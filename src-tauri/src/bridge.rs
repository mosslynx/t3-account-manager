use crate::catalog::Res;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read},
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use url::Url;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BridgeRoute {
    pub local_port: u16,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BridgeConfig {
    /// Optional local HTTP front proxy "host:port" (e.g. "127.0.0.1:7897"); None = direct SOCKS5.
    pub front_addr: Option<String>,
    pub routes: Vec<BridgeRoute>,
}

const IO_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_HEADER_BYTES: usize = 64 * 1024;

pub fn run_from_stdin() -> Res<()> {
    let mut input = Vec::new();
    io::stdin()
        .read_to_end(&mut input)
        .map_err(|_| "无法读取桥接配置")?;
    let cfg: BridgeConfig = serde_json::from_slice(&input).map_err(|_| "桥接配置格式无效")?;
    if cfg.routes.is_empty() {
        return Err("没有可启动的静态线路".into());
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(4)
        .build()
        .map_err(|_| "无法初始化异步运行时")?;
    rt.block_on(serve_bridge(cfg))
}

async fn serve_bridge(cfg: BridgeConfig) -> Res<()> {
    let mut listeners = Vec::with_capacity(cfg.routes.len());
    for route in &cfg.routes {
        let addr = SocketAddr::from(([127, 0, 0, 1], route.local_port));
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|_| format!("本地端口 {} 绑定失败或被占用", route.local_port))?;
        listeners.push((listener, route.clone()));
    }
    let front = cfg.front_addr;
    let mut handles = Vec::with_capacity(listeners.len());
    for (listener, route) in listeners {
        let front = front.clone();
        handles.push(tokio::spawn(async move {
            loop {
                let Ok((client, _)) = listener.accept().await else {
                    continue;
                };
                let _ = client.set_nodelay(true);
                let route = route.clone();
                let front = front.clone();
                tokio::spawn(async move {
                    let _ = handle_client(client, route, front).await;
                });
            }
        }));
    }
    for h in handles {
        let _ = h.await;
    }
    Ok(())
}

async fn read_until_headers_end(stream: &mut TcpStream) -> io::Result<(Vec<u8>, usize)> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 2048];
    loop {
        if let Some(pos) = find_header_end(&buf) {
            return Ok((buf, pos));
        }
        if buf.len() >= MAX_HEADER_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "headers too large",
            ));
        }
        let n = timeout(IO_TIMEOUT, stream.read(&mut tmp))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "header timeout"))??;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof"));
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

fn parse_host_port(authority: &str, default_port: u16) -> Option<(String, u16)> {
    let authority = authority.trim();
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        let port = if let Some(p) = tail.strip_prefix(':') {
            p.parse::<u16>().ok()?
        } else {
            default_port
        };
        return Some((host.to_owned(), port));
    }
    if let Some((host, p)) = authority.rsplit_once(':') {
        if !host.is_empty() {
            if let Ok(port) = p.parse::<u16>() {
                return Some((host.to_owned(), port));
            }
        }
    }
    if !authority.is_empty() {
        Some((authority.to_owned(), default_port))
    } else {
        None
    }
}

async fn handle_client(
    mut client: TcpStream,
    route: BridgeRoute,
    front_addr: Option<String>,
) -> io::Result<()> {
    let (buf, header_end) = read_until_headers_end(&mut client).await?;
    let header_text = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = header_text.split("\r\n");
    let first_line = lines.next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let version = parts.next().unwrap_or("HTTP/1.1");

    if method.eq_ignore_ascii_case("CONNECT") {
        let Some((dest_host, dest_port)) = parse_host_port(target, 443) else {
            let _ = client
                .write_all(
                    b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            return Ok(());
        };
        let mut upstream = match dial_via_socks5(
            &route,
            front_addr.as_deref(),
            &dest_host,
            dest_port,
        )
        .await
        {
            Ok(s) => s,
            Err(_) => {
                let _ = client
                    .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
                return Ok(());
            }
        };
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await?;
        if header_end < buf.len() {
            upstream.write_all(&buf[header_end..]).await?;
        }
        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
        return Ok(());
    }

    // Plain HTTP proxy request (e.g., GET http://example.com/path HTTP/1.1)
    let Ok(url) = Url::parse(target) else {
        let _ = client
            .write_all(
                b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await;
        return Ok(());
    };
    let Some(dest_host) = url.host_str() else {
        let _ = client
            .write_all(
                b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await;
        return Ok(());
    };
    let dest_port = url.port_or_known_default().unwrap_or(80);
    let mut upstream =
        match dial_via_socks5(&route, front_addr.as_deref(), dest_host, dest_port).await {
            Ok(s) => s,
            Err(_) => {
                let _ = client
                .write_all(
                    b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
                return Ok(());
            }
        };
    let mut path_and_query = url.path().to_owned();
    if path_and_query.is_empty() {
        path_and_query.push('/');
    }
    if let Some(q) = url.query() {
        path_and_query.push('?');
        path_and_query.push_str(q);
    }
    let mut rebuilt = format!("{method} {path_and_query} {version}\r\n");
    for line in lines {
        if line.is_empty() {
            break;
        }
        if line.to_ascii_lowercase().starts_with("proxy-connection:") {
            continue;
        }
        rebuilt.push_str(line);
        rebuilt.push_str("\r\n");
    }
    rebuilt.push_str("Connection: close\r\n\r\n");
    upstream.write_all(rebuilt.as_bytes()).await?;
    if header_end < buf.len() {
        upstream.write_all(&buf[header_end..]).await?;
    }
    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
    Ok(())
}

pub async fn dial_via_socks5(
    route: &BridgeRoute,
    front_addr: Option<&str>,
    dest_host: &str,
    dest_port: u16,
) -> io::Result<TcpStream> {
    let mut stream = if let Some(front) = front_addr {
        let mut s = timeout(IO_TIMEOUT, TcpStream::connect(front))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "front connect timeout"))??;
        let _ = s.set_nodelay(true);
        let connect_req = format!(
            "CONNECT {}:{} HTTP/1.1\r\nHost: {}:{}\r\nProxy-Connection: Keep-Alive\r\n\r\n",
            route.host, route.port, route.host, route.port
        );
        timeout(IO_TIMEOUT, s.write_all(connect_req.as_bytes()))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "front write timeout"))??;
        let (resp, header_end) = read_until_headers_end(&mut s).await?;
        let status_line = String::from_utf8_lossy(&resp[..header_end])
            .lines()
            .next()
            .unwrap_or("")
            .to_owned();
        let ok = status_line
            .split_whitespace()
            .nth(1)
            .is_some_and(|code| code.starts_with('2'));
        if !ok {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                "front proxy rejected tunnel",
            ));
        }
        s
    } else {
        let s = timeout(
            IO_TIMEOUT,
            TcpStream::connect((route.host.as_str(), route.port)),
        )
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "socks5 connect timeout"))??;
        let _ = s.set_nodelay(true);
        s
    };

    // RFC 1928 method negotiation: username/password auth (0x02)
    timeout(IO_TIMEOUT, stream.write_all(&[0x05, 0x01, 0x02]))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "socks5 greeting timeout"))??;
    let mut greeting = [0u8; 2];
    timeout(IO_TIMEOUT, stream.read_exact(&mut greeting))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "socks5 greeting read timeout"))??;
    if greeting != [0x05, 0x02] {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "socks5 server rejected auth method",
        ));
    }

    // RFC 1929 username/password subnegotiation
    let ubytes = route.username.as_bytes();
    let pbytes = route.password.as_bytes();
    if ubytes.is_empty() || ubytes.len() > 255 || pbytes.is_empty() || pbytes.len() > 255 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid socks5 credentials",
        ));
    }
    let mut auth = Vec::with_capacity(3 + ubytes.len() + pbytes.len());
    auth.push(0x01);
    auth.push(ubytes.len() as u8);
    auth.extend_from_slice(ubytes);
    auth.push(pbytes.len() as u8);
    auth.extend_from_slice(pbytes);
    timeout(IO_TIMEOUT, stream.write_all(&auth))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "socks5 auth write timeout"))??;
    let mut auth_rep = [0u8; 2];
    timeout(IO_TIMEOUT, stream.read_exact(&mut auth_rep))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "socks5 auth read timeout"))??;
    if auth_rep[1] != 0x00 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "socks5 auth failed",
        ));
    }

    // RFC 1928 CONNECT request (remote DNS via ATYP=0x03 for hostnames)
    let mut req = Vec::with_capacity(7 + dest_host.len());
    req.extend_from_slice(&[0x05, 0x01, 0x00]);
    if let Ok(ip) = dest_host.parse::<IpAddr>() {
        match ip {
            IpAddr::V4(v4) => {
                req.push(0x01);
                req.extend_from_slice(&v4.octets());
            }
            IpAddr::V6(v6) => {
                req.push(0x04);
                req.extend_from_slice(&v6.octets());
            }
        }
    } else {
        let hbytes = dest_host.as_bytes();
        if hbytes.is_empty() || hbytes.len() > 255 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid target host",
            ));
        }
        req.push(0x03);
        req.push(hbytes.len() as u8);
        req.extend_from_slice(hbytes);
    }
    req.extend_from_slice(&dest_port.to_be_bytes());
    timeout(IO_TIMEOUT, stream.write_all(&req))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "socks5 connect write timeout"))??;

    let mut rep = [0u8; 4];
    timeout(IO_TIMEOUT, stream.read_exact(&mut rep))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "socks5 connect read timeout"))??;
    if rep[0] != 0x05 || rep[1] != 0x00 {
        return Err(io::Error::new(
            io::ErrorKind::ConnectionRefused,
            "socks5 connect rejected",
        ));
    }
    let drain_len = match rep[3] {
        0x01 => 4 + 2,
        0x04 => 16 + 2,
        0x03 => {
            let mut l = [0u8; 1];
            timeout(IO_TIMEOUT, stream.read_exact(&mut l))
                .await
                .map_err(|_| {
                    io::Error::new(io::ErrorKind::TimedOut, "socks5 domain len timeout")
                })??;
            l[0] as usize + 2
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid socks5 atyp",
            ))
        }
    };
    let mut discard = vec![0u8; drain_len];
    timeout(IO_TIMEOUT, stream.read_exact(&mut discard))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "socks5 bound addr timeout"))??;

    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn spawn_mock_socks5(expected_user: &'static str, expected_pass: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut greet = [0u8; 3];
                    if s.read_exact(&mut greet).await.is_err() || greet != [5, 1, 2] {
                        return;
                    }
                    let _ = s.write_all(&[5, 2]).await;
                    let mut hdr = [0u8; 2];
                    if s.read_exact(&mut hdr).await.is_err() {
                        return;
                    }
                    let mut u = vec![0u8; hdr[1] as usize];
                    let _ = s.read_exact(&mut u).await;
                    let mut pl = [0u8; 1];
                    let _ = s.read_exact(&mut pl).await;
                    let mut p = vec![0u8; pl[0] as usize];
                    let _ = s.read_exact(&mut p).await;
                    if u != expected_user.as_bytes() || p != expected_pass.as_bytes() {
                        let _ = s.write_all(&[1, 1]).await;
                        return;
                    }
                    let _ = s.write_all(&[1, 0]).await;
                    let mut req = [0u8; 4];
                    if s.read_exact(&mut req).await.is_err() {
                        return;
                    }
                    let target_host = match req[3] {
                        1 => {
                            let mut b = [0u8; 4];
                            let _ = s.read_exact(&mut b).await;
                            std::net::Ipv4Addr::from(b).to_string()
                        }
                        3 => {
                            let mut l = [0u8; 1];
                            let _ = s.read_exact(&mut l).await;
                            let mut d = vec![0u8; l[0] as usize];
                            let _ = s.read_exact(&mut d).await;
                            String::from_utf8_lossy(&d).into_owned()
                        }
                        _ => return,
                    };
                    let mut pb = [0u8; 2];
                    let _ = s.read_exact(&mut pb).await;
                    let target_port = u16::from_be_bytes(pb);
                    if let Ok(mut target) =
                        TcpStream::connect((target_host.as_str(), target_port)).await
                    {
                        let _ = s.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0]).await;
                        let _ = tokio::io::copy_bidirectional(&mut s, &mut target).await;
                    } else {
                        let _ = s.write_all(&[5, 4, 0, 1, 0, 0, 0, 0, 0, 0]).await;
                    }
                });
            }
        });
        port
    }

    async fn spawn_mock_front_http_proxy() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let Ok((buf, end)) = read_until_headers_end(&mut s).await else {
                        return;
                    };
                    let line = String::from_utf8_lossy(&buf[..end])
                        .lines()
                        .next()
                        .unwrap_or("")
                        .to_owned();
                    let target = line.split_whitespace().nth(1).unwrap_or("");
                    if let Ok(mut up) = TcpStream::connect(target).await {
                        let _ = s
                            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                            .await;
                        let _ = tokio::io::copy_bidirectional(&mut s, &mut up).await;
                    }
                });
            }
        });
        port
    }

    async fn spawn_echo_target() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 64];
                    if let Ok(n) = s.read(&mut buf).await {
                        let _ = s.write_all(&buf[..n]).await;
                    }
                });
            }
        });
        port
    }

    #[tokio::test]
    async fn bridge_direct_and_chained_socks5_and_fail_closed() {
        let socks_port = spawn_mock_socks5("alice", "secret").await;
        let front_port = spawn_mock_front_http_proxy().await;
        let echo_port = spawn_echo_target().await;

        let route = BridgeRoute {
            local_port: 0,
            host: "127.0.0.1".into(),
            port: socks_port,
            username: "alice".into(),
            password: "secret".into(),
        };

        // 1. Direct SOCKS5 (no Clash front proxy)
        let mut s1 = dial_via_socks5(&route, None, "127.0.0.1", echo_port)
            .await
            .unwrap();
        s1.write_all(b"PING_DIRECT").await.unwrap();
        let mut out = [0u8; 11];
        s1.read_exact(&mut out).await.unwrap();
        assert_eq!(&out, b"PING_DIRECT");

        // 2. Chained via front HTTP proxy -> SOCKS5
        let front_addr = format!("127.0.0.1:{front_port}");
        let mut s2 = dial_via_socks5(&route, Some(&front_addr), "127.0.0.1", echo_port)
            .await
            .unwrap();
        s2.write_all(b"PING_CHAIN!").await.unwrap();
        s2.read_exact(&mut out).await.unwrap();
        assert_eq!(&out, b"PING_CHAIN!");

        // 3. Wrong credentials must fail closed
        let bad = BridgeRoute {
            password: "wrong".into(),
            ..route.clone()
        };
        assert!(dial_via_socks5(&bad, None, "127.0.0.1", echo_port)
            .await
            .is_err());

        // 4. Unreachable front proxy must fail closed
        assert!(
            dial_via_socks5(&route, Some("127.0.0.1:1"), "127.0.0.1", echo_port)
                .await
                .is_err()
        );
    }
}

use crate::{
    catalog::{endpoint, home, instance, proxy_key, read, Res, KEYS},
    env_config::{self, active_front_proxy},
};
use serde_json::{json, Value};
use std::{
    fs, fs::OpenOptions, io::Write, net::TcpStream, os::windows::fs::OpenOptionsExt, path::Path,
    time::Duration,
};
use tempfile::NamedTempFile;
use url::Url;

#[cfg(test)]
const CLASH: &str = "http://127.0.0.1:7897";

pub fn needs_clash(raw: &str) -> bool {
    match raw.trim_end_matches('/').rsplit_once(':') {
        Some(("http://127.0.0.1" | "http://localhost", port)) => {
            matches!(port.parse::<u16>(), Ok(18080 | 18082..=18099))
        }
        _ => false,
    }
}

fn check_route_with_front(
    raw: &str,
    front: Option<&str>,
    mut connect: impl FnMut(&str) -> Res<()>,
) -> Res<()> {
    let address = endpoint(raw)?;
    if needs_clash(&address) {
        if let Some(front_addr) = front {
            connect(front_addr)
                .map_err(|_| format!("前置代理 {front_addr} 不可达，请先启动或切换直连模式。"))?;
            connect(&address).map_err(|_| format!("前置代理可达，本地桥接 {address} 不可达。"))
        } else {
            connect(&address).map_err(|_| format!("本地桥接 {address} 不可达。"))
        }
    } else {
        connect(&address)
    }
}
#[cfg(test)]
fn check_route(raw: &str, connect: impl FnMut(&str) -> Res<()>) -> Res<()> {
    check_route_with_front(raw, Some(CLASH), connect)
}
pub fn probe(raw: &str) -> Res<()> {
    let front = active_front_proxy(&env_config::load());
    check_route_with_front(raw, front.as_deref(), connect_tcp)
}
fn connect_tcp(raw: &str) -> Res<()> {
    let url = Url::parse(&endpoint(raw)?).map_err(|_| "代理地址无效")?;
    let addrs = url.socket_addrs(|| None).map_err(|_| "代理主机无法解析")?;
    for addr in addrs.into_iter().take(3) {
        if TcpStream::connect_timeout(&addr, Duration::from_secs(3)).is_ok() {
            return Ok(());
        }
    }
    Err("代理端口连接失败，请检查代理是否运行和地址是否正确。".into())
}
#[tauri::command]
pub async fn test_proxy(raw: String) -> Res<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let front = active_front_proxy(&env_config::load());
        probe(&raw)?;
        Ok(if needs_clash(&endpoint(&raw)?) {
            if front.is_some() {
                "前置代理与内置桥接端口均可达，静态出口尚未验证。"
            } else {
                "直连模式内置桥接端口可达，静态出口尚未验证。"
            }
        } else {
            "TCP 端口可达，尚未验证协议、身份或出口 IP。"
        }
        .into())
    })
    .await
    .map_err(|_| "检测任务失败")?
}

// Store only a single reversible change. Never duplicate the full T3 settings file.
pub(crate) fn write_json(dir: &Path, path: &Path, value: &Value) -> Res<()> {
    let mut f = NamedTempFile::new_in(dir).map_err(|_| "无法创建临时配置")?;
    let data = serde_json::to_vec_pretty(value).map_err(|_| "序列化失败")?;
    f.write_all(&data)
        .and_then(|_| f.write_all(b"\n"))
        .and_then(|_| f.as_file().sync_all())
        .map_err(|_| "无法写入临时配置")?;
    f.persist(path)
        .map_err(|_| "无法原子替换配置，请检查文件是否被占用")?;
    Ok(())
}
fn update(dir: &Path, id: &str, expected: Option<String>, raw: &str) -> Res<()> {
    let next = if raw.is_empty() {
        None
    } else {
        Some(endpoint(raw)?)
    };
    // T3 keeps this SQLite file open for the lifetime of the server on Windows.
    let _guard = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(dir.join("server-owner.sqlite"))
        .map_err(|_| "请先完全退出 T3 和后台服务，或检查服务锁文件是否可用。")?;
    let original = read(dir)?;
    let mut cfg = original.clone();
    let v = &mut cfg["providerInstances"][id];
    let prev = instance(id, v).ok_or("实例不存在，请刷新")?;
    if prev.protected || prev.proxy != expected {
        return Err("代理为受保护配置或已发生变化，请刷新".into());
    }
    if prev.proxy == next {
        return Err("代理没有变化".into());
    }
    let mut env = v["environment"].as_array().cloned().unwrap_or_default();
    env.retain(|e| !proxy_key(e));
    if let Some(ref address) = next {
        for key in KEYS {
            env.push(json!({"name":key,"value":address,"sensitive":false}))
        }
    }
    v["environment"] = Value::Array(env);
    if read(dir)? != original {
        return Err("T3 配置已变更，未保存".into());
    }
    let backup = dir.join("account-manager-network-undo.json");
    write_json(
        dir,
        &backup,
        &json!({"id":id,"before":prev.proxy,"after":next}),
    )?;
    write_json(dir, &dir.join("settings.json"), &cfg)?;
    if read(dir)? != cfg {
        return Err("回读不一致，请核对 T3 配置。".into());
    }
    Ok(())
}
#[tauri::command]
pub fn save_proxy(id: String, expected: Option<String>, raw: String) -> Res<()> {
    update(&home()?, &id, expected, &raw)
}
#[tauri::command]
pub fn undo_proxy(id: String, expected: Option<String>) -> Res<()> {
    undo(&home()?, &id, expected)
}
fn undo(dir: &Path, id: &str, expected: Option<String>) -> Res<()> {
    #[derive(serde::Deserialize)]
    struct Undo {
        id: String,
        before: Option<String>,
        after: Option<String>,
    }
    let file = fs::read(dir.join("account-manager-network-undo.json"))
        .map_err(|_| "没有可撤销的网络修改")?;
    let undo: Undo = serde_json::from_slice(&file).map_err(|_| "无法读取撤销记录")?;
    if id != undo.id || expected != undo.after {
        return Err("最近一次修改与该实例不匹配，未执行撤销。".into());
    }
    update(dir, id, expected, &undo.before.unwrap_or_default())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bridge_needs_clash_first() {
        let bridge = "http://127.0.0.1:18080";
        for failure in [CLASH, bridge, ""] {
            let mut calls = vec![];
            let result = check_route(bridge, |s| {
                calls.push(s.to_owned());
                if s == failure {
                    Err("closed".into())
                } else {
                    Ok(())
                }
            });
            assert_eq!(calls[0], CLASH);
            assert_eq!(calls.len(), if failure == CLASH { 1 } else { 2 });
            assert_eq!(result.is_ok(), failure.is_empty());
            if calls.len() == 2 {
                assert_eq!(calls[1], bridge)
            }
        }
        assert!(check_route("http://localhost:18080/", |s| {
            assert_eq!(s, CLASH);
            Err("closed".into())
        })
        .is_err());
        for port in [18082, 18083, 18084, 18099] {
            let address = format!("http://127.0.0.1:{port}");
            let mut calls = vec![];
            let result = check_route(&address, |s| {
                calls.push(s.to_owned());
                if s == CLASH {
                    Ok(())
                } else {
                    Err("closed".into())
                }
            });
            assert_eq!(calls, [CLASH, address.as_str()]);
            assert!(result.unwrap_err().contains(&address));
        }
        assert!(!needs_clash("http://localhost:18081"));
        assert!(!needs_clash("http://example.org:18082"));
        check_route("socks5://localhost:9000", |s| {
            assert_eq!(s, "socks5://localhost:9000");
            Ok(())
        })
        .unwrap();
    }
    #[test]
    fn network_roundtrip_and_conflict() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        let env = json!([{"name":"NO_PROXY","value":"localhost"},{"name":"OTHER","sensitive":true,"value":"never-copy"}]);
        let cfg = json!({"unrelated":true,"providerInstances":{"x":{"driver":"codex","environment":env},"y":{"driver":"antigravity"}}});
        write_json(dir, &dir.join("settings.json"), &cfg).unwrap();
        let addr = "http://127.0.0.1:7890";
        let lock = fs::File::create(dir.join("server-owner.sqlite")).unwrap();
        assert!(update(dir, "x", None, addr).is_err());
        drop(lock);
        update(dir, "x", None, addr).unwrap();
        let saved = read(dir).unwrap();
        assert_eq!(
            saved["providerInstances"]["y"],
            cfg["providerInstances"]["y"]
        );
        assert_eq!(
            saved["providerInstances"]["x"]["environment"]
                .as_array()
                .unwrap()
                .len(),
            5
        );
        assert!(update(dir, "x", None, "").is_err());
        assert!(undo(dir, "y", Some(addr.into())).is_err());
        assert!(
            !fs::read_to_string(dir.join("account-manager-network-undo.json"))
                .unwrap()
                .contains("never-copy")
        );
        undo(dir, "x", Some(addr.into())).unwrap();
        assert_eq!(read(dir).unwrap(), cfg);
    }
    #[test]
    fn replacing_existing_settings_is_supported() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("settings.json");
        fs::write(&path, b"old").unwrap();
        write_json(d.path(), &path, &json!({"new":true})).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "{\n  \"new\": true\n}\n");
    }
    #[test]
    fn tcp_check() {
        let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let s = format!("http://{}", srv.local_addr().unwrap());
        probe(&s).unwrap();
    }
}

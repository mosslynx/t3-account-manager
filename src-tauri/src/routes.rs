use crate::{
    bridge::{BridgeConfig, BridgeRoute},
    catalog::{digest, Res},
    env_config::{self, active_front_proxy, resolve_curl_exe, tcp_reachable},
    win32::{
        dpapi_protect, dpapi_unprotect, find_pids_by_exe_name, is_pid_matching_exe, terminate_pid,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, OpenOptions},
    io::Write,
    net::{IpAddr, Ipv4Addr, TcpListener, TcpStream},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

const SITES: [&str; 2] = ["https://api.ipify.org", "https://checkip.amazonaws.com"];

pub fn allowed_route_port(key: &str) -> Option<u16> {
    match key {
        "antigravity" => Some(18082),
        "codex" => Some(18083),
        other => other
            .strip_prefix("extra-")
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|p| (18084..=18099).contains(p)),
    }
}

pub fn ordered_route_keys() -> Vec<String> {
    let mut keys = vec!["antigravity".to_owned(), "codex".to_owned()];
    for p in 18084..=18099 {
        keys.push(format!("extra-{p}"));
    }
    keys
}

pub fn routes_root() -> Res<PathBuf> {
    Ok(env_config::app_root()?.join("routes"))
}

pub fn routes_vault_path(root: &Path) -> PathBuf {
    root.join("upstreams.dpapi")
}

pub fn routes_labels_path(root: &Path) -> PathBuf {
    root.join("labels.json")
}

pub fn sanitize_route_label(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|&c| (c as u32) >= 32)
        .take(40)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub fn load_route_labels_in(root: &Path) -> BTreeMap<String, String> {
    let Ok(bytes) = fs::read(routes_labels_path(root)) else {
        return BTreeMap::new();
    };
    let Ok(raw_map) = serde_json::from_slice::<BTreeMap<String, String>>(&bytes) else {
        return BTreeMap::new();
    };
    raw_map
        .into_iter()
        .filter_map(|(k, v)| {
            allowed_route_port(&k)?;
            let clean = sanitize_route_label(&v);
            (!clean.is_empty()).then_some((k, clean))
        })
        .collect()
}

pub fn save_route_labels_in(root: &Path, labels: &BTreeMap<String, String>) -> Res<()> {
    let mut cleaned = BTreeMap::new();
    for (k, v) in labels {
        if allowed_route_port(k).is_none() {
            continue;
        }
        let clean = sanitize_route_label(v);
        if !clean.is_empty() {
            cleaned.insert(k.clone(), clean);
        }
    }
    let payload = serde_json::to_vec_pretty(&cleaned).map_err(|_| "序列化线路名称失败")?;
    atomic_write_bytes(&routes_labels_path(root), &payload)
}

fn bridge_pid_path(root: &Path) -> PathBuf {
    root.join("bridge.pid")
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
struct BridgePidInfo {
    pid: u32,
    exe: String,
    ports: Vec<u16>,
    front: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ParsedRoute {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
}

pub fn is_global_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || ip.is_unspecified()
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0 && ip.octets()[2] == 0)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 240)
}

pub fn parse_route_entry(raw: &str) -> Res<ParsedRoute> {
    let mut parts = raw.splitn(4, ':');
    let host = parts.next().unwrap_or("");
    let port_s = parts.next().unwrap_or("");
    let user = parts.next().unwrap_or("");
    let pass = parts.next().unwrap_or("");
    let ip: Ipv4Addr = host.parse().map_err(|_| "线路 IPv4 地址无效")?;
    let port: u16 = port_s
        .parse()
        .ok()
        .filter(|&p| p >= 1)
        .ok_or("线路端口无效")?;
    if user.is_empty() || pass.is_empty() {
        return Err("线路认证信息无效".into());
    }
    Ok(ParsedRoute {
        host: ip.to_string(),
        port,
        username: user.to_owned(),
        password: pass.to_owned(),
    })
}

pub fn routes_revision_in(root: &Path) -> String {
    let path = routes_vault_path(root);
    fs::read(path)
        .map(|bytes| {
            use sha2::{Digest, Sha256};
            Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        })
        .unwrap_or_default()
}

pub fn load_routes_map_in(root: &Path) -> Res<BTreeMap<String, String>> {
    let path = routes_vault_path(root);
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let blob = fs::read(&path).map_err(|_| "无法读取本机加密线路配置")?;
    let plain = dpapi_unprotect(&blob)?;
    let map: BTreeMap<String, String> =
        serde_json::from_slice(&plain).map_err(|_| "本机加密线路配置格式异常")?;
    for (k, v) in &map {
        if allowed_route_port(k).is_none() {
            return Err("线路配置包含无效端口标识".into());
        }
        parse_route_entry(v)?;
    }
    Ok(map)
}

pub fn atomic_write_bytes(path: &Path, data: &[u8]) -> Res<()> {
    let parent = path.parent().ok_or("无效路径")?;
    fs::create_dir_all(parent).map_err(|_| "无法创建配置目录")?;
    let mut f = NamedTempFile::new_in(parent).map_err(|_| "无法创建临时文件")?;
    f.write_all(data)
        .and_then(|_| f.as_file().sync_all())
        .map_err(|_| "无法写入临时文件")?;
    f.persist(path).map_err(|_| "无法原子替换配置文件")?;
    Ok(())
}

pub fn save_routes_map_in(root: &Path, map: &BTreeMap<String, String>) -> Res<String> {
    for (k, v) in map {
        if allowed_route_port(k).is_none() {
            return Err("线路配置包含无效端口标识".into());
        }
        parse_route_entry(v)?;
    }
    let payload = serde_json::to_vec(map).map_err(|_| "序列化线路失败")?;
    let blob = dpapi_protect(&payload, "T3 routes")?;
    let path = routes_vault_path(root);
    atomic_write_bytes(&path, &blob)?;
    Ok(routes_revision_in(root))
}

fn port_open(port: u16) -> bool {
    TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(450),
    )
    .is_ok()
}

fn front_host_port(front_url: Option<&str>) -> Option<String> {
    let raw = front_url?;
    let u = url::Url::parse(raw).ok()?;
    let host = u.host_str()?;
    let port = u.port_or_known_default()?;
    Some(format!("{host}:{port}"))
}

fn read_owned_bridge(root: &Path) -> Option<BridgePidInfo> {
    let raw = fs::read(bridge_pid_path(root)).ok()?;
    let info: BridgePidInfo = serde_json::from_slice(&raw).ok()?;
    if is_pid_matching_exe(info.pid, Path::new(&info.exe)) {
        Some(info)
    } else {
        let _ = fs::remove_file(bridge_pid_path(root));
        None
    }
}

fn stop_legacy_mihomo_bridge(root: &Path) {
    // Only legacy v0.1 verge-mihomo creates cache.db inside the routes directory.
    if !root.join("cache.db").exists() {
        return;
    }
    let pids = find_pids_by_exe_name("verge-mihomo.exe");
    if pids.is_empty() {
        return;
    }
    let marker = root.to_string_lossy().to_ascii_lowercase();
    if marker.is_empty() {
        return;
    }
    let ps = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
        .join("System32\\WindowsPowerShell\\v1.0\\powershell.exe");
    let Ok(mut child) = Command::new(ps)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_Process -Filter \"Name='verge-mihomo.exe'\" | ForEach-Object { \"$($_.ProcessId)`t$($_.CommandLine)\" }",
        ])
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return;
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < Duration::from_secs(3) => {
                thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        }
    }
    let Ok(out) = child.wait_with_output() else {
        return;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let Some((pid_s, cmd)) = line.split_once('\t') else {
            continue;
        };
        let cmd_low = cmd.to_ascii_lowercase();
        if cmd_low.contains(&marker) && cmd_low.contains("-d") {
            if let Ok(pid) = pid_s.trim().parse::<u32>() {
                let _ = terminate_pid(pid, 4000);
            }
        }
    }
}

pub(crate) fn stop_bridge_in(root: &Path) -> Res<()> {
    if let Some(info) = read_owned_bridge(root) {
        let _ = terminate_pid(info.pid, 4000);
    }
    stop_legacy_mihomo_bridge(root);
    let _ = fs::remove_file(bridge_pid_path(root));
    Ok(())
}

pub(crate) fn stop_bridge_if_running() -> Res<()> {
    let root = routes_root()?;
    stop_bridge_in(&root)
}

fn start_builtin_bridge(
    root: &Path,
    routes: &BTreeMap<String, String>,
    front_url: Option<&str>,
) -> Res<BridgePidInfo> {
    let mut bridge_routes = Vec::new();
    let mut ports = Vec::new();
    for key in ordered_route_keys() {
        let Some(raw) = routes.get(&key) else {
            continue;
        };
        let local_port = allowed_route_port(&key).ok_or("无效线路端口")?;
        let parsed = parse_route_entry(raw)?;
        // Verify local port is free before spawning
        if TcpListener::bind(("127.0.0.1", local_port)).is_err() {
            return Err(format!(
                "本地端口 {local_port} 已被旧桥接或其他程序占用，请先释放端口后重试"
            ));
        }
        ports.push(local_port);
        bridge_routes.push(BridgeRoute {
            local_port,
            host: parsed.host,
            port: parsed.port,
            username: parsed.username,
            password: parsed.password,
        });
    }
    if bridge_routes.is_empty() {
        return Err("没有可启动的静态线路".into());
    }
    let exe = std::env::current_exe().map_err(|_| "无法定位当前程序路径")?;
    let cfg = BridgeConfig {
        front_addr: front_host_port(front_url),
        routes: bridge_routes,
    };
    let payload = serde_json::to_vec(&cfg).map_err(|_| "序列化桥接配置失败")?;

    // CREATE_NO_WINDOW (0x08000000) | DETACHED_PROCESS (0x00000008) | CREATE_NEW_PROCESS_GROUP (0x00000200)
    // Detaches the bridge cleanly so it keeps serving T3 Code even after closing the GUI window.
    let mut child = Command::new(&exe)
        .arg("--bridge")
        .creation_flags(0x08000000 | 0x00000200)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动内置代理桥接进程")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&payload)
            .map_err(|_| "向内置桥接传入配置失败")?;
    }

    let pid = child.id();
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            return Err("内置代理桥接启动后异常退出，请检查端口占用".into());
        }
        if ports.iter().all(|&p| port_open(p)) {
            let info = BridgePidInfo {
                pid,
                exe: exe.to_string_lossy().into_owned(),
                ports,
                front: front_url.map(str::to_owned),
            };
            let _ = atomic_write_bytes(
                &bridge_pid_path(root),
                &serde_json::to_vec(&info).unwrap_or_default(),
            );
            return Ok(info);
        }
        thread::sleep(Duration::from_millis(80));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err("内置代理桥接启动超时".into())
}

fn external_ip(curl: &Path, port: u16, site: &str) -> Option<String> {
    let mut child = Command::new(curl)
        .args([
            "-q",
            "-fsS",
            "--max-time",
            "15",
            "--noproxy",
            "localhost",
            "--proxy",
            &format!("http://127.0.0.1:{port}"),
            site,
        ])
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let out = child.wait_with_output().ok()?;
                let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                let ip: IpAddr = text.parse().ok()?;
                return Some(ip.to_string());
            }
            Ok(None) if start.elapsed() < Duration::from_secs(20) => {
                thread::sleep(Duration::from_millis(40));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

fn measure_routes(routes: &BTreeMap<String, String>) -> HashMap<String, Vec<Option<String>>> {
    let Ok(curl) = resolve_curl_exe() else {
        return HashMap::new();
    };
    let mut jobs = Vec::new();
    for key in ordered_route_keys() {
        if !routes.contains_key(&key) {
            continue;
        }
        let Some(port) = allowed_route_port(&key) else {
            continue;
        };
        for site in SITES {
            let k = key.clone();
            let c = curl.clone();
            let s = site.to_owned();
            jobs.push((k, thread::spawn(move || external_ip(&c, port, &s))));
        }
    }
    let mut readings: HashMap<String, Vec<Option<String>>> = HashMap::new();
    for (k, handle) in jobs {
        readings
            .entry(k)
            .or_default()
            .push(handle.join().ok().flatten());
    }
    readings
}

fn replace_route_in_map(
    routes: &BTreeMap<String, String>,
    request: &Value,
) -> Res<(String, BTreeMap<String, String>)> {
    let req_key = request["key"].as_str().unwrap_or("").trim();
    let key = if req_key.is_empty() {
        ordered_route_keys()
            .into_iter()
            .find(|k| !routes.contains_key(k))
            .ok_or("已达到本机静态线路上限")?
    } else if routes.contains_key(req_key) {
        req_key.to_owned()
    } else {
        return Err("线路已变化，请刷新".into());
    };

    let host = request["host"].as_str().unwrap_or("").trim();
    let port = request["port"].as_u64().unwrap_or(0);
    let username = request["username"].as_str().unwrap_or("");
    let password = request["password"].as_str().unwrap_or("");

    let valid_ip = host.parse::<Ipv4Addr>().is_ok_and(is_global_ipv4);
    if !valid_ip
        || !(1..=65535).contains(&port)
        || username.contains(':')
        || username
            .chars()
            .chain(password.chars())
            .any(|c| (c as u32) < 32)
    {
        return Err("请核对公网 IPv4、端口和认证信息".into());
    }
    if username.is_empty() || password.is_empty() {
        return Err("修改或新增线路时请填写用户名和密码".into());
    }
    let mut updated = routes.clone();
    updated.insert(key.clone(), format!("{host}:{port}:{username}:{password}"));
    if &updated == routes {
        return Err("线路没有变化".into());
    }
    Ok((key, updated))
}

fn acquire_routes_lock(root: &Path) -> Res<fs::File> {
    fs::create_dir_all(root).map_err(|_| "无法创建线路目录")?;
    OpenOptions::new()
        .write(true)
        .create(true)
        .share_mode(0)
        .open(root.join("manager.lock"))
        .map_err(|_| "线路组件忙，请稍后重试".into())
}

fn manage_in(root: &Path, request: &Value) -> Res<Value> {
    let _lock = acquire_routes_lock(root)?;
    let action = request["action"].as_str().unwrap_or("");
    let env_cfg = env_config::load();
    let front_url = active_front_proxy(&env_cfg);
    let front_ok = match front_url.as_deref() {
        Some(url) => tcp_reachable(url, 1200),
        None => true,
    };

    let mut version = routes_revision_in(root);
    let mut routes = load_routes_map_in(root)?;
    let mut labels = load_route_labels_in(root);
    let mut readings: HashMap<String, Vec<Option<String>>> = HashMap::new();
    let mut warning = String::new();
    let mut running = false;

    if action == "save" {
        let expected_rev = request["revision"].as_str().unwrap_or("");
        if expected_rev != version {
            return Err("配置已变化，请刷新".into());
        }
        let req_key = request["key"].as_str().unwrap_or("").trim();
        let req_label = sanitize_route_label(request["label"].as_str().unwrap_or(""));
        let req_host = request["host"].as_str().unwrap_or("").trim();
        let req_port = request["port"].as_u64().unwrap_or(0);
        let req_user = request["username"].as_str().unwrap_or("");
        let req_pass = request["password"].as_str().unwrap_or("");

        // Fast path: rename-only edit on an existing route (host/port unchanged & empty credentials)
        let rename_only = !req_key.is_empty()
            && req_user.is_empty()
            && req_pass.is_empty()
            && routes
                .get(req_key)
                .and_then(|raw| parse_route_entry(raw).ok())
                .is_some_and(|cur| cur.host == req_host && u64::from(cur.port) == req_port);

        if rename_only {
            let prev_label = labels.get(req_key).map(String::as_str).unwrap_or("");
            if req_label == prev_label {
                return Err("线路名称与配置均没有变化".into());
            }
            if req_label.is_empty() {
                labels.remove(req_key);
            } else {
                labels.insert(req_key.to_owned(), req_label);
            }
            save_route_labels_in(root, &labels)?;
            let expected_ports: Vec<u16> = ordered_route_keys()
                .into_iter()
                .filter(|k| routes.contains_key(k))
                .filter_map(|k| allowed_route_port(&k))
                .collect();
            running = !expected_ports.is_empty() && expected_ports.iter().all(|&p| port_open(p));
        } else {
            if !front_ok {
                let label = front_url.as_deref().unwrap_or("前置代理");
                return Err(format!(
                    "前置代理 {label} 不可达，请先启动或切换为直连 SOCKS5 模式"
                ));
            }
            let (key, updated) = replace_route_in_map(&routes, request)?;
            let prev_bridge = read_owned_bridge(root);
            let had_prev = prev_bridge.is_some() || !routes.is_empty();
            stop_bridge_in(root)?;
            match start_builtin_bridge(root, &updated, front_url.as_deref()) {
                Ok(_) => {
                    let mut single = BTreeMap::new();
                    single.insert(key.clone(), updated[&key].clone());
                    let checked = measure_routes(&single);
                    let expected_host = request["host"].as_str().unwrap_or("").trim();
                    let passed = checked.get(&key).is_some_and(|vals| {
                        vals.len() == SITES.len()
                            && vals.iter().all(|ip| ip.as_deref() == Some(expected_host))
                    });
                    if !passed || expected_rev != routes_revision_in(root) {
                        let _ = stop_bridge_in(root);
                        if had_prev {
                            let _ = start_builtin_bridge(root, &routes, front_url.as_deref());
                        }
                        return Err("启动或双站验证失败，未保存新线路".into());
                    }
                    version = save_routes_map_in(root, &updated)?;
                    if req_label.is_empty() {
                        labels.remove(&key);
                    } else {
                        labels.insert(key.clone(), req_label);
                    }
                    let _ = save_route_labels_in(root, &labels);
                    routes = updated;
                    readings = checked;
                    running = true;
                }
                Err(err) => {
                    if had_prev {
                        let _ = start_builtin_bridge(root, &routes, front_url.as_deref());
                    }
                    return Err(err);
                }
            }
        }
    } else if action == "delete" {
        let expected_rev = request["revision"].as_str().unwrap_or("");
        if expected_rev != version {
            return Err("配置已变化，请刷新".into());
        }
        let req_key = request["key"].as_str().unwrap_or("").trim();
        if !req_key.starts_with("extra-") {
            return Err("默认基础线路（18082 / 18083）受保护，仅支持删除额外添加的线路".into());
        }
        if !routes.contains_key(req_key) {
            return Err("线路不存在，请刷新".into());
        }
        let mut updated = routes.clone();
        updated.remove(req_key);
        stop_bridge_in(root)?;
        version = save_routes_map_in(root, &updated)?;
        labels.remove(req_key);
        let _ = save_route_labels_in(root, &labels);
        routes = updated;
        if !routes.is_empty() && front_ok {
            match start_builtin_bridge(root, &routes, front_url.as_deref()) {
                Ok(_) => running = true,
                Err(e) => warning = e,
            }
        }
    } else if matches!(action, "ensure" | "verify") {
        if !routes.is_empty() && front_ok {
            let expected_ports: Vec<u16> = ordered_route_keys()
                .into_iter()
                .filter(|k| routes.contains_key(k))
                .filter_map(|k| allowed_route_port(&k))
                .collect();
            let owned = read_owned_bridge(root);
            let owned_matches = owned.as_ref().is_some_and(|info| {
                info.ports == expected_ports
                    && info.front == front_url
                    && expected_ports.iter().all(|&p| port_open(p))
            });
            if owned_matches {
                running = true;
            } else {
                if owned.is_some() {
                    let _ = stop_bridge_in(root);
                }
                // Check if a legacy bridge (e.g. old verge-mihomo from before upgrade) is already serving all ports
                let all_open = expected_ports.iter().all(|&p| port_open(p));
                if all_open && env_cfg.proxy_mode == "front" {
                    running = true;
                } else if expected_ports.iter().any(|&p| port_open(p)) {
                    warning = "部分静态入口端口被其他进程占用，请释放冲突端口后重试".into();
                } else {
                    match start_builtin_bridge(root, &routes, front_url.as_deref()) {
                        Ok(_) => running = true,
                        Err(e) => warning = e,
                    }
                }
            }
            if running && action == "verify" {
                readings = measure_routes(&routes);
            }
        } else if !front_ok {
            let label = front_url.as_deref().unwrap_or("前置代理");
            warning = format!("前置代理 {label} 不可达，请启动或改用直连 SOCKS5 模式");
        }
    } else {
        return Err("不支持的线路操作".into());
    }

    if version != routes_revision_in(root) {
        return Err("配置已变化，请刷新".into());
    }

    let mut items = Vec::new();
    for key in ordered_route_keys() {
        let Some(raw) = routes.get(&key) else {
            continue;
        };
        let Some(local) = allowed_route_port(&key) else {
            continue;
        };
        let parsed = parse_route_entry(raw)?;
        let res_vec = readings.get(&key).cloned().unwrap_or_default();
        items.push(json!({
            "key": key,
            "label": labels.get(&key).cloned().unwrap_or_default(),
            "local": local,
            "host": parsed.host,
            "port": parsed.port,
            "results": res_vec,
        }));
    }

    let _ = digest(&version);
    Ok(json!({
        "revision": version,
        "front": front_ok,
        "proxyMode": env_cfg.proxy_mode,
        "frontProxy": front_url.unwrap_or_default(),
        "running": running,
        "warning": warning,
        "items": items,
    }))
}

pub(crate) fn run(request: Value) -> Res<Value> {
    let root = routes_root()?;
    manage_in(&root, &request)
}

#[tauri::command]
pub async fn static_routes(request: Value) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || run(request))
        .await
        .map_err(|_| "线路任务中断")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_routes_roundtrip_and_redaction() {
        let d = tempfile::tempdir().unwrap();
        let mut map = BTreeMap::new();
        map.insert(
            "antigravity".into(),
            "203.0.113.10:443:userA:secretA".into(),
        );
        map.insert("codex".into(), "198.51.100.20:443:userB:secretB".into());
        let rev = save_routes_map_in(d.path(), &map).unwrap();
        assert!(!rev.is_empty());
        let raw_bytes = fs::read(routes_vault_path(d.path())).unwrap();
        assert!(!raw_bytes.windows(7).any(|w| w == b"secretA"));
        assert!(!raw_bytes.windows(7).any(|w| w == b"secretB"));
        let loaded = load_routes_map_in(d.path()).unwrap();
        assert_eq!(loaded, map);
    }

    #[test]
    fn route_validation_rejects_private_ip_and_bad_credentials() {
        let map = BTreeMap::new();
        assert!(replace_route_in_map(
            &map,
            &json!({"key": "", "host": "127.0.0.1", "port": 443, "username": "u", "password": "p"})
        )
        .is_err());
        assert!(replace_route_in_map(
            &map,
            &json!({"key": "", "host": "1.1.1.1", "port": 443, "username": "u:bad", "password": "p"})
        )
        .is_err());
        let (key, updated) = replace_route_in_map(
            &map,
            &json!({"key": "", "host": "1.1.1.1", "port": 443, "username": "u", "password": "p"}),
        )
        .unwrap();
        assert_eq!(key, "antigravity");
        assert_eq!(updated[&key], "1.1.1.1:443:u:p");
    }

    #[test]
    fn route_labels_rename_only_and_delete_extra_route() {
        let d = tempfile::tempdir().unwrap();
        let mut map = BTreeMap::new();
        map.insert("antigravity".into(), "8.8.4.4:443:u1:p1".into());
        map.insert("extra-18084".into(), "1.1.1.1:443:u2:p2".into());
        let rev = save_routes_map_in(d.path(), &map).unwrap();

        // Rename-only edit succeeds without credentials or bridge restart
        let res = manage_in(
            d.path(),
            &json!({
                "action": "save",
                "revision": rev,
                "key": "extra-18084",
                "label": "  日本住宅-01  ",
                "host": "1.1.1.1",
                "port": 443,
                "username": "",
                "password": ""
            }),
        )
        .unwrap();
        let extra = res["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["key"] == "extra-18084")
            .unwrap();
        assert_eq!(extra["label"], "日本住宅-01");

        // Primary route cannot be deleted
        assert!(manage_in(
            d.path(),
            &json!({"action": "delete", "revision": rev, "key": "antigravity"})
        )
        .is_err());

        // Extra route can be deleted and its label is cleaned up
        let after_del = manage_in(
            d.path(),
            &json!({"action": "delete", "revision": rev, "key": "extra-18084"}),
        )
        .unwrap();
        assert_eq!(after_del["items"].as_array().unwrap().len(), 1);
        assert!(load_route_labels_in(d.path()).get("extra-18084").is_none());
    }

    #[test]
    #[ignore = "uses local static routes and checks public exits"]
    fn live_routes() {
        let state = run(json!({"action": "verify"})).unwrap();
        assert_eq!(state["running"], true);
        let items = state["items"].as_array().unwrap();
        assert!(items.len() >= 2);
        for item in items {
            assert_eq!(item["results"], json!([item["host"], item["host"]]));
        }
    }
}

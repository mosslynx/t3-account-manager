use crate::{
    catalog::{home, instance, read, Res},
    network::probe,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    env,
    io::{BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[derive(Serialize, Debug)]
pub struct Window {
    group: String,
    period: String,
    left: f64,
    reset: Option<String>,
}

fn parse_agy(v: &Value) -> Vec<Window> {
    let mut windows = Vec::new();
    for group in v["command"]["data"]["groups"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let name = match group["name"].as_str() {
            Some("Gemini Models") => "Gemini",
            Some("Claude and GPT models") => "Claude/GPT",
            Some(name) => name,
            None => continue,
        };
        for b in group["buckets"].as_array().into_iter().flatten() {
            let Some(f) = b["remaining_fraction"]
                .as_f64()
                .filter(|x| (0.0..=1.0).contains(x))
            else {
                continue;
            };
            let period = match b["window"].as_str() {
                Some("weekly") => "周",
                Some("5h") => "5h",
                Some(label) => label,
                None => continue,
            };
            windows.push(Window {
                group: name.into(),
                period: period.into(),
                left: f * 100.0,
                reset: b["reset_time"].as_str().map(str::to_owned),
            });
        }
    }
    windows.sort_by_key(|w| w.period != "5h");
    windows
}

fn parse_codex(v: &Value) -> Vec<Window> {
    ["primary", "secondary"]
        .iter()
        .filter_map(|key| {
            let b = &v["rateLimits"][*key];
            let used = b["usedPercent"]
                .as_f64()
                .filter(|x| (0.0..=100.0).contains(x))?;
            let period = match b["windowDurationMins"].as_u64() {
                Some(10080) => "周".into(),
                Some(n) if n > 0 && n % 60 == 0 => format!("{}h", n / 60),
                Some(n) if n > 0 => format!("{n}m"),
                _ if *key == "primary" => "主".into(),
                _ => "次".into(),
            };
            Some(Window {
                group: "Codex".into(),
                period,
                left: 100.0 - used,
                reset: b["resetsAt"].as_u64().map(|n| n.to_string()),
            })
        })
        .collect()
}

pub(crate) fn codex_exe() -> Res<PathBuf> {
    let paths = env::var_os("PATH").unwrap_or_default();
    for dir in env::split_paths(&paths).filter(|p| p.is_absolute()) {
        for file in [
            "codex.exe",
            "node_modules/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/bin/codex.exe",
        ] {
            let exe = dir.join(file);
            if exe.is_file() {
                return Ok(exe);
            }
        }
    }
    Err("找不到 Codex CLI".into())
}

fn rpc_error(error: &Value) -> &'static str {
    let message = error["message"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if message.contains("auth") || message.contains("login") || message.contains("sign in") {
        "请检查 Codex 登录状态"
    } else {
        "额度查询失败，请检查登录或网络"
    }
}

fn codex_rpc(cmd: &mut Command) -> Res<Vec<Window>> {
    let mut child = cmd
        .arg("app-server")
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动 Codex")?;
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let result = (|| -> Res<Vec<Window>> {
            let mut lines = BufReader::new(output.take(4 * 1024 * 1024)).lines();
            for msg in [
                json!({"method":"initialize","id":1,"params":{"clientInfo":{"name":"account_manager","version":"0.1.0"}}}),
                json!({"method":"initialized","params":{}}),
                json!({"method":"account/rateLimits/read","id":2,"params":{}}),
            ] {
                writeln!(input, "{msg}").map_err(|_| "Codex 通信中断")?;
                if msg.get("id").is_none() {
                    continue;
                }
                loop {
                    let line = lines
                        .next()
                        .ok_or("Codex 未返回额度")?
                        .map_err(|_| "Codex 读取失败")?;
                    let reply: Value =
                        serde_json::from_str(&line).map_err(|_| "Codex 响应格式异常")?;
                    if reply["id"] != msg["id"] {
                        continue;
                    }
                    if let Some(error) = reply.get("error") {
                        return Err(rpc_error(error).into());
                    }
                    if msg["id"] == 2 {
                        return Ok(parse_codex(&reply["result"]));
                    }
                    break;
                }
            }
            Err("未收到用量".into())
        })();
        let _ = tx.send(result);
    });
    let result = rx.recv_timeout(Duration::from_secs(30));
    let _ = child.kill();
    let _ = child.wait();
    result.map_err(|_| "Codex 查询超时")?
}

pub(crate) fn execute(command: &mut Command, timeout: u64) -> Res<(bool, Vec<u8>)> {
    let mut child = command
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "无法启动本机命令，请检查程序安装目录")?;
    let pipe = child.stdout.take().ok_or("读取 CLI 输出失败")?;
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        pipe.take(16 * 1024 * 1024)
            .read_to_end(&mut buf)
            .map(|_| buf)
    });
    let start = Instant::now();
    let status = loop {
        if let Ok(Some(status)) = child.try_wait() {
            break status;
        }
        if start.elapsed() > Duration::from_secs(timeout) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("CLI 响应超时，请刷新核对状态".into());
        }
        thread::sleep(Duration::from_millis(40));
    };
    let buf = reader
        .join()
        .map_err(|_| "读取 CLI 响应失败")?
        .map_err(|_| "CLI 响应中断")?;
    Ok((status.success(), buf))
}

#[derive(Serialize, Debug)]
pub struct Usage {
    windows: Vec<Window>,
    local: bool,
}

fn agy_profile_dir(dir: &std::path::Path, id: &str) -> PathBuf {
    dir.join("providers/antigravity")
        .join(crate::catalog::digest(id))
}

fn agy_home(dir: &std::path::Path, id: &str) -> PathBuf {
    agy_profile_dir(dir, id).join("usage-home")
}

fn sync_agy_usage_token(dir: &std::path::Path, id: &str) -> bool {
    let base = agy_profile_dir(dir, id);
    let acp_token = base.join("antigravity-acp").join("antigravity-oauth-token");
    let usage_token = base
        .join("usage-home")
        .join(".gemini")
        .join("antigravity-cli")
        .join("antigravity-oauth-token");
    if let Ok(meta) = std::fs::symlink_metadata(&acp_token) {
        if !meta.file_type().is_symlink() && meta.is_file() {
            if let Ok(bytes) = std::fs::read(&acp_token) {
                if !bytes.is_empty() {
                    if let Some(parent) = usage_token.parent() {
                        if std::fs::create_dir_all(parent).is_ok()
                            && !std::fs::symlink_metadata(&usage_token)
                                .is_ok_and(|m| m.file_type().is_symlink())
                        {
                            let needs_write = std::fs::read(&usage_token)
                                .map(|cur| cur != bytes)
                                .unwrap_or(true);
                            if !needs_write || std::fs::write(&usage_token, &bytes).is_ok() {
                                return true;
                            }
                        }
                    }
                }
            }
        }
    }
    std::fs::symlink_metadata(&usage_token)
        .is_ok_and(|m| !m.file_type().is_symlink() && m.is_file() && m.len() > 0)
}

fn local_allowed(cfg: &Value, id: &str) -> bool {
    id == "antigravity"
        && cfg["providerInstances"].as_object().is_some_and(|items| {
            items
                .values()
                .filter(|a| a["driver"] == "antigravity")
                .count()
                == 1
        })
}

fn query_agy(mut cmd: Command, dir: &std::path::Path, id: &str, cfg: &Value) -> Res<Usage> {
    let has_token = sync_agy_usage_token(dir, id);
    let profile = agy_home(dir, id);
    let fallback = local_allowed(cfg, id);
    cmd.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1")
        .env("AGY_ACP_FORCE_FILE_STORAGE", "1")
        .env("SSH_CONNECTION", "127.0.0.1 0 127.0.0.1 0")
        .env_remove("GEMINI_HOME");
    let mut local = false;
    if has_token && profile.is_dir() {
        cmd.current_dir(&profile)
            .env("HOME", &profile)
            .env("USERPROFILE", &profile);
    } else if profile.is_dir() && fallback {
        cmd.current_dir(&profile)
            .env("HOME", &profile)
            .env("USERPROFILE", &profile);
        let mut status = Command::new(cmd.get_program());
        status
            .current_dir(&profile)
            .envs(cmd.get_envs().filter_map(|(k, v)| v.map(|v| (k, v))))
            .env_remove("GEMINI_HOME");
        local = !execute(status.args(["login", "--status"]), 10)?.0;
    } else if fallback {
        local = true;
    } else {
        return Err("请在 T3 或账号管理中完成该 AGY 实例登录".into());
    }
    if local {
        let home = env::var_os("USERPROFILE").ok_or("无法定位本机用户目录")?;
        cmd.current_dir(&home)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env_remove("SSH_CONNECTION")
            .env_remove("AGY_CLI_FORCE_FILE_TOKEN_STORAGE")
            .env_remove("AGY_ACP_FORCE_FILE_STORAGE");
    }
    let (ok, bytes) = execute(cmd.args(["usage", "--json"]), 30)?;
    if !ok {
        return Err("AGY 查询失败，请检查该实例登录或网络".into());
    }
    let windows = parse_agy(&serde_json::from_slice(&bytes).map_err(|_| "AGY 格式异常")?);
    Ok(Usage { windows, local })
}

pub(crate) fn instance_command(cfg: &Value, id: &str, expected: &str) -> Res<Command> {
    let raw = &cfg["providerInstances"][id];
    let a = instance(id, raw).ok_or("实例不存在")?;
    if !a.enabled || a.protected {
        return Err("已停用或受保护".into());
    }
    if a.bypass {
        return Err("存在非本地代理例外，已暂停查询".into());
    }
    let addr = a.proxy.as_deref().ok_or("未绑定代理，已暂停查询")?;
    if addr != expected || (crate::network::needs_clash(addr) && addr.ends_with(":18080")) {
        return Err("代理变化或旧桥接可能回退，已暂停查询".into());
    }
    probe(addr)?;
    let agy = a.driver == "antigravity";
    let mut cmd = if agy {
        Command::new(
            PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("找不到 AGY")?).join("agy/bin/agy.exe"),
        )
    } else {
        let mut cmd = Command::new(codex_exe()?);
        cmd.env_remove("CODEX_HOME");
        if a.mode == "共享会话" {
            return Err("共享目录无法确认账号".into());
        }
        if let Some(path) = raw["config"]["homePath"].as_str().filter(|s| !s.is_empty()) {
            let path = PathBuf::from(path);
            if !path.is_absolute() || !path.is_dir() {
                return Err("实例目录不可用".into());
            }
            cmd.env("CODEX_HOME", path);
        }
        cmd
    };
    if a.proxy.is_some() {
        cmd.env_remove("NO_PROXY");
    }
    for e in raw["environment"].as_array().into_iter().flatten() {
        if let (Some(name), Some(value)) = (e["name"].as_str(), e["value"].as_str()) {
            if matches!(
                name,
                "HTTP_PROXY" | "HTTPS_PROXY" | "ALL_PROXY" | "NO_PROXY"
            ) && e["sensitive"] != true
            {
                cmd.env(name, value);
            }
        }
    }
    Ok(cmd)
}

fn fetch(id: &str, expected: &str) -> Res<Usage> {
    let dir = home()?;
    let cfg = read(&dir)?;
    let mut cmd = instance_command(&cfg, id, expected)?;
    let usage = if cfg["providerInstances"][id]["driver"] == "antigravity" {
        query_agy(cmd, &dir, id, &cfg)?
    } else {
        Usage {
            windows: codex_rpc(&mut cmd)?,
            local: false,
        }
    };
    if read(&dir)?["providerInstances"] != cfg["providerInstances"] {
        return Err("实例已变化，请刷新".into());
    }
    if usage.windows.is_empty() {
        return Err("服务未提供额度".into());
    }
    Ok(usage)
}

#[tauri::command]
pub async fn read_usage(id: String, proxy: String) -> Res<Usage> {
    tauri::async_runtime::spawn_blocking(move || fetch(&id, &proxy))
        .await
        .map_err(|_| "查询中断")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn syncs_agy_acp_token_into_usage_home() {
        let dir = tempfile::tempdir().unwrap();
        let base = agy_profile_dir(dir.path(), "agy_multi");
        let acp_dir = base.join("antigravity-acp");
        std::fs::create_dir_all(&acp_dir).unwrap();
        let token =
            br#"{"token":"sample","auth_method":"oauth-personal","id_token_email":"a@b.com"}"#;
        std::fs::write(acp_dir.join("antigravity-oauth-token"), token).unwrap();
        assert!(sync_agy_usage_token(dir.path(), "agy_multi"));
        let copied = base.join("usage-home/.gemini/antigravity-cli/antigravity-oauth-token");
        assert_eq!(std::fs::read(copied).unwrap(), token);
        assert!(!sync_agy_usage_token(dir.path(), "missing_agy"));
    }

    #[test]
    fn different_agy_instances_never_share_a_default_query() {
        let dir = std::path::Path::new("example");
        let mut cfg = json!({"providerInstances":{"antigravity":{"driver":"antigravity"}}});
        assert!(local_allowed(&cfg, "antigravity"));
        cfg["providerInstances"]["agy2"] = json!({"driver":"antigravity"});
        assert_ne!(agy_home(dir, "agy2"), agy_home(dir, "antigravity"));
        assert!(!local_allowed(&cfg, "antigravity"));
        assert!(!local_allowed(&cfg, "agy2"));
        assert!(query_agy(Command::new("unused"), dir, "agy2", &cfg)
            .unwrap_err()
            .contains("登录"));
    }

    #[test]
    fn rpc_errors_do_not_echo_service_details() {
        assert_eq!(
            rpc_error(&json!({"code":-32600,"message":"Auth required: private detail"})),
            "请检查 Codex 登录状态"
        );
        assert_eq!(
            rpc_error(&json!({"message":"unrelated private detail"})),
            "额度查询失败，请检查登录或网络"
        );
    }
    #[test]
    fn converts_actual_windows_and_rejects_invalid_values() {
        let windows = parse_codex(
            &json!({"rateLimits":{"primary":{"usedPercent":100,"windowDurationMins":300},"secondary":{"usedPercent":23,"windowDurationMins":10080,"resetsAt":1000}}}),
        );
        assert_eq!(windows[0].left, 0.0);
        assert_eq!(windows[0].period, "5h");
        assert_eq!(windows[1].period, "周");
        assert_eq!(windows[1].left, 77.0);
        assert_eq!(windows[1].reset.as_deref(), Some("1000"));
        assert!(parse_codex(&json!({"rateLimits":{"primary":{"usedPercent":-1}}})).is_empty());
        let windows = parse_agy(
            &json!({"command":{"data":{"groups":[{"name":"Gemini Models","buckets":[{"window":"weekly","remaining_fraction":0.25},{"window":"5h","remaining_fraction":1},{"window":"5h"}]}]}}}),
        );
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].left, 100.0);
        assert!(windows[0].reset.is_none());
        assert_eq!(windows[1].left, 25.0);
    }
    #[test]
    #[ignore = "explicit live provider quota queries"]
    fn live_usage() {
        let accounts = crate::catalog::instances(&read(&home().unwrap()).unwrap());
        let mut seen = std::collections::HashSet::new();
        for a in accounts.iter().filter(|a| a.enabled && !a.protected) {
            match fetch(&a.id, a.proxy.as_deref().unwrap_or("")) {
                Ok(values) => {
                    println!("{} {} {:?}", a.driver, a.mode, values);
                    seen.insert(a.driver.clone());
                }
                Err(e) => println!("{} {} {}", a.driver, a.mode, e),
            }
        }
        assert!(seen.contains("codex") && seen.contains("antigravity"));
    }
}

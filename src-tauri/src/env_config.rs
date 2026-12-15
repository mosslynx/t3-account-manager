use crate::{
    catalog::{endpoint, Res},
    network::write_json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    env, fs,
    net::TcpStream,
    path::{Path, PathBuf},
    time::Duration,
};
use url::Url;

pub const DEFAULT_FRONT_PROXY: &str = "http://127.0.0.1:7897";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EnvConfig {
    /// "front" (chain through local HTTP proxy such as Clash 7897) or "direct" (connect directly to SOCKS5 upstream).
    #[serde(default = "default_proxy_mode")]
    pub proxy_mode: String,
    #[serde(default = "default_front_proxy")]
    pub front_proxy: String,
    #[serde(default)]
    pub codex_path: String,
    #[serde(default)]
    pub agy_path: String,
    #[serde(default)]
    pub t3_home: String,
}

fn default_proxy_mode() -> String {
    "front".into()
}

fn default_front_proxy() -> String {
    DEFAULT_FRONT_PROXY.into()
}

impl Default for EnvConfig {
    fn default() -> Self {
        Self {
            proxy_mode: default_proxy_mode(),
            front_proxy: default_front_proxy(),
            codex_path: String::new(),
            agy_path: String::new(),
            t3_home: String::new(),
        }
    }
}

pub fn app_root() -> Res<PathBuf> {
    let base = env::var_os("LOCALAPPDATA").ok_or("找不到本机 LOCALAPPDATA 目录")?;
    Ok(PathBuf::from(base).join("T3AccountManager"))
}

pub fn config_path_in(root: &Path) -> PathBuf {
    root.join("env.json")
}

pub fn load_in(root: &Path) -> EnvConfig {
    let path = config_path_in(root);
    let Ok(bytes) = fs::read(path) else {
        return EnvConfig::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

pub fn load() -> EnvConfig {
    app_root().map(|root| load_in(&root)).unwrap_or_default()
}

pub fn validate_and_normalize(mut cfg: EnvConfig) -> Res<EnvConfig> {
    cfg.proxy_mode = cfg.proxy_mode.trim().to_ascii_lowercase();
    if !matches!(cfg.proxy_mode.as_str(), "front" | "direct") {
        return Err("代理模式仅支持前置代理（front）或直连 SOCKS5（direct）".into());
    }
    cfg.front_proxy = cfg.front_proxy.trim().to_owned();
    if cfg.proxy_mode == "front" {
        if cfg.front_proxy.is_empty() {
            cfg.front_proxy = DEFAULT_FRONT_PROXY.into();
        }
        let normalized = endpoint(&cfg.front_proxy)?;
        if !normalized.starts_with("http://") {
            return Err(
                "前置代理目前仅支持本机 HTTP 代理地址（例如 http://127.0.0.1:7897）".into(),
            );
        }
        cfg.front_proxy = normalized;
    } else if !cfg.front_proxy.is_empty() {
        cfg.front_proxy = endpoint(&cfg.front_proxy).unwrap_or_else(|_| DEFAULT_FRONT_PROXY.into());
    }
    cfg.codex_path = cfg.codex_path.trim().to_owned();
    cfg.agy_path = cfg.agy_path.trim().to_owned();
    cfg.t3_home = cfg.t3_home.trim().to_owned();
    if !cfg.t3_home.is_empty() && !Path::new(&cfg.t3_home).is_absolute() {
        return Err("自定义 T3 数据目录必须是绝对路径".into());
    }
    Ok(cfg)
}

pub fn save_in(root: &Path, cfg: EnvConfig) -> Res<EnvConfig> {
    let normalized = validate_and_normalize(cfg)?;
    fs::create_dir_all(root).map_err(|_| "无法创建应用配置目录")?;
    let val = serde_json::to_value(&normalized).map_err(|_| "序列化环境配置失败")?;
    write_json(root, &config_path_in(root), &val)?;
    Ok(normalized)
}

pub fn active_front_proxy(cfg: &EnvConfig) -> Option<String> {
    if cfg.proxy_mode == "direct" {
        None
    } else {
        Some(if cfg.front_proxy.is_empty() {
            DEFAULT_FRONT_PROXY.into()
        } else {
            cfg.front_proxy.clone()
        })
    }
}

pub fn tcp_reachable(url_str: &str, timeout_ms: u64) -> bool {
    let Ok(url) = Url::parse(url_str) else {
        return false;
    };
    let Ok(addrs) = url.socket_addrs(|| None) else {
        return false;
    };
    addrs
        .into_iter()
        .take(3)
        .any(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms)).is_ok())
}

pub fn resolve_t3_root(cfg: &EnvConfig) -> Res<PathBuf> {
    if !cfg.t3_home.is_empty() {
        let p = PathBuf::from(&cfg.t3_home);
        if p.is_absolute() {
            return Ok(p);
        }
    }
    env::var_os("T3CODE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".t3")))
        .filter(|p| p.is_absolute())
        .ok_or_else(|| "找不到本机 T3 数据目录".into())
}

pub fn resolve_codex_exe(cfg: &EnvConfig) -> Res<PathBuf> {
    if !cfg.codex_path.is_empty() {
        let p = PathBuf::from(&cfg.codex_path);
        if p.is_file() {
            return Ok(p);
        }
    }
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
    if let Some(appdata) = env::var_os("APPDATA") {
        let npm_codex = PathBuf::from(appdata).join(
            "npm/node_modules/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/bin/codex.exe",
        );
        if npm_codex.is_file() {
            return Ok(npm_codex);
        }
    }
    Err("找不到 Codex CLI（请安装 @openai/codex 或在环境设置中指定路径）".into())
}

pub fn resolve_agy_exe(cfg: &EnvConfig) -> Res<PathBuf> {
    if !cfg.agy_path.is_empty() {
        let p = PathBuf::from(&cfg.agy_path);
        if p.is_file() {
            return Ok(p);
        }
    }
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        let standard = PathBuf::from(local).join("agy/bin/agy.exe");
        if standard.is_file() {
            return Ok(standard);
        }
    }
    let paths = env::var_os("PATH").unwrap_or_default();
    for dir in env::split_paths(&paths).filter(|p| p.is_absolute()) {
        let exe = dir.join("agy.exe");
        if exe.is_file() {
            return Ok(exe);
        }
    }
    Err("找不到 AGY CLI（请安装 Antigravity CLI 或在环境设置中指定路径）".into())
}

pub fn resolve_curl_exe() -> Res<PathBuf> {
    if let Some(root) = env::var_os("SystemRoot") {
        let sys = PathBuf::from(root).join("System32/curl.exe");
        if sys.is_file() {
            return Ok(sys);
        }
    }
    let paths = env::var_os("PATH").unwrap_or_default();
    for dir in env::split_paths(&paths).filter(|p| p.is_absolute()) {
        let exe = dir.join("curl.exe");
        if exe.is_file() {
            return Ok(exe);
        }
    }
    Err("找不到系统 curl.exe".into())
}

fn find_browser_exe(exe_name: &str, candidates: &[(&str, &str)]) -> Option<PathBuf> {
    for (env_key, rel) in candidates {
        if let Some(base) = env::var_os(env_key) {
            let p = PathBuf::from(base).join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let paths = env::var_os("PATH").unwrap_or_default();
    for dir in env::split_paths(&paths).filter(|p| p.is_absolute()) {
        let p = dir.join(exe_name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn resolve_chrome_exe() -> Option<PathBuf> {
    find_browser_exe(
        "chrome.exe",
        &[
            ("ProgramFiles", r"Google\Chrome\Application\chrome.exe"),
            ("ProgramFiles(x86)", r"Google\Chrome\Application\chrome.exe"),
            ("LOCALAPPDATA", r"Google\Chrome\Application\chrome.exe"),
        ],
    )
}

pub fn resolve_edge_exe() -> Option<PathBuf> {
    find_browser_exe(
        "msedge.exe",
        &[
            (
                "ProgramFiles(x86)",
                r"Microsoft\Edge\Application\msedge.exe",
            ),
            ("ProgramFiles", r"Microsoft\Edge\Application\msedge.exe"),
            ("LOCALAPPDATA", r"Microsoft\Edge\Application\msedge.exe"),
        ],
    )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvStatus {
    pub config: EnvConfig,
    pub front_reachable: bool,
    pub codex_found: bool,
    pub codex_resolved: Option<String>,
    pub agy_found: bool,
    pub agy_resolved: Option<String>,
    pub t3_found: bool,
    pub t3_resolved: Option<String>,
    pub curl_found: bool,
    pub chrome_found: bool,
    pub chrome_resolved: Option<String>,
    pub edge_found: bool,
    pub edge_resolved: Option<String>,
}

pub fn inspect_env() -> EnvStatus {
    let config = load();
    let front_reachable = match active_front_proxy(&config) {
        Some(ref addr) => tcp_reachable(addr, 1200),
        None => true,
    };
    let codex = resolve_codex_exe(&config).ok();
    let agy = resolve_agy_exe(&config).ok();
    let t3_root = resolve_t3_root(&config).ok();
    let t3_found = t3_root
        .as_ref()
        .is_some_and(|r| r.join("userdata/settings.json").is_file());
    let chrome = resolve_chrome_exe();
    let edge = resolve_edge_exe();
    EnvStatus {
        config,
        front_reachable,
        codex_found: codex.is_some(),
        codex_resolved: codex.map(|p| p.to_string_lossy().into_owned()),
        agy_found: agy.is_some(),
        agy_resolved: agy.map(|p| p.to_string_lossy().into_owned()),
        t3_found,
        t3_resolved: t3_root.map(|p| p.to_string_lossy().into_owned()),
        curl_found: resolve_curl_exe().is_ok(),
        chrome_found: chrome.is_some(),
        chrome_resolved: chrome.map(|p| p.to_string_lossy().into_owned()),
        edge_found: edge.is_some(),
        edge_resolved: edge.map(|p| p.to_string_lossy().into_owned()),
    }
}

#[tauri::command]
pub async fn get_env_status() -> Res<EnvStatus> {
    tauri::async_runtime::spawn_blocking(inspect_env)
        .await
        .map_err(|_| "环境检测中断".into())
}

#[tauri::command]
pub async fn save_env_config(config: EnvConfig) -> Res<EnvStatus> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = app_root()?;
        save_in(&root, config)?;
        // Also stop running bridge if proxy mode / front proxy changed so next ensure/verify restarts cleanly
        let _ = crate::routes::stop_bridge_if_running();
        let _ = json!(true);
        Ok(inspect_env())
    })
    .await
    .map_err(|_| "保存环境配置中断")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_config_roundtrip_and_validation() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(load_in(d.path()), EnvConfig::default());

        let saved = save_in(
            d.path(),
            EnvConfig {
                proxy_mode: "direct".into(),
                front_proxy: "http://127.0.0.1:7890".into(),
                codex_path: String::new(),
                agy_path: String::new(),
                t3_home: String::new(),
            },
        )
        .unwrap();
        assert_eq!(saved.proxy_mode, "direct");
        assert_eq!(active_front_proxy(&saved), None);
        assert_eq!(load_in(d.path()), saved);

        // Front mode rejects non-HTTP proxy
        assert!(validate_and_normalize(EnvConfig {
            proxy_mode: "front".into(),
            front_proxy: "socks5://127.0.0.1:1080".into(),
            ..EnvConfig::default()
        })
        .is_err());

        // Relative t3_home rejected
        assert!(validate_and_normalize(EnvConfig {
            t3_home: "relative/path".into(),
            ..EnvConfig::default()
        })
        .is_err());
    }
}

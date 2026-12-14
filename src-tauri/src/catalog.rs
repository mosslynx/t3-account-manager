use serde::Serialize;
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
};
use url::Url;

pub type Res<T> = Result<T, String>;
pub fn home() -> Res<PathBuf> {
    let root = env::var_os("T3CODE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".t3")))
        .filter(|p| p.is_absolute())
        .ok_or("找不到本机 T3 数据目录")?;
    Ok(root.join("userdata"))
}

pub fn read(dir: &Path) -> Res<Value> {
    let bytes = fs::read(dir.join("settings.json"))
        .map_err(|_| "无法读取 T3 settings.json，请先启动并配置 T3")?;
    let cfg: Value = serde_json::from_slice(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes))
        .map_err(|_| "T3 配置无法解析")?;
    if !cfg["providerInstances"].is_object() {
        return Err("T3 配置缺少实例信息".into());
    }
    Ok(cfg)
}
#[derive(Serialize, Clone)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub enabled: bool,
    pub mode: String,
    pub proxy: Option<String>,
    pub protected: bool,
    pub bypass: bool,
}
pub fn endpoint(raw: &str) -> Res<String> {
    let err = "仅支持不带凭据、路径和参数的 HTTP 或 SOCKS5 地址，请填写主机和端口";
    let u = Url::parse(raw).map_err(|_| err)?;
    if !matches!(u.scheme(), "http" | "socks5")
        || !u.has_host()
        || raw.contains(['@', '\\', '?', '#', '%'])
        || raw.chars().any(char::is_whitespace)
        || !matches!(u.path(), "" | "/")
        || !raw.split_once("://").is_some_and(|(_, s)| {
            !s.trim_end_matches('/').contains('/')
                && s.trim_end_matches('/')
                    .rsplit_once(':')
                    .is_some_and(|(_, p)| p.parse::<u16>().is_ok_and(|n| n != 0))
        })
    {
        return Err(err.into());
    }
    Ok(format!(
        "{}://{}:{}",
        u.scheme(),
        u.host().ok_or(err)?,
        u.port_or_known_default().ok_or(err)?
    ))
}
pub const KEYS: [&str; 3] = ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"];
pub fn proxy_key(e: &Value) -> bool {
    e["name"]
        .as_str()
        .is_some_and(|s| KEYS.iter().any(|k| k.eq_ignore_ascii_case(s)))
}
pub fn instance(id: &str, v: &Value) -> Option<Instance> {
    let driver = v["driver"].as_str()?;
    if !matches!(driver, "codex" | "antigravity") {
        return None;
    }
    let mut protected = v.get("environment").is_some_and(|e| !e.is_array());
    let bypass = v["environment"].as_array().into_iter().flatten().any(|e| {
        e["name"]
            .as_str()
            .is_some_and(|n| n.eq_ignore_ascii_case("NO_PROXY"))
            && (e["sensitive"] == true
                || e["value"].as_str().is_none_or(|value| {
                    value
                        .split(',')
                        .any(|host| !matches!(host.trim(), "" | "localhost" | "127.0.0.1" | "::1"))
                }))
    });
    let mut proxy = None;
    let mut names = Vec::new();
    for e in v["environment"].as_array().into_iter().flatten() {
        if !proxy_key(e) {
            continue;
        }
        let name = e["name"].as_str()?;
        if !KEYS.contains(&name)
            || names.contains(&name)
            || e["sensitive"] == true
            || e.as_object()?
                .keys()
                .any(|k| !matches!(k.as_str(), "name" | "value" | "sensitive"))
        {
            protected = true
        }
        names.push(name);
        match endpoint(e["value"].as_str().unwrap_or_default()) {
            Ok(s) if proxy.as_ref().is_none_or(|p| p == &s) => proxy = Some(s),
            _ => protected = true,
        }
    }
    if !names.is_empty() && names.len() != 3 {
        protected = true
    }
    let mode = if driver == "antigravity" {
        "独立实例"
    } else if v["config"]["shadowHomePath"]
        .as_str()
        .is_some_and(|s| !s.is_empty())
    {
        "共享会话"
    } else if v["config"]["homePath"]
        .as_str()
        .is_some_and(|s| !s.is_empty())
    {
        "独立目录"
    } else {
        "默认目录"
    };
    Some(Instance {
        id: id.into(),
        driver: driver.into(),
        enabled: v["enabled"].as_bool().unwrap_or(true),
        name: v["displayName"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(if id == "codex" {
                "Codex"
            } else if id == "antigravity" {
                "Antigravity"
            } else {
                id
            })
            .into(),
        mode: mode.into(),
        proxy: if protected { None } else { proxy },
        protected,
        bypass,
    })
}
pub fn instances(cfg: &Value) -> Vec<Instance> {
    let mut all: Vec<_> = cfg["providerInstances"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| instance(k, v))
        .collect();
    all.sort_by_key(|v| v.driver != "codex");
    all
}
#[derive(Serialize)]
pub struct Catalog {
    pub instances: Vec<Instance>,
    pub revision: String,
}
pub(crate) fn digest(value: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(value)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
#[tauri::command]
pub fn catalog() -> Res<Catalog> {
    let cfg = read(&home()?)?;
    let revision = digest(&cfg["providerInstances"].to_string());
    Ok(Catalog {
        instances: instances(&cfg),
        revision,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn only_local_exclusions_are_allowed() {
        let make = |v: &str| {
            instance(
                "codex",
                &json!({"driver":"codex","environment":[{"name":"NO_PROXY","value":v}]}),
            )
            .unwrap()
            .bypass
        };
        assert!(!make("localhost,127.0.0.1,::1"));
        assert!(make("*"));
        assert!(make("localhost,example.org"));
    }
    #[test]
    fn protects_environment() {
        let cfg = json!({"providerInstances":{"one":{"driver":"codex","config":{"homePath":"private-dir"},"environment":[{"name":"HTTP_PROXY","value":"http://example.invalid:80","sensitive":true},{"name":"OTHER","value":"redacted-value"}]},"two":{"driver":"antigravity","enabled":false},"alien":{"driver":"other"}}});
        let all = instances(&cfg);
        assert_eq!(all.len(), 2);
        assert!(all[0].protected && !all[1].enabled);
        let s = serde_json::to_string(&all).unwrap();
        assert!(!s.contains("private") && !s.contains("sensitive"));
    }
    #[test]
    fn endpoint_validation() {
        for bad in [
            "http://user%40host:1",
            "https://host:1",
            "http://host:0",
            "http://host:5/a",
            "http://host:1?x",
            "http://host",
        ] {
            assert!(endpoint(bad).is_err())
        }
        assert_eq!(
            endpoint("socks5://127.0.0.1:1080").unwrap(),
            "socks5://127.0.0.1:1080"
        );
    }
}

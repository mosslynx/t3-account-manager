use crate::{
    accounts::valid_instance_id,
    catalog::{digest, Res},
    env_config,
    routes::{
        allowed_route_port, atomic_write_bytes, is_global_ipv4, load_route_labels_in,
        load_routes_map_in, ordered_route_keys, parse_route_entry, sanitize_route_label,
        save_route_labels_in, save_routes_map_in, stop_bridge_in,
    },
    win32::{
        cred_read_utf8, cred_write_utf8, dpapi_protect, dpapi_unprotect, pick_file_dialog,
        pick_files_dialog, pick_folder_dialog,
    },
};
use aes_gcm::{
    aead::{rand_core::RngCore, Aead, KeyInit, OsRng, Payload},
    Aes256Gcm, Nonce,
};
use base64::{
    engine::general_purpose::STANDARD as B64, engine::general_purpose::URL_SAFE_NO_PAD, Engine,
};
use scrypt::{scrypt, Params as ScryptParams};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env,
    fs::{self, OpenOptions},
    net::Ipv4Addr,
    os::windows::fs::OpenOptionsExt,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const AGY_CRED_TARGET: &str = "gemini:antigravity";
const PACK_FORMAT: &str = "t3-account-pack";
const PACK_VERSION: u64 = 1;
const SCRYPT_LOG_N: u8 = 15; // N = 32768
const SCRYPT_N: u32 = 32768;
const SCRYPT_R: u32 = 8;
const SCRYPT_P: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct VaultEntry {
    pub id: String,
    pub driver: String,
    pub name: String,
    #[serde(default)]
    pub route_key: String,
    #[serde(default)]
    pub t3_instance_id: String,
    pub credential: String,
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub identity: String,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct VaultDoc {
    #[serde(default = "default_version")]
    version: u64,
    #[serde(default)]
    accounts: BTreeMap<String, VaultEntry>,
}

fn default_version() -> u64 {
    1
}

impl Default for VaultDoc {
    fn default() -> Self {
        Self {
            version: 1,
            accounts: BTreeMap::new(),
        }
    }
}

pub struct VaultContext {
    pub vault_root: PathBuf,
    pub route_root: PathBuf,
    pub user_home: PathBuf,
    pub use_os_keyring: bool,
    pub mock_keyring: Option<std::sync::Mutex<Option<String>>>,
}

impl VaultContext {
    pub fn live() -> Res<Self> {
        let app = env_config::app_root()?;
        let user_home = env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .ok_or("找不到本机 USERPROFILE 目录")?;
        Ok(Self {
            vault_root: app.join("accounts"),
            route_root: app.join("routes"),
            user_home,
            use_os_keyring: true,
            mock_keyring: None,
        })
    }

    fn vault_file(&self) -> PathBuf {
        self.vault_root.join("vault.dpapi")
    }

    fn backup_dir(&self) -> PathBuf {
        self.vault_root.join("cli-backups")
    }

    fn codex_auth_path(&self) -> PathBuf {
        self.user_home.join(".codex").join("auth.json")
    }

    fn codex_config_path(&self) -> PathBuf {
        self.user_home.join(".codex").join("config.toml")
    }

    fn agy_auth_path(&self) -> PathBuf {
        self.user_home
            .join(".gemini")
            .join("antigravity-cli")
            .join("antigravity-oauth-token")
    }

    fn read_agy_keyring(&self) -> Option<String> {
        if self.use_os_keyring {
            cred_read_utf8(AGY_CRED_TARGET)
        } else {
            self.mock_keyring
                .as_ref()
                .and_then(|m| m.lock().ok())
                .and_then(|g| g.clone())
        }
    }

    fn write_agy_keyring(&self, raw: &str) -> Res<()> {
        if self.use_os_keyring {
            cred_write_utf8(AGY_CRED_TARGET, "antigravity", raw)
        } else {
            if let Some(m) = &self.mock_keyring {
                if let Ok(mut g) = m.lock() {
                    *g = Some(raw.to_owned());
                }
            }
            Ok(())
        }
    }

    fn vault_revision(&self) -> String {
        fs::read(self.vault_file())
            .map(|b| sha256_hex(&b))
            .unwrap_or_default()
    }

    fn load_doc(&self) -> Res<VaultDoc> {
        let path = self.vault_file();
        if !path.exists() {
            return Ok(VaultDoc::default());
        }
        let blob = fs::read(&path).map_err(|_| "无法读取本地账号库")?;
        let plain = dpapi_unprotect(&blob)?;
        serde_json::from_slice(&plain).map_err(|_| "本地账号库格式异常".into())
    }

    fn save_doc(&self, doc: &VaultDoc) -> Res<String> {
        let payload = serde_json::to_vec(doc).map_err(|_| "序列化账号库失败")?;
        let blob = dpapi_protect(&payload, "T3 account vault")?;
        let path = self.vault_file();
        atomic_write_bytes(&path, &blob)?;
        let readback = dpapi_unprotect(&fs::read(&path).map_err(|_| "账号库回读失败")?)?;
        if readback != payload {
            return Err("账号库回读校验失败".into());
        }
        Ok(self.vault_revision())
    }

    fn lock_vault(&self) -> Res<fs::File> {
        fs::create_dir_all(&self.vault_root).map_err(|_| "无法创建账号库目录")?;
        OpenOptions::new()
            .write(true)
            .create(true)
            .share_mode(0)
            .open(self.vault_root.join("vault.lock"))
            .map_err(|_| "账号库忙，请稍后重试".into())
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn format_unix_rfc3339(secs: u64, tz_suffix: &str) -> String {
    // Howard Hinnant's civil_from_days algorithm (UTC, zero external dependencies)
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}{tz_suffix}")
}

fn jwt_exp_rfc3339(token: &str) -> String {
    let Some(payload) = token.split('.').nth(1) else {
        return String::new();
    };
    let Ok(bytes) = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')) else {
        return String::new();
    };
    let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
        return String::new();
    };
    val["exp"]
        .as_u64()
        .filter(|&e| e > 946_684_800)
        .map(|e| format_unix_rfc3339(e, "+00:00"))
        .unwrap_or_default()
}

fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn canonical_json(val: &Value) -> String {
    match val {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = String::from("{");
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push(':');
                out.push_str(&canonical_json(&map[*k]));
            }
            out.push('}');
            out
        }
        Value::Array(arr) => {
            let mut out = String::from("[");
            for (i, v) in arr.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&canonical_json(v));
            }
            out.push(']');
            out
        }
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn mask_email(email: &str) -> String {
    let email = email.trim();
    let Some((local, domain)) = email.split_once('@') else {
        let prefix: String = email.chars().take(2).collect();
        return if email.chars().count() > 2 {
            format!("{prefix}***")
        } else {
            "***".into()
        };
    };
    let local_take = if local.chars().count() > 2 { 2 } else { 1 };
    let local_masked: String = local.chars().take(local_take).collect();
    if let Some((host, tld)) = domain.rsplit_once('.') {
        let host_take = if host.chars().count() > 2 { 2 } else { 1 };
        let host_masked: String = host.chars().take(host_take).collect();
        format!("{local_masked}***@{host_masked}***.{tld}")
    } else {
        let dom_masked: String = domain.chars().take(2).collect();
        format!("{local_masked}***@{dom_masked}***")
    }
}

fn jwt_email(token: &str) -> String {
    let Some(payload) = token.split('.').nth(1) else {
        return String::new();
    };
    let Ok(bytes) = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')) else {
        return String::new();
    };
    let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
        return String::new();
    };
    for key in ["email", "preferred_username", "sub"] {
        if let Some(s) = val[key].as_str() {
            if s.contains('@') {
                return s.trim().to_owned();
            }
        }
    }
    String::new()
}

pub struct ParsedCred {
    pub credential: String,
    pub fingerprint: String,
    pub identity: String,
    pub hint: String,
    pub suggested_name: String,
}

fn non_empty_str<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn detect_entry_driver(obj: &Map<String, Value>) -> Option<Result<&'static str, String>> {
    let classify = |raw: &str, ignore_auth_kind: bool| -> Option<Result<&'static str, String>> {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return None;
        }
        match lower.as_str() {
            "codex" | "openai" | "chatgpt" | "openai-codex" => Some(Ok("codex")),
            "antigravity" | "agy" | "gemini" | "gemini-cli" | "google" => Some(Ok("antigravity")),
            "oauth" | "oauth2" | "oauth-personal" | "consumer" | "apikey" | "api_key"
            | "bearer"
                if ignore_auth_kind =>
            {
                None
            }
            _ => Some(Err(raw.trim().to_owned())),
        }
    };
    if let Some(platform) = non_empty_str(obj, "platform") {
        if let Some(res) = classify(platform, false) {
            return Some(res);
        }
    }
    if let Some(kind) = non_empty_str(obj, "type") {
        if let Some(res) = classify(kind, true) {
            return Some(res);
        }
    }
    let sub_creds = obj.get("credentials").and_then(Value::as_object);
    let src = sub_creds.unwrap_or(obj);
    if obj.get("tokens").is_some_and(Value::is_object)
        || non_empty_str(obj, "OPENAI_API_KEY").is_some()
        || non_empty_str(src, "chatgpt_account_id").is_some()
        || non_empty_str(obj, "chatgpt_account_id").is_some()
    {
        return Some(Ok("codex"));
    }
    if non_empty_str(obj, "auth_method").is_some()
        || non_empty_str(obj, "id_token_email").is_some()
        || obj.get("token").is_some_and(Value::is_object)
        || non_empty_str(src, "refresh_token").is_some_and(|s| s.starts_with("1//"))
        || non_empty_str(obj, "refresh_token").is_some_and(|s| s.starts_with("1//"))
    {
        return Some(Ok("antigravity"));
    }
    None
}

pub fn parse_credential(driver: &str, raw_text: &str) -> Res<ParsedCred> {
    if !matches!(driver, "codex" | "antigravity") {
        return Err("不支持的账号类型".into());
    }
    let trimmed = raw_text.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() || trimmed.len() > 2 * 1024 * 1024 {
        return Err("凭据内容为空或大小异常".into());
    }
    let parsed_top: Value =
        serde_json::from_str(trimmed).map_err(|_| "凭据不是有效的 JSON 格式")?;
    let parsed_owned: Value;
    let parsed: &Value = if let Some(accounts) = parsed_top
        .as_object()
        .and_then(|m| m.get("accounts"))
        .and_then(Value::as_array)
    {
        if accounts.len() == 1 && accounts[0].is_object() {
            parsed_owned = accounts[0].clone();
            &parsed_owned
        } else {
            return Err("该文件包含多个账号条目，请通过「导入凭据文件」批量导入".into());
        }
    } else {
        &parsed_top
    };
    let Some(obj) = parsed.as_object() else {
        return Err("凭据结构无效".into());
    };
    if let Some(detected) = detect_entry_driver(obj) {
        match detected {
            Ok(other) if other != driver => {
                let target_label = if other == "codex" {
                    "Codex"
                } else {
                    "Antigravity"
                };
                return Err(
                    format!("该凭据属于 {target_label}，请切换账号类型或直接通过文件导入").into(),
                );
            }
            Err(unsupported) => {
                return Err(format!("不支持的平台凭据类型：{unsupported}").into());
            }
            _ => {}
        }
    }
    let cred_hash = digest(&canonical_json(parsed));
    let sub_creds = obj.get("credentials").and_then(Value::as_object);
    let extra = obj.get("extra").and_then(Value::as_object);

    if driver == "codex" {
        let tokens = obj.get("tokens").and_then(Value::as_object);
        let has_native_tokens = tokens.is_some_and(|t| {
            ["access_token", "refresh_token", "id_token"]
                .iter()
                .any(|k| non_empty_str(t, k).is_some())
        });
        let has_native_key = non_empty_str(obj, "OPENAI_API_KEY").is_some();

        if has_native_tokens || has_native_key {
            let email = tokens
                .and_then(|t| non_empty_str(t, "id_token"))
                .map(jwt_email)
                .filter(|s| !s.is_empty())
                .or_else(|| non_empty_str(obj, "email").map(str::to_owned))
                .unwrap_or_default();
            let account_id = tokens
                .and_then(|t| non_empty_str(t, "account_id"))
                .map(str::to_owned)
                .unwrap_or_default();
            let (identity, hint) = if !email.is_empty() {
                (
                    format!("codex:email:{}", email.to_ascii_lowercase()),
                    mask_email(&email),
                )
            } else if !account_id.is_empty() {
                let h = if account_id.len() > 10 {
                    format!(
                        "ID {}…{}",
                        &account_id[..6],
                        &account_id[account_id.len() - 4..]
                    )
                } else {
                    format!("ID {account_id}")
                };
                (format!("codex:acct:{account_id}"), h)
            } else {
                (
                    format!("codex:hash:{}", &cred_hash[..16]),
                    if has_native_key { "API Key" } else { "OAuth" }.into(),
                )
            };
            return Ok(ParsedCred {
                credential: trimmed.to_owned(),
                fingerprint: cred_hash,
                identity,
                hint,
                suggested_name: email,
            });
        }

        // sub2api (nested `credentials`) or CPA (flat top-level) Codex credential normalization
        let src = sub_creds.unwrap_or(obj);
        let id_token = non_empty_str(src, "id_token")
            .or_else(|| non_empty_str(obj, "id_token"))
            .unwrap_or("");
        let access_token = non_empty_str(src, "access_token")
            .or_else(|| non_empty_str(obj, "access_token"))
            .unwrap_or("");
        let refresh_token = non_empty_str(src, "refresh_token")
            .or_else(|| non_empty_str(obj, "refresh_token"))
            .unwrap_or("");
        let account_id = non_empty_str(src, "account_id")
            .or_else(|| non_empty_str(src, "chatgpt_account_id"))
            .or_else(|| non_empty_str(obj, "account_id"))
            .or_else(|| non_empty_str(obj, "chatgpt_account_id"))
            .unwrap_or("");
        let last_refresh = non_empty_str(obj, "last_refresh")
            .or_else(|| extra.and_then(|e| non_empty_str(e, "last_refresh")))
            .or_else(|| non_empty_str(src, "last_refresh"))
            .unwrap_or("");
        let api_key = non_empty_str(src, "api_key")
            .or_else(|| non_empty_str(src, "openai_api_key"))
            .or_else(|| non_empty_str(obj, "api_key"))
            .unwrap_or("");

        let has_oauth =
            !id_token.is_empty() || !access_token.is_empty() || !refresh_token.is_empty();
        if !has_oauth && api_key.is_empty() {
            return Err(
                "Codex 凭据缺少有效的登录令牌或 API Key（支持原生 auth.json、sub2api 与 CPA 格式）"
                    .into(),
            );
        }

        let normalized = if has_oauth {
            let mut tok_map = Map::new();
            if !id_token.is_empty() {
                tok_map.insert("id_token".into(), json!(id_token));
            }
            if !access_token.is_empty() {
                tok_map.insert("access_token".into(), json!(access_token));
            }
            if !refresh_token.is_empty() {
                tok_map.insert("refresh_token".into(), json!(refresh_token));
            }
            if !account_id.is_empty() {
                tok_map.insert("account_id".into(), json!(account_id));
            }
            let mut root = Map::new();
            root.insert("OPENAI_API_KEY".into(), Value::Null);
            root.insert("tokens".into(), Value::Object(tok_map));
            if !last_refresh.is_empty() {
                root.insert("last_refresh".into(), json!(last_refresh));
            }
            Value::Object(root)
        } else {
            json!({ "OPENAI_API_KEY": api_key })
        };

        let stored_text = serde_json::to_string(&normalized).map_err(|_| "凭据序列化失败")?;
        let final_hash = digest(&canonical_json(&normalized));
        let email = (!id_token.is_empty())
            .then(|| jwt_email(id_token))
            .filter(|s| !s.is_empty())
            .or_else(|| non_empty_str(src, "email").map(str::to_owned))
            .or_else(|| non_empty_str(obj, "email").map(str::to_owned))
            .or_else(|| {
                extra
                    .and_then(|e| non_empty_str(e, "email"))
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        let (identity, hint) = if !email.is_empty() {
            (
                format!("codex:email:{}", email.to_ascii_lowercase()),
                mask_email(&email),
            )
        } else if !account_id.is_empty() {
            let h = if account_id.len() > 10 {
                format!(
                    "ID {}…{}",
                    &account_id[..6],
                    &account_id[account_id.len() - 4..]
                )
            } else {
                format!("ID {account_id}")
            };
            (format!("codex:acct:{account_id}"), h)
        } else {
            (
                format!("codex:hash:{}", &final_hash[..16]),
                if has_oauth { "OAuth" } else { "API Key" }.into(),
            )
        };
        return Ok(ParsedCred {
            credential: stored_text,
            fingerprint: final_hash,
            identity,
            hint,
            suggested_name: email,
        });
    }

    // Antigravity: supports native nested token dict, string token, simplified {email, refresh_token},
    // CPA flat JSON, and sub2api nested `credentials`
    let src = sub_creds.unwrap_or(obj);
    let top_token_val = obj.get("token");
    let has_top_nested_token = top_token_val.and_then(Value::as_object).is_some_and(|t| {
        ["access_token", "refresh_token", "id_token"]
            .iter()
            .any(|k| non_empty_str(t, k).is_some())
    });
    let has_top_str_token = top_token_val
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    let nested_src_token = src.get("token").and_then(Value::as_object);
    let raw_refresh = non_empty_str(src, "refresh_token")
        .or_else(|| non_empty_str(obj, "refresh_token"))
        .or_else(|| nested_src_token.and_then(|t| non_empty_str(t, "refresh_token")))
        .unwrap_or("");
    let raw_access = non_empty_str(src, "access_token")
        .or_else(|| non_empty_str(obj, "access_token"))
        .or_else(|| nested_src_token.and_then(|t| non_empty_str(t, "access_token")))
        .unwrap_or("");
    let raw_id_token = non_empty_str(src, "id_token")
        .or_else(|| non_empty_str(obj, "id_token"))
        .or_else(|| nested_src_token.and_then(|t| non_empty_str(t, "id_token")))
        .unwrap_or("");
    let has_alt = !raw_refresh.is_empty() || !raw_access.is_empty();
    if !(has_top_nested_token || has_top_str_token || has_alt) {
        return Err(
            "AGY 凭据缺少有效令牌（支持原生 antigravity-oauth-token、sub2api、CPA 与 JSON 列表）"
                .into(),
        );
    }
    let email = non_empty_str(obj, "id_token_email")
        .or_else(|| non_empty_str(src, "id_token_email"))
        .or_else(|| non_empty_str(src, "email"))
        .or_else(|| non_empty_str(obj, "email"))
        .or_else(|| extra.and_then(|e| non_empty_str(e, "email")))
        .map(str::to_owned)
        .or_else(|| {
            (!raw_id_token.is_empty())
                .then(|| jwt_email(raw_id_token))
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_default();

    let (stored_text, final_hash) = if !has_top_nested_token
        && !has_top_str_token
        && (!raw_refresh.is_empty() || sub_creds.is_some())
    {
        let normalized = json!({
            "token": {
                "access_token": if raw_access.is_empty() { "expired" } else { raw_access },
                "token_type": "Bearer",
                "refresh_token": raw_refresh,
                "expiry": "2000-01-01T00:00:00Z",
                "expires_in": 3599,
            },
            "auth_method": "consumer",
            "id_token_email": email,
        });
        let text = serde_json::to_string(&normalized).map_err(|_| "凭据序列化失败")?;
        let h = digest(&canonical_json(&normalized));
        (text, h)
    } else {
        (trimmed.to_owned(), cred_hash)
    };

    let (identity, hint) = if !email.is_empty() {
        (
            format!("antigravity:email:{}", email.to_ascii_lowercase()),
            mask_email(&email),
        )
    } else {
        (
            format!("antigravity:hash:{}", &final_hash[..16]),
            "Google OAuth".into(),
        )
    };
    Ok(ParsedCred {
        credential: stored_text,
        fingerprint: final_hash,
        identity,
        hint,
        suggested_name: email,
    })
}

fn sanitize_slug(driver: &str, name: &str, existing: &HashSet<String>) -> String {
    let mut base = String::new();
    let mut prev_sep = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            base.push(ch);
            prev_sep = false;
        } else if !prev_sep {
            base.push('_');
            prev_sep = true;
        }
    }
    let base = base.trim_matches(['_', '-']);
    let mut base =
        if base.is_empty() || !base.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            if base.is_empty() {
                format!("{driver}_acct")
            } else {
                format!("{driver}_{base}")
            }
        } else {
            base.to_owned()
        };
    if matches!(base.as_str(), "codex" | "antigravity") {
        base.push_str("_1");
    }
    base.truncate(56);
    let mut candidate = base.clone();
    let mut idx = 2usize;
    while existing.contains(&candidate) || !valid_instance_id(&candidate) {
        let prefix = &base[..base.len().min(50)];
        candidate = format!("{prefix}_{idx}");
        idx += 1;
    }
    candidate
}

fn codex_has_custom_auth_config(ctx: &VaultContext) -> bool {
    let Ok(text) = fs::read_to_string(ctx.codex_config_path()) else {
        return false;
    };
    text.lines().any(|line| {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            k.trim() == "requires_openai_auth"
                && v.split('#').next().unwrap_or("").trim() == "false"
        } else {
            false
        }
    })
}

fn detect_local_cli(ctx: &VaultContext, accounts: &BTreeMap<String, VaultEntry>) -> Value {
    // Codex
    let mut codex_present = false;
    let mut codex_fp = String::new();
    let mut codex_id = String::new();
    let mut codex_hint = String::new();
    let mut codex_matched: Option<String> = None;

    if let Ok(raw) = fs::read_to_string(ctx.codex_auth_path()) {
        if let Ok(p) = parse_credential("codex", &raw) {
            codex_present = true;
            codex_fp = p.fingerprint;
            codex_id = p.identity;
            codex_hint = p.hint;
            for (acc_id, acc) in accounts {
                if acc.driver == "codex"
                    && (acc.fingerprint == codex_fp
                        || (!acc.identity.is_empty() && acc.identity == codex_id))
                {
                    codex_matched = Some(acc_id.clone());
                    break;
                }
            }
        }
    }

    // Antigravity
    let kr_parsed = ctx
        .read_agy_keyring()
        .and_then(|s| parse_credential("antigravity", &s).ok());
    let file_parsed = fs::read_to_string(ctx.agy_auth_path())
        .ok()
        .and_then(|s| parse_credential("antigravity", &s).ok());
    let keyring_synced = matches!((&kr_parsed, &file_parsed), (Some(k), Some(f)) if k.fingerprint == f.fingerprint || k.identity == f.identity);
    let active_agy = kr_parsed.or(file_parsed);
    let mut agy_present = false;
    let mut agy_fp = String::new();
    let mut agy_id = String::new();
    let mut agy_hint = String::new();
    let mut agy_matched: Option<String> = None;
    if let Some(p) = active_agy {
        agy_present = true;
        agy_fp = p.fingerprint;
        agy_id = p.identity;
        agy_hint = p.hint;
        for (acc_id, acc) in accounts {
            if acc.driver == "antigravity"
                && (acc.fingerprint == agy_fp
                    || (!acc.identity.is_empty() && acc.identity == agy_id))
            {
                agy_matched = Some(acc_id.clone());
                break;
            }
        }
    }

    json!({
        "codex": {
            "present": codex_present,
            "fingerprint": codex_fp,
            "identity": codex_id,
            "hint": codex_hint,
            "matchedAccountId": codex_matched,
            "customAuthConfig": codex_has_custom_auth_config(ctx),
        },
        "antigravity": {
            "present": agy_present,
            "fingerprint": agy_fp,
            "identity": agy_id,
            "hint": agy_hint,
            "matchedAccountId": agy_matched,
            "keyringSynced": keyring_synced,
        }
    })
}

fn public_state(ctx: &VaultContext, doc: &VaultDoc) -> Value {
    let local_cli = detect_local_cli(ctx, &doc.accounts);
    let codex_matched = local_cli["codex"]["matchedAccountId"].as_str();
    let agy_matched = local_cli["antigravity"]["matchedAccountId"].as_str();
    let mut items: Vec<&VaultEntry> = doc.accounts.values().collect();
    items.sort_by(|a, b| {
        (a.driver != "codex")
            .cmp(&(b.driver != "codex"))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    let pub_items: Vec<Value> = items
        .into_iter()
        .map(|acc| {
            let active = if acc.driver == "codex" {
                codex_matched == Some(acc.id.as_str())
            } else {
                agy_matched == Some(acc.id.as_str())
            };
            json!({
                "id": acc.id,
                "driver": acc.driver,
                "name": acc.name,
                "routeKey": acc.route_key,
                "t3InstanceId": acc.t3_instance_id,
                "hint": acc.hint,
                "identity": acc.identity,
                "fingerprint": acc.fingerprint,
                "createdAt": acc.created_at,
                "updatedAt": acc.updated_at,
                "localActive": active,
            })
        })
        .collect();
    json!({
        "revision": ctx.vault_revision(),
        "accounts": pub_items,
        "localCli": local_cli,
    })
}

fn check_revision(ctx: &VaultContext, req: &Value) -> Res<()> {
    if let Some(expected) = req.get("expectedRevision").and_then(|v| v.as_str()) {
        if expected != ctx.vault_revision() {
            return Err("账号库已变化，请刷新后重试".into());
        }
    }
    Ok(())
}

fn action_upsert(ctx: &VaultContext, req: &Value) -> Res<Value> {
    check_revision(ctx, req)?;
    let mut doc = ctx.load_doc()?;
    let driver = req["driver"].as_str().unwrap_or("");
    if !matches!(driver, "codex" | "antigravity") {
        return Err("请选择 Codex 或 Antigravity".into());
    }
    let name = req["name"].as_str().unwrap_or("").trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err("请填写 1 至 80 字符的账号名称".into());
    }
    let route_key = req["routeKey"].as_str().unwrap_or("").trim();
    if !route_key.is_empty() && allowed_route_port(route_key).is_none() {
        return Err("无效的静态线路标识".into());
    }
    let t3_id = req["t3InstanceId"].as_str().unwrap_or("").trim();
    if !t3_id.is_empty() && !valid_instance_id(t3_id) {
        return Err("无效的 T3 实例 ID".into());
    }
    let req_id = req["id"].as_str().unwrap_or("").trim();
    let acc_id = if !req_id.is_empty() {
        if !valid_instance_id(req_id) {
            return Err("账号 ID 仅支持字母开头及字母、数字、横线或下划线".into());
        }
        req_id.to_owned()
    } else {
        let keys: HashSet<String> = doc.accounts.keys().cloned().collect();
        sanitize_slug(driver, name, &keys)
    };

    let existing = doc.accounts.get(&acc_id).cloned();
    let now = now_secs();
    let (credential, fingerprint, identity, hint) = if req["keepCredential"].as_bool() == Some(true)
    {
        let Some(ref prev) = existing else {
            return Err("账号不存在，请刷新".into());
        };
        if prev.driver != driver {
            return Err("不支持更改已有账号的类型".into());
        }
        (
            prev.credential.clone(),
            prev.fingerprint.clone(),
            prev.identity.clone(),
            prev.hint.clone(),
        )
    } else {
        let p = parse_credential(driver, req["credential"].as_str().unwrap_or(""))?;
        (p.credential, p.fingerprint, p.identity, p.hint)
    };

    if !t3_id.is_empty() {
        for (oid, other) in doc.accounts.iter_mut() {
            if oid != &acc_id && other.t3_instance_id == t3_id {
                other.t3_instance_id.clear();
            }
        }
    }

    doc.accounts.insert(
        acc_id.clone(),
        VaultEntry {
            id: acc_id.clone(),
            driver: driver.to_owned(),
            name: name.to_owned(),
            route_key: route_key.to_owned(),
            t3_instance_id: t3_id.to_owned(),
            credential,
            fingerprint,
            identity,
            hint,
            created_at: existing.as_ref().map(|e| e.created_at).unwrap_or(now),
            updated_at: now,
        },
    );
    ctx.save_doc(&doc)?;
    let mut state = public_state(ctx, &doc);
    state["accountId"] = json!(acc_id);
    Ok(state)
}

fn import_credential_text_into_doc(
    doc: &mut VaultDoc,
    driver: &str,
    route_key: &str,
    custom_name: &str,
    raw_content: &str,
    now: u64,
) -> Res<(Vec<String>, usize)> {
    let content = raw_content.trim_start_matches('\u{feff}').trim();
    if content.is_empty() {
        return Err("凭据文件内容为空".into());
    }
    let parsed_top: Value =
        serde_json::from_str(content).map_err(|_| "凭据文件不是有效的 JSON 格式")?;

    let (items, is_sub2api_bundle): (Vec<Value>, bool) = match parsed_top {
        Value::Array(arr) => {
            if arr.is_empty() {
                return Err("凭据数组为空".into());
            }
            (arr, false)
        }
        Value::Object(mut map) => {
            if let Some(Value::Array(arr)) = map.remove("accounts") {
                if arr.is_empty() {
                    return Err("凭据文件中的 accounts 列表为空".into());
                }
                (arr, true)
            } else {
                (vec![Value::Object(map)], false)
            }
        }
        _ => return Err("不支持的凭据 JSON 结构".into()),
    };

    let mut imported_ids = Vec::new();
    let mut skipped_count = 0usize;

    for (idx, entry) in items.iter().enumerate() {
        let Some(entry_obj) = entry.as_object() else {
            return Err("凭据列表中包含无效条目".into());
        };
        let entry_driver = match detect_entry_driver(entry_obj) {
            Some(Ok(detected)) => detected,
            Some(Err(unsupported)) => {
                if is_sub2api_bundle || items.len() > 1 {
                    skipped_count += 1;
                    continue;
                }
                return Err(format!(
                    "暂不支持导入平台类型「{unsupported}」，目前仅支持 Codex 与 Antigravity"
                )
                .into());
            }
            None => driver,
        };
        let raw_entry = serde_json::to_string(entry).map_err(|_| "凭据条目无效")?;
        let cred_info = parse_credential(entry_driver, &raw_entry)?;

        let existing_id = doc
            .accounts
            .iter()
            .find(|(_, acc)| {
                acc.driver == entry_driver
                    && (acc.identity == cred_info.identity
                        || acc.fingerprint == cred_info.fingerprint)
            })
            .map(|(k, _)| k.clone());

        let suggested = entry["name"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_owned())
            .unwrap_or_else(|| cred_info.suggested_name.clone());

        let raw_name = if items.len() == 1 && !custom_name.is_empty() {
            custom_name.to_owned()
        } else if !custom_name.is_empty() && items.len() > 1 {
            if !suggested.is_empty() {
                suggested.clone()
            } else {
                format!("{custom_name} #{}", idx + 1)
            }
        } else if !suggested.is_empty() {
            suggested.clone()
        } else {
            format!(
                "{} ({})",
                if entry_driver == "codex" {
                    "Codex"
                } else {
                    "AGY"
                },
                cred_info.hint
            )
        };
        let name: String = raw_name.chars().take(80).collect();

        let acc_id = if let Some(eid) = existing_id {
            if let Some(prev) = doc.accounts.get_mut(&eid) {
                if items.len() == 1 && !custom_name.is_empty() {
                    prev.name = name;
                }
                if !route_key.is_empty() {
                    prev.route_key = route_key.to_owned();
                }
                prev.credential = cred_info.credential;
                prev.fingerprint = cred_info.fingerprint;
                prev.identity = cred_info.identity;
                prev.hint = cred_info.hint;
                prev.updated_at = now;
            }
            eid
        } else {
            let seed = if let Some((local, _)) = suggested.split_once('@') {
                local.to_owned()
            } else {
                name.clone()
            };
            let existing_keys: HashSet<String> = doc.accounts.keys().cloned().collect();
            let id = sanitize_slug(
                entry_driver,
                &format!("{entry_driver}_{seed}"),
                &existing_keys,
            );
            doc.accounts.insert(
                id.clone(),
                VaultEntry {
                    id: id.clone(),
                    driver: entry_driver.to_owned(),
                    name,
                    route_key: route_key.to_owned(),
                    t3_instance_id: String::new(),
                    credential: cred_info.credential,
                    fingerprint: cred_info.fingerprint,
                    identity: cred_info.identity,
                    hint: cred_info.hint,
                    created_at: now,
                    updated_at: now,
                },
            );
            id
        };
        imported_ids.push(acc_id);
    }

    if imported_ids.is_empty() {
        return Err("文件中未找到可导入的 Codex 或 Antigravity 账号".into());
    }
    Ok((imported_ids, skipped_count))
}

fn action_import_credential_text(ctx: &VaultContext, req: &Value) -> Res<Value> {
    let driver = req["driver"].as_str().unwrap_or("");
    if !matches!(driver, "codex" | "antigravity") {
        return Err("请选择 Codex 或 Antigravity".into());
    }
    let route_key = req["routeKey"].as_str().unwrap_or("").trim();
    if !route_key.is_empty() && allowed_route_port(route_key).is_none() {
        return Err("无效的静态线路标识".into());
    }
    let custom_name = req["name"].as_str().unwrap_or("").trim();
    let raw_content = req["content"].as_str().unwrap_or("");

    let mut doc = ctx.load_doc()?;
    let (imported_ids, skipped_count) = import_credential_text_into_doc(
        &mut doc,
        driver,
        route_key,
        custom_name,
        raw_content,
        now_secs(),
    )?;

    ctx.save_doc(&doc)?;
    let mut state = public_state(ctx, &doc);
    state["importedIds"] = json!(imported_ids);
    state["skippedCount"] = json!(skipped_count);
    Ok(state)
}

fn action_import_credential_batch(ctx: &VaultContext, req: &Value) -> Res<Value> {
    let driver = req["driver"].as_str().unwrap_or("");
    if !matches!(driver, "codex" | "antigravity") {
        return Err("请选择 Codex 或 Antigravity".into());
    }
    let route_key = req["routeKey"].as_str().unwrap_or("").trim();
    if !route_key.is_empty() && allowed_route_port(route_key).is_none() {
        return Err("无效的静态线路标识".into());
    }
    let Some(files) = req["files"].as_array() else {
        return Err("未提供要导入的文件列表".into());
    };
    if files.is_empty() {
        return Err("请至少选择一个凭据文件".into());
    }
    let custom_name = if files.len() == 1 {
        req["name"].as_str().unwrap_or("").trim()
    } else {
        ""
    };

    let mut doc = ctx.load_doc()?;
    let now = now_secs();
    let mut imported_ids = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut skipped_count = 0usize;
    let mut failed_files = Vec::new();

    for (idx, item) in files.iter().enumerate() {
        let label = item["file"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("文件 #{}", idx + 1));
        if let Some(read_err) = item["readError"].as_str().filter(|s| !s.is_empty()) {
            failed_files.push(json!({"file": label, "error": read_err}));
            continue;
        }
        let content = item["content"].as_str().unwrap_or("");
        match import_credential_text_into_doc(
            &mut doc,
            driver,
            route_key,
            custom_name,
            content,
            now,
        ) {
            Ok((ids, skipped)) => {
                skipped_count += skipped;
                for id in ids {
                    if seen_ids.insert(id.clone()) {
                        imported_ids.push(id);
                    }
                }
            }
            Err(err) => {
                failed_files.push(json!({"file": label, "error": err}));
            }
        }
    }

    if imported_ids.is_empty() {
        let detail = failed_files
            .first()
            .and_then(|f| Some(format!("{}：{}", f["file"].as_str()?, f["error"].as_str()?)))
            .unwrap_or_else(|| "所选文件中未找到可导入的 Codex 或 Antigravity 账号".into());
        return Err(detail);
    }

    ctx.save_doc(&doc)?;
    let mut state = public_state(ctx, &doc);
    state["importedIds"] = json!(imported_ids);
    state["fileCount"] = json!(files.len());
    state["skippedCount"] = json!(skipped_count);
    state["failedFiles"] = json!(failed_files);
    Ok(state)
}

fn action_set_t3_link(ctx: &VaultContext, req: &Value) -> Res<Value> {
    check_revision(ctx, req)?;
    let mut doc = ctx.load_doc()?;
    let acc_id = req["id"].as_str().unwrap_or("").trim();
    let t3_id = req["t3InstanceId"].as_str().unwrap_or("").trim();
    if !doc.accounts.contains_key(acc_id) {
        return Err("账号不存在，请刷新".into());
    }
    if !t3_id.is_empty() && !valid_instance_id(t3_id) {
        return Err("无效的 T3 实例 ID".into());
    }
    if !t3_id.is_empty() {
        for (oid, other) in doc.accounts.iter_mut() {
            if oid != acc_id && other.t3_instance_id == t3_id {
                other.t3_instance_id.clear();
            }
        }
    }
    if let Some(acc) = doc.accounts.get_mut(acc_id) {
        acc.t3_instance_id = t3_id.to_owned();
        if let Some(rk) = req.get("routeKey").and_then(|v| v.as_str()) {
            let rk = rk.trim();
            if !rk.is_empty() && allowed_route_port(rk).is_none() {
                return Err("无效的静态线路标识".into());
            }
            acc.route_key = rk.to_owned();
        }
        acc.updated_at = now_secs();
    }
    ctx.save_doc(&doc)?;
    Ok(public_state(ctx, &doc))
}

fn action_delete(ctx: &VaultContext, req: &Value) -> Res<Value> {
    check_revision(ctx, req)?;
    let mut doc = ctx.load_doc()?;
    let acc_id = req["id"].as_str().unwrap_or("").trim();
    if doc.accounts.remove(acc_id).is_none() {
        return Err("账号不存在，请刷新".into());
    }
    ctx.save_doc(&doc)?;
    Ok(public_state(ctx, &doc))
}

fn action_batch_set_route(ctx: &VaultContext, req: &Value) -> Res<Value> {
    check_revision(ctx, req)?;
    let route_key = req["routeKey"].as_str().unwrap_or("").trim();
    if !route_key.is_empty() && allowed_route_port(route_key).is_none() {
        return Err("无效的静态线路标识".into());
    }
    let ids: Vec<String> = req["ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::trim))
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if ids.is_empty() {
        return Err("请至少选择一个账号".into());
    }
    let mut doc = ctx.load_doc()?;
    let now = now_secs();
    let mut updated_ids = Vec::new();
    let mut linked_t3 = Vec::new();
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id.clone()) {
            continue;
        }
        if let Some(acc) = doc.accounts.get_mut(&id) {
            acc.route_key = route_key.to_owned();
            acc.updated_at = now;
            if !acc.t3_instance_id.is_empty() {
                linked_t3.push(json!({
                    "id": acc.id,
                    "t3InstanceId": acc.t3_instance_id,
                }));
            }
            updated_ids.push(id);
        }
    }
    if updated_ids.is_empty() {
        return Err("所选账号已不存在，请刷新".into());
    }
    ctx.save_doc(&doc)?;
    Ok(json!({
        "updatedIds": updated_ids,
        "linkedT3": linked_t3,
        "vault": public_state(ctx, &doc),
    }))
}

fn action_batch_delete(ctx: &VaultContext, req: &Value) -> Res<Value> {
    check_revision(ctx, req)?;
    let ids: Vec<String> = req["ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::trim))
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if ids.is_empty() {
        return Err("请至少选择一个账号".into());
    }
    let mut doc = ctx.load_doc()?;
    let mut deleted_ids = Vec::new();
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id.clone()) {
            continue;
        }
        if doc.accounts.remove(&id).is_some() {
            deleted_ids.push(id);
        }
    }
    if deleted_ids.is_empty() {
        return Err("所选账号已不存在，请刷新".into());
    }
    ctx.save_doc(&doc)?;
    Ok(json!({
        "deletedIds": deleted_ids,
        "vault": public_state(ctx, &doc),
    }))
}

fn action_get_credential(ctx: &VaultContext, req: &Value) -> Res<Value> {
    let doc = ctx.load_doc()?;
    let acc_id = req["id"].as_str().unwrap_or("").trim();
    let acc = doc.accounts.get(acc_id).ok_or("账号不存在，请刷新")?;
    Ok(json!({
        "id": acc.id,
        "driver": acc.driver,
        "name": acc.name,
        "routeKey": acc.route_key,
        "t3InstanceId": acc.t3_instance_id,
        "credential": acc.credential,
        "hint": acc.hint,
        "revision": ctx.vault_revision(),
    }))
}

fn action_capture_local(ctx: &VaultContext, req: &Value) -> Res<Value> {
    let driver = req["driver"].as_str().unwrap_or("");
    if !matches!(driver, "codex" | "antigravity") {
        return Err("不支持的账号类型".into());
    }
    let raw = if driver == "codex" {
        fs::read_to_string(ctx.codex_auth_path())
            .map_err(|_| "本机 ~/.codex/auth.json 不存在，请先登录 Codex CLI")?
    } else if let Some(kr) = ctx.read_agy_keyring() {
        kr
    } else {
        fs::read_to_string(ctx.agy_auth_path())
            .map_err(|_| "未找到本机 AGY CLI 登录凭据，请先登录 AGY")?
    };
    let parsed = parse_credential(driver, &raw)?;
    let doc = ctx.load_doc()?;
    let existing = doc
        .accounts
        .values()
        .find(|a| {
            a.driver == driver
                && (a.identity == parsed.identity || a.fingerprint == parsed.fingerprint)
        })
        .cloned();
    let name = req["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| existing.as_ref().map(|e| e.name.clone()))
        .unwrap_or_else(|| {
            format!(
                "{} 本机 ({})",
                if driver == "codex" { "Codex" } else { "AGY" },
                parsed.hint
            )
        });
    let rk = req["routeKey"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| existing.as_ref().map(|e| e.route_key.clone()))
        .unwrap_or_default();
    action_upsert(
        ctx,
        &json!({
            "id": existing.as_ref().map(|e| e.id.as_str()).unwrap_or(""),
            "driver": driver,
            "name": name.chars().take(80).collect::<String>(),
            "routeKey": rk,
            "t3InstanceId": existing.as_ref().map(|e| e.t3_instance_id.as_str()).unwrap_or(""),
            "credential": raw,
        }),
    )
}

fn backup_local_cli(ctx: &VaultContext, driver: &str, raw: &str) -> Res<bool> {
    if raw.trim().is_empty() {
        return Ok(false);
    }
    let dir = ctx.backup_dir();
    fs::create_dir_all(&dir).map_err(|_| "无法创建备份目录")?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let target = dir.join(format!("{driver}-{stamp}.dpapi"));
    let blob = dpapi_protect(raw.as_bytes(), &format!("T3 CLI backup {driver}"))?;
    atomic_write_bytes(&target, &blob)?;

    let prefix = format!("{driver}-");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".dpapi"))
        })
        .collect();
    files.sort();
    if files.len() > 10 {
        for old in &files[..files.len() - 10] {
            let _ = fs::remove_file(old);
        }
    }
    Ok(true)
}

fn action_switch_cli(ctx: &VaultContext, req: &Value) -> Res<Value> {
    let doc = ctx.load_doc()?;
    let acc_id = req["id"].as_str().unwrap_or("").trim();
    let acc = doc.accounts.get(acc_id).ok_or("账号不存在，请刷新")?;
    let parsed = parse_credential(&acc.driver, &acc.credential)?;
    let mut backup_saved = false;
    let mut notice = String::new();

    if acc.driver == "codex" {
        let target = ctx.codex_auth_path();
        if let Ok(old) = fs::read_to_string(&target) {
            if let Ok(old_p) = parse_credential("codex", &old) {
                if old_p.fingerprint != parsed.fingerprint {
                    backup_saved = backup_local_cli(ctx, "codex", &old)?;
                }
            }
        }
        let mut bytes = acc.credential.as_bytes().to_vec();
        if !bytes.ends_with(b"\n") {
            bytes.push(b'\n');
        }
        atomic_write_bytes(&target, &bytes)?;
        if codex_has_custom_auth_config(ctx) {
            notice = "已写入 ~/.codex/auth.json。注意：~/.codex/config.toml 中设置了 requires_openai_auth = false，请确认当前 provider 是否使用官方 OAuth 登录。".into();
        }
    } else {
        let target = ctx.agy_auth_path();
        let old_any = ctx
            .read_agy_keyring()
            .or_else(|| fs::read_to_string(&target).ok());
        if let Some(old) = old_any {
            if let Ok(old_p) = parse_credential("antigravity", &old) {
                if old_p.fingerprint != parsed.fingerprint {
                    backup_saved = backup_local_cli(ctx, "antigravity", &old)?;
                }
            }
        }
        atomic_write_bytes(&target, acc.credential.as_bytes())?;
        ctx.write_agy_keyring(&acc.credential)?;
    }

    let mut state = public_state(ctx, &doc);
    state["backupSaved"] = json!(backup_saved);
    state["notice"] = json!(notice);
    Ok(state)
}

fn derive_pack_key(passphrase: &str, salt: &[u8], n: u32, r: u32, p: u32) -> Res<[u8; 32]> {
    if !n.is_power_of_two()
        || !(16384..=131072).contains(&n)
        || !(4..=16).contains(&r)
        || !(1..=4).contains(&p)
    {
        return Err("迁移包加密参数异常".into());
    }
    let log_n = n.trailing_zeros() as u8;
    let params = ScryptParams::new(log_n, r, p, 32).map_err(|_| "密钥派生参数无效")?;
    let mut key = [0u8; 32];
    scrypt(passphrase.as_bytes(), salt, &params, &mut key).map_err(|_| "密钥派生失败")?;
    Ok(key)
}

pub fn encrypt_pack(payload: &Value, passphrase: &str) -> Res<Vec<u8>> {
    if passphrase.chars().count() < 6 {
        return Err("请设置至少 6 位迁移口令".into());
    }
    let mut salt = [0u8; 16];
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce_bytes);
    let key = derive_pack_key(passphrase, &salt, SCRYPT_N, SCRYPT_R, SCRYPT_P)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| "初始化加密器失败")?;
    let aad = format!("{PACK_FORMAT}:{PACK_VERSION}");
    let plaintext = serde_json::to_vec(payload).map_err(|_| "序列化迁移数据失败")?;
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &plaintext,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| "加密迁移包失败")?;
    let envelope = json!({
        "format": PACK_FORMAT,
        "version": PACK_VERSION,
        "kdf": {
            "name": "scrypt",
            "n": SCRYPT_N,
            "r": SCRYPT_R,
            "p": SCRYPT_P,
            "salt": B64.encode(salt),
        },
        "cipher": "aes-256-gcm",
        "nonce": B64.encode(nonce_bytes),
        "ciphertext": B64.encode(ciphertext),
    });
    let mut out = serde_json::to_vec_pretty(&envelope).map_err(|_| "封装迁移包失败")?;
    out.push(b'\n');
    let _ = SCRYPT_LOG_N;
    Ok(out)
}

pub fn decrypt_pack(raw_bytes: &[u8], passphrase: &str) -> Res<Value> {
    if passphrase.is_empty() {
        return Err("请输入迁移口令".into());
    }
    let trimmed = raw_bytes
        .strip_prefix(&[239, 187, 191])
        .unwrap_or(raw_bytes);
    let envelope: Value = serde_json::from_slice(trimmed).map_err(|_| "无法识别的迁移包文件")?;
    if envelope["format"] != PACK_FORMAT
        || envelope["version"] != PACK_VERSION
        || envelope["cipher"] != "aes-256-gcm"
    {
        return Err("迁移包格式或版本不受支持".into());
    }
    let kdf = &envelope["kdf"];
    if kdf["name"] != "scrypt" {
        return Err("不支持的密钥派生方式".into());
    }
    let n = kdf["n"].as_u64().unwrap_or(0) as u32;
    let r = kdf["r"].as_u64().unwrap_or(0) as u32;
    let p = kdf["p"].as_u64().unwrap_or(0) as u32;
    let salt = B64
        .decode(kdf["salt"].as_str().unwrap_or(""))
        .map_err(|_| "迁移包内容损坏")?;
    let nonce_bytes = B64
        .decode(envelope["nonce"].as_str().unwrap_or(""))
        .map_err(|_| "迁移包内容损坏")?;
    let ciphertext = B64
        .decode(envelope["ciphertext"].as_str().unwrap_or(""))
        .map_err(|_| "迁移包内容损坏")?;
    if nonce_bytes.len() != 12 {
        return Err("迁移包内容损坏".into());
    }
    let key = derive_pack_key(passphrase, &salt, n, r, p)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| "初始化解密器失败")?;
    let aad = format!("{PACK_FORMAT}:{PACK_VERSION}");
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &ciphertext,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| "口令错误或迁移包已被篡改")?;
    let payload: Value = serde_json::from_slice(&plaintext).map_err(|_| "迁移包数据结构无效")?;
    if !payload["accounts"].is_array() {
        return Err("迁移包数据结构无效".into());
    }
    Ok(payload)
}

fn action_export_bundle(ctx: &VaultContext, req: &Value) -> Res<Value> {
    let doc = ctx.load_doc()?;
    let ids: Vec<&str> = req["accountIds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .collect();
    if ids.is_empty() {
        return Err("请至少选择一个要导出的账号".into());
    }
    let mut selected = Vec::new();
    let mut linked_keys = HashSet::new();
    for id in ids {
        let acc = doc.accounts.get(id).ok_or("所选账号已变化，请刷新后重试")?;
        if !acc.route_key.is_empty() {
            linked_keys.insert(acc.route_key.clone());
        }
        selected.push(json!({
            "id": acc.id,
            "driver": acc.driver,
            "name": acc.name,
            "routeKey": acc.route_key,
            "t3InstanceId": acc.t3_instance_id,
            "credential": acc.credential,
            "createdAt": acc.created_at,
            "updatedAt": acc.updated_at,
        }));
    }

    let include_routes = req["includeRoutes"].as_bool().unwrap_or(false);
    let route_scope = req["routeScope"].as_str().unwrap_or("linked");
    let mut exported_routes = Vec::new();
    if include_routes {
        let routes = load_routes_map_in(&ctx.route_root).unwrap_or_default();
        let labels = load_route_labels_in(&ctx.route_root);
        for key in ordered_route_keys() {
            let Some(raw) = routes.get(&key) else {
                continue;
            };
            if route_scope == "linked" && !linked_keys.contains(&key) {
                continue;
            }
            let Ok(parsed) = parse_route_entry(raw) else {
                continue;
            };
            let Some(local_port) = allowed_route_port(&key) else {
                continue;
            };
            exported_routes.push(json!({
                "key": key,
                "label": labels.get(&key).cloned().unwrap_or_default(),
                "localPort": local_port,
                "host": parsed.host,
                "port": parsed.port,
                "username": parsed.username,
                "password": parsed.password,
            }));
        }
    }

    let out_raw = req["outputPath"].as_str().unwrap_or("").trim();
    if out_raw.is_empty() {
        return Err("请选择导出文件路径".into());
    }
    let out_path = PathBuf::from(out_raw);
    if !out_path.is_absolute() {
        return Err("导出路径必须为绝对路径".into());
    }

    let payload = json!({
        "exportedAt": now_secs(),
        "accounts": selected,
        "routes": exported_routes,
    });
    let blob = encrypt_pack(&payload, req["passphrase"].as_str().unwrap_or(""))?;
    atomic_write_bytes(&out_path, &blob)?;
    Ok(json!({
        "path": out_path.to_string_lossy(),
        "accountCount": selected.len(),
        "routeCount": exported_routes.len(),
    }))
}

fn safe_export_filename(prefix: &str, seed: &str, used: &mut HashSet<String>) -> String {
    let mut base = String::new();
    let mut prev_sep = false;
    for ch in seed.trim().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.') {
            base.push(ch);
            prev_sep = false;
        } else if !prev_sep {
            base.push('_');
            prev_sep = true;
        }
    }
    let clean = base.trim_matches(['_', '-', '.']);
    let stem = if clean.is_empty() {
        prefix.to_owned()
    } else {
        let mut s = format!("{prefix}-{clean}");
        s.truncate(72);
        s
    };
    let mut candidate = format!("{stem}.json");
    let mut idx = 2usize;
    while !used.insert(candidate.to_ascii_lowercase()) {
        candidate = format!("{stem}_{idx}.json");
        idx += 1;
    }
    candidate
}

fn extract_codex_export_fields(acc: &VaultEntry) -> Option<Value> {
    let parsed: Value = serde_json::from_str(&acc.credential).ok()?;
    let obj = parsed.as_object()?;
    let tokens = obj.get("tokens").and_then(Value::as_object);
    let id_token = tokens
        .and_then(|t| non_empty_str(t, "id_token"))
        .unwrap_or("");
    let access_token = tokens
        .and_then(|t| non_empty_str(t, "access_token"))
        .unwrap_or("");
    let refresh_token = tokens
        .and_then(|t| non_empty_str(t, "refresh_token"))
        .unwrap_or("");
    let account_id = tokens
        .and_then(|t| non_empty_str(t, "account_id"))
        .unwrap_or("");
    let api_key = non_empty_str(obj, "OPENAI_API_KEY").unwrap_or("");
    let last_refresh = non_empty_str(obj, "last_refresh").unwrap_or("");
    let email = (!id_token.is_empty())
        .then(|| jwt_email(id_token))
        .filter(|s| !s.is_empty())
        .or_else(|| acc.identity.strip_prefix("codex:email:").map(str::to_owned))
        .unwrap_or_default();
    let expired = if !access_token.is_empty() {
        jwt_exp_rfc3339(access_token)
    } else {
        String::new()
    };
    let expired = if expired.is_empty() && !id_token.is_empty() {
        jwt_exp_rfc3339(id_token)
    } else {
        expired
    };
    Some(json!({
        "id_token": id_token,
        "access_token": access_token,
        "refresh_token": refresh_token,
        "account_id": account_id,
        "api_key": api_key,
        "last_refresh": last_refresh,
        "email": email,
        "expired": expired,
    }))
}

fn extract_agy_export_fields(acc: &VaultEntry) -> Option<Value> {
    let parsed: Value = serde_json::from_str(&acc.credential).ok()?;
    let obj = parsed.as_object()?;
    let nested = obj.get("token").and_then(Value::as_object);
    let access_token = nested
        .and_then(|t| non_empty_str(t, "access_token"))
        .or_else(|| non_empty_str(obj, "access_token"))
        .unwrap_or("");
    let refresh_token = nested
        .and_then(|t| non_empty_str(t, "refresh_token"))
        .or_else(|| non_empty_str(obj, "refresh_token"))
        .unwrap_or("");
    let expiry = nested
        .and_then(|t| non_empty_str(t, "expiry"))
        .filter(|s| !s.starts_with("2000-01-01"))
        .unwrap_or("");
    let email = non_empty_str(obj, "id_token_email")
        .or_else(|| non_empty_str(obj, "email"))
        .map(str::to_owned)
        .or_else(|| {
            acc.identity
                .strip_prefix("antigravity:email:")
                .map(str::to_owned)
        })
        .unwrap_or_default();
    Some(json!({
        "access_token": access_token,
        "refresh_token": refresh_token,
        "email": email,
        "expired": expiry,
    }))
}

fn action_export_external(ctx: &VaultContext, req: &Value) -> Res<Value> {
    let doc = ctx.load_doc()?;
    let format = req["format"].as_str().unwrap_or("").trim();
    if !matches!(format, "cpa" | "sub2api" | "agy_json") {
        return Err("不支持的外部导出格式".into());
    }
    let ids: Vec<&str> = req["accountIds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .collect();
    if ids.is_empty() {
        return Err("请至少选择一个要导出的账号".into());
    }
    let out_raw = req["outputPath"].as_str().unwrap_or("").trim();
    if out_raw.is_empty() {
        return Err(if format == "cpa" {
            "请选择导出目标文件夹".into()
        } else {
            "请选择导出文件路径".into()
        });
    }
    let out_path = PathBuf::from(out_raw);
    if !out_path.is_absolute() {
        return Err("导出路径必须为绝对路径".into());
    }

    let mut accounts = Vec::new();
    for id in ids {
        let acc = doc.accounts.get(id).ok_or("所选账号已变化，请刷新后重试")?;
        accounts.push(acc);
    }

    let mut exported_count = 0usize;
    let mut skipped_count = 0usize;
    let mut written_files: Vec<String> = Vec::new();

    match format {
        "cpa" => {
            fs::create_dir_all(&out_path).map_err(|_| "无法创建导出目标文件夹")?;
            let mut used_names = HashSet::new();
            let now_iso = format_unix_rfc3339(now_secs(), "+00:00");
            for acc in accounts {
                if acc.driver == "codex" {
                    let Some(f) = extract_codex_export_fields(acc) else {
                        skipped_count += 1;
                        continue;
                    };
                    let id_tok = f["id_token"].as_str().unwrap_or("");
                    let acc_tok = f["access_token"].as_str().unwrap_or("");
                    let ref_tok = f["refresh_token"].as_str().unwrap_or("");
                    if id_tok.is_empty() && acc_tok.is_empty() && ref_tok.is_empty() {
                        skipped_count += 1;
                        continue;
                    }
                    let email = f["email"].as_str().unwrap_or("");
                    let account_id = f["account_id"].as_str().unwrap_or("");
                    let last_refresh = f["last_refresh"].as_str().unwrap_or("");
                    let expired = f["expired"].as_str().unwrap_or("");
                    let mut cpa_obj = Map::new();
                    cpa_obj.insert("access_token".into(), json!(acc_tok));
                    if !account_id.is_empty() {
                        cpa_obj.insert("account_id".into(), json!(account_id));
                    }
                    cpa_obj.insert("disabled".into(), json!(false));
                    if !email.is_empty() {
                        cpa_obj.insert("email".into(), json!(email));
                    }
                    if !expired.is_empty() {
                        cpa_obj.insert("expired".into(), json!(expired));
                    }
                    if !id_tok.is_empty() {
                        cpa_obj.insert("id_token".into(), json!(id_tok));
                    }
                    cpa_obj.insert(
                        "last_refresh".into(),
                        json!(if last_refresh.is_empty() {
                            now_iso.as_str()
                        } else {
                            last_refresh
                        }),
                    );
                    if !ref_tok.is_empty() {
                        cpa_obj.insert("refresh_token".into(), json!(ref_tok));
                    }
                    cpa_obj.insert("type".into(), json!("codex"));
                    let seed = if !email.is_empty() {
                        email.split('@').next().unwrap_or(email)
                    } else {
                        &acc.id
                    };
                    let fname = safe_export_filename("codex", seed, &mut used_names);
                    let mut bytes = serde_json::to_vec_pretty(&Value::Object(cpa_obj))
                        .map_err(|_| "序列化 CPA 文件失败")?;
                    bytes.push(b'\n');
                    atomic_write_bytes(&out_path.join(&fname), &bytes)?;
                    written_files.push(fname);
                    exported_count += 1;
                } else {
                    let Some(f) = extract_agy_export_fields(acc) else {
                        skipped_count += 1;
                        continue;
                    };
                    let acc_tok = f["access_token"].as_str().unwrap_or("");
                    let ref_tok = f["refresh_token"].as_str().unwrap_or("");
                    if acc_tok.is_empty() && ref_tok.is_empty() {
                        skipped_count += 1;
                        continue;
                    }
                    let email = f["email"].as_str().unwrap_or("");
                    let expired = f["expired"].as_str().unwrap_or("");
                    let mut cpa_obj = Map::new();
                    if !acc_tok.is_empty() && acc_tok != "expired" {
                        cpa_obj.insert("access_token".into(), json!(acc_tok));
                    }
                    cpa_obj.insert("disabled".into(), json!(false));
                    if !email.is_empty() {
                        cpa_obj.insert("email".into(), json!(email));
                    }
                    if !expired.is_empty() {
                        cpa_obj.insert("expired".into(), json!(expired));
                    }
                    if !ref_tok.is_empty() {
                        cpa_obj.insert("refresh_token".into(), json!(ref_tok));
                    }
                    cpa_obj.insert("type".into(), json!("antigravity"));
                    let seed = if !email.is_empty() {
                        email.split('@').next().unwrap_or(email)
                    } else {
                        &acc.id
                    };
                    let fname = safe_export_filename("antigravity", seed, &mut used_names);
                    let mut bytes = serde_json::to_vec_pretty(&Value::Object(cpa_obj))
                        .map_err(|_| "序列化 CPA 文件失败")?;
                    bytes.push(b'\n');
                    atomic_write_bytes(&out_path.join(&fname), &bytes)?;
                    written_files.push(fname);
                    exported_count += 1;
                }
            }
            if exported_count == 0 {
                return Err("所选账号中没有可导出为 CPA 格式的 OAuth 凭据".into());
            }
        }
        "sub2api" => {
            let mut entries = Vec::new();
            let now_iso = format_unix_rfc3339(now_secs(), "Z");
            for acc in accounts {
                if acc.driver == "codex" {
                    let Some(f) = extract_codex_export_fields(acc) else {
                        skipped_count += 1;
                        continue;
                    };
                    let id_tok = f["id_token"].as_str().unwrap_or("");
                    let acc_tok = f["access_token"].as_str().unwrap_or("");
                    let ref_tok = f["refresh_token"].as_str().unwrap_or("");
                    let api_key = f["api_key"].as_str().unwrap_or("");
                    let account_id = f["account_id"].as_str().unwrap_or("");
                    let email = f["email"].as_str().unwrap_or("");
                    let last_refresh = f["last_refresh"].as_str().unwrap_or("");
                    let expired = f["expired"].as_str().unwrap_or("");
                    let label_name = if !email.is_empty() { email } else { &acc.name };
                    if !id_tok.is_empty() || !acc_tok.is_empty() || !ref_tok.is_empty() {
                        let mut creds = Map::new();
                        if !acc_tok.is_empty() {
                            creds.insert("access_token".into(), json!(acc_tok));
                        }
                        if !ref_tok.is_empty() {
                            creds.insert("refresh_token".into(), json!(ref_tok));
                        }
                        if !id_tok.is_empty() {
                            creds.insert("id_token".into(), json!(id_tok));
                        }
                        if !account_id.is_empty() {
                            creds.insert("chatgpt_account_id".into(), json!(account_id));
                        }
                        if !email.is_empty() {
                            creds.insert("email".into(), json!(email));
                        }
                        if !expired.is_empty() {
                            creds.insert("expires_at".into(), json!(expired));
                        }
                        let mut extra = Map::new();
                        if !email.is_empty() {
                            extra.insert("email".into(), json!(email));
                        }
                        if !last_refresh.is_empty() {
                            extra.insert("last_refresh".into(), json!(last_refresh));
                        }
                        entries.push(json!({
                            "name": label_name,
                            "platform": "openai",
                            "type": "oauth",
                            "credentials": Value::Object(creds),
                            "extra": Value::Object(extra),
                        }));
                        exported_count += 1;
                    } else if !api_key.is_empty() {
                        entries.push(json!({
                            "name": label_name,
                            "platform": "openai",
                            "type": "apikey",
                            "credentials": { "api_key": api_key },
                            "extra": {},
                        }));
                        exported_count += 1;
                    } else {
                        skipped_count += 1;
                    }
                } else {
                    let Some(f) = extract_agy_export_fields(acc) else {
                        skipped_count += 1;
                        continue;
                    };
                    let acc_tok = f["access_token"].as_str().unwrap_or("");
                    let ref_tok = f["refresh_token"].as_str().unwrap_or("");
                    let email = f["email"].as_str().unwrap_or("");
                    if acc_tok.is_empty() && ref_tok.is_empty() {
                        skipped_count += 1;
                        continue;
                    }
                    let mut creds = Map::new();
                    if !ref_tok.is_empty() {
                        creds.insert("refresh_token".into(), json!(ref_tok));
                    }
                    if !acc_tok.is_empty() && acc_tok != "expired" {
                        creds.insert("access_token".into(), json!(acc_tok));
                    }
                    if !email.is_empty() {
                        creds.insert("email".into(), json!(email));
                    }
                    let mut extra = Map::new();
                    if !email.is_empty() {
                        extra.insert("email".into(), json!(email));
                    }
                    entries.push(json!({
                        "name": if !email.is_empty() { email } else { &acc.name },
                        "platform": "antigravity",
                        "type": "oauth",
                        "credentials": Value::Object(creds),
                        "extra": Value::Object(extra),
                    }));
                    exported_count += 1;
                }
            }
            if exported_count == 0 {
                return Err("所选账号中没有可导出为 sub2api 格式的凭据".into());
            }
            let payload = json!({
                "exported_at": now_iso,
                "proxies": [],
                "accounts": entries,
            });
            let mut bytes =
                serde_json::to_vec_pretty(&payload).map_err(|_| "序列化 sub2api 文件失败")?;
            bytes.push(b'\n');
            atomic_write_bytes(&out_path, &bytes)?;
            written_files.push(
                out_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("sub2api.json")
                    .to_owned(),
            );
        }
        "agy_json" => {
            let mut entries = Vec::new();
            for acc in accounts {
                if acc.driver != "antigravity" {
                    skipped_count += 1;
                    continue;
                }
                let Some(f) = extract_agy_export_fields(acc) else {
                    skipped_count += 1;
                    continue;
                };
                let ref_tok = f["refresh_token"].as_str().unwrap_or("");
                let email = f["email"].as_str().unwrap_or("");
                if ref_tok.is_empty() {
                    skipped_count += 1;
                    continue;
                }
                entries.push(json!({
                    "email": if !email.is_empty() { email } else { &acc.name },
                    "refresh_token": ref_tok,
                }));
                exported_count += 1;
            }
            if exported_count == 0 {
                return Err("所选账号中没有含 refresh_token 的 Antigravity (AGY) 账号".into());
            }
            let mut bytes = serde_json::to_vec_pretty(&Value::Array(entries))
                .map_err(|_| "序列化 AGY JSON 列表失败")?;
            bytes.push(b'\n');
            atomic_write_bytes(&out_path, &bytes)?;
            written_files.push(
                out_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("antigravity_accounts.json")
                    .to_owned(),
            );
        }
        _ => unreachable!(),
    }

    Ok(json!({
        "format": format,
        "path": out_path.to_string_lossy(),
        "exportedCount": exported_count,
        "skippedCount": skipped_count,
        "files": written_files,
    }))
}

fn plan_route_merge(
    existing_routes: &BTreeMap<String, String>,
    incoming: &[Value],
) -> (Vec<Value>, HashMap<String, String>) {
    let mut existing_by_upstream: HashMap<(String, u16), String> = HashMap::new();
    for (k, raw) in existing_routes {
        if let Ok(p) = parse_route_entry(raw) {
            existing_by_upstream.insert((p.host, p.port), k.clone());
        }
    }
    let mut used_keys: HashSet<String> = existing_routes.keys().cloned().collect();
    let mut preview = Vec::new();
    let mut key_map = HashMap::new();

    for item in incoming {
        let old_key = item["key"].as_str().unwrap_or("").to_owned();
        let host = item["host"].as_str().unwrap_or("").to_owned();
        let port = item["port"].as_u64().unwrap_or(0) as u16;
        let (mapped, conflict) = if let Some(ek) = existing_by_upstream.get(&(host.clone(), port)) {
            (ek.clone(), "same_upstream")
        } else if allowed_route_port(&old_key).is_some() && !used_keys.contains(&old_key) {
            used_keys.insert(old_key.clone());
            (old_key.clone(), "none")
        } else {
            let free = ordered_route_keys()
                .into_iter()
                .find(|k| !used_keys.contains(k))
                .unwrap_or_default();
            if !free.is_empty() {
                used_keys.insert(free.clone());
            }
            (free, "port_taken")
        };
        if !old_key.is_empty() && !mapped.is_empty() {
            key_map.insert(old_key.clone(), mapped.clone());
        }
        preview.push(json!({
            "key": old_key,
            "label": sanitize_route_label(item["label"].as_str().unwrap_or("")),
            "mappedKey": mapped,
            "localPort": allowed_route_port(&mapped).unwrap_or(0),
            "host": host,
            "port": port,
            "conflict": conflict,
        }));
    }
    (preview, key_map)
}

fn action_inspect_bundle(ctx: &VaultContext, req: &Value) -> Res<Value> {
    let in_raw = req["inputPath"].as_str().unwrap_or("").trim();
    if in_raw.is_empty() {
        return Err("请选择迁移包文件".into());
    }
    let bytes = fs::read(in_raw).map_err(|_| "找不到指定的迁移包文件")?;
    let payload = decrypt_pack(&bytes, req["passphrase"].as_str().unwrap_or(""))?;
    let doc = ctx.load_doc()?;
    let existing_routes = load_routes_map_in(&ctx.route_root).unwrap_or_default();
    let incoming_routes = payload["routes"].as_array().cloned().unwrap_or_default();
    let (route_preview, _) = plan_route_merge(&existing_routes, &incoming_routes);

    let mut acc_preview = Vec::new();
    for item in payload["accounts"].as_array().into_iter().flatten() {
        let driver = item["driver"].as_str().unwrap_or("");
        let parsed = parse_credential(driver, item["credential"].as_str().unwrap_or(""))?;
        let acc_id = item["id"].as_str().unwrap_or("").trim();
        let mut conflict = "none";
        let mut existing_id = String::new();
        let mut existing_name = String::new();
        if let Some(eacc) = doc.accounts.get(acc_id) {
            conflict = "id";
            existing_id = acc_id.to_owned();
            existing_name = eacc.name.clone();
        } else if let Some((eid, eacc)) = doc.accounts.iter().find(|(_, e)| {
            e.driver == driver
                && (e.identity == parsed.identity || e.fingerprint == parsed.fingerprint)
        }) {
            conflict = "identity";
            existing_id = eid.clone();
            existing_name = eacc.name.clone();
        }
        acc_preview.push(json!({
            "id": acc_id,
            "driver": driver,
            "name": item["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(acc_id),
            "routeKey": item["routeKey"].as_str().unwrap_or("").trim(),
            "hint": parsed.hint,
            "conflict": conflict,
            "existingId": existing_id,
            "existingName": existing_name,
        }));
    }
    Ok(json!({
        "exportedAt": payload["exportedAt"].as_u64().unwrap_or(0),
        "accounts": acc_preview,
        "routes": route_preview,
    }))
}

fn action_import_bundle(ctx: &VaultContext, req: &Value) -> Res<Value> {
    let in_raw = req["inputPath"].as_str().unwrap_or("").trim();
    if in_raw.is_empty() {
        return Err("请选择迁移包文件".into());
    }
    let bytes = fs::read(in_raw).map_err(|_| "找不到指定的迁移包文件")?;
    let conflict_mode = req["conflictMode"].as_str().unwrap_or("skip");
    if !matches!(conflict_mode, "skip" | "overwrite" | "copy") {
        return Err("无效的冲突处理策略".into());
    }
    let import_routes = req["importRoutes"].as_bool().unwrap_or(false);
    let selected_ids: Option<HashSet<String>> = req.get("selectedIds").and_then(|v| {
        v.as_array().map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
    });

    let payload = decrypt_pack(&bytes, req["passphrase"].as_str().unwrap_or(""))?;
    let mut doc = ctx.load_doc()?;

    let mut imported_routes = 0usize;
    let mut remapped_routes: Map<String, Value> = Map::new();
    let mut key_map_final: HashMap<String, String> = HashMap::new();

    let incoming_routes = payload["routes"].as_array().cloned().unwrap_or_default();
    if import_routes && !incoming_routes.is_empty() {
        fs::create_dir_all(&ctx.route_root).map_err(|_| "无法创建线路目录")?;
        let _route_lock = OpenOptions::new()
            .write(true)
            .create(true)
            .share_mode(0)
            .open(ctx.route_root.join("manager.lock"))
            .map_err(|_| "线路组件忙，请稍后重试")?;
        let existing_routes = load_routes_map_in(&ctx.route_root).unwrap_or_default();
        let existing_labels = load_route_labels_in(&ctx.route_root);
        let (route_preview, key_map) = plan_route_merge(&existing_routes, &incoming_routes);
        let mut updated_routes = existing_routes.clone();
        let mut updated_labels = existing_labels.clone();
        for (item, plan) in incoming_routes.iter().zip(route_preview.iter()) {
            let target_key = plan["mappedKey"].as_str().unwrap_or("");
            if target_key.is_empty() {
                continue;
            }
            let host = item["host"].as_str().unwrap_or("");
            let Ok(ip) = host.parse::<Ipv4Addr>() else {
                continue;
            };
            if !is_global_ipv4(ip) {
                continue;
            }
            let port = item["port"].as_u64().unwrap_or(0);
            let username = item["username"].as_str().unwrap_or("");
            let password = item["password"].as_str().unwrap_or("");
            if !(1..=65535).contains(&port)
                || username.is_empty()
                || password.is_empty()
                || username.contains(':')
            {
                continue;
            }
            let old_key = plan["key"].as_str().unwrap_or("").to_owned();
            let incoming_label = sanitize_route_label(item["label"].as_str().unwrap_or(""));
            if plan["conflict"] == "same_upstream" && conflict_mode != "overwrite" {
                remapped_routes.insert(old_key.clone(), json!(target_key));
                key_map_final.insert(old_key, target_key.to_owned());
                if !incoming_label.is_empty() && !updated_labels.contains_key(target_key) {
                    updated_labels.insert(target_key.to_owned(), incoming_label);
                }
                continue;
            }
            updated_routes.insert(
                target_key.to_owned(),
                format!("{ip}:{port}:{username}:{password}"),
            );
            if !incoming_label.is_empty() {
                updated_labels.insert(target_key.to_owned(), incoming_label);
            }
            remapped_routes.insert(old_key.clone(), json!(target_key));
            key_map_final.insert(old_key, target_key.to_owned());
            imported_routes += 1;
        }
        if updated_routes != existing_routes {
            let _ = stop_bridge_in(&ctx.route_root);
            save_routes_map_in(&ctx.route_root, &updated_routes)?;
        }
        if updated_labels != existing_labels {
            let _ = save_route_labels_in(&ctx.route_root, &updated_labels);
        }
        for (k, v) in key_map {
            key_map_final.entry(k).or_insert(v);
        }
    }

    let mut imported_accounts = Vec::new();
    let mut skipped_accounts = Vec::new();
    let now = now_secs();

    for item in payload["accounts"].as_array().into_iter().flatten() {
        let raw_id = item["id"].as_str().unwrap_or("").trim();
        if let Some(ref sel) = selected_ids {
            if !sel.contains(raw_id) {
                continue;
            }
        }
        let driver = item["driver"].as_str().unwrap_or("");
        let parsed = parse_credential(driver, item["credential"].as_str().unwrap_or(""))?;
        let mut name = item["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(if raw_id.is_empty() { driver } else { raw_id })
            .to_owned();
        let old_rk = item["routeKey"].as_str().unwrap_or("").trim();
        let rk = key_map_final.get(old_rk).cloned().unwrap_or_else(|| {
            if allowed_route_port(old_rk).is_some() {
                old_rk.to_owned()
            } else {
                String::new()
            }
        });

        let existing_match = if doc.accounts.contains_key(raw_id) {
            Some(raw_id.to_owned())
        } else {
            doc.accounts
                .iter()
                .find(|(_, e)| {
                    e.driver == driver
                        && (e.identity == parsed.identity || e.fingerprint == parsed.fingerprint)
                })
                .map(|(eid, _)| eid.clone())
        };

        let (target_id, t3_id) = if let Some(eid) = existing_match {
            match conflict_mode {
                "skip" => {
                    skipped_accounts.push(if raw_id.is_empty() {
                        name.clone()
                    } else {
                        raw_id.to_owned()
                    });
                    continue;
                }
                "overwrite" => {
                    let prev_t3 = doc.accounts[&eid].t3_instance_id.clone();
                    (eid, prev_t3)
                }
                _ => {
                    let keys: HashSet<String> = doc.accounts.keys().cloned().collect();
                    let new_id = sanitize_slug(
                        driver,
                        if raw_id.is_empty() { &name } else { raw_id },
                        &keys,
                    );
                    if name == doc.accounts[&eid].name {
                        name = format!("{name} (导入)");
                    }
                    (new_id, String::new())
                }
            }
        } else {
            let new_id = if !raw_id.is_empty()
                && valid_instance_id(raw_id)
                && !doc.accounts.contains_key(raw_id)
            {
                raw_id.to_owned()
            } else {
                let keys: HashSet<String> = doc.accounts.keys().cloned().collect();
                sanitize_slug(driver, &name, &keys)
            };
            (new_id, String::new())
        };

        let created = doc
            .accounts
            .get(&target_id)
            .map(|a| a.created_at)
            .unwrap_or(now);
        doc.accounts.insert(
            target_id.clone(),
            VaultEntry {
                id: target_id.clone(),
                driver: driver.to_owned(),
                name: name.chars().take(80).collect(),
                route_key: rk,
                t3_instance_id: t3_id,
                credential: parsed.credential,
                fingerprint: parsed.fingerprint,
                identity: parsed.identity,
                hint: parsed.hint,
                created_at: created,
                updated_at: now,
            },
        );
        imported_accounts.push(target_id);
    }

    if !imported_accounts.is_empty() {
        ctx.save_doc(&doc)?;
    }

    Ok(json!({
        "importedAccounts": imported_accounts,
        "skippedAccounts": skipped_accounts,
        "importedRoutes": imported_routes,
        "remappedRoutes": Value::Object(remapped_routes),
        "vault": public_state(ctx, &doc),
    }))
}

pub fn manage_with(ctx: &VaultContext, req: &Value) -> Res<Value> {
    let action = req["action"].as_str().unwrap_or("");
    if action == "pick_file" {
        let save = req["mode"].as_str() == Some("save");
        let default_name = req["defaultName"].as_str().unwrap_or("");
        let filter = req["filter"]
            .as_str()
            .unwrap_or("T3 账号迁移包 (*.t3pack)\0*.t3pack\0所有文件 (*.*)\0*.*\0");
        let path = pick_file_dialog(save, default_name, filter)?;
        return Ok(json!({"path": path}));
    }
    if action == "pick_files" {
        let filter = req["filter"]
            .as_str()
            .unwrap_or("凭据文件 (*.json)\0*.json\0所有文件 (*.*)\0*.*\0");
        let paths = pick_files_dialog(filter)?;
        return Ok(json!({"paths": paths}));
    }
    if action == "pick_folder" {
        let title = req["title"].as_str().unwrap_or("选择导出文件夹");
        let path = pick_folder_dialog(title)?;
        return Ok(json!({"path": path}));
    }
    let _lock = ctx.lock_vault()?;
    match action {
        "list" => Ok(public_state(ctx, &ctx.load_doc()?)),
        "upsert" => action_upsert(ctx, req),
        "import_credential_text" => action_import_credential_text(ctx, req),
        "import_credential_batch" => action_import_credential_batch(ctx, req),
        "set_t3_link" => action_set_t3_link(ctx, req),
        "delete" => action_delete(ctx, req),
        "batch_set_route" => action_batch_set_route(ctx, req),
        "batch_delete" => action_batch_delete(ctx, req),
        "get_credential" => action_get_credential(ctx, req),
        "capture_local" => action_capture_local(ctx, req),
        "switch_cli" => action_switch_cli(ctx, req),
        "export_bundle" => action_export_bundle(ctx, req),
        "export_external" => action_export_external(ctx, req),
        "inspect_bundle" => action_inspect_bundle(ctx, req),
        "import_bundle" => action_import_bundle(ctx, req),
        _ => Err("不支持的账号库操作".into()),
    }
}

pub fn run(req: Value) -> Res<Value> {
    let ctx = VaultContext::live()?;
    manage_with(&ctx, &req)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn test_ctx(dir: &Path) -> VaultContext {
        VaultContext {
            vault_root: dir.join("accounts"),
            route_root: dir.join("routes"),
            user_home: dir.join("user"),
            use_os_keyring: false,
            mock_keyring: Some(std::sync::Mutex::new(None)),
        }
    }

    fn sample_codex(email: &str, tok: &str) -> String {
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"none"}"#);
        let body = URL_SAFE_NO_PAD.encode(format!(r#"{{"email":"{email}"}}"#));
        json!({
            "OPENAI_API_KEY": null,
            "tokens": {
                "id_token": format!("{header}.{body}.sig"),
                "access_token": tok,
                "refresh_token": format!("ref-{tok}"),
                "account_id": "acct_demo"
            }
        })
        .to_string()
    }

    fn sample_agy(email: &str, tok: &str) -> String {
        json!({
            "token": {
                "access_token": tok,
                "token_type": "Bearer",
                "refresh_token": format!("ref-{tok}"),
                "expiry": "2026-12-14T15:00:00Z",
                "expires_in": 3599
            },
            "auth_method": "consumer",
            "id_token_email": email
        })
        .to_string()
    }

    #[test]
    fn vault_upsert_switch_cli_agy_array_and_t3pack_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let ctx = test_ctx(d.path());

        // Seed routes (global IPs)
        let mut rmap = BTreeMap::new();
        rmap.insert("antigravity".into(), "8.8.4.4:443:u1:p1".into());
        rmap.insert("codex".into(), "1.1.1.1:443:u2:p2".into());
        save_routes_map_in(&ctx.route_root, &rmap).unwrap();

        // Import Codex + AGY refresh_token array
        let s1 = manage_with(
            &ctx,
            &json!({
                "action": "upsert",
                "id": "codex_work",
                "driver": "codex",
                "name": "Work Codex",
                "routeKey": "codex",
                "credential": sample_codex("alice@example.com", "secret-codex")
            }),
        )
        .unwrap();
        assert!(!s1.to_string().contains("secret-codex"));
        assert!(s1["accounts"][0]["hint"]
            .as_str()
            .unwrap()
            .contains("al***@ex***.com"));

        let s2 = manage_with(
            &ctx,
            &json!({
                "action": "import_credential_text",
                "driver": "antigravity",
                "name": "",
                "routeKey": "antigravity",
                "content": json!([{"email": "bob@gmail.com", "refresh_token": "1//0secret-ref"}]).to_string()
            }),
        )
        .unwrap();
        let agy_id = s2["importedIds"][0].as_str().unwrap().to_owned();
        let cred = manage_with(&ctx, &json!({"action": "get_credential", "id": agy_id})).unwrap();
        let cred_val: Value = serde_json::from_str(cred["credential"].as_str().unwrap()).unwrap();
        assert_eq!(cred_val["auth_method"], "consumer");
        assert_eq!(cred_val["token"]["refresh_token"], "1//0secret-ref");

        // Switch local CLI for both Codex & AGY (with backup + keyring sync)
        fs::create_dir_all(ctx.user_home.join(".codex")).unwrap();
        fs::write(
            ctx.codex_auth_path(),
            sample_codex("old@example.com", "old-tok"),
        )
        .unwrap();
        fs::write(ctx.codex_config_path(), "requires_openai_auth = false\n").unwrap();
        let sw_c = manage_with(&ctx, &json!({"action": "switch_cli", "id": "codex_work"})).unwrap();
        assert_eq!(sw_c["backupSaved"], true);
        assert!(sw_c["notice"]
            .as_str()
            .unwrap()
            .contains("requires_openai_auth"));
        assert_eq!(sw_c["localCli"]["codex"]["matchedAccountId"], "codex_work");

        let sw_a = manage_with(&ctx, &json!({"action": "switch_cli", "id": agy_id})).unwrap();
        assert_eq!(sw_a["localCli"]["antigravity"]["matchedAccountId"], agy_id);
        assert_eq!(sw_a["localCli"]["antigravity"]["keyringSynced"], true);

        // Export .t3pack with routes
        let pack_path = d.path().join("bundle.t3pack");
        let exp = manage_with(
            &ctx,
            &json!({
                "action": "export_bundle",
                "accountIds": ["codex_work", agy_id],
                "includeRoutes": true,
                "routeScope": "linked",
                "passphrase": "my-secret-pass",
                "outputPath": pack_path.to_string_lossy()
            }),
        )
        .unwrap();
        assert_eq!(exp["accountCount"], 2);
        assert_eq!(exp["routeCount"], 2);
        let raw_pack = fs::read(&pack_path).unwrap();
        assert!(!raw_pack.windows(12).any(|w| w == b"secret-codex"));
        assert!(!raw_pack.windows(12).any(|w| w == b"1//0secret-r"));

        // Wrong passphrase must fail
        assert!(manage_with(
            &ctx,
            &json!({
                "action": "inspect_bundle",
                "inputPath": pack_path.to_string_lossy(),
                "passphrase": "wrong-password"
            })
        )
        .is_err());

        // Simulate a NEW computer where codex port 18083 is already taken by another IP
        let d2 = tempfile::tempdir().unwrap();
        let ctx2 = test_ctx(d2.path());
        let mut rmap2 = BTreeMap::new();
        rmap2.insert("antigravity".into(), "8.8.4.4:443:u1:p1".into());
        rmap2.insert("codex".into(), "9.9.9.9:443:other:otherpass".into());
        save_routes_map_in(&ctx2.route_root, &rmap2).unwrap();

        let preview = manage_with(
            &ctx2,
            &json!({
                "action": "inspect_bundle",
                "inputPath": pack_path.to_string_lossy(),
                "passphrase": "my-secret-pass"
            }),
        )
        .unwrap();
        assert_eq!(preview["accounts"].as_array().unwrap().len(), 2);

        let imp = manage_with(
            &ctx2,
            &json!({
                "action": "import_bundle",
                "inputPath": pack_path.to_string_lossy(),
                "passphrase": "my-secret-pass",
                "importRoutes": true,
                "conflictMode": "skip"
            }),
        )
        .unwrap();
        assert_eq!(imp["importedAccounts"].as_array().unwrap().len(), 2);
        assert_eq!(imp["importedRoutes"], 1); // antigravity deduped, codex remapped to extra-18084
        let imported_codex = imp["vault"]["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == "codex_work")
            .unwrap();
        assert_eq!(imported_codex["routeKey"], "extra-18084");

        // Verify sample_agy helper works too
        assert!(parse_credential("antigravity", &sample_agy("x@y.com", "t")).is_ok());
    }

    #[test]
    fn import_sub2api_and_cpa_codex_and_agy_formats_and_dedup() {
        let d = tempfile::tempdir().unwrap();
        let ctx = test_ctx(d.path());

        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"none"}"#);
        let body = URL_SAFE_NO_PAD.encode(r#"{"email":"demo_user@icloud.com"}"#);
        let id_jwt = format!("{header}.{body}.sig");

        // 1. sub2api export with mixed platforms: openai + antigravity + unsupported claude
        let sub2api_json = json!({
            "exported_at": "2026-12-14T09:22:00Z",
            "proxies": [],
            "accounts": [
                {
                    "name": "demo_user@icloud.com",
                    "platform": "openai",
                    "type": "oauth",
                    "credentials": {
                        "access_token": "acc-tok-1",
                        "refresh_token": "ref-tok-1",
                        "id_token": id_jwt,
                        "chatgpt_account_id": "53025094-adf5-4f36-999f-edd7cb3ec956",
                        "email": "demo_user@icloud.com",
                        "plan_type": "plus"
                    },
                    "extra": {
                        "email": "demo_user@icloud.com",
                        "last_refresh": "2026-12-14T09:21:57+00:00"
                    }
                },
                {
                    "name": "agy_demo",
                    "platform": "antigravity",
                    "type": "oauth",
                    "credentials": {
                        "refresh_token": "1//0agy-sub2-ref",
                        "access_token": "ya29.sub2",
                        "email": "agy_user@gmail.com"
                    }
                },
                {
                    "name": "skip_claude",
                    "platform": "claude",
                    "type": "oauth",
                    "credentials": {
                        "access_token": "claude-tok"
                    }
                }
            ]
        });

        let res1 = manage_with(
            &ctx,
            &json!({
                "action": "import_credential_text",
                "driver": "codex",
                "name": "",
                "routeKey": "codex",
                "content": sub2api_json.to_string()
            }),
        )
        .unwrap();
        let ids1 = res1["importedIds"].as_array().unwrap();
        assert_eq!(ids1.len(), 2);
        assert_eq!(res1["skippedCount"], 1);

        let codex_id = ids1[0].as_str().unwrap().to_owned();
        let agy_id = ids1[1].as_str().unwrap().to_owned();

        let codex_cred =
            manage_with(&ctx, &json!({"action": "get_credential", "id": codex_id})).unwrap();
        assert_eq!(codex_cred["driver"], "codex");
        let codex_val: Value =
            serde_json::from_str(codex_cred["credential"].as_str().unwrap()).unwrap();
        assert!(codex_val["OPENAI_API_KEY"].is_null());
        assert_eq!(codex_val["tokens"]["access_token"], "acc-tok-1");
        assert_eq!(codex_val["tokens"]["refresh_token"], "ref-tok-1");
        assert_eq!(
            codex_val["tokens"]["account_id"],
            "53025094-adf5-4f36-999f-edd7cb3ec956"
        );
        assert_eq!(codex_val["last_refresh"], "2026-12-14T09:21:57+00:00");

        let agy_cred =
            manage_with(&ctx, &json!({"action": "get_credential", "id": agy_id})).unwrap();
        assert_eq!(agy_cred["driver"], "antigravity");
        let agy_val: Value =
            serde_json::from_str(agy_cred["credential"].as_str().unwrap()).unwrap();
        assert_eq!(agy_val["auth_method"], "consumer");
        assert_eq!(agy_val["token"]["refresh_token"], "1//0agy-sub2-ref");
        assert_eq!(agy_val["id_token_email"], "agy_user@gmail.com");

        // 2. CPA flat Codex JSON for the SAME account must normalize identically and deduplicate
        // (even if dropdown was left on "antigravity", explicit type="codex" auto-detects Codex)
        let cpa_codex = json!({
            "access_token": "acc-tok-1",
            "account_id": "53025094-adf5-4f36-999f-edd7cb3ec956",
            "disabled": false,
            "email": "demo_user@icloud.com",
            "expired": "2026-12-24T09:21:57+00:00",
            "id_token": id_jwt,
            "last_refresh": "2026-12-14T09:21:57+00:00",
            "refresh_token": "ref-tok-1",
            "type": "codex"
        });
        let res2 = manage_with(
            &ctx,
            &json!({
                "action": "import_credential_text",
                "driver": "antigravity",
                "name": "",
                "routeKey": "",
                "content": cpa_codex.to_string()
            }),
        )
        .unwrap();
        assert_eq!(res2["importedIds"].as_array().unwrap().len(), 1);
        assert_eq!(res2["importedIds"][0].as_str().unwrap(), codex_id);
        assert_eq!(res2["accounts"].as_array().unwrap().len(), 2);

        // 3. CPA flat AGY/Gemini JSON
        let cpa_agy = json!({
            "type": "gemini",
            "email": "second_agy@gmail.com",
            "refresh_token": "1//0cpa-agy-ref",
            "access_token": "ya29.cpa"
        });
        let res3 = manage_with(
            &ctx,
            &json!({
                "action": "import_credential_text",
                "driver": "codex",
                "name": "",
                "routeKey": "",
                "content": cpa_agy.to_string()
            }),
        )
        .unwrap();
        assert_eq!(res3["accounts"].as_array().unwrap().len(), 3);
        let new_agy_id = res3["importedIds"][0].as_str().unwrap();
        let new_agy =
            manage_with(&ctx, &json!({"action": "get_credential", "id": new_agy_id})).unwrap();
        assert_eq!(new_agy["driver"], "antigravity");

        // 4. Single unsupported platform must return a clear error
        let bad = manage_with(
            &ctx,
            &json!({
                "action": "import_credential_text",
                "driver": "codex",
                "name": "",
                "routeKey": "",
                "content": json!({"type": "claude", "access_token": "x"}).to_string()
            }),
        );
        assert!(bad.is_err());
    }

    #[test]
    fn batch_import_multiple_files_dedups_and_tolerates_bad_file() {
        let d = tempfile::tempdir().unwrap();
        let ctx = test_ctx(d.path());

        let f1 = json!({
            "type": "codex",
            "email": "one@icloud.com",
            "account_id": "acct-1",
            "access_token": "tok-1",
            "refresh_token": "ref-1"
        })
        .to_string();
        let f2 = json!({
            "type": "codex",
            "email": "two@icloud.com",
            "account_id": "acct-2",
            "access_token": "tok-2",
            "refresh_token": "ref-2"
        })
        .to_string();
        let f3_dup = json!({
            "accounts": [{
                "name": "one@icloud.com",
                "platform": "openai",
                "type": "oauth",
                "credentials": {
                    "access_token": "tok-1-newer",
                    "refresh_token": "ref-1",
                    "chatgpt_account_id": "acct-1",
                    "email": "one@icloud.com"
                }
            }]
        })
        .to_string();
        let f4_agy = json!([
            {"email": "a1@gmail.com", "refresh_token": "1//ref-a1"},
            {"email": "a2@gmail.com", "refresh_token": "1//ref-a2"}
        ])
        .to_string();

        let res = manage_with(
            &ctx,
            &json!({
                "action": "import_credential_batch",
                "driver": "codex",
                "name": "ignored-in-multi",
                "routeKey": "codex",
                "files": [
                    {"file": "cpa1.json", "content": f1},
                    {"file": "cpa2.json", "content": f2},
                    {"file": "sub2_dup.json", "content": f3_dup},
                    {"file": "agy_list.json", "content": f4_agy},
                    {"file": "broken.json", "content": "{not json"}
                ]
            }),
        )
        .unwrap();

        // 4 unique accounts across 4 valid files (one@icloud.com deduped), 1 broken file reported
        assert_eq!(res["importedIds"].as_array().unwrap().len(), 4);
        assert_eq!(res["accounts"].as_array().unwrap().len(), 4);
        assert_eq!(res["fileCount"], 5);
        assert_eq!(res["failedFiles"].as_array().unwrap().len(), 1);
        assert_eq!(res["failedFiles"][0]["file"], "broken.json");

        // Verify batch_set_route and batch_delete atomicity & revision check
        let rev = res["revision"].as_str().unwrap().to_owned();
        let all_ids: Vec<String> = res["importedIds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        let b_route = manage_with(
            &ctx,
            &json!({
                "action": "batch_set_route",
                "ids": [&all_ids[0], &all_ids[1]],
                "routeKey": "extra-18084",
                "expectedRevision": rev
            }),
        )
        .unwrap();
        assert_eq!(b_route["updatedIds"].as_array().unwrap().len(), 2);
        let rev2 = b_route["vault"]["revision"].as_str().unwrap().to_owned();
        let changed = b_route["vault"]["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["routeKey"] == "extra-18084")
            .count();
        assert_eq!(changed, 2);

        // Stale revision must be rejected
        assert!(manage_with(
            &ctx,
            &json!({
                "action": "batch_delete",
                "ids": [&all_ids[0]],
                "expectedRevision": rev
            })
        )
        .is_err());

        let b_del = manage_with(
            &ctx,
            &json!({
                "action": "batch_delete",
                "ids": [&all_ids[0], &all_ids[1]],
                "expectedRevision": rev2
            }),
        )
        .unwrap();
        assert_eq!(b_del["deletedIds"].as_array().unwrap().len(), 2);
        assert_eq!(b_del["vault"]["accounts"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn export_cpa_sub2api_and_agy_json_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let ctx = test_ctx(d.path());

        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"none"}"#);
        let id_body = URL_SAFE_NO_PAD.encode(r#"{"email":"rt_user@icloud.com","exp":1798104117}"#);
        let id_jwt = format!("{header}.{id_body}.sig");
        let codex_raw = json!({
            "OPENAI_API_KEY": null,
            "tokens": {
                "id_token": id_jwt,
                "access_token": id_jwt,
                "refresh_token": "rt_ref_demo",
                "account_id": "53025094-adf5-4f36-999f-edd7cb3ec956"
            },
            "last_refresh": "2026-12-14T09:21:57+00:00"
        })
        .to_string();
        manage_with(
            &ctx,
            &json!({
                "action": "upsert",
                "id": "codex_rt",
                "driver": "codex",
                "name": "RT Codex",
                "routeKey": "codex",
                "credential": codex_raw
            }),
        )
        .unwrap();
        manage_with(
            &ctx,
            &json!({
                "action": "upsert",
                "id": "agy_rt",
                "driver": "antigravity",
                "name": "RT AGY",
                "routeKey": "antigravity",
                "credential": sample_agy("rt_agy@gmail.com", "ya29.rt")
            }),
        )
        .unwrap();

        // 1. Export CPA directory (one file per account) and round-trip into a fresh vault
        let cpa_dir = d.path().join("cpa-out");
        let cpa_res = manage_with(
            &ctx,
            &json!({
                "action": "export_external",
                "format": "cpa",
                "accountIds": ["codex_rt", "agy_rt"],
                "outputPath": cpa_dir.to_string_lossy()
            }),
        )
        .unwrap();
        assert_eq!(cpa_res["exportedCount"], 2);
        let files = cpa_res["files"].as_array().unwrap();
        assert_eq!(files.len(), 2);
        let cpa_codex_val: Value = serde_json::from_str(
            &fs::read_to_string(cpa_dir.join(files[0].as_str().unwrap())).unwrap(),
        )
        .unwrap();
        assert_eq!(cpa_codex_val["type"], "codex");
        assert_eq!(cpa_codex_val["email"], "rt_user@icloud.com");
        assert_eq!(
            cpa_codex_val["account_id"],
            "53025094-adf5-4f36-999f-edd7cb3ec956"
        );
        assert_eq!(cpa_codex_val["disabled"], false);
        assert!(cpa_codex_val["expired"]
            .as_str()
            .unwrap()
            .starts_with("2026-12-24T"));

        let d2 = tempfile::tempdir().unwrap();
        let ctx2 = test_ctx(d2.path());
        let batch_files: Vec<Value> = files
            .iter()
            .map(|f| {
                let name = f.as_str().unwrap();
                json!({
                    "file": name,
                    "content": fs::read_to_string(cpa_dir.join(name)).unwrap()
                })
            })
            .collect();
        let reimp_cpa = manage_with(
            &ctx2,
            &json!({
                "action": "import_credential_batch",
                "driver": "codex",
                "name": "",
                "routeKey": "",
                "files": batch_files
            }),
        )
        .unwrap();
        assert_eq!(reimp_cpa["importedIds"].as_array().unwrap().len(), 2);

        // 2. Export sub2api single JSON and round-trip into a fresh vault
        let sub2_path = d.path().join("sub2api.json");
        let sub2_res = manage_with(
            &ctx,
            &json!({
                "action": "export_external",
                "format": "sub2api",
                "accountIds": ["codex_rt", "agy_rt"],
                "outputPath": sub2_path.to_string_lossy()
            }),
        )
        .unwrap();
        assert_eq!(sub2_res["exportedCount"], 2);
        let d3 = tempfile::tempdir().unwrap();
        let ctx3 = test_ctx(d3.path());
        let reimp_sub2 = manage_with(
            &ctx3,
            &json!({
                "action": "import_credential_text",
                "driver": "codex",
                "name": "",
                "routeKey": "",
                "content": fs::read_to_string(&sub2_path).unwrap()
            }),
        )
        .unwrap();
        assert_eq!(reimp_sub2["importedIds"].as_array().unwrap().len(), 2);

        // 3. Export AGY Tool JSON list (skips Codex cleanly) and round-trip
        let agy_list_path = d.path().join("agy-list.json");
        let agy_res = manage_with(
            &ctx,
            &json!({
                "action": "export_external",
                "format": "agy_json",
                "accountIds": ["codex_rt", "agy_rt"],
                "outputPath": agy_list_path.to_string_lossy()
            }),
        )
        .unwrap();
        assert_eq!(agy_res["exportedCount"], 1);
        assert_eq!(agy_res["skippedCount"], 1);
        let d4 = tempfile::tempdir().unwrap();
        let ctx4 = test_ctx(d4.path());
        let reimp_agy = manage_with(
            &ctx4,
            &json!({
                "action": "import_credential_text",
                "driver": "antigravity",
                "name": "",
                "routeKey": "",
                "content": fs::read_to_string(&agy_list_path).unwrap()
            }),
        )
        .unwrap();
        assert_eq!(reimp_agy["importedIds"].as_array().unwrap().len(), 1);
    }
}

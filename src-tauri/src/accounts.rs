use crate::{
    catalog::{digest, home, instance, proxy_key, read, Res, KEYS},
    env_config,
    network::{probe, write_json},
    usage::codex_exe,
    vault,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env,
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, ErrorKind, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;

const T3_UNDO_FILE: &str = "account-manager-t3-undo.json";

pub fn valid_instance_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    id.len() <= 64
        && first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub fn is_default_slot(id: &str) -> bool {
    matches!(id, "codex" | "antigravity")
}

pub fn route_key_to_proxy(route_key: &str) -> Option<String> {
    match route_key {
        "antigravity" => Some("http://127.0.0.1:18082".into()),
        "codex" => Some("http://127.0.0.1:18083".into()),
        other => other
            .strip_prefix("extra-")
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|p| (18084..=18099).contains(p))
            .map(|p| format!("http://127.0.0.1:{p}")),
    }
}

pub fn proxy_to_route_key(proxy: Option<&str>) -> String {
    let Some(raw) = proxy else {
        return String::new();
    };
    let trimmed = raw.trim_end_matches('/');
    let Some(("http://127.0.0.1" | "http://localhost", port_str)) = trimmed.rsplit_once(':') else {
        return String::new();
    };
    match port_str.parse::<u16>() {
        Ok(18082) => "antigravity".into(),
        Ok(18083) => "codex".into(),
        Ok(p @ 18084..=18099) => format!("extra-{p}"),
        _ => String::new(),
    }
}

fn run_vault(request: Value) -> Res<Value> {
    vault::run(request)
}

fn acquire_t3_lock(dir: &Path) -> Res<Option<fs::File>> {
    let lock_path = dir.join("server-owner.sqlite");
    match OpenOptions::new().read(true).share_mode(0).open(&lock_path) {
        Ok(file) => Ok(Some(file)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err("请先完全退出 T3 和后台服务，再修改 T3 实例。".into()),
    }
}

fn ensure_real_dir(path: &Path) -> Res<()> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err("目标目录为符号链接或非目录，已拒绝写入".into());
        }
    }
    fs::create_dir_all(path).map_err(|_| "无法创建实例目录")?;
    Ok(())
}

fn atomic_write_real_file(path: &Path, bytes: &[u8]) -> Res<()> {
    let parent = path.parent().ok_or("无效的目标文件路径")?;
    ensure_real_dir(parent)?;
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err("目标凭据文件为符号链接，已拒绝写入".into());
        }
    }
    let mut f = NamedTempFile::new_in(parent).map_err(|_| "无法创建临时凭据文件")?;
    f.write_all(bytes)
        .and_then(|_| f.as_file().sync_all())
        .map_err(|_| "无法写入临时凭据文件")?;
    f.persist(path)
        .map_err(|_| "无法原子替换凭据文件，请检查占用状态")?;
    Ok(())
}

fn default_codex_profiles_root() -> Res<PathBuf> {
    let profile = env::var_os("USERPROFILE").ok_or("找不到本机用户目录")?;
    Ok(PathBuf::from(profile).join(".codex-profiles"))
}

fn upsert_env_var(env_list: &mut Vec<Value>, name: &str, value: &str) {
    env_list.retain(|e| {
        !e["name"]
            .as_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
    });
    env_list.push(json!({"name": name, "value": value, "sensitive": false}));
}

fn build_instance_env(existing: Option<&Value>, driver: &str, proxy: Option<&str>) -> Vec<Value> {
    let mut env_list = existing
        .and_then(|v| v["environment"].as_array())
        .cloned()
        .unwrap_or_default();
    if let Some(addr) = proxy {
        env_list.retain(|e| !proxy_key(e));
        for key in KEYS {
            env_list.push(json!({"name": key, "value": addr, "sensitive": false}));
        }
        let has_no_proxy = env_list.iter().any(|e| {
            e["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case("NO_PROXY"))
        });
        if !has_no_proxy {
            env_list.push(json!({
                "name": "NO_PROXY",
                "value": "localhost,127.0.0.1,::1",
                "sensitive": false
            }));
        }
    }
    if driver == "antigravity" {
        upsert_env_var(&mut env_list, "AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1");
    }
    env_list
}

fn default_agy_models() -> Value {
    json!([
        {
            "slug": "gemini-4-neon",
            "name": "Gemini 4 Neon",
            "aliases": ["antigravity-default"],
            "isCustom": false,
            "isDefault": true,
            "capabilities": {
                "optionDescriptors": [
                    {
                        "id": "thought_level",
                        "label": "Thinking Level",
                        "type": "select",
                        "options": [
                            {"id": "low", "label": "Low"},
                            {"id": "medium", "label": "Medium"},
                            {"id": "high", "label": "High"},
                            {"id": "xhigh", "label": "Extra"}
                        ],
                        "currentValue": "high",
                        "role": "reasoning"
                    }
                ]
            }
        },
        {
            "slug": "gemini-4-carbon",
            "name": "Gemini 4 Carbon",
            "isCustom": false,
            "capabilities": {"optionDescriptors": []}
        },
        {
            "slug": "gemini-4-hydrogen",
            "name": "Gemini 4 Hydrogen",
            "isCustom": false,
            "capabilities": {"optionDescriptors": []}
        },
        {
            "slug": "claude-opus-5-5",
            "name": "Claude Opus 5.5",
            "isCustom": false,
            "capabilities": {"optionDescriptors": []}
        },
        {
            "slug": "claude-sonnet-5-5",
            "name": "Claude Sonnet 5.5",
            "isCustom": false,
            "capabilities": {"optionDescriptors": []}
        }
    ])
}

fn find_ready_agy_cache_template(caches_dir: &Path) -> Option<Value> {
    let preferred = caches_dir.join("antigravity.json");
    let mut candidates = Vec::new();
    if preferred.is_file() {
        candidates.push(preferred);
    }
    if let Ok(entries) = fs::read_dir(caches_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("json")
                && path.file_name().and_then(|s| s.to_str()) != Some("antigravity.json")
            {
                candidates.push(path);
            }
        }
    }
    for path in candidates {
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if val["driver"] == "antigravity"
            && val["status"] == "ready"
            && val["auth"]["status"] == "authenticated"
            && val["models"]
                .as_array()
                .is_some_and(|models| !models.is_empty())
        {
            return Some(val);
        }
    }
    None
}

// T3 Code's AntigravityProvider passive health check skips opening a live ACP session on boot
// and relies on `<T3CODE_HOME>/caches/<instanceId>.json` (`carrySavedAntigravityAccount` +
// `mergeProviderModels` in ProviderRegistry.ts) to mark the instance ready with selectable models.
fn seed_agy_status_cache(t3_dir: &Path, instance_id: &str, display_name: &str) -> Res<()> {
    let Some(t3_root) = t3_dir.parent() else {
        return Ok(());
    };
    let caches_dir = t3_root.join("caches");
    ensure_real_dir(&caches_dir)?;
    let target = caches_dir.join(format!("{instance_id}.json"));

    let existing_ready = fs::read(&target)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(|v| {
            v["driver"] == "antigravity"
                && v["status"] == "ready"
                && v["auth"]["status"] == "authenticated"
                && v["models"].as_array().is_some_and(|m| !m.is_empty())
        });

    let mut doc = if let Some(ready) = existing_ready {
        ready
    } else if let Some(template) = find_ready_agy_cache_template(&caches_dir) {
        template
    } else {
        json!({
            "displayName": display_name,
            "showInteractionModeToggle": false,
            "supportedRuntimeModes": [
                "approval-required",
                "auto-accept-edits",
                "full-access"
            ],
            "enabled": true,
            "installed": true,
            "version": null,
            "status": "ready",
            "auth": {
                "status": "authenticated",
                "type": "oauth-personal",
                "label": "Google account"
            },
            "setup": {
                "canAuthenticate": true,
                "canInstall": false
            },
            "checkedAt": "2026-01-01T00:00:00.000Z",
            "models": default_agy_models(),
            "slashCommands": [],
            "skills": [],
            "supportsConversationRollback": true,
            "supportsTextGeneration": false,
            "instanceId": instance_id,
            "driver": "antigravity",
            "continuation": {
                "groupKey": format!("antigravity:instance:{instance_id}")
            }
        })
    };

    if let Some(obj) = doc.as_object_mut() {
        obj.insert("instanceId".into(), json!(instance_id));
        obj.insert("driver".into(), json!("antigravity"));
        obj.insert(
            "displayName".into(),
            json!(if is_default_slot(instance_id) {
                "Antigravity"
            } else {
                display_name.trim()
            }),
        );
        obj.insert("enabled".into(), json!(true));
        obj.insert("installed".into(), json!(true));
        obj.insert("status".into(), json!("ready"));
        obj.insert(
            "auth".into(),
            json!({
                "status": "authenticated",
                "type": "oauth-personal",
                "label": "Google account"
            }),
        );
        obj.insert(
            "continuation".into(),
            json!({"groupKey": format!("antigravity:instance:{instance_id}")}),
        );
        obj.remove("message");
        obj.remove("usageLimits");
    }

    write_json(&caches_dir, &target, &doc)
}

fn sync_instance_to_t3_in(
    t3_dir: &Path,
    profiles_root: &Path,
    instance_id: &str,
    driver: &str,
    display_name: &str,
    route_key: &str,
    credential: &str,
) -> Res<String> {
    if !valid_instance_id(instance_id) {
        return Err("T3 实例 ID 格式无效（需以字母开头，仅含字母/数字/_/-，最多 64 字符）".into());
    }
    if !matches!(driver, "codex" | "antigravity") {
        return Err("不支持的实例类型".into());
    }
    let _guard = acquire_t3_lock(t3_dir)?;
    let original = read(t3_dir)?;
    let mut cfg = original.clone();

    let existing = cfg["providerInstances"].get(instance_id).cloned();
    if let Some(ref prev_val) = existing {
        if let Some(prev_inst) = instance(instance_id, prev_val) {
            if prev_inst.protected {
                return Err("该 T3 实例包含受保护环境变量，请先在 T3 内核对后再操作".into());
            }
            if prev_inst.driver != driver {
                return Err("目标 T3 实例 ID 已被其他类型的服务占用".into());
            }
        }
    }

    let proxy = route_key_to_proxy(route_key);
    let mut entry = existing.clone().unwrap_or_else(|| json!({}));
    let obj = entry.as_object_mut().ok_or("T3 实例配置结构异常")?;
    obj.insert("driver".into(), json!(driver));
    if !is_default_slot(instance_id) {
        obj.insert("displayName".into(), json!(display_name.trim()));
    }
    obj.insert("enabled".into(), json!(true));

    if driver == "codex" {
        if !is_default_slot(instance_id) {
            let existing_home = existing
                .as_ref()
                .and_then(|v| v["config"]["homePath"].as_str())
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from);
            let home_dir = existing_home.unwrap_or_else(|| profiles_root.join(instance_id));
            ensure_real_dir(&home_dir)?;
            let mut auth_bytes = credential.as_bytes().to_vec();
            if !auth_bytes.ends_with(b"\n") {
                auth_bytes.push(b'\n');
            }
            atomic_write_real_file(&home_dir.join("auth.json"), &auth_bytes)?;
            let mut sub_cfg = obj
                .get("config")
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();
            sub_cfg.insert(
                "homePath".into(),
                json!(home_dir.to_string_lossy().replace('\\', "/")),
            );
            obj.insert("config".into(), Value::Object(sub_cfg));
        } else {
            let default_codex = profiles_root
                .parent()
                .ok_or("无法定位默认 Codex 目录")?
                .join(".codex");
            ensure_real_dir(&default_codex)?;
            let mut auth_bytes = credential.as_bytes().to_vec();
            if !auth_bytes.ends_with(b"\n") {
                auth_bytes.push(b'\n');
            }
            atomic_write_real_file(&default_codex.join("auth.json"), &auth_bytes)?;
        }
    } else {
        // Antigravity: materialize real files under providers/antigravity/<sha256(id)>/
        let profile_dir = t3_dir
            .join("providers")
            .join("antigravity")
            .join(digest(instance_id));
        let acp_dir = profile_dir.join("antigravity-acp");
        let usage_cli_dir = profile_dir
            .join("usage-home")
            .join(".gemini")
            .join("antigravity-cli");
        ensure_real_dir(&profile_dir)?;
        ensure_real_dir(&acp_dir)?;
        ensure_real_dir(&usage_cli_dir)?;
        atomic_write_real_file(
            &acp_dir.join("antigravity-oauth-token"),
            credential.as_bytes(),
        )?;
        let acp_settings = acp_dir.join("settings.json");
        if !acp_settings.exists() {
            atomic_write_real_file(&acp_settings, br#"{"auth":{"type":"oauth-personal"}}"#)?;
        }
        atomic_write_real_file(
            &usage_cli_dir.join("antigravity-oauth-token"),
            credential.as_bytes(),
        )?;
        let mut sub_cfg = obj
            .get("config")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        if !sub_cfg.contains_key("authMethod") {
            sub_cfg.insert("authMethod".into(), json!("oauth-personal"));
        }
        obj.insert("config".into(), Value::Object(sub_cfg));
        seed_agy_status_cache(t3_dir, instance_id, display_name)?;
    }

    let env_list = build_instance_env(existing.as_ref(), driver, proxy.as_deref());
    if !env_list.is_empty() {
        obj.insert("environment".into(), Value::Array(env_list));
    }

    cfg["providerInstances"][instance_id] = entry;
    if read(t3_dir)? != original {
        return Err("T3 配置已变更，未保存".into());
    }
    let undo_doc = json!({
        "operation": if existing.is_some() { "update" } else { "create" },
        "instanceId": instance_id,
        "previousInstance": existing,
        "previousOverrides": {}
    });
    write_json(t3_dir, &t3_dir.join(T3_UNDO_FILE), &undo_doc)?;
    write_json(t3_dir, &t3_dir.join("settings.json"), &cfg)?;
    if read(t3_dir)? != cfg {
        return Err("回读不一致，请核对 T3 配置。".into());
    }
    Ok(instance_id.to_owned())
}

fn remove_instance_from_t3_in(t3_dir: &Path, instance_id: &str) -> Res<()> {
    if is_default_slot(instance_id) {
        return Err("默认基础槽位（codex / antigravity）受保护，不可直接删除".into());
    }
    let _guard = acquire_t3_lock(t3_dir)?;
    let original = read(t3_dir)?;
    let mut cfg = original.clone();
    let Some(prev_val) = cfg["providerInstances"].get(instance_id).cloned() else {
        return Err("T3 中不存在该实例，请刷新".into());
    };
    if let Some(prev_inst) = instance(instance_id, &prev_val) {
        if prev_inst.protected {
            return Err("该实例含受保护配置，为防误删已拒绝自动移除，请在 T3 内手动处理".into());
        }
    }

    if let Some(map) = cfg["providerInstances"].as_object_mut() {
        map.remove(instance_id);
    }

    // Match pingdotgg/t3code serverSettings.ts: clean per-project overrides for removed custom instance.
    let mut removed_overrides = serde_json::Map::new();
    if let Some(overrides) = cfg
        .get_mut("projectSettingsOverrides")
        .and_then(|v| v.as_object_mut())
    {
        for (project_id, proj_entry) in overrides.iter_mut() {
            if let Some(proj_instances) = proj_entry
                .get_mut("providerInstances")
                .and_then(|v| v.as_object_mut())
            {
                if let Some(old_override) = proj_instances.remove(instance_id) {
                    removed_overrides.insert(project_id.clone(), old_override);
                }
            }
        }
    }

    if read(t3_dir)? != original {
        return Err("T3 配置已变更，未执行移除".into());
    }
    let undo_doc = json!({
        "operation": "remove",
        "instanceId": instance_id,
        "previousInstance": prev_val,
        "previousOverrides": Value::Object(removed_overrides),
    });
    write_json(t3_dir, &t3_dir.join(T3_UNDO_FILE), &undo_doc)?;
    write_json(t3_dir, &t3_dir.join("settings.json"), &cfg)?;
    if read(t3_dir)? != cfg {
        return Err("回读不一致，请核对 T3 配置。".into());
    }
    if let Some(t3_root) = t3_dir.parent() {
        let _ = fs::remove_file(t3_root.join("caches").join(format!("{instance_id}.json")));
    }
    Ok(())
}

fn undo_t3_change_in(t3_dir: &Path) -> Res<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct T3Undo {
        instance_id: String,
        previous_instance: Option<Value>,
        #[serde(default)]
        previous_overrides: Value,
    }
    let _guard = acquire_t3_lock(t3_dir)?;
    let raw = fs::read(t3_dir.join(T3_UNDO_FILE)).map_err(|_| "没有可撤销的 T3 实例变更")?;
    let undo: T3Undo = serde_json::from_slice(&raw).map_err(|_| "无法读取 T3 撤销记录")?;
    let original = read(t3_dir)?;
    let mut cfg = original.clone();
    if let Some(prev) = undo.previous_instance {
        cfg["providerInstances"][&undo.instance_id] = prev;
    } else if let Some(map) = cfg["providerInstances"].as_object_mut() {
        map.remove(&undo.instance_id);
    }
    if let Some(old_map) = undo.previous_overrides.as_object() {
        if let Some(overrides) = cfg
            .get_mut("projectSettingsOverrides")
            .and_then(|v| v.as_object_mut())
        {
            for (project_id, prev_override) in old_map {
                if let Some(proj_instances) = overrides
                    .get_mut(project_id)
                    .and_then(|e| e.get_mut("providerInstances"))
                    .and_then(|v| v.as_object_mut())
                {
                    proj_instances.insert(undo.instance_id.clone(), prev_override.clone());
                }
            }
        }
    }
    if read(t3_dir)? != original {
        return Err("T3 配置已变更，未执行撤销".into());
    }
    write_json(t3_dir, &t3_dir.join("settings.json"), &cfg)?;
    if read(t3_dir)? != cfg {
        return Err("撤销回读不一致，请核对 T3 配置。".into());
    }
    let _ = fs::remove_file(t3_dir.join(T3_UNDO_FILE));
    Ok(undo.instance_id)
}

fn disable_t3_instances_in(t3_dir: &Path, ids: &[String]) -> Res<usize> {
    if ids.is_empty() {
        return Ok(0);
    }
    let _guard = acquire_t3_lock(t3_dir)?;
    let original = read(t3_dir)?;
    let mut cfg = original.clone();
    let mut changed = 0;
    for id in ids {
        if let Some(obj) = cfg["providerInstances"]
            .get_mut(id)
            .and_then(|v| v.as_object_mut())
        {
            if obj.get("enabled").and_then(|v| v.as_bool()) != Some(false) {
                obj.insert("enabled".into(), json!(false));
                changed += 1;
            }
        }
    }
    if changed == 0 {
        return Ok(0);
    }
    if read(t3_dir)? != original {
        return Err("T3 配置已变更，未停用实例".into());
    }
    write_json(t3_dir, &t3_dir.join("settings.json"), &cfg)?;
    if read(t3_dir)? != cfg {
        return Err("停用回读不一致，请核对 T3 配置。".into());
    }
    Ok(changed)
}

fn read_t3_instance_credential(t3_dir: &Path, id: &str, raw: &Value) -> Option<String> {
    let driver = raw["driver"].as_str()?;
    if driver == "codex" {
        let candidate = raw["config"]["shadowHomePath"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                raw["config"]["homePath"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
            })
            .map(PathBuf::from)
            .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex")))?;
        let auth_file = candidate.join("auth.json");
        fs::read_to_string(auth_file).ok()
    } else if driver == "antigravity" {
        let base = t3_dir
            .join("providers")
            .join("antigravity")
            .join(digest(id));
        for rel in [
            PathBuf::from("antigravity-acp").join("antigravity-oauth-token"),
            PathBuf::from("usage-home")
                .join(".gemini")
                .join("antigravity-cli")
                .join("antigravity-oauth-token"),
        ] {
            let p = base.join(rel);
            if let Ok(content) = fs::read_to_string(p) {
                if !content.trim().is_empty() {
                    return Some(content);
                }
            }
        }
        None
    } else {
        None
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSummary {
    pub imported: usize,
    pub skipped: usize,
    pub vault: Value,
}

#[tauri::command]
pub async fn vault_list() -> Res<Value> {
    tauri::async_runtime::spawn_blocking(|| run_vault(json!({"action": "list"})))
        .await
        .map_err(|_| "账号库读取中断")?
}

#[tauri::command]
pub async fn vault_capture_existing() -> Res<CaptureSummary> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut imported = 0usize;
        let mut skipped = 0usize;
        if let Ok(t3_dir) = home() {
            if let Ok(cfg) = read(&t3_dir) {
                if let Some(map) = cfg["providerInstances"].as_object() {
                    for (id, raw) in map {
                        let Some(inst) = instance(id, raw) else {
                            continue;
                        };
                        let Some(cred) = read_t3_instance_credential(&t3_dir, id, raw) else {
                            skipped += 1;
                            continue;
                        };
                        let rk = proxy_to_route_key(inst.proxy.as_deref());
                        let vault_id = if is_default_slot(id) {
                            format!("{id}_default")
                        } else {
                            id.clone()
                        };
                        let req = json!({
                            "action": "upsert",
                            "id": vault_id,
                            "driver": inst.driver,
                            "name": inst.name,
                            "routeKey": rk,
                            "t3InstanceId": id,
                            "credential": cred,
                        });
                        if run_vault(req).is_ok() {
                            imported += 1;
                        } else {
                            skipped += 1;
                        }
                    }
                }
            }
        }
        // Also try capturing local CLI credentials if not already in vault
        for driver in ["codex", "antigravity"] {
            if run_vault(json!({"action": "capture_local", "driver": driver})).is_ok() {
                imported += 1;
            }
        }
        let vault = run_vault(json!({"action": "list"}))?;
        Ok(CaptureSummary {
            imported,
            skipped,
            vault,
        })
    })
    .await
    .map_err(|_| "纳管任务中断")?
}

#[tauri::command]
pub async fn vault_update_account(
    id: String,
    driver: String,
    name: String,
    route_key: String,
    expected_revision: String,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let current = run_vault(json!({"action": "get_credential", "id": id}))?;
        run_vault(json!({
            "action": "upsert",
            "id": id,
            "driver": driver,
            "name": name,
            "routeKey": route_key,
            "t3InstanceId": current["t3InstanceId"].as_str().unwrap_or(""),
            "keepCredential": true,
            "expectedRevision": expected_revision,
        }))
    })
    .await
    .map_err(|_| "更新账号中断")?
}

#[tauri::command]
pub async fn vault_import_credential_file(
    driver: String,
    name: String,
    route_key: String,
    file_path: String,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let content = fs::read_to_string(&file_path).map_err(|_| "无法读取所选凭据文件")?;
        run_vault(json!({
            "action": "import_credential_text",
            "driver": driver,
            "name": name,
            "routeKey": route_key,
            "content": content,
        }))
    })
    .await
    .map_err(|_| "导入凭据中断")?
}

#[tauri::command]
pub async fn vault_import_credential_files(
    driver: String,
    name: String,
    route_key: String,
    file_paths: Vec<String>,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        if file_paths.is_empty() {
            return Err("请至少选择一个凭据文件".into());
        }
        let mut files = Vec::with_capacity(file_paths.len());
        for raw_path in file_paths {
            let trimmed = raw_path.trim();
            if trimmed.is_empty() {
                continue;
            }
            let label = Path::new(trimmed)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(trimmed)
                .to_owned();
            match fs::read_to_string(trimmed) {
                Ok(content) => files.push(json!({"file": label, "content": content})),
                Err(_) => files.push(json!({"file": label, "readError": "无法读取文件"})),
            }
        }
        run_vault(json!({
            "action": "import_credential_batch",
            "driver": driver,
            "name": name,
            "routeKey": route_key,
            "files": files,
        }))
    })
    .await
    .map_err(|_| "批量导入凭据中断")?
}

#[tauri::command]
pub async fn vault_login_new(driver: String, name: String, route_key: String) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        if !matches!(driver.as_str(), "codex" | "antigravity") {
            return Err("不支持的登录类型".into());
        }
        if name.trim().is_empty() {
            return Err("请先填写账号名称".into());
        }
        let proxy = route_key_to_proxy(&route_key);
        if let Some(ref addr) = proxy {
            probe(addr)?;
        }
        let temp = tempfile::tempdir().map_err(|_| "无法创建隔离登录目录")?;
        let mut cmd = if driver == "codex" {
            let mut c = Command::new(codex_exe()?);
            c.env("CODEX_HOME", temp.path()).args([
                "-c",
                "cli_auth_credentials_store=\"file\"",
                "login",
            ]);
            c
        } else {
            let agy = env_config::resolve_agy_exe(&env_config::load())?;
            let mut c = Command::new(agy);
            c.current_dir(temp.path())
                .env("HOME", temp.path())
                .env("USERPROFILE", temp.path())
                .env("SSH_CONNECTION", "127.0.0.1 0 127.0.0.1 0")
                .env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1")
                .env("AGY_ACP_FORCE_FILE_STORAGE", "1")
                .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
                .env_remove("GEMINI_HOME")
                .arg("login");
            c
        };
        if let Some(ref addr) = proxy {
            for key in KEYS {
                cmd.env(key, addr);
            }
            cmd.env("NO_PROXY", "localhost,127.0.0.1,::1");
        }
        // Spawn with a visible console window so the user can see OAuth URL / paste code if needed.
        let mut child = cmd
            .spawn()
            .map_err(|_| "无法启动登录 CLI，请检查本机安装")?;
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if start.elapsed().as_secs() < 240 => {
                    thread::sleep(Duration::from_millis(200));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("登录等待超时（4 分钟），请重试".into());
                }
            }
        };
        if !status.success() {
            return Err("登录未完成或已取消".into());
        }
        let cred = if driver == "codex" {
            fs::read_to_string(temp.path().join("auth.json"))
                .map_err(|_| "登录完成但未找到生成的 auth.json，请确认 Codex CLI 文件存储可用")?
        } else {
            let p1 = temp
                .path()
                .join(".gemini/antigravity-cli/antigravity-oauth-token");
            let p2 = temp.path().join("antigravity-acp/antigravity-oauth-token");
            fs::read_to_string(&p1)
                .or_else(|_| fs::read_to_string(&p2))
                .map_err(|_| "登录完成但未找到生成的 antigravity-oauth-token")?
        };
        run_vault(json!({
            "action": "upsert",
            "driver": driver,
            "name": name.trim(),
            "routeKey": route_key,
            "credential": cred,
        }))
    })
    .await
    .map_err(|_| "登录任务中断")?
}

struct ActiveLoginSession {
    id: String,
    driver: String,
    name: String,
    route_key: String,
    browser_exe: PathBuf,
    proxy: Option<String>,
    cli_dir: PathBuf,
    browser_dir: PathBuf,
    cli_child: Child,
    cli_stdin: Option<ChildStdin>,
    browser_pids: Vec<u32>,
    auth_url: Arc<Mutex<Option<String>>>,
    last_error: Arc<Mutex<String>>,
    needs_code: bool,
    started_at: Instant,
}

impl ActiveLoginSession {
    fn cleanup(&mut self) {
        let _ = self.cli_child.kill();
        let _ = self.cli_child.wait();
        for pid in self.browser_pids.drain(..) {
            let _ = crate::win32::terminate_pid(pid, 2000);
        }
        // Best-effort cleanup; browser child processes may release locks slightly asynchronously.
        for _ in 0..4 {
            let _ = fs::remove_dir_all(&self.cli_dir);
            let _ = fs::remove_dir_all(&self.browser_dir);
            if !self.cli_dir.exists() && !self.browser_dir.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(120));
        }
    }
}

static LOGIN_SESSION: OnceLock<Mutex<Option<ActiveLoginSession>>> = OnceLock::new();

fn login_slot() -> &'static Mutex<Option<ActiveLoginSession>> {
    LOGIN_SESSION.get_or_init(|| Mutex::new(None))
}

fn strip_ansi(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for ch in chars.by_ref() {
                    if ('@'..='~').contains(&ch) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

pub fn extract_oauth_url(line: &str) -> Option<String> {
    let clean = strip_ansi(line);
    for token in clean.split_whitespace() {
        let trimmed = token
            .trim_matches(|c: char| matches!(c, '"' | '\'' | '<' | '>' | '(' | ')' | ',' | ';'));
        if (trimmed.starts_with("https://auth.openai.com/")
            || trimmed.starts_with("https://accounts.google.com/"))
            && trimmed.len() > 28
        {
            return Some(trimmed.to_owned());
        }
    }
    None
}

pub fn build_isolated_browser_args(
    profile_dir: &Path,
    proxy: Option<&str>,
    url: &str,
) -> Vec<String> {
    let mut args = vec![
        format!("--user-data-dir={}", profile_dir.to_string_lossy()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-sync".into(),
        "--disable-extensions".into(),
        "--new-window".into(),
    ];
    if let Some(addr) = proxy.filter(|s| !s.trim().is_empty()) {
        args.push(format!("--proxy-server={}", addr.trim()));
        args.push("--proxy-bypass-list=localhost;127.0.0.1;::1".into());
    }
    args.push(url.to_owned());
    args
}

fn cleanup_stale_login_dirs(tmp_root: &Path) {
    let Ok(entries) = fs::read_dir(tmp_root) else {
        return;
    };
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(600))
        .unwrap_or(UNIX_EPOCH);
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if !name.starts_with("login-") {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .map(|t| t < cutoff)
            .unwrap_or(false);
        if old {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

fn spawn_isolated_browser(
    browser_exe: &Path,
    profile_dir: &Path,
    proxy: Option<&str>,
    url: &str,
) -> Res<u32> {
    fs::create_dir_all(profile_dir).map_err(|_| "无法创建独立浏览器临时目录")?;
    let args = build_isolated_browser_args(profile_dir, proxy, url);
    let child = Command::new(browser_exe)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动独立浏览器，请检查 Chrome / Edge 安装")?;
    Ok(child.id())
}

#[tauri::command]
pub async fn vault_login_start(
    driver: String,
    name: String,
    route_key: String,
    browser_mode: String,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        if !matches!(driver.as_str(), "codex" | "antigravity") {
            return Err("不支持的登录类型".into());
        }
        if name.trim().is_empty() {
            return Err("请先填写账号名称".into());
        }
        let browser_exe = match browser_mode.as_str() {
            "chrome" => env_config::resolve_chrome_exe()
                .ok_or("未检测到本机 Google Chrome，请改选 Edge 或系统默认浏览器")?,
            "edge" => env_config::resolve_edge_exe()
                .ok_or("未检测到本机 Microsoft Edge，请改选 Chrome 或系统默认浏览器")?,
            _ => return Err("不支持的独立浏览器类型".into()),
        };

        let proxy = route_key_to_proxy(&route_key);
        if let Some(ref addr) = proxy {
            probe(addr)?;
        }

        // Clean any previous abandoned session first
        if let Ok(mut guard) = login_slot().lock() {
            if let Some(mut prev) = guard.take() {
                prev.cleanup();
            }
        }

        let tmp_root = env_config::app_root()?.join("tmp");
        let _ = fs::create_dir_all(&tmp_root);
        cleanup_stale_login_dirs(&tmp_root);

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let session_id = format!("login-{stamp}");
        let cli_dir = tmp_root.join(format!("{session_id}-cli"));
        let browser_dir = tmp_root.join(format!("{session_id}-browser"));
        fs::create_dir_all(&cli_dir).map_err(|_| "无法创建隔离登录目录")?;
        fs::create_dir_all(&browser_dir).map_err(|_| "无法创建独立浏览器目录")?;

        let needs_code = driver == "antigravity";
        let mut cmd = if driver == "codex" {
            let mut c = Command::new(codex_exe()?);
            c.current_dir(&cli_dir)
                .env("CODEX_HOME", &cli_dir)
                .env("NO_BROWSER", "1")
                .env("SSH_CONNECTION", "127.0.0.1 0 127.0.0.1 0")
                .args(["-c", "cli_auth_credentials_store=\"file\"", "login"]);
            c
        } else {
            let agy = env_config::resolve_agy_exe(&env_config::load())?;
            let mut c = Command::new(agy);
            c.current_dir(&cli_dir)
                .env("HOME", &cli_dir)
                .env("USERPROFILE", &cli_dir)
                .env("SSH_CONNECTION", "127.0.0.1 0 127.0.0.1 0")
                .env("NO_BROWSER", "1")
                .env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1")
                .env("AGY_ACP_FORCE_FILE_TOKEN_STORAGE", "1")
                .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
                .env_remove("GEMINI_HOME")
                .args(["login", "--no-browser"]);
            c
        };
        if let Some(ref addr) = proxy {
            for key in KEYS {
                cmd.env(key, addr);
            }
            cmd.env("NO_PROXY", "localhost,127.0.0.1,::1");
        }
        cmd.creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|_| "无法启动登录 CLI，请检查本机安装")?;
        let cli_stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let auth_url: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let last_error: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));

        let spawn_reader = |pipe: Option<Box<dyn std::io::Read + Send>>,
                            url_ref: Arc<Mutex<Option<String>>>,
                            err_ref: Arc<Mutex<String>>| {
            let Some(reader) = pipe else {
                return;
            };
            thread::spawn(move || {
                let buf = BufReader::new(reader);
                for line in buf.lines().map_while(Result::ok) {
                    if let Some(u) = extract_oauth_url(&line) {
                        if let Ok(mut g) = url_ref.lock() {
                            if g.is_none() {
                                *g = Some(u);
                            }
                        }
                    } else {
                        let clean = strip_ansi(&line);
                        let trimmed = clean.trim();
                        if !trimmed.is_empty() && !trimmed.starts_with("WARNING:") {
                            if let Ok(mut g) = err_ref.lock() {
                                *g = trimmed.chars().take(160).collect();
                            }
                        }
                    }
                }
            });
        };
        spawn_reader(
            stdout.map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
            Arc::clone(&auth_url),
            Arc::clone(&last_error),
        );
        spawn_reader(
            stderr.map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
            Arc::clone(&auth_url),
            Arc::clone(&last_error),
        );

        // Wait up to 12 seconds for CLI to emit the OAuth URL
        let wait_start = Instant::now();
        let captured_url = loop {
            if let Some(u) = auth_url.lock().ok().and_then(|g| g.clone()) {
                break Some(u);
            }
            if let Ok(Some(_)) = child.try_wait() {
                break None;
            }
            if wait_start.elapsed() > Duration::from_secs(12) {
                break None;
            }
            thread::sleep(Duration::from_millis(80));
        };

        let Some(url) = captured_url else {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_dir_all(&cli_dir);
            let _ = fs::remove_dir_all(&browser_dir);
            let detail = last_error
                .lock()
                .ok()
                .map(|g| g.clone())
                .unwrap_or_default();
            return Err(if detail.is_empty() {
                "未能获取登录链接（请检查本机 CLI 及代理状态）".into()
            } else {
                format!("未能获取登录链接：{detail}")
            });
        };

        let browser_pid =
            match spawn_isolated_browser(&browser_exe, &browser_dir, proxy.as_deref(), &url) {
                Ok(pid) => pid,
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = fs::remove_dir_all(&cli_dir);
                    let _ = fs::remove_dir_all(&browser_dir);
                    return Err(e);
                }
            };

        let proxy_out = proxy.clone().unwrap_or_default();
        let session = ActiveLoginSession {
            id: session_id.clone(),
            driver,
            name: name.trim().to_owned(),
            route_key,
            browser_exe,
            proxy,
            cli_dir,
            browser_dir,
            cli_child: child,
            cli_stdin,
            browser_pids: vec![browser_pid],
            auth_url,
            last_error,
            needs_code,
            started_at: Instant::now(),
        };
        if let Ok(mut guard) = login_slot().lock() {
            *guard = Some(session);
        }

        Ok(json!({
            "sessionId": session_id,
            "status": "waiting",
            "authUrl": url,
            "needsCode": needs_code,
            "browserMode": browser_mode,
            "proxyAddress": proxy_out,
        }))
    })
    .await
    .map_err(|_| "启动独立浏览器登录中断")?
}

#[tauri::command]
pub async fn vault_login_poll(session_id: String) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = login_slot().lock().map_err(|_| "登录会话状态异常")?;
        let Some(sess) = guard.as_mut() else {
            return Ok(json!({"status": "cancelled"}));
        };
        if sess.id != session_id {
            return Ok(json!({"status": "cancelled"}));
        }
        if sess.started_at.elapsed() > Duration::from_secs(300) {
            let mut expired = guard.take().unwrap();
            expired.cleanup();
            return Ok(json!({"status": "error", "error": "登录等待超时（5 分钟），已自动取消并清理临时浏览器目录"}));
        }

        match sess.cli_child.try_wait() {
            Ok(None) => Ok(json!({
                "status": "waiting",
                "needsCode": sess.needs_code,
                "authUrl": sess.auth_url.lock().ok().and_then(|g| g.clone()).unwrap_or_default(),
            })),
            Ok(Some(exit_status)) => {
                let mut done = guard.take().unwrap();
                if !exit_status.success() {
                    let err_msg = done
                        .last_error
                        .lock()
                        .ok()
                        .map(|g| g.clone())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "登录未完成或已取消".into());
                    done.cleanup();
                    return Ok(json!({"status": "error", "error": err_msg}));
                }
                let cred_res = if done.driver == "codex" {
                    fs::read_to_string(done.cli_dir.join("auth.json"))
                        .map_err(|_| "登录完成但未找到生成的 auth.json".to_owned())
                } else {
                    let p1 = done
                        .cli_dir
                        .join(".gemini/antigravity-cli/antigravity-oauth-token");
                    let p2 = done.cli_dir.join("antigravity-acp/antigravity-oauth-token");
                    fs::read_to_string(&p1)
                        .or_else(|_| fs::read_to_string(&p2))
                        .map_err(|_| "登录完成但未找到生成的 antigravity-oauth-token".to_owned())
                };
                let cred = match cred_res {
                    Ok(c) => c,
                    Err(e) => {
                        done.cleanup();
                        return Ok(json!({"status": "error", "error": e}));
                    }
                };
                let saved = run_vault(json!({
                    "action": "upsert",
                    "driver": done.driver,
                    "name": done.name,
                    "routeKey": done.route_key,
                    "credential": cred,
                }));
                done.cleanup();
                match saved {
                    Ok(vault) => Ok(json!({"status": "completed", "vault": vault})),
                    Err(e) => Ok(json!({"status": "error", "error": e})),
                }
            }
            Err(_) => {
                let mut failed = guard.take().unwrap();
                failed.cleanup();
                Ok(json!({"status": "error", "error": "登录进程状态异常"}))
            }
        }
    })
    .await
    .map_err(|_| "轮询登录状态中断")?
}

#[tauri::command]
pub async fn vault_login_submit_code(session_id: String, code: String) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let trimmed = code.trim();
        if trimmed.is_empty() {
            return Err("请先粘贴授权码或完整回调 URL".into());
        }
        let mut guard = login_slot().lock().map_err(|_| "登录会话状态异常")?;
        let Some(sess) = guard.as_mut() else {
            return Err("登录会话已结束，请重新启动登录".into());
        };
        if sess.id != session_id {
            return Err("登录会话已变更，请重试".into());
        }
        let Some(stdin) = sess.cli_stdin.as_mut() else {
            return Err("当前登录模式不需要手动提交授权码".into());
        };
        writeln!(stdin, "{trimmed}")
            .and_then(|_| stdin.flush())
            .map_err(|_| "提交授权码失败，登录进程可能已退出".into())
    })
    .await
    .map_err(|_| "提交授权码中断")?
}

#[tauri::command]
pub async fn vault_login_reopen_browser(session_id: String) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = login_slot().lock().map_err(|_| "登录会话状态异常")?;
        let Some(sess) = guard.as_mut() else {
            return Err("登录会话已结束".into());
        };
        if sess.id != session_id {
            return Err("登录会话已变更".into());
        }
        let url = sess
            .auth_url
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .ok_or("暂未获取到登录链接")?;
        let pid = spawn_isolated_browser(
            &sess.browser_exe,
            &sess.browser_dir,
            sess.proxy.as_deref(),
            &url,
        )?;
        sess.browser_pids.push(pid);
        Ok(())
    })
    .await
    .map_err(|_| "重新打开独立浏览器中断")?
}

#[tauri::command]
pub async fn vault_login_cancel(session_id: String) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || {
        if let Ok(mut guard) = login_slot().lock() {
            if guard.as_ref().is_some_and(|s| s.id == session_id) {
                if let Some(mut sess) = guard.take() {
                    sess.cleanup();
                }
            }
        }
        Ok(())
    })
    .await
    .map_err(|_| "取消登录中断")?
}

#[tauri::command]
pub async fn vault_switch_cli(id: String) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        run_vault(json!({"action": "switch_cli", "id": id}))
    })
    .await
    .map_err(|_| "切换本地 CLI 中断")?
}

#[tauri::command]
pub async fn vault_sync_to_t3(id: String, target_instance_id: Option<String>) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let cred = run_vault(json!({"action": "get_credential", "id": id}))?;
        let driver = cred["driver"].as_str().ok_or("账号类型缺失")?;
        let name = cred["name"].as_str().ok_or("账号名称缺失")?;
        let route_key = cred["routeKey"].as_str().unwrap_or("");
        let credential = cred["credential"].as_str().ok_or("账号凭据缺失")?;
        let existing_link = cred["t3InstanceId"].as_str().unwrap_or("");
        let instance_id = target_instance_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| (!existing_link.is_empty()).then_some(existing_link))
            .unwrap_or(&id)
            .to_owned();
        let t3_dir = home()?;
        let profiles_root = default_codex_profiles_root()?;
        sync_instance_to_t3_in(
            &t3_dir,
            &profiles_root,
            &instance_id,
            driver,
            name,
            route_key,
            credential,
        )?;
        run_vault(json!({
            "action": "set_t3_link",
            "id": id,
            "t3InstanceId": instance_id,
        }))
    })
    .await
    .map_err(|_| "同步到 T3 中断")?
}

#[tauri::command]
pub async fn vault_remove_from_t3(id: String, t3_instance_id: String) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let t3_dir = home()?;
        remove_instance_from_t3_in(&t3_dir, &t3_instance_id)?;
        if !id.is_empty() {
            run_vault(json!({
                "action": "set_t3_link",
                "id": id,
                "t3InstanceId": "",
            }))
        } else {
            run_vault(json!({"action": "list"}))
        }
    })
    .await
    .map_err(|_| "从 T3 移除实例中断")?
}

#[tauri::command]
pub async fn vault_delete_account(
    id: String,
    remove_from_t3: bool,
    expected_revision: String,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let cred = run_vault(json!({"action": "get_credential", "id": id}))?;
        let t3_id = cred["t3InstanceId"].as_str().unwrap_or("").to_owned();
        if remove_from_t3 && !t3_id.is_empty() && !is_default_slot(&t3_id) {
            let t3_dir = home()?;
            let _ = remove_instance_from_t3_in(&t3_dir, &t3_id)?;
        }
        run_vault(json!({
            "action": "delete",
            "id": id,
            "expectedRevision": expected_revision,
        }))
    })
    .await
    .map_err(|_| "删除账号中断")?
}

fn update_t3_proxies_batch_in(
    t3_dir: &Path,
    instance_ids: &[String],
    route_key: &str,
) -> Res<(usize, usize)> {
    let _guard = acquire_t3_lock(t3_dir)?;
    let original = read(t3_dir)?;
    let mut cfg = original.clone();
    let proxy = route_key_to_proxy(route_key);
    let mut updated = 0usize;
    let mut skipped = 0usize;

    for id in instance_ids {
        let Some(entry) = cfg["providerInstances"].get_mut(id) else {
            skipped += 1;
            continue;
        };
        if let Some(inst) = instance(id, entry) {
            if inst.protected {
                skipped += 1;
                continue;
            }
        }
        let mut env_list = entry["environment"].as_array().cloned().unwrap_or_default();
        env_list.retain(|e| !proxy_key(e));
        if let Some(ref addr) = proxy {
            for key in KEYS {
                env_list.push(json!({"name": key, "value": addr, "sensitive": false}));
            }
            let has_no_proxy = env_list.iter().any(|e| {
                e["name"]
                    .as_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case("NO_PROXY"))
            });
            if !has_no_proxy {
                env_list.push(json!({
                    "name": "NO_PROXY",
                    "value": "localhost,127.0.0.1,::1",
                    "sensitive": false
                }));
            }
        }
        entry["environment"] = Value::Array(env_list);
        updated += 1;
    }

    if updated > 0 {
        if read(t3_dir)? != original {
            return Err("T3 配置已变更，未写入代理更新".into());
        }
        write_json(t3_dir, &t3_dir.join("settings.json"), &cfg)?;
        if read(t3_dir)? != cfg {
            return Err("回读不一致，请核对 T3 配置。".into());
        }
    }
    Ok((updated, skipped))
}

#[tauri::command]
pub async fn vault_batch_set_route(
    ids: Vec<String>,
    route_key: String,
    sync_t3: bool,
    expected_revision: String,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let res = run_vault(json!({
            "action": "batch_set_route",
            "ids": ids,
            "routeKey": route_key,
            "expectedRevision": expected_revision,
        }))?;
        let updated_count = res["updatedIds"].as_array().map(|a| a.len()).unwrap_or(0);
        let linked_t3_ids: Vec<String> = res["linkedT3"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["t3InstanceId"].as_str().map(str::to_owned))
            .collect();
        let mut synced_t3 = 0usize;
        let mut skipped_t3 = 0usize;
        let mut warning = String::new();
        if sync_t3 && !linked_t3_ids.is_empty() {
            match home()
                .and_then(|dir| update_t3_proxies_batch_in(&dir, &linked_t3_ids, &route_key))
            {
                Ok((ok, skip)) => {
                    synced_t3 = ok;
                    skipped_t3 = skip;
                }
                Err(e) => {
                    warning = format!("账号库线路已更新，但同步 T3 失败：{e}");
                }
            }
        }
        Ok(json!({
            "vault": res["vault"],
            "updatedCount": updated_count,
            "syncedT3": synced_t3,
            "skippedT3": skipped_t3,
            "warning": warning,
        }))
    })
    .await
    .map_err(|_| "批量更新线路中断")?
}

#[tauri::command]
pub async fn vault_batch_sync_to_t3(ids: Vec<String>) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        if ids.is_empty() {
            return Err("请至少选择一个账号".into());
        }
        let t3_dir = home()?;
        // Fail fast if T3 is currently running before looping
        drop(acquire_t3_lock(&t3_dir)?);
        let profiles_root = default_codex_profiles_root()?;
        let mut synced_count = 0usize;
        let mut failed: Vec<Value> = Vec::new();
        let mut seen = std::collections::HashSet::new();

        for id in ids {
            if !seen.insert(id.clone()) {
                continue;
            }
            let cred = match run_vault(json!({"action": "get_credential", "id": id})) {
                Ok(c) => c,
                Err(e) => {
                    failed.push(json!({"id": id, "error": e}));
                    continue;
                }
            };
            let driver = cred["driver"].as_str().unwrap_or("");
            let name = cred["name"].as_str().unwrap_or(&id);
            let route_key = cred["routeKey"].as_str().unwrap_or("");
            let credential = cred["credential"].as_str().unwrap_or("");
            let existing_link = cred["t3InstanceId"].as_str().unwrap_or("");
            let instance_id = if !existing_link.is_empty() {
                existing_link.to_owned()
            } else {
                id.clone()
            };
            match sync_instance_to_t3_in(
                &t3_dir,
                &profiles_root,
                &instance_id,
                driver,
                name,
                route_key,
                credential,
            ) {
                Ok(_) => {
                    let _ = run_vault(json!({
                        "action": "set_t3_link",
                        "id": id,
                        "t3InstanceId": instance_id,
                    }));
                    synced_count += 1;
                }
                Err(e) => {
                    failed.push(json!({"id": name, "error": e}));
                }
            }
        }
        if synced_count == 0 {
            let first_err = failed
                .first()
                .and_then(|f| f["error"].as_str())
                .unwrap_or("批量同步到 T3 失败");
            return Err(first_err.into());
        }
        let vault = run_vault(json!({"action": "list"}))?;
        Ok(json!({
            "vault": vault,
            "syncedCount": synced_count,
            "failed": failed,
        }))
    })
    .await
    .map_err(|_| "批量同步到 T3 中断")?
}

#[tauri::command]
pub async fn vault_batch_delete(
    ids: Vec<String>,
    mode: String,
    remove_from_t3: bool,
    expected_revision: String,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        if ids.is_empty() {
            return Err("请至少选择一个账号".into());
        }
        let t3_only = mode == "t3_only";
        if !t3_only && mode != "delete" {
            return Err("无效的批量删除模式".into());
        }
        let list = run_vault(json!({"action": "list"}))?;
        let current_rev = list["revision"].as_str().unwrap_or("");
        if !expected_revision.is_empty() && expected_revision != current_rev {
            return Err("账号库已变化，请刷新后重试".into());
        }

        let mut id_set = std::collections::HashSet::new();
        let mut unique_ids = Vec::new();
        for id in ids {
            let trimmed = id.trim().to_owned();
            if !trimmed.is_empty() && id_set.insert(trimmed.clone()) {
                unique_ids.push(trimmed);
            }
        }

        let mut t3_targets: Vec<(String, String)> = Vec::new();
        let mut skipped_default = 0usize;
        let mut skipped_not_in_t3 = 0usize;
        if let Some(accounts) = list["accounts"].as_array() {
            for acc in accounts {
                let acc_id = acc["id"].as_str().unwrap_or("");
                if !id_set.contains(acc_id) {
                    continue;
                }
                let t3_id = acc["t3InstanceId"].as_str().unwrap_or("");
                if t3_id.is_empty() {
                    skipped_not_in_t3 += 1;
                } else if is_default_slot(t3_id) {
                    skipped_default += 1;
                } else {
                    t3_targets.push((acc_id.to_owned(), t3_id.to_owned()));
                }
            }
        }

        let mut removed_t3 = 0usize;
        let mut warning = String::new();
        if (t3_only || remove_from_t3) && !t3_targets.is_empty() {
            let t3_dir = home()?;
            drop(acquire_t3_lock(&t3_dir)?);
            let mut errs = Vec::new();
            for (acc_id, t3_id) in &t3_targets {
                match remove_instance_from_t3_in(&t3_dir, t3_id) {
                    Ok(()) => {
                        removed_t3 += 1;
                        if t3_only {
                            let _ = run_vault(json!({
                                "action": "set_t3_link",
                                "id": acc_id,
                                "t3InstanceId": "",
                            }));
                        }
                    }
                    Err(e) => {
                        errs.push(format!("{t3_id}：{e}"));
                    }
                }
            }
            if !errs.is_empty() {
                warning = format!("部分 T3 实例未移除：{}", errs.join("；"));
            }
        }

        if t3_only {
            if removed_t3 == 0 && !warning.is_empty() {
                return Err(warning);
            }
            let vault = run_vault(json!({"action": "list"}))?;
            return Ok(json!({
                "vault": vault,
                "deletedCount": 0,
                "removedT3": removed_t3,
                "skippedDefault": skipped_default,
                "skippedNotInT3": skipped_not_in_t3,
                "warning": warning,
            }));
        }

        let del_res = run_vault(json!({
            "action": "batch_delete",
            "ids": unique_ids,
            "expectedRevision": expected_revision,
        }))?;
        let deleted_count = del_res["deletedIds"]
            .as_array()
            .map(|a| a.len())
            .unwrap_or(0);
        Ok(json!({
            "vault": del_res["vault"],
            "deletedCount": deleted_count,
            "removedT3": removed_t3,
            "skippedDefault": skipped_default,
            "skippedNotInT3": skipped_not_in_t3,
            "warning": warning,
        }))
    })
    .await
    .map_err(|_| "批量删除中断")?
}

#[tauri::command]
pub async fn vault_undo_t3() -> Res<String> {
    tauri::async_runtime::spawn_blocking(|| {
        let t3_dir = home()?;
        undo_t3_change_in(&t3_dir)
    })
    .await
    .map_err(|_| "撤销 T3 变更中断")?
}

#[tauri::command]
pub async fn vault_pick_file(
    mode: String,
    default_name: Option<String>,
    filter: Option<String>,
) -> Res<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let res = run_vault(json!({
            "action": "pick_file",
            "mode": mode,
            "defaultName": default_name.unwrap_or_default(),
            "filter": filter,
        }))?;
        Ok(res["path"].as_str().map(str::to_owned))
    })
    .await
    .map_err(|_| "打开文件选择器中断")?
}

#[tauri::command]
pub async fn vault_pick_files(filter: Option<String>) -> Res<Vec<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let res = run_vault(json!({
            "action": "pick_files",
            "filter": filter,
        }))?;
        Ok(res["paths"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect())
    })
    .await
    .map_err(|_| "打开多选文件选择器中断")?
}

#[tauri::command]
pub async fn vault_pick_folder(title: Option<String>) -> Res<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let res = run_vault(json!({
            "action": "pick_folder",
            "title": title.unwrap_or_else(|| "选择导出文件夹".into()),
        }))?;
        Ok(res["path"].as_str().map(str::to_owned))
    })
    .await
    .map_err(|_| "打开文件夹选择器中断")?
}

#[tauri::command]
pub async fn vault_export_bundle(
    account_ids: Vec<String>,
    include_routes: bool,
    route_scope: String,
    disable_exported_t3: bool,
    passphrase: String,
    output_path: String,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        // Collect linked T3 instance IDs before export if user requested disabling them
        let mut linked_t3_ids = Vec::new();
        if disable_exported_t3 {
            let list = run_vault(json!({"action": "list"}))?;
            for item in list["accounts"].as_array().into_iter().flatten() {
                if let (Some(id), Some(t3_id)) =
                    (item["id"].as_str(), item["t3InstanceId"].as_str())
                {
                    if account_ids.iter().any(|x| x == id) && !t3_id.is_empty() {
                        linked_t3_ids.push(t3_id.to_owned());
                    }
                }
            }
        }
        let mut result = run_vault(json!({
            "action": "export_bundle",
            "accountIds": account_ids,
            "includeRoutes": include_routes,
            "routeScope": route_scope,
            "passphrase": passphrase,
            "outputPath": output_path,
        }))?;
        let mut disabled_count = 0usize;
        if disable_exported_t3 && !linked_t3_ids.is_empty() {
            let t3_dir = home()?;
            disabled_count = disable_t3_instances_in(&t3_dir, &linked_t3_ids)?;
        }
        if let Some(obj) = result.as_object_mut() {
            obj.insert("disabledT3Count".into(), json!(disabled_count));
        }
        Ok(result)
    })
    .await
    .map_err(|_| "导出迁移包中断")?
}

#[tauri::command]
pub async fn vault_export_external(
    format: String,
    account_ids: Vec<String>,
    disable_exported_t3: bool,
    output_path: String,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut linked_t3_ids = Vec::new();
        if disable_exported_t3 {
            let list = run_vault(json!({"action": "list"}))?;
            for item in list["accounts"].as_array().into_iter().flatten() {
                if let (Some(id), Some(t3_id)) =
                    (item["id"].as_str(), item["t3InstanceId"].as_str())
                {
                    if account_ids.iter().any(|x| x == id) && !t3_id.is_empty() {
                        linked_t3_ids.push(t3_id.to_owned());
                    }
                }
            }
        }
        let mut result = run_vault(json!({
            "action": "export_external",
            "format": format,
            "accountIds": account_ids,
            "outputPath": output_path,
        }))?;
        let mut disabled_count = 0usize;
        if disable_exported_t3 && !linked_t3_ids.is_empty() {
            let t3_dir = home()?;
            disabled_count = disable_t3_instances_in(&t3_dir, &linked_t3_ids)?;
        }
        if let Some(obj) = result.as_object_mut() {
            obj.insert("disabledT3Count".into(), json!(disabled_count));
        }
        Ok(result)
    })
    .await
    .map_err(|_| "导出凭据失败")?
}

#[tauri::command]
pub async fn vault_inspect_bundle(input_path: String, passphrase: String) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        run_vault(json!({
            "action": "inspect_bundle",
            "inputPath": input_path,
            "passphrase": passphrase,
        }))
    })
    .await
    .map_err(|_| "解析迁移包中断")?
}

#[tauri::command]
pub async fn vault_import_bundle(
    input_path: String,
    passphrase: String,
    import_routes: bool,
    conflict_mode: String,
    sync_to_t3: bool,
    selected_ids: Option<Vec<String>>,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut res = run_vault(json!({
            "action": "import_bundle",
            "inputPath": input_path,
            "passphrase": passphrase,
            "importRoutes": import_routes,
            "conflictMode": conflict_mode,
            "selectedIds": selected_ids,
        }))?;
        let mut synced_t3 = 0usize;
        let mut sync_warning = String::new();
        if sync_to_t3 {
            let t3_dir = home()?;
            let profiles_root = default_codex_profiles_root()?;
            let imported_ids: Vec<String> = res["importedAccounts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            for acc_id in imported_ids {
                let cred = run_vault(json!({"action": "get_credential", "id": acc_id}))?;
                match sync_instance_to_t3_in(
                    &t3_dir,
                    &profiles_root,
                    &acc_id,
                    cred["driver"].as_str().unwrap_or(""),
                    cred["name"].as_str().unwrap_or(&acc_id),
                    cred["routeKey"].as_str().unwrap_or(""),
                    cred["credential"].as_str().unwrap_or(""),
                ) {
                    Ok(inst_id) => {
                        let _ = run_vault(json!({
                            "action": "set_t3_link",
                            "id": acc_id,
                            "t3InstanceId": inst_id,
                        }));
                        synced_t3 += 1;
                    }
                    Err(err) => {
                        sync_warning = err;
                        break;
                    }
                }
            }
            if let Ok(fresh) = run_vault(json!({"action": "list"})) {
                res["vault"] = fresh;
            }
        }
        if let Some(obj) = res.as_object_mut() {
            obj.insert("syncedT3".into(), json!(synced_t3));
            obj.insert("syncWarning".into(), json!(sync_warning));
        }
        Ok(res)
    })
    .await
    .map_err(|_| "导入迁移包中断")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_vault_lists_without_python() {
        let state = run_vault(json!({"action": "list"})).unwrap();
        assert!(state["accounts"].is_array());
        assert!(state["localCli"]["codex"].is_object());
        assert!(state["localCli"]["antigravity"].is_object());
    }

    #[test]
    fn validates_t3_instance_id_and_route_mapping() {
        assert!(valid_instance_id("codex_work-1"));
        assert!(!valid_instance_id("1bad"));
        assert!(!valid_instance_id("bad id"));
        assert!(!valid_instance_id(""));
        assert!(!valid_instance_id(&"a".repeat(65)));
        assert_eq!(
            route_key_to_proxy("antigravity").as_deref(),
            Some("http://127.0.0.1:18082")
        );
        assert_eq!(
            route_key_to_proxy("extra-18084").as_deref(),
            Some("http://127.0.0.1:18084")
        );
        assert_eq!(route_key_to_proxy("extra-18080"), None);
        assert_eq!(proxy_to_route_key(Some("http://localhost:18083/")), "codex");
    }

    #[test]
    fn t3_sync_remove_overrides_cleanup_and_undo() {
        let d = tempfile::tempdir().unwrap();
        let t3_dir = d.path().join("userdata");
        let profiles = d.path().join("profiles");
        fs::create_dir_all(&t3_dir).unwrap();
        let initial = json!({
            "providerInstances": {
                "codex": {"driver": "codex", "enabled": true},
                "antigravity": {"driver": "antigravity", "enabled": true}
            },
            "projectSettingsOverrides": {
                "proj-1": {
                    "providerInstances": {
                        "codex_alpha": {"enabled": false}
                    }
                }
            }
        });
        write_json(&t3_dir, &t3_dir.join("settings.json"), &initial).unwrap();

        // Active T3 lock must block modification
        let lock = fs::File::create(t3_dir.join("server-owner.sqlite")).unwrap();
        assert!(sync_instance_to_t3_in(
            &t3_dir,
            &profiles,
            "codex_alpha",
            "codex",
            "Alpha",
            "codex",
            r#"{"tokens":{"access_token":"abc"}}"#,
        )
        .is_err());
        drop(lock);

        // Add Codex instance
        sync_instance_to_t3_in(
            &t3_dir,
            &profiles,
            "codex_alpha",
            "codex",
            "Alpha",
            "codex",
            r#"{"tokens":{"access_token":"abc"}}"#,
        )
        .unwrap();
        let after_codex = read(&t3_dir).unwrap();
        assert_eq!(
            after_codex["providerInstances"]["codex_alpha"]["displayName"],
            "Alpha"
        );
        assert!(profiles.join("codex_alpha").join("auth.json").is_file());

        // Add AGY instance: writes both antigravity-acp and usage-home token files + authMethod + enabled + ready status cache
        sync_instance_to_t3_in(
            &t3_dir,
            &profiles,
            "agy_beta",
            "antigravity",
            "Beta AGY",
            "antigravity",
            r#"{"token":"xyz","auth_method":"consumer","id_token_email":"b@example.com"}"#,
        )
        .unwrap();
        let after_agy = read(&t3_dir).unwrap();
        assert_eq!(after_agy["providerInstances"]["agy_beta"]["enabled"], true);
        assert_eq!(
            after_agy["providerInstances"]["agy_beta"]["config"]["authMethod"],
            "oauth-personal"
        );
        let agy_cache_path = d.path().join("caches").join("agy_beta.json");
        let agy_cache: Value = serde_json::from_slice(&fs::read(&agy_cache_path).unwrap()).unwrap();
        assert_eq!(agy_cache["status"], "ready");
        assert_eq!(agy_cache["auth"]["status"], "authenticated");
        assert_eq!(agy_cache["instanceId"], "agy_beta");
        assert_eq!(
            agy_cache["continuation"]["groupKey"],
            "antigravity:instance:agy_beta"
        );
        assert!(agy_cache["models"].as_array().unwrap().len() >= 4);
        assert!(agy_cache.get("message").is_none());
        assert!(agy_cache["auth"].get("email").is_none());
        let agy_root = t3_dir
            .join("providers")
            .join("antigravity")
            .join(digest("agy_beta"));
        assert!(agy_root
            .join("antigravity-acp")
            .join("antigravity-oauth-token")
            .is_file());
        assert!(agy_root
            .join("antigravity-acp")
            .join("settings.json")
            .is_file());
        assert!(agy_root
            .join("usage-home")
            .join(".gemini")
            .join("antigravity-cli")
            .join("antigravity-oauth-token")
            .is_file());

        // Default slots cannot be deleted
        assert!(remove_instance_from_t3_in(&t3_dir, "codex").is_err());
        assert!(remove_instance_from_t3_in(&t3_dir, "antigravity").is_err());

        // Removing custom instance also cleans projectSettingsOverrides
        remove_instance_from_t3_in(&t3_dir, "codex_alpha").unwrap();
        let after_rm = read(&t3_dir).unwrap();
        assert!(after_rm["providerInstances"].get("codex_alpha").is_none());
        assert!(
            after_rm["projectSettingsOverrides"]["proj-1"]["providerInstances"]
                .get("codex_alpha")
                .is_none()
        );

        // Undo restores both instance and its per-project override
        let restored_id = undo_t3_change_in(&t3_dir).unwrap();
        assert_eq!(restored_id, "codex_alpha");
        let after_undo = read(&t3_dir).unwrap();
        assert_eq!(
            after_undo["providerInstances"]["codex_alpha"]["displayName"],
            "Alpha"
        );
        assert_eq!(
            after_undo["projectSettingsOverrides"]["proj-1"]["providerInstances"]["codex_alpha"]
                ["enabled"],
            false
        );

        // Disable exported T3 instances
        let disabled = disable_t3_instances_in(&t3_dir, &["codex_alpha".into()]).unwrap();
        assert_eq!(disabled, 1);
        assert_eq!(
            read(&t3_dir).unwrap()["providerInstances"]["codex_alpha"]["enabled"],
            false
        );

        // Removing custom AGY cleans up its provider status cache
        remove_instance_from_t3_in(&t3_dir, "agy_beta").unwrap();
        assert!(!agy_cache_path.exists());
    }

    #[test]
    fn agy_status_cache_clones_existing_ready_template_without_leaking_account_fields() {
        let d = tempfile::tempdir().unwrap();
        let t3_dir = d.path().join("userdata");
        let caches = d.path().join("caches");
        fs::create_dir_all(&t3_dir).unwrap();
        fs::create_dir_all(&caches).unwrap();
        let template = json!({
            "displayName": "Antigravity",
            "enabled": true,
            "installed": true,
            "version": "1.5.30",
            "status": "ready",
            "auth": {"status": "authenticated", "type": "oauth-personal", "label": "Google account", "email": "owner@example.com"},
            "models": [{"slug": "gemini-4-neon", "name": "Gemini 4 Neon", "isCustom": false, "isDefault": true}],
            "slashCommands": [{"name": "plan"}],
            "usageLimits": {"windows": [{"id": "old"}]},
            "instanceId": "antigravity",
            "driver": "antigravity",
            "continuation": {"groupKey": "antigravity:instance:antigravity"}
        });
        write_json(&caches, &caches.join("antigravity.json"), &template).unwrap();
        // Existing warning cache (empty models) should be upgraded from template
        write_json(
            &caches,
            &caches.join("agy_second.json"),
            &json!({"driver": "antigravity", "instanceId": "agy_second", "status": "warning", "auth": {"status": "unknown"}, "models": [], "message": "not checked yet"}),
        )
        .unwrap();

        seed_agy_status_cache(&t3_dir, "agy_second", "Second AGY").unwrap();
        let seeded: Value =
            serde_json::from_slice(&fs::read(caches.join("agy_second.json")).unwrap()).unwrap();
        assert_eq!(seeded["instanceId"], "agy_second");
        assert_eq!(seeded["displayName"], "Second AGY");
        assert_eq!(seeded["status"], "ready");
        assert_eq!(seeded["version"], "1.5.30");
        assert_eq!(seeded["models"][0]["slug"], "gemini-4-neon");
        assert_eq!(seeded["slashCommands"][0]["name"], "plan");
        assert_eq!(
            seeded["continuation"]["groupKey"],
            "antigravity:instance:agy_second"
        );
        assert!(seeded["auth"].get("email").is_none());
        assert!(seeded.get("message").is_none());
        assert!(seeded.get("usageLimits").is_none());
    }

    #[test]
    fn batch_update_t3_proxies_sets_and_clears_while_skipping_protected() {
        let d = tempfile::tempdir().unwrap();
        let t3_dir = d.path().join("userdata");
        fs::create_dir_all(&t3_dir).unwrap();
        let initial = json!({
            "providerInstances": {
                "c1": {"driver": "codex", "displayName": "C1", "enabled": true, "environment": [{"name": "CUSTOM_VAR", "value": "1", "sensitive": false}]},
                "c2": {"driver": "codex", "displayName": "C2", "enabled": true, "environment": [{"name": "HTTPS_PROXY", "value": "http://user:pass@1.2.3.4:8080", "sensitive": true}]}
            }
        });
        write_json(&t3_dir, &t3_dir.join("settings.json"), &initial).unwrap();

        let (updated, skipped) = update_t3_proxies_batch_in(
            &t3_dir,
            &["c1".into(), "c2".into(), "missing".into()],
            "extra-18084",
        )
        .unwrap();
        assert_eq!(updated, 1);
        assert_eq!(skipped, 2);
        let cfg1 = read(&t3_dir).unwrap();
        let c1_env = cfg1["providerInstances"]["c1"]["environment"]
            .as_array()
            .unwrap();
        assert!(c1_env.iter().any(|e| e["name"] == "CUSTOM_VAR"));
        assert!(c1_env
            .iter()
            .any(|e| e["name"] == "HTTPS_PROXY" && e["value"] == "http://127.0.0.1:18084"));

        // Clearing route_key removes proxy keys while preserving CUSTOM_VAR
        let (updated2, _) = update_t3_proxies_batch_in(&t3_dir, &["c1".into()], "").unwrap();
        assert_eq!(updated2, 1);
        let cfg2 = read(&t3_dir).unwrap();
        let c1_env2 = cfg2["providerInstances"]["c1"]["environment"]
            .as_array()
            .unwrap();
        assert!(c1_env2.iter().any(|e| e["name"] == "CUSTOM_VAR"));
        assert!(!c1_env2.iter().any(proxy_key));
    }

    #[test]
    fn extracts_oauth_urls_and_builds_isolated_browser_args() {
        let codex_line = "\x1b[32mhttps://auth.openai.com/oauth/authorize?response_type=code&client_id=abc\x1b[0m";
        assert_eq!(
            extract_oauth_url(codex_line).as_deref(),
            Some("https://auth.openai.com/oauth/authorize?response_type=code&client_id=abc")
        );
        let agy_line = "  https://accounts.google.com/o/oauth2/auth?client_id=123&state=xyz  ";
        assert_eq!(
            extract_oauth_url(agy_line).as_deref(),
            Some("https://accounts.google.com/o/oauth2/auth?client_id=123&state=xyz")
        );
        assert!(
            extract_oauth_url("Starting local login server on http://localhost:1455.").is_none()
        );

        let args = build_isolated_browser_args(
            Path::new(r"C:\tmp\browser-1"),
            Some("http://127.0.0.1:18083"),
            "https://auth.openai.com/oauth/authorize?x=1",
        );
        assert!(args
            .iter()
            .any(|a| a == r"--user-data-dir=C:\tmp\browser-1"));
        assert!(args
            .iter()
            .any(|a| a == "--proxy-server=http://127.0.0.1:18083"));
        assert!(args
            .iter()
            .any(|a| a == "--proxy-bypass-list=localhost;127.0.0.1;::1"));
        assert_eq!(
            args.last().map(String::as_str),
            Some("https://auth.openai.com/oauth/authorize?x=1")
        );

        let args_no_proxy = build_isolated_browser_args(
            Path::new(r"C:\tmp\browser-2"),
            None,
            "https://accounts.google.com/o/oauth2/auth?a=1",
        );
        assert!(!args_no_proxy
            .iter()
            .any(|a| a.starts_with("--proxy-server=")));
    }
}

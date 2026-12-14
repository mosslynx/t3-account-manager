use crate::{
    catalog::{digest, home, instance, proxy_key, read, Res, KEYS},
    network::{probe, write_json},
    usage::codex_exe,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env,
    fs::{self, OpenOptions},
    io::{ErrorKind, Read, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

// Embed the vault helper and stream it over stdin to avoid Windows' 32,767-char argv limit
// without writing any executable script file to disk.
const VAULT_HELPER: &str = include_str!("../../tools/account_vault.py");
const VAULT_BOOTSTRAP: &str = "import json,sys; p=json.loads(sys.stdin.buffer.read().decode('utf-8')); ns={'__name__':'account_vault'}; exec(compile(p['code'],'account_vault.py','exec'),ns); ns['desktop_request'](p['request'])";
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
    let timeout = match request["action"].as_str() {
        Some("pick_file") => 300,
        Some("export_bundle" | "inspect_bundle" | "import_bundle") => 90,
        Some(
            "list"
            | "upsert"
            | "import_credential_text"
            | "set_t3_link"
            | "delete"
            | "get_credential"
            | "capture_local"
            | "switch_cli",
        ) => 40,
        _ => return Err("不支持的账号库操作".into()),
    };
    let python = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("无法定位本机 Python")?)
        .join("Programs/Python/Python311/python.exe");
    let mut child = Command::new(python)
        .args(["-I", "-X", "utf8", "-c", VAULT_BOOTSTRAP])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动本机 Python 3.11，请检查安装路径")?;
    let mut input = child.stdin.take().ok_or("无法连接账号库组件")?;
    let receiver = thread::spawn({
        let mut stdout = child.stdout.take().ok_or("无法读取账号库输出")?;
        move || {
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes).map(|_| bytes)
        }
    });
    let payload = json!({"code": VAULT_HELPER, "request": request}).to_string();
    let sender = thread::spawn(move || input.write_all(payload.as_bytes()));
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed().as_secs() < timeout => {
                thread::sleep(Duration::from_millis(40));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("账号库操作超时，请刷新检查状态".into());
            }
        }
    }
    let status = child.wait().map_err(|_| "账号库响应读取失败")?;
    if !status.success() || !matches!(sender.join(), Ok(Ok(()))) {
        return Err("无法运行账号库组件，请检查 Python、pywin32 和 cryptography".into());
    }
    let output = receiver
        .join()
        .ok()
        .and_then(Result::ok)
        .ok_or("无法读取账号库状态")?;
    let result: Value = serde_json::from_slice(&output).map_err(|_| "账号库响应异常")?;
    if let Some(message) = result["error"].as_str() {
        return Err(message.to_owned());
    }
    Ok(result)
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
            let agy = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("找不到 AGY 安装目录")?)
                .join("agy/bin/agy.exe");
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
    fn embedded_vault_lists_via_python() {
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
}

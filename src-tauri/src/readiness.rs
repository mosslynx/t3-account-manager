use crate::{
    catalog::{home, instance, read, Res},
    network::probe,
    threads::{cli, execute, valid, SWITCH},
};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Deserialize)]
pub struct Target {
    pub target: String,
    pub model: String,
    pub proxy: Option<String>,
}

#[derive(Serialize, Debug)]
pub struct Readiness {
    completed: bool,
    levels: Vec<String>,
    source: &'static str,
}

pub fn option(driver: &str) -> &'static str {
    if driver == "antigravity" {
        "thought_level"
    } else {
        "reasoningEffort"
    }
}

fn history(db: &Connection, req: &Target, driver: &str) -> rusqlite::Result<(bool, Vec<String>)> {
    // A thread can be switched later. Only provider turns prove which instance actually ran.
    let mut stmt = db.prepare(
        "SELECT DISTINCT json_extract(u.payload_json,'$.model')
         FROM orchestration_v2_projection_provider_turns u
         JOIN orchestration_v2_projection_provider_threads p
           ON p.provider_thread_id=u.provider_thread_id AND p.thread_id=u.thread_id
         WHERE p.provider_instance_id=?1 AND p.driver=?2 AND u.status='completed'
           AND u.completed_at IS NOT NULL",
    )?;
    let mut completed = false;
    for name in stmt.query_map((&req.target, driver), |r| r.get::<_, Option<String>>(0))? {
        let Some(name) = name? else { continue };
        if name == req.model
            || (driver == "antigravity"
                && name
                    .strip_prefix(&req.model)
                    .is_some_and(|tail| matches!(tail, "-low" | "-medium" | "-high" | "-xhigh")))
        {
            completed = true;
        }
    }
    let mut levels = vec![];
    if driver == "codex" && completed {
        let mut stmt=db.prepare(
            "SELECT DISTINCT json_extract(o.value,'$.value')
             FROM orchestration_v2_projection_threads t,
                  json_each(t.payload_json,'$.modelSelection.options') o
             WHERE t.provider_instance_id=?1 AND t.deleted_at IS NULL
               AND json_extract(t.payload_json,'$.modelSelection.model')=?2
               AND json_extract(o.value,'$.id')='reasoningEffort'
               AND EXISTS (SELECT 1 FROM orchestration_v2_projection_provider_turns u
                   JOIN orchestration_v2_projection_provider_threads p ON p.provider_thread_id=u.provider_thread_id
                   WHERE p.thread_id=t.thread_id AND p.provider_instance_id=?1 AND p.driver='codex'
                   AND u.status='completed' AND json_extract(u.payload_json,'$.model')=?2)")?;
        for item in stmt.query_map((&req.target, &req.model), |r| r.get::<_, String>(0))? {
            let value = item?;
            if valid(&value) {
                levels.push(value);
            }
        }
    }
    Ok((completed, levels))
}

fn agy_levels(raw: &str, model: &str) -> Vec<String> {
    let prefix = format!("{model}-");
    raw.lines()
        .filter_map(|line| line.split_whitespace().next()?.strip_prefix(&prefix))
        .filter(|v| matches!(*v, "low" | "medium" | "high" | "xhigh"))
        .map(str::to_owned)
        .collect()
}

fn cache_levels(cfg: &Value, model: &str) -> Option<Vec<String>> {
    let dir = if let Some(home) = cfg["config"]["homePath"].as_str().filter(|v| !v.is_empty()) {
        PathBuf::from(home)
    } else {
        env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("USERPROFILE").map(|v| PathBuf::from(v).join(".codex")))?
    };
    if !dir.is_absolute() || dir.to_string_lossy().starts_with(r"\\") {
        return None;
    }
    let data: Value =
        serde_json::from_slice(&fs::read(dir.join("models_cache.json")).ok()?).ok()?;
    let entry = data["models"]
        .as_array()?
        .iter()
        .find(|v| v["slug"] == model)?;
    Some(
        entry["supported_reasoning_levels"]
            .as_array()?
            .iter()
            .filter_map(|v| v["effort"].as_str())
            .filter(|v| valid(v))
            .map(str::to_owned)
            .collect(),
    )
}

fn inspect(dir: &Path, cfg: &Value, req: &Target) -> Res<Readiness> {
    if !valid(&req.target) || !valid(&req.model) {
        return Err("请先填写有效的实例和模型 ID".into());
    }
    let raw = &cfg["providerInstances"][&req.target];
    let dest = instance(&req.target, raw).ok_or("目标实例不存在")?;
    if !dest.enabled || dest.protected || dest.proxy != req.proxy {
        return Err("实例不可用或代理已变更，请刷新。".into());
    }
    let (completed, prior) =
        Connection::open_with_flags(dir.join("statev2.sqlite"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|db| history(&db, req, &dest.driver))
            .map_err(|_| "无法读取 T3 已完成对话，请检查数据库或 T3 版本。")?;
    let (mut levels, source) = if dest.driver == "antigravity" {
        if let Some(addr) = &dest.proxy {
            probe(addr)?;
        }
        let mut cmd = Command::new(
            PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("找不到 AGY 安装目录")?)
                .join("agy/bin/agy.exe"),
        );
        cmd.arg("models");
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
        let bytes = execute(&mut cmd, 25)
            .map_err(|e| format!("AGY 模型列表读取失败，请核对登录及网络。{e}"))?;
        (
            agy_levels(&String::from_utf8_lossy(&bytes), &req.model),
            "AGY 模型列表",
        )
    } else if let Some(values) = cache_levels(raw, &req.model) {
        (values, "Codex 模型缓存")
    } else {
        (prior, "本实例历史配置")
    };
    levels.sort_by_key(|s| {
        [
            "none",
            "minimal",
            "low",
            "medium",
            "high",
            "xhigh",
            "max",
            "ultra",
            "persistent",
        ]
        .iter()
        .position(|x| x == s)
        .unwrap_or(99)
    });
    levels.dedup();
    Ok(Readiness {
        completed,
        levels,
        source,
    })
}

impl Readiness {
    fn require(&self, effort: &str) -> Res<()> {
        if !self.completed {
            return Err("该实例和模型尚无已完成对话，请先初始化。".into());
        }
        if !self.levels.iter().any(|s| s == effort) {
            return Err("无法核实所选思考强度，请重新检查。".into());
        }
        Ok(())
    }
}

pub fn check(dir: &Path, cfg: &Value, req: &Target, effort: &str) -> Res<()> {
    inspect(dir, cfg, req)?.require(effort)?;
    if read(dir)? != *cfg {
        return Err("检查期间 T3 配置变更，请刷新重试。".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn inspect_target(request: Target) -> Res<Readiness> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = home()?;
        inspect(&dir, &read(&dir)?, &request)
    })
    .await
    .map_err(|_| "初始化检查中断")?
}

fn send_test(project: &str, req: &Target, run: impl FnOnce(&[String]) -> Res<Value>) -> Res<()> {
    if !valid(project) && !Path::new(project).is_absolute() {
        return Err("请选择测试项目".into());
    }
    let result = run(&[
        "start".into(),
        project.to_owned(),
        "仅回复 READY，不要使用工具或读写文件。".into(),
        "--provider".into(),
        req.target.clone(),
        "--model".into(),
        req.model.clone(),
        "--title".into(),
        "实例初始化测试".into(),
        "--wait".into(),
    ])
    .map_err(|e| format!("测试结果未知，请先在 T3 检查是否已有测试会话，勿重复发送。{e}"))?;
    if result["status"] != "completed"
        || result["threadId"].as_str().is_none()
        || !result["reply"]
            .as_str()
            .is_some_and(|v| !v.trim().is_empty())
    {
        return Err("测试对话尚未成功完成，请在 T3 核对。".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn initialize_target(project: String, request: Target) -> Res<Readiness> {
    tauri::async_runtime::spawn_blocking(move || {
        let _lock = SWITCH
            .try_lock()
            .map_err(|_| "另一项切换或初始化正在进行")?;
        let dir = home()?;
        let cfg = read(&dir)?;
        let state = inspect(&dir, &cfg, &request)?;
        if state.completed {
            return Ok(state);
        }
        if let Some(addr) = &request.proxy {
            probe(addr)?;
        }
        if read(&dir)? != cfg {
            return Err("实例配置已变更，未发送测试消息。".into());
        }
        send_test(&project, &request, cli)?;
        let after = inspect(&dir, &read(&dir)?, &request)
            .map_err(|e| format!("已发测试消息，回读失败。{e}"))?;
        if !after.completed {
            return Err("测试已返回，尚未查到匹配的完成记录。请稍后重新检查。".into());
        }
        Ok(after)
    })
    .await
    .map_err(|_| "初始化中断，请核对 T3 测试会话")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn target() -> Target {
        Target {
            target: "a".into(),
            model: "neon".into(),
            proxy: None,
        }
    }

    #[test]
    fn requires_actual_completed_turn_of_same_instance_and_model() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(r#"
        CREATE TABLE orchestration_v2_projection_provider_threads(provider_thread_id,thread_id,provider_instance_id,driver);
        CREATE TABLE orchestration_v2_projection_provider_turns(provider_thread_id,thread_id,status,completed_at,payload_json);
        INSERT INTO orchestration_v2_projection_provider_threads VALUES ('p','t','a','antigravity'),('q','u','b','antigravity');
        INSERT INTO orchestration_v2_projection_provider_turns VALUES
         ('p','t','failed',1,'{"model":"neon"}'),
         ('q','u','completed',1,'{"model":"neon"}'),
         ('p','t','completed',1,'{"model":"neon-other-high"}');
        "#).unwrap();
        assert!(!history(&db, &target(), "antigravity").unwrap().0);
        db.execute_batch(r#"INSERT INTO orchestration_v2_projection_provider_turns VALUES ('p','t','completed',1,'{"model":"neon-xhigh"}');"#).unwrap();
        assert!(history(&db, &target(), "antigravity").unwrap().0);
    }

    #[test]
    fn checks_exact_model_and_level() {
        let mut state = Readiness {
            completed: false,
            source: "test",
            levels: agy_levels("neon-high\tHigh\nneon-other-low\tLow\nother-medium", "neon"),
        };
        assert_eq!(state.levels, ["high"]);
        assert!(state.require("high").is_err());
        state.completed = true;
        assert!(state.require("low").is_err());
        assert!(state.require("high").is_ok());
    }

    #[test]
    fn test_creates_new_thread_once_and_does_not_retry_unknown_result() {
        let mut calls = 0;
        let result = send_test("project", &target(), |args| {
            calls += 1;
            assert_eq!(args[0], "start");
            assert_eq!(args[1], "project");
            assert!(args.contains(&"--wait".into()));
            Err("timeout".into())
        });
        assert_eq!(calls, 1);
        assert!(result.unwrap_err().contains("勿重复发送"));
        assert!(send_test("project", &target(), |_| Ok(json!({"status":"failed"}))).is_err());
        assert!(send_test("project", &target(), |_| Ok(
            json!({"status":"completed","reply":"READY","threadId":"test"})
        ))
        .is_ok());
    }
}

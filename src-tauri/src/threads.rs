use crate::{
    catalog::{home, instance, read, Res},
    network::probe,
    readiness::{self, Target},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env,
    io::Read,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

pub(crate) fn cli(args: &[String]) -> Res<Value> {
    let base = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("找不到本地程序目录")?)
        .join("Programs/t3code");
    let mut command = Command::new(base.join("T3 Code (Beta).exe"));
    command
        .arg(base.join("resources/server.asar/apps/server/dist/bin.mjs"))
        .env("ELECTRON_RUN_AS_NODE", "1")
        .env("T3CODE_DESKTOP_CLI_LAUNCHER", "1")
        .env(
            "T3CODE_CLI_PATH",
            home()?.parent().ok_or("T3 路径无效")?.join("bin/t3.cmd"),
        )
        .arg("thread")
        .args(args)
        .arg("--json");
    let init = args.first().is_some_and(|s| s == "start");
    let buf = execute(&mut command, if init { 120 } else { 18 })?;
    serde_json::from_slice(&buf).map_err(|_| "无法解析 T3 结果，可能存在版本差异".into())
}
pub(crate) fn execute(command: &mut Command, timeout: u64) -> Res<Vec<u8>> {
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
            return Err("T3 响应超时，请刷新核对状态".into());
        }
        thread::sleep(Duration::from_millis(40));
    };
    let buf = reader
        .join()
        .map_err(|_| "读取 T3 响应失败")?
        .map_err(|_| "T3 响应中断")?;
    if !status.success() {
        return Err(format!(
            "T3 命令未成功（{}），请检查服务、项目和会话状态",
            status.code().unwrap_or(-1)
        ));
    }
    Ok(buf)
}
pub(crate) fn valid(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.len() <= 180
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._:/@+-".contains(&c))
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    thread_id: String,
    title: String,
    provider_instance_id: Option<String>,
    model: Option<String>,
    status: String,
    #[serde(default)]
    busy: bool,
}
fn list(project: &str, run: &mut impl FnMut(&[String]) -> Res<Value>) -> Res<Vec<Thread>> {
    if !valid(project) && !std::path::Path::new(project).is_absolute() {
        return Err("请选择有效的项目".into());
    }
    let v = run(&["list".into(), "--project".into(), project.into()])?;
    v.as_array()
        .ok_or("会话列表格式错误")?
        .iter()
        .map(|x| {
            let mut t: Thread = serde_json::from_value(x.clone()).map_err(|_| "会话字段不兼容")?;
            t.busy = !matches!(
                t.status.as_str(),
                "idle" | "completed" | "interrupted" | "failed"
            ) || x["waitingForInput"] != false
                || x["blockedOnThreadWait"] == true
                || !x["pendingBackgroundTasks"]
                    .as_array()
                    .is_some_and(Vec::is_empty);
            Ok(t)
        })
        .collect()
}
#[tauri::command]
pub async fn threads(project: String) -> Res<Vec<Thread>> {
    tauri::async_runtime::spawn_blocking(move || list(&project, &mut cli))
        .await
        .map_err(|_| "查询失败")?
}
#[derive(Deserialize)]
pub struct Request {
    project: String,
    thread: String,
    source: String,
    previous: String,
    target: String,
    model: String,
    proxy: Option<String>,
    effort: String,
}
fn switch(
    req: Request,
    cfg: &Value,
    mut run: impl FnMut(&[String]) -> Res<Value>,
    check: impl FnOnce(&Target, &str) -> Res<()>,
) -> Res<String> {
    let Request {
        project,
        thread,
        source,
        previous,
        target,
        model,
        proxy,
        effort,
    } = req;
    if ![&thread, &source, &target, &model].iter().all(|s| valid(s)) || source == target {
        return Err("实例、会话或模型 ID 无效".into());
    }
    let lookup =
        |id: &str| instance(id, &cfg["providerInstances"][id]).ok_or("实例不存在或类型不支持");
    let dest = lookup(&target)?;
    let origin = lookup(&source)?;
    if !dest.enabled || dest.protected || dest.proxy != proxy {
        return Err("实例不可用或网络配置变化，请刷新".into());
    }
    if let Some(raw) = &proxy {
        probe(raw)?
    }
    let key = readiness::option(&dest.driver);
    check(
        &Target {
            target: target.clone(),
            model: model.clone(),
            proxy,
        },
        &effort,
    )?;
    let t = list(&project, &mut run)?
        .into_iter()
        .find(|t| t.thread_id == thread)
        .ok_or("会话已不在所选项目中")?;
    if t.busy {
        return Err("会话繁忙或有待处理操作，未切换".into());
    }
    let query = vec!["configure".to_owned(), thread];
    let before = run(&query)?;
    if before["instanceId"] != source
        || before["model"] != previous
        || t.provider_instance_id.as_ref() != Some(&source)
        || t.model.as_ref() != Some(&previous)
    {
        return Err("原会话状态已改变，请刷新后重试".into());
    }
    let mut change = query.clone();
    change.extend([
        "--provider".to_owned(),
        target.clone(),
        "--model".into(),
        model.clone(),
    ]);
    if origin.driver == dest.driver && previous == model {
        for o in before["options"].as_array().into_iter().flatten() {
            let id = o["id"]
                .as_str()
                .filter(|v| valid(v))
                .ok_or("模型选项 ID 无效")?;
            if id == key {
                continue;
            }
            let value = match &o["value"] {
                Value::String(v) if !v.chars().any(char::is_control) => v.clone(),
                Value::Bool(_) | Value::Number(_) => o["value"].to_string(),
                _ => return Err("无法安全保留现有模型选项".into()),
            };
            change.extend(["--option".into(), format!("{id}={value}")]);
        }
    }
    change.extend(["--option".into(), format!("{key}={effort}")]);
    let outcome = run(&change);
    let after =
        run(&query).map_err(|_| "操作后回读失败，结果未知。请在 T3 中核对，勿重复提交。")?;
    if after["instanceId"] == target && after["model"] == model {
        let levels: Vec<_> = after["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|o| o["id"] == key)
            .collect();
        if levels.len() != 1 || levels[0]["value"] != effort {
            return Err(format!(
                "实例和模型已切换，思考强度未核对通过（预期 {effort}）。请在 T3 检查，勿重复提交。"
            ));
        }
        if outcome.is_err() {
            return Err("命令报错，回读显示已切至目标实例。请在 T3 中核对。".into());
        }
        return Ok(format!("已确认会话实例、模型和思考强度 {effort}。"));
    }
    if before == after {
        return Err("T3 未应用变更，已核对原配置仍保留。请检查目标模型、登录和会话兼容性。".into());
    }
    Err("回读结果与目标不一致，可能有并发修改。已停止写入，请在 T3 中核对。".into())
}
pub(crate) static SWITCH: Mutex<()> = Mutex::new(());
#[tauri::command]
pub async fn switch_thread(request: Request) -> Res<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _lock = SWITCH.try_lock().map_err(|_| "另一项切换正在进行")?;
        let dir = home()?;
        let cfg = read(&dir)?;
        switch(request, &cfg, cli, |target, effort| {
            readiness::check(&dir, &cfg, target, effort)
        })
    })
    .await
    .map_err(|_| "切换任务中断")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn request() -> Request {
        Request {
            thread: "t".into(),
            project: "p".into(),
            source: "a".into(),
            previous: "m".into(),
            target: "b".into(),
            model: "m".into(),
            proxy: None,
            effort: "high".into(),
        }
    }
    fn cfg() -> Value {
        json!({"providerInstances":{"a":{"driver":"codex"},"b":{"driver":"codex"}}})
    }
    fn rows() -> Value {
        json!([{"threadId":"t","title":"example","status":"idle","waitingForInput":false,"providerInstanceId":"a","model":"m","pendingBackgroundTasks":[]}])
    }
    #[test]
    fn change_and_verify() {
        let mut calls = 0;
        let out = switch(
            request(),
            &cfg(),
            |args| {
                calls += 1;
                match calls {
                    1 => Ok(rows()),
                    2 => Ok(
                        json!({"instanceId":"a","model":"m","options":[{"id":"effort","value":"high"}]}),
                    ),
                    3 => {
                        assert_eq!(
                            args,
                            [
                                "configure",
                                "t",
                                "--provider",
                                "b",
                                "--model",
                                "m",
                                "--option",
                                "effort=high",
                                "--option",
                                "reasoningEffort=high"
                            ]
                        );
                        Ok(Value::Null)
                    }
                    4 => Ok(
                        json!({"instanceId":"b","model":"m","options":[{"id":"reasoningEffort","value":"high"}]}),
                    ),
                    _ => panic!(),
                }
            },
            |_, _| Ok(()),
        );
        assert!(out.is_ok());
        assert_eq!(calls, 4);
    }
    #[test]
    fn busy_or_stale_never_writes() {
        for status in ["running", "future", "idle"] {
            let result = switch(
                request(),
                &cfg(),
                |args| {
                    assert!(!args.iter().any(|s| s == "--provider"));
                    let mut row = rows();
                    row[0]["status"] = json!(status);
                    if args[0] == "list" {
                        Ok(row)
                    } else {
                        assert_eq!(status, "idle");
                        Ok(json!({"instanceId":"c","model":"m"}))
                    }
                },
                |_, _| Ok(()),
            );
            assert!(result.is_err())
        }
    }
    #[test]
    fn conflict_does_not_trigger_second_write() {
        let mut writes = 0;
        let result = switch(
            request(),
            &cfg(),
            |args| {
                if args[0] == "list" {
                    return Ok(rows());
                }
                if args.len() > 2 {
                    writes += 1;
                    return Err("timeout".into());
                }
                Ok(json!({"instanceId":if writes==0{"a"}else{"c"},"model":"m"}))
            },
            |_, _| Ok(()),
        );
        assert!(result.is_err());
        assert_eq!(writes, 1);
    }
    #[test]
    fn blocks_unready_and_rejects_lost_effort() {
        let mut config = cfg();
        config["providerInstances"]["b"]["driver"] = json!("antigravity");
        assert!(switch(
            request(),
            &config,
            |_| panic!(),
            |_, _| Err("missing".into())
        )
        .is_err());
        let mut writes = 0;
        let result = switch(
            request(),
            &config,
            |args| {
                if args[0] == "list" {
                    return Ok(rows());
                }
                if args.len() > 2 {
                    writes += 1;
                    assert_eq!(args.last().unwrap(), "thought_level=high");
                    return Ok(Value::Null);
                }
                Ok(json!({"instanceId":if writes==0{"a"}else{"b"},"model":"m"}))
            },
            |_, _| Ok(()),
        );
        assert_eq!(writes, 1);
        assert!(result.unwrap_err().contains("思考强度"));
    }
    #[test]
    #[ignore = "explicit live read-only T3 check"]
    fn live_read_only() {
        let data = crate::catalog::load(&home().unwrap()).unwrap();
        assert!(!data.projects.is_empty());
        let mut count = 0;
        for p in &data.projects {
            let ts = list(&p.id, &mut cli).unwrap();
            if count == 0 && !ts.is_empty() {
                let v = cli(&["configure".into(), ts[0].thread_id.clone()]).unwrap();
                assert!(v["instanceId"].as_str() == ts[0].provider_instance_id.as_deref());
                assert!(v["model"].as_str() == ts[0].model.as_deref());
            }
            count += ts.len();
        }
        assert!(count > 0);
        println!(
            "instances={} projects={} threads={count}",
            data.instances.len(),
            data.projects.len()
        );
    }
}

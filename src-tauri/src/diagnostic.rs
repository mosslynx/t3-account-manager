use crate::{
    catalog::{digest, home, instance, read, Res},
    routes, usage,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Instant;

const QUIZ: &str = "Solve independently without tools. Return ONLY a JSON array of four answers in order (integer, uppercase string, integer, integer). No explanations. 1. (37*29-58)/7. 2. Arrange ABCD once each. C is immediately after B, D precedes A and A precedes C. Return the four letters in order without spaces. 3. Smallest positive integer with remainders 4,5,2 modulo 7,9,5 respectively. 4. Count length-8 binary strings containing exactly three ones with no adjacent ones.";

#[derive(Serialize, Debug)]
pub struct Report {
    correct: [bool; 4],
    seconds: u64,
}

// Only return known categories and scores. CLI output can contain account details.
fn failure(text: &str) -> &'static str {
    let text = text.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    let quotes = text.replace(['\'', '"', '‘', '’'], "");
    if quotes.contains("unsupported value: disabled") && quotes.contains("gpt-6.3-astra") {
        "GPT-6.3 Astra 拒绝了 disabled 参数。仅确认参数不兼容，无法判断账号是否降级。"
    } else if has(&[
        "unsupported value",
        "not supported",
        "invalid value",
        "unknown variant",
    ]) && has(&["persistent", "reasoning.effort", "reasoning_effort"])
    {
        "当前 CLI 或模型不支持该推理设置，无法评分。"
    } else if has(&[
        "unauthorized",
        "auth required",
        "sign in",
        "login",
        "logged in",
        "401",
    ]) {
        "登录不可用，请检查该 Codex 实例的登录状态。"
    } else if has(&["rate limit", "usage limit", "quota", "429"]) {
        "请求受限或额度不足，请稍后再试。"
    } else if has(&[
        "model_not_found",
        "model is not supported",
        "model is not available",
        "403",
    ]) {
        "模型不可用或当前实例没有访问权限。"
    } else if has(&[
        "connect",
        "network",
        "timeout",
        "timed out",
        "stream disconnected",
        "proxy",
    ]) {
        "连接异常，请检查该实例的代理与网络。"
    } else {
        "测试未完成，请检查 Codex CLI 版本、登录和模型可用性。"
    }
}

fn score(ok: bool, output: &[u8]) -> Res<[bool; 4]> {
    let text = String::from_utf8_lossy(output);
    let mut answer = None;
    let mut done = false;
    let mut error = None;
    for line in text.lines() {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match event["type"].as_str() {
            Some("turn.failed") => error = Some(failure(&event.to_string())),
            Some("turn.completed") => done = true,
            Some("item.completed") if event["item"]["type"] == "agent_message" => {
                answer = event["item"]["text"].as_str().map(str::to_owned);
            }
            _ => {}
        }
    }
    if !ok || !done || error.is_some() {
        return Err(error.unwrap_or_else(|| failure(&text)).into());
    }
    let invalid = "已收到回复，但答案格式不完整，未评分。";
    let answer = answer.as_deref().ok_or(invalid)?.trim();
    let answer = answer
        .strip_prefix("```json")
        .or_else(|| answer.strip_prefix("```"))
        .and_then(|s| s.strip_suffix("```"))
        .unwrap_or(answer);
    let (a, b, c, d): (i64, String, i64, i64) =
        serde_json::from_str(answer).map_err(|_| invalid)?;
    Ok([a == 145, b == "DABC", c == 32, d == 20])
}

fn verified(state: &Value, proxy: &str, revision: &str) -> bool {
    state["front"] == true
        && state["running"] == true
        && state["revision"] == revision
        && !revision.is_empty()
        && state["items"].as_array().into_iter().flatten().any(|r| {
            let Some(port @ 18082..=18099) = r["local"].as_u64() else {
                return false;
            };
            let Some(host) = r["host"].as_str().filter(|s| !s.is_empty()) else {
                return false;
            };
            (proxy == format!("http://127.0.0.1:{port}")
                || proxy == format!("http://localhost:{port}"))
                && r["results"] == json!([host, host])
        })
}

fn run(id: &str, proxy: &str, revision: &str, route_revision: &str) -> Res<Report> {
    let dir = home()?;
    let check = || {
        let cfg = read(&dir)?;
        if digest(&cfg["providerInstances"].to_string()) != revision {
            return Err("实例配置已变化，请刷新后重试。".to_owned());
        }
        let a = instance(id, &cfg["providerInstances"][id]).ok_or("实例不存在")?;
        if a.driver != "codex"
            || !a.enabled
            || a.protected
            || a.bypass
            || a.mode == "共享会话"
            || a.proxy.as_deref() != Some(proxy)
        {
            return Err("请使用已启用并绑定静态线路的独立 Codex 账号。".into());
        }
        Ok(cfg)
    };
    check()?;
    if !verified(
        &routes::run(json!({"action":"verify"}))?,
        proxy,
        route_revision,
    ) {
        return Err("静态线路变化或双站核验失败，未发送测试。请刷新。".into());
    }
    let mut cmd = usage::instance_command(&check()?, id, proxy)?;
    let work = tempfile::tempdir().map_err(|_| "无法创建测试目录")?;
    for key in [
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "OPENAI_BASE_URL",
        "CODEX_THREAD_ID",
        "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
    ] {
        cmd.env_remove(key);
    }
    cmd.current_dir(work.path()).args([
        "--no-daemon",
        "exec",
        "--ephemeral",
        "--ignore-user-config",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
        "--json",
        "--disable",
        "shell_tool",
        "--disable",
        "hooks",
        "--disable",
        "multi_agent",
        "--disable",
        "multi_agent_v2",
        "-c",
        "web_search=\"disabled\"",
        "--model",
        "gpt-6.3-astra",
        "-c",
        "model_reasoning_effort=\"persistent\"",
        QUIZ,
    ]);
    let start = Instant::now();
    let (ok, bytes) = usage::execute(&mut cmd, 120)?;
    check()?;
    Ok(Report {
        correct: score(ok, &bytes)?,
        seconds: start.elapsed().as_secs(),
    })
}

#[tauri::command]
pub async fn test_gpt(
    id: String,
    proxy: String,
    revision: String,
    route_revision: String,
) -> Res<Report> {
    tauri::async_runtime::spawn_blocking(move || run(&id, &proxy, &revision, &route_revision))
        .await
        .map_err(|_| "测试中断")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires explicit opt-in for a billable model turn"]
    fn live_gpt() {
        if std::env::var("ACCOUNT_MANAGER_LIVE_GPT").as_deref() != Ok("once") {
            eprintln!("No opt-in for model turn");
            return;
        }
        let catalog = crate::catalog::catalog().unwrap();
        let account = catalog
            .instances
            .iter()
            .find(|a| {
                a.driver == "codex"
                    && a.mode == "独立目录"
                    && a.enabled
                    && !a.protected
                    && !a.bypass
                    && a.proxy.is_some()
            })
            .expect("no eligible Codex");
        let state = routes::run(json!({"action":"ensure"})).unwrap();
        let result = run(
            &account.id,
            account.proxy.as_deref().unwrap(),
            &catalog.revision,
            state["revision"].as_str().unwrap(),
        )
        .unwrap();
        println!("{result:?}");
    }
    #[test]
    fn route_identity_and_both_sites_required() {
        let state = json!({"front":true,"running":true,"revision":"r","items":[{"local":18083,"host":"example","results":["example","example"]}]});
        let p = "http://127.0.0.1:18083";
        assert!(verified(&state, p, "r"));
        assert!(!verified(&state, p, "new"));
        assert!(!verified(&state, "http://127.0.0.1:18082", "r"));
        for bad in [
            json!(["example", null]),
            json!(["example", "other"]),
            json!([]),
        ] {
            let mut broken = state.clone();
            broken["items"][0]["results"] = bad;
            assert!(!verified(&broken, p, "r"));
        }
    }
    #[test]
    fn scores_only_complete_turns() {
        let line = json!({"type":"item.completed","item":{"type":"agent_message","text":"[145,\"DABC\",0,20]"}});
        let done = format!("{}\n{}", line, json!({"type":"turn.completed"}));
        assert_eq!(
            score(true, done.as_bytes()).unwrap(),
            [true, true, false, true]
        );
        assert!(score(true, line.to_string().as_bytes()).is_err());
        assert!(score(false, done.as_bytes()).is_err());
        assert!(score(true, done.replace("145,", "").as_bytes()).is_err());
    }
    #[test]
    fn unsupported_effort_never_implies_account_status() {
        let event = json!({"type":"turn.failed","error":{"message":"Unsupported value: 'disabled' is not supported with the 'gpt-6.3-astra' model. private"}});
        let message = score(false, event.to_string().as_bytes()).unwrap_err();
        assert!(
            message.contains("disabled")
                && message.contains("无法判断")
                && !message.contains("private")
        );
        assert!(failure("429").contains("额度"));
        assert!(failure("401").contains("登录"));
        assert!(failure("stream disconnected").contains("连接"));
        assert!(!failure("unsupported value: disabled for web_search").contains("Astra"));
    }
}

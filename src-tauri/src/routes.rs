use crate::catalog::Res;
use serde_json::Value;
use std::{
    env,
    io::Write,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

// Embed the bridge helper so moving the exe cannot redirect credential input
// to another script. Only the request goes through stdin.
const HELPER: &str = include_str!("../../tools/static_routes.py");

pub(crate) fn run(request: Value) -> Res<Value> {
    let timeout = match request["action"].as_str() {
        Some("save") => 65,
        Some("ensure") => 22,
        Some("verify") => 210,
        _ => return Err("不支持的线路操作".into()),
    };
    let python = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("无法定位本机 Python")?)
        .join("Programs/Python/Python311/python.exe");
    let mut child = Command::new(python)
        .args(["-I", "-X", "utf8", "-c", HELPER, "desktop"])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动本机 Python 3.11，请检查安装路径")?;
    let mut input = child.stdin.take().ok_or("无法连接线路管理程序")?;
    let receiver = thread::spawn({
        let mut stdout = child.stdout.take().ok_or("无法读取线路状态")?;
        move || {
            use std::io::Read;
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes).map(|_| bytes)
        }
    });
    let sender = thread::spawn(move || input.write_all(request.to_string().as_bytes()));
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed().as_secs() < timeout => {
                thread::sleep(Duration::from_millis(40))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("线路操作超时，结果未知，请刷新检查".into());
            }
        }
    }
    let status = child.wait().map_err(|_| "线路响应读取失败")?;
    if !status.success() || !matches!(sender.join(), Ok(Ok(()))) {
        return Err("无法运行线路组件，请检查 Python、pywin32 和 psutil".into());
    }
    let output = receiver
        .join()
        .ok()
        .and_then(Result::ok)
        .ok_or("无法读取线路状态")?;
    let result: Value = serde_json::from_slice(&output).map_err(|_| "线路响应异常")?;
    if let Some(message) = result["error"].as_str() {
        return Err(message.to_owned());
    }
    Ok(result)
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
    use serde_json::json;

    #[test]
    #[ignore = "uses local static routes and checks public exits"]
    fn live_routes() {
        let state = run(json!({"action":"verify"})).unwrap();
        assert_eq!(state["running"], true);
        let items = state["items"].as_array().unwrap();
        assert!(items.len() >= 2);
        for item in items {
            assert_eq!(item["results"], json!([item["host"], item["host"]]));
            assert_eq!(item.as_object().unwrap().len(), 5);
        }
    }
}

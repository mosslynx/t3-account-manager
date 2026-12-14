import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Gauge, RefreshCw, X } from "lucide-react";

type Result = { correct: boolean[]; seconds: number };

export function GptTest({
  name,
  exit,
  request,
  close,
}: {
  name: string;
  exit?: string;
  request: {
    id: string;
    proxy: string | null;
    revision: string;
    routeRevision: string;
  };
  close: () => void;
}) {
  const [result, setResult] = useState<Result | null>(null);
  const [error, setError] = useState("");
  const [running, setRunning] = useState(false);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !running) close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [running, close]);
  async function start() {
    if (running) return;
    setRunning(true);
    setError("");
    setResult(null);
    try {
      setResult(await invoke<Result>("test_gpt", request));
    } catch (e) {
      setError(String(e));
    } finally {
      setRunning(false);
    }
  }
  return (
    <div className="shade">
      <section
        className="panel form dialog gpt-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="gpt-title"
      >
        <header>
          <h2 id="gpt-title">GPT 推理测试</h2>
          <button aria-label="关闭" disabled={running} onClick={close}>
            <X />
          </button>
        </header>
        <div className="gpt-banner">
          <div>
            <b>GPT-6.3 Astra · Persistent</b>
            <span>
              {name} · {exit}
            </span>
          </div>
          {result ? (
            <strong>{result.correct.filter(Boolean).length}/4</strong>
          ) : (
            <Gauge />
          )}
        </div>
        <p role="status">
          {running
            ? "正在核验出口并测试，请等待本次请求完成…"
            : result
              ? "请求已完成 · 模型调用耗时 " + result.seconds + " 秒"
              : "先复核静态出口，再通过该实例发送一次固定测试。"}
        </p>
        {error ? (
          <div className="warning" role="alert">
            {error}
          </div>
        ) : (
          <div className="gpt-questions">
            {["算式计算", "条件排列", "余数推算", "组合计数"].map(
              (label, i) => (
                <div key={label}>
                  <span>
                    {"0" + (i + 1)}　{label}
                  </span>
                  {result && (
                    <b className={result.correct[i] ? "right" : "wrong"}>
                      {result.correct[i] ? "正确" : "错误"}
                    </b>
                  )}
                </div>
              ),
            )}
          </div>
        )}
        <p>
          每次测试会消耗额度，不会写入 T3
          对话。答题分数和参数报错都无法单独证明账号被降级。
        </p>
        <div className="actions">
          <button disabled={running} onClick={close}>
            关闭
          </button>
          <button
            className="primary"
            disabled={running}
            onClick={() => void start()}
          >
            {running && <RefreshCw className="spin" />}
            {running ? "测试中…" : result || error ? "再测一次" : "开始测试"}
          </button>
        </div>
      </section>
    </div>
  );
}

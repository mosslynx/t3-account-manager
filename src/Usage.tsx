import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { CircleAlert, RefreshCw } from "lucide-react";

type Instance = {
  id: string;
  proxy: string | null;
  enabled: boolean;
  protected: boolean;
};
type UsageWindow = {
  group: string;
  period: string;
  left: number;
  reset: string | null;
};
type Result =
  | { windows: UsageWindow[]; updated: number; local: boolean }
  | { error: string };

// A catalog reload replaces the pending queue, even if IDs are reused.
// Already running CLI calls still count towards the concurrency limit.
export function useUsage(instances: Instance[], blocked: Set<string>) {
  const blockedIds = JSON.stringify([...blocked]);
  const [results, setResults] = useState(new Map<Instance, Result>());
  const [now, setNow] = useState(Date.now);
  const [queue] = useState(() => {
    let pending: Instance[] = [];
    const running = new Set<Instance>();
    let current = new Set<Instance>();
    async function read(account: Instance) {
      let result: Result;
      try {
        const { windows, local } = await invoke<{
          windows: UsageWindow[];
          local: boolean;
        }>("read_usage", {
          id: account.id,
          proxy: account.proxy,
        });
        result = windows.length
          ? { windows, local, updated: Date.now() }
          : { error: "服务未提供额度" };
      } catch (e) {
        result = { error: typeof e === "string" ? e : "额度查询失败" };
      }
      if (current.has(account)) {
        setNow(Date.now());
        setResults((prev) => new Map(prev).set(account, result));
      }
      running.delete(account);
      pump();
    }
    function pump() {
      while (running.size < 2 && pending.length) {
        const index = pending.findIndex(
          (a) => ![...running].some((other) => a.id === other.id),
        );
        if (index < 0) return;
        const [account] = pending.splice(index, 1);
        running.add(account);
        void read(account);
      }
    }
    return {
      reset(accounts: Instance[]) {
        current = new Set(accounts.filter((a) => a.enabled && !a.protected));
        pending = [...current].filter((a) => !running.has(a));
        setResults(new Map());
        pump();
      },
      refresh(account: Instance) {
        if (
          !current.has(account) ||
          pending.includes(account) ||
          running.has(account)
        )
          return;
        setResults((prev) => {
          const next = new Map(prev);
          next.delete(account);
          return next;
        });
        pending.unshift(account);
        pump();
      },
    };
  });
  useEffect(() => {
    queue.reset(instances.filter((a) => !blocked.has(a.id)));
    return () => queue.reset([]);
  }, [instances, queue, blockedIds]);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 15000);
    return () => window.clearInterval(timer);
  }, []);
  return {
    results,
    now,
    refresh: queue.refresh,
    paused: (a: Instance) => blocked.has(a.id),
  };
}

function countdown(ms: number) {
  if (!Number.isFinite(ms)) return "—";
  if (ms <= 0) return "待刷新";
  const minutes = Math.ceil(ms / 60000);
  const hours = Math.floor(minutes / 60);
  if (hours >= 24) return Math.floor(hours / 24) + "天" + (hours % 24) + "时";
  return (hours ? hours + "时" : "") + (minutes % 60) + "分";
}

function Meter({ item, now }: { item: UsageWindow; now: number }) {
  const { left, period, reset, group } = item;
  const time = !reset
    ? NaN
    : /^\d+$/.test(reset)
      ? Number(reset) * 1000
      : Date.parse(reset);
  const date = new Date(time);
  const exact = Number.isFinite(date.getTime())
    ? date.toLocaleString() + " 重置"
    : "未提供重置时间";
  const percent =
    left > 0 && left < 1
      ? "<1%"
      : left > 99 && left < 100
        ? ">99%"
        : Math.round(left) + "%";
  const tone = left <= 10 ? "low" : left <= 30 ? "mid" : "full";
  const description =
    group + " · " + period + " 剩余 " + percent + " · " + exact;
  return (
    <div
      className={"meter " + tone}
      title={description}
      role="img"
      aria-label={description}
    >
      <i style={{ width: left + "%" }} />
      <b>{period}</b>
      <span>{countdown(date.getTime() - now)}</span>
      <strong>{percent}</strong>
    </div>
  );
}

export function Usage({
  account,
  name,
  usage,
}: {
  account: Instance;
  name: string;
  usage: ReturnType<typeof useUsage>;
}) {
  if (!account.enabled || account.protected)
    return <small>此实例不查询额度</small>;
  if (usage.paused(account))
    return <small className="quota-error">等待出口验证</small>;
  const result = usage.results.get(account);
  const groups = new Map<string, UsageWindow[]>();
  if (result && "windows" in result) {
    for (const item of result.windows) {
      if (!groups.has(item.group)) groups.set(item.group, []);
      groups.get(item.group)!.push(item);
    }
  }
  const updated =
    result && "updated" in result
      ? " · 上次查询 " + new Date(result.updated).toLocaleTimeString()
      : "";
  return (
    <div className="usage" aria-busy={!result}>
      <div className="quotas">
        {result && "local" in result && result.local && (
          <small className="local-usage">本机 CLI · 未核实实例归属</small>
        )}
        {!result ? (
          <small>正在查询额度…</small>
        ) : "error" in result ? (
          <small className="quota-error">
            <CircleAlert />
            {result.error}
          </small>
        ) : (
          [...groups].map(([group, items]) => (
            <div className="quota-line" key={group}>
              <b title={group}>{group}</b>
              <div className="meters">
                {items.map((item, i) => (
                  <Meter key={i} item={item} now={usage.now} />
                ))}
              </div>
            </div>
          ))
        )}
      </div>
      <button
        className="refresh-usage"
        disabled={!result}
        aria-label={"刷新 " + name + " 的额度"}
        title={"刷新额度" + updated}
        onClick={() => usage.refresh(account)}
      >
        <RefreshCw className={result ? "" : "spin"} />
      </button>
    </div>
  );
}

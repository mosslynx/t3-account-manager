import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import { Network, RefreshCw, Settings2, ShieldCheck, X } from "lucide-react";

export type EnvConfig = {
  proxyMode: "front" | "direct";
  frontProxy: string;
  codexPath: string;
  agyPath: string;
  t3Home: string;
};

export type EnvStatus = {
  config: EnvConfig;
  frontReachable: boolean;
  codexFound: boolean;
  codexResolved: string | null;
  agyFound: boolean;
  agyResolved: string | null;
  t3Found: boolean;
  t3Resolved: string | null;
  curlFound: boolean;
  chromeFound?: boolean;
  chromeResolved?: string | null;
  edgeFound?: boolean;
  edgeResolved?: string | null;
};

export type Route = {
  key: string;
  label?: string;
  host: string;
  port: number;
  local: number;
  results: (string | null)[];
};
export type Routes = {
  revision: string;
  front: boolean;
  proxyMode?: string;
  frontProxy?: string;
  running: boolean;
  warning: string;
  items: Route[];
};

export const localAddress = (r: Route) => "http://127.0.0.1:" + r.local;
export const routeName = (r: Route) => {
  const custom = r.label?.trim();
  if (custom) return `${custom} · ${r.local}`;
  return (
    (r.key === "antigravity"
      ? "AGY 分流"
      : r.key === "codex"
        ? "Codex 分流"
        : "静态线路") +
    " " +
    r.local
  );
};
export const routeFor = (routes: Routes | null, raw: string | null) =>
  routes?.items.find(
    (r) =>
      localAddress(r) ===
      raw?.replace("://localhost:", "://127.0.0.1:").replace(/\/$/, ""),
  );

export function RoutePanel({
  routes,
  envStatus,
  busy,
  verify,
  edit,
  openEnv,
  proxies,
}: {
  routes: Routes | null;
  envStatus: EnvStatus | null;
  busy: boolean;
  verify: () => void;
  edit: (r: Route | "new") => void;
  openEnv: () => void;
  proxies: (string | null)[];
}) {
  const isDirect =
    routes?.proxyMode === "direct" || envStatus?.config.proxyMode === "direct";
  const frontLabel =
    routes?.frontProxy ||
    envStatus?.config.frontProxy ||
    "http://127.0.0.1:7897";
  const frontPort = frontLabel.split(":").pop() || "7897";
  return (
    <>
      <div className="route">
        <div>
          <Network />
          <strong>静态代理</strong>
          <span>
            {isDirect
              ? "直连 SOCKS5（无需前置）"
              : `前置 ${frontPort} · ${!routes ? "状态未知" : routes.front ? "可达" : "不可达"}`}
          </span>
          <button disabled={busy} onClick={openEnv}>
            <Settings2 />
            环境设置
          </button>
          <button disabled={busy || !routes} onClick={() => edit("new")}>
            ＋ 添加线路
          </button>
          <button disabled={busy} onClick={verify}>
            <RefreshCw className={busy ? "spin" : ""} />
            验证出口 IP
          </button>
        </div>
        <p>
          {isDirect
            ? "内置零依赖桥接：本机 HTTP 入口 → 直连 SOCKS5 静态出口 · 断线停止转发"
            : `内置零依赖桥接：本机 HTTP 入口 → 前置代理 (${frontPort}) → SOCKS5 静态出口 · 断线停止转发`}
        </p>
      </div>
      {routes?.warning && <div className="warning">{routes.warning}</div>}
      <div className="route-cards">
        {routes?.items.map((r) => {
          const tested = r.results.length > 0;
          const ok =
            r.results.length === 2 && r.results.every((ip) => ip === r.host);
          const count = proxies.filter((p) => routeFor(routes, p) === r).length;
          return (
            <div
              key={r.key}
              className={
                "panel route-card " + (r.key === "antigravity" ? "p1" : "p0")
              }
            >
              <div>
                <b title={routeName(r)}>{routeName(r)}</b>
                <small>{count} 个实例</small>
                <button disabled={busy} onClick={() => edit(r)}>
                  编辑线路
                </button>
              </div>
              <strong>
                {r.host}:{r.port}
              </strong>
              <div>
                <span
                  className={"status " + (ok ? "" : tested ? "locked" : "off")}
                >
                  {ok
                    ? "双站验证通过"
                    : tested
                      ? "验证失败 · " +
                        r.results.map((ip) => ip || "无响应").join(" / ")
                      : routes.running
                        ? "桥接运行中 · 未验证"
                        : "桥接不可用"}
                </span>
                <small>
                  <ShieldCheck />
                  已加密
                </small>
              </div>
            </div>
          );
        })}
      </div>
      <p className="network-tip">
        修改实例绑定前请完全退出 T3。线路编辑会影响共用该线路的所有实例。
      </p>
    </>
  );
}

export function RouteEditor({
  route,
  inUseCount,
  busy,
  close,
  save,
  remove,
  error,
}: {
  route: Route | "new";
  inUseCount: number;
  busy: boolean;
  close: () => void;
  save: (
    params: Record<string, string | number>,
    renameOnly: boolean,
  ) => void;
  remove?: (key: string) => void;
  error: string;
}) {
  const current = route === "new" ? null : route;
  const [hostVal, setHostVal] = useState(current?.host ?? "");
  const [portVal, setPortVal] = useState(String(current?.port ?? 443));
  const [userVal, setUserVal] = useState("");
  const [passVal, setPassVal] = useState("");
  const canDelete = Boolean(current && current.key.startsWith("extra-") && remove);
  const endpointUnchanged =
    Boolean(current) &&
    hostVal.trim() === current?.host &&
    Number(portVal) === current?.port;
  const credsRequired =
    !current || !endpointUnchanged || Boolean(userVal) || Boolean(passVal);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [busy, close]);

  return (
    <div className="shade">
      <form
        role="dialog"
        className="panel form dialog"
        autoComplete="off"
        onSubmit={(event) => {
          event.preventDefault();
          if (busy) return;
          const values = new FormData(event.currentTarget);
          const label = String(values.get("label") ?? "").trim();
          const host = String(values.get("host") ?? "").trim();
          const port = Number(values.get("port"));
          const username = String(values.get("username") ?? "");
          const password = String(values.get("password") ?? "");
          const renameOnly =
            Boolean(current) &&
            host === current?.host &&
            port === current?.port &&
            !username &&
            !password;
          save(
            {
              key: current?.key ?? "",
              label,
              host,
              port,
              username,
              password,
            },
            renameOnly,
          );
        }}
      >
        <header>
          <h2>{current ? routeName(current) : "添加静态线路"} · SOCKS5</h2>
          <button
            type="button"
            aria-label="关闭"
            disabled={busy}
            onClick={close}
          >
            <X />
          </button>
        </header>
        <fieldset disabled={busy}>
          <label>
            线路名称（备注，可选）
            <input
              name="label"
              defaultValue={current?.label ?? ""}
              placeholder="例如：日本住宅-01、美国独享（留空使用默认名称）"
              maxLength={40}
            />
          </label>
          <div className="route-fields">
            <label>
              静态 IPv4
              <input
                name="host"
                value={hostVal}
                onChange={(e) => setHostVal(e.target.value)}
                required
                maxLength={15}
              />
            </label>
            <label>
              端口
              <input
                type="number"
                name="port"
                value={portVal}
                onChange={(e) => setPortVal(e.target.value)}
                min={1}
                max={65535}
                required
              />
            </label>
          </div>
          <label>
            代理用户名{current && !credsRequired ? "（仅改名可留空）" : ""}
            <input
              name="username"
              type="password"
              autoComplete="off"
              value={userVal}
              onChange={(e) => setUserVal(e.target.value)}
              required={credsRequired}
              maxLength={255}
            />
          </label>
          <label>
            代理密码{current && !credsRequired ? "（仅改名可留空）" : ""}
            <input
              name="password"
              type="password"
              autoComplete="new-password"
              value={passVal}
              onChange={(e) => setPassVal(e.target.value)}
              required={credsRequired}
              maxLength={255}
            />
          </label>
          <p>
            {current
              ? "仅修改线路名称时可留空用户名和密码，直接保存即可；修改 IP、端口或凭据需重新填写账密，双站验证通过后才替换加密配置。"
              : "保存会短暂重启全部静态线路，双站验证通过后才替换加密配置。"}
          </p>
          {error && (
            <div className="warning" role="alert">
              {error}
            </div>
          )}
          <div className="actions">
            {canDelete && current && remove && (
              <button
                type="button"
                className="danger-solid"
                disabled={busy || inUseCount > 0}
                title={
                  inUseCount > 0
                    ? `仍有 ${inUseCount} 个实例或账号绑定了此线路，请先解绑后再删除`
                    : "删除该额外静态线路"
                }
                onClick={() => {
                  if (
                    window.confirm(
                      `确认删除静态线路「${routeName(current)}」？`,
                    )
                  ) {
                    remove(current.key);
                  }
                }}
              >
                删除线路
              </button>
            )}
            <button type="submit" className="primary">
              {busy
                ? credsRequired
                  ? "验证中…"
                  : "保存中…"
                : credsRequired
                  ? "验证并保存"
                  : "保存名称"}
            </button>
          </div>
        </fieldset>
      </form>
    </div>
  );
}

export function EnvSettingsModal({
  envStatus,
  busy,
  close,
  onSaved,
}: {
  envStatus: EnvStatus | null;
  busy: boolean;
  close: () => void;
  onSaved: (next: EnvStatus) => Promise<void>;
}) {
  const initial = envStatus?.config ?? {
    proxyMode: "front" as const,
    frontProxy: "http://127.0.0.1:7897",
    codexPath: "",
    agyPath: "",
    t3Home: "",
  };
  const [proxyMode, setProxyMode] = useState<"front" | "direct">(
    initial.proxyMode === "direct" ? "direct" : "front",
  );
  const [frontProxy, setFrontProxy] = useState(
    initial.frontProxy || "http://127.0.0.1:7897",
  );
  const [codexPath, setCodexPath] = useState(initial.codexPath);
  const [agyPath, setAgyPath] = useState(initial.agyPath);
  const [t3Home, setT3Home] = useState(initial.t3Home);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !saving && !busy) close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [saving, busy, close]);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (saving || busy) return;
    setSaving(true);
    setError("");
    try {
      const next = await invoke<EnvStatus>("save_env_config", {
        config: {
          proxyMode,
          frontProxy: frontProxy.trim(),
          codexPath: codexPath.trim(),
          agyPath: agyPath.trim(),
          t3Home: t3Home.trim(),
        },
      });
      await onSaved(next);
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  return createPortal(
    <div className="shade">
      <form
        role="dialog"
        className="panel form dialog wide-dialog"
        onSubmit={(e) => void submit(e)}
      >
        <header>
          <h2>环境体检与代理设置</h2>
          <button
            type="button"
            aria-label="关闭"
            disabled={saving}
            onClick={close}
          >
            <X />
          </button>
        </header>
        <fieldset disabled={saving || busy}>
          <div className="env-grid">
            <div className="env-item">
              <span className="status">内置代理桥接 · 就绪</span>
              <small>零 Python / 零 Mihomo 外部依赖</small>
            </div>
            <div
              className="env-item"
              title={envStatus?.codexResolved || "未在 PATH 找到 codex.exe"}
            >
              <span
                className={"status " + (envStatus?.codexFound ? "" : "off")}
              >
                Codex CLI · {envStatus?.codexFound ? "已检测" : "未检测到"}
              </span>
              <small>{envStatus?.codexResolved || "可下方自定义路径"}</small>
            </div>
            <div
              className="env-item"
              title={envStatus?.agyResolved || "未找到 agy.exe"}
            >
              <span className={"status " + (envStatus?.agyFound ? "" : "off")}>
                AGY CLI · {envStatus?.agyFound ? "已检测" : "未检测到"}
              </span>
              <small>{envStatus?.agyResolved || "可下方自定义路径"}</small>
            </div>
            <div
              className="env-item"
              title={envStatus?.t3Resolved || "未检测到 T3 settings.json"}
            >
              <span className={"status " + (envStatus?.t3Found ? "" : "off")}>
                T3 Code · {envStatus?.t3Found ? "已配置" : "未检测到"}
              </span>
              <small>
                {envStatus?.t3Found
                  ? envStatus.t3Resolved
                  : "未安装时仍可用账号库与本地 CLI"}
              </small>
            </div>
          </div>

          <div className="mode-switch">
            <button
              type="button"
              aria-pressed={proxyMode === "front"}
              onClick={() => setProxyMode("front")}
            >
              经前置代理链式转发（Clash）
            </button>
            <button
              type="button"
              aria-pressed={proxyMode === "direct"}
              onClick={() => setProxyMode("direct")}
            >
              直连静态 SOCKS5（无需 Clash）
            </button>
          </div>

          {proxyMode === "front" && (
            <label>
              前置 HTTP 代理地址（如 Clash 7897 / 7890）
              <input
                value={frontProxy}
                onChange={(e) => setFrontProxy(e.target.value)}
                placeholder="http://127.0.0.1:7897"
                required
              />
            </label>
          )}

          <label>
            Codex CLI 路径（可选，留空自动探测）
            <input
              value={codexPath}
              onChange={(e) => setCodexPath(e.target.value)}
              placeholder="留空自动从 PATH / npm 目录查找 codex.exe"
            />
          </label>
          <label>
            AGY CLI 路径（可选，留空自动探测）
            <input
              value={agyPath}
              onChange={(e) => setAgyPath(e.target.value)}
              placeholder="留空自动查找 %LOCALAPPDATA%\\agy\\bin\\agy.exe 或 PATH"
            />
          </label>
          <label>
            T3 Code 数据目录（可选，留空自动探测）
            <input
              value={t3Home}
              onChange={(e) => setT3Home(e.target.value)}
              placeholder="留空默认使用 T3CODE_HOME 或 %USERPROFILE%\\.t3"
            />
          </label>
          <p>
            保存后若更改了前置代理模式，将自动按新模式重启内置桥接并重新核验出口。
          </p>
          {error && (
            <div className="warning" role="alert">
              {error}
            </div>
          )}
          <div className="actions">
            <button type="button" onClick={close}>
              取消
            </button>
            <button type="submit" className="primary">
              {saving ? "保存中…" : "保存环境配置"}
            </button>
          </div>
        </fieldset>
      </form>
    </div>,
    document.body,
  );
}

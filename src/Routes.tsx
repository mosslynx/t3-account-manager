import { Network, RefreshCw, ShieldCheck, X } from "lucide-react";

export type Route = {
  key: string;
  host: string;
  port: number;
  local: number;
  results: (string | null)[];
};
export type Routes = {
  revision: string;
  front: boolean;
  running: boolean;
  warning: string;
  items: Route[];
};

export const localAddress = (r: Route) => "http://127.0.0.1:" + r.local;
export const routeName = (r: Route) =>
  (r.key === "antigravity"
    ? "AGY 分流"
    : r.key === "codex"
      ? "Codex 分流"
      : "静态线路") +
  " " +
  r.local;
export const routeFor = (routes: Routes | null, raw: string | null) =>
  routes?.items.find(
    (r) =>
      localAddress(r) ===
      raw?.replace("://localhost:", "://127.0.0.1:").replace(/\/$/, ""),
  );

export function RoutePanel({
  routes,
  busy,
  verify,
  edit,
  proxies,
}: {
  routes: Routes | null;
  busy: boolean;
  verify: () => void;
  edit: (r: Route | "new") => void;
  proxies: (string | null)[];
}) {
  return (
    <>
      <div className="route">
        <div>
          <Network />
          <strong>静态代理</strong>
          <span>
            Clash 7897 ·{" "}
            {!routes ? "状态未知" : routes.front ? "可达" : "不可达"}
          </span>
          <button disabled={busy || !routes} onClick={() => edit("new")}>
            ＋ 添加线路
          </button>
          <button disabled={busy} onClick={verify}>
            <RefreshCw className={busy ? "spin" : ""} />
            验证出口 IP
          </button>
        </div>
        <p>本机 HTTP 入口 → Clash → SOCKS5 静态出口 · 断线停止转发</p>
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
                <b>{routeName(r)}</b>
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
  busy,
  close,
  save,
  error,
}: {
  route: Route | "new";
  busy: boolean;
  close: () => void;
  save: (params: Record<string, string | number>) => void;
  error: string;
}) {
  const current = route === "new" ? null : route;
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
          save({
            key: current?.key ?? "",
            host: String(values.get("host")).trim(),
            port: Number(values.get("port")),
            username: String(values.get("username")),
            password: String(values.get("password")),
          });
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
          <div className="route-fields">
            <label>
              静态 IPv4
              <input
                name="host"
                defaultValue={current?.host}
                required
                maxLength={15}
              />
            </label>
            <label>
              端口
              <input
                type="number"
                name="port"
                defaultValue={current?.port ?? 443}
                min={1}
                max={65535}
                required
              />
            </label>
          </div>
          <label>
            代理用户名
            <input
              name="username"
              type="password"
              autoComplete="off"
              required
              maxLength={255}
            />
          </label>
          <label>
            代理密码
            <input
              name="password"
              type="password"
              autoComplete="new-password"
              required
              maxLength={255}
            />
          </label>
          <p>
            请重新填写认证信息，原凭据不会回显。保存会短暂重启全部静态线路，双站验证通过后才替换加密配置。
          </p>
          {error && (
            <div className="warning" role="alert">
              {error}
            </div>
          )}
          <div className="actions">
            <button type="submit" className="primary">
              {busy ? "验证中…" : "验证并保存"}
            </button>
          </div>
        </fieldset>
      </form>
    </div>
  );
}

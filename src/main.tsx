import { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import {
  ArrowLeftRight,
  RefreshCw,
  Boxes,
  Network,
  Terminal,
  Triangle,
  CircleAlert,
  Check,
  X,
  ShieldCheck,
  Search,
  Eye,
  EyeOff,
  ArrowUpRight,
  Gauge,
  KeyRound,
  LockKeyhole,
} from "lucide-react";
import { AccountsPanel, type VaultState } from "./Accounts";
import { Artwork } from "./Artwork";
import { GptTest } from "./GptTest";
import { Usage, useUsage } from "./Usage";
import {
  EnvSettingsModal,
  RouteEditor,
  RoutePanel,
  routeFor,
  routeName,
  localAddress,
  type EnvStatus,
  type Route,
  type Routes,
} from "./Routes";
import "./style.css";

type Account = {
  id: string;
  name: string;
  driver: string;
  enabled: boolean;
  mode: string;
  proxy: string | null;
  protected: boolean;
  bypass: boolean;
};
type Catalog = { instances: Account[]; revision: string };
const label = (a: Account) => (a.driver === "codex" ? "Codex" : "Antigravity");
const address = (a: Account) =>
  a.protected ? "自定义配置 · 只读" : a.proxy || "继承环境";
const stateLabel = (a: Account) =>
  !a.enabled ? "已停用" : a.protected ? "只读" : "已启用";
function Status({ account: a }: { account: Account }) {
  return (
    <span
      className={"status " + (!a.enabled ? "off" : a.protected ? "locked" : "")}
    >
      {stateLabel(a)}
    </span>
  );
}
const bridge = (raw: string | null) =>
  /^http:\/\/(localhost|127\.0\.0\.1):180(8[02-9]|9\d)\/?$/i.test(raw || "");
function issue(a: Account, routes: Routes | null) {
  if (a.protected) return "代理只读";
  if (a.bypass) return "存在代理例外";
  if (!a.proxy) return "未绑定代理";
  if (!bridge(a.proxy)) return "自定义 · 未验证";
  if (a.proxy.includes(":18080")) return "旧桥接可能回退";
  if (!routes) return "无法检测出口";
  if (!routes.front) return "Clash 不可达";
  const r = routeFor(routes, a.proxy);
  if (!r || !routes.running) return "桥接不可用";
  if (r.results.length !== 2 || !r.results.every((ip) => ip === r.host))
    return "出口验证失败";
  return "";
}
function Exit({
  account: a,
  routes,
}: {
  account: Account;
  routes: Routes | null;
}) {
  const route = routeFor(routes, a.proxy),
    reason = issue(a, routes);
  const ips = [...new Set(route?.results.filter(Boolean) ?? [])];
  return (
    <div className={"net" + (reason ? " unhealthy" : "")}>
      <span
        title={
          route
            ? "配置 " +
              route.host +
              " · " +
              address(a) +
              " · 实测 " +
              (ips.join(" / ") || "无响应")
            : address(a)
        }
      >
        {ips.length
          ? ips.join(" / ")
          : route
            ? "预期 " + route.host
            : address(a)}
      </span>
      <small>{reason || "已验证 · " + route?.local}</small>
    </div>
  );
}
const tabs = ["代理与用量", "网络配置", "账号管理"];
function Logo({ account: a }: { account: Account }) {
  return (
    <div className={"logo " + a.driver}>
      {a.driver === "codex" ? <Terminal size={21} /> : <Triangle size={19} />}
    </div>
  );
}
function App() {
  const [data, setData] = useState<Catalog>({
    instances: [],
    revision: "",
  });
  const [page, setPage] = useState(0),
    [filter, setFilter] = useState("全部");
  const [error, err] = useState(""),
    [note, tell] = useState(""),
    [busy, setBusy] = useState(false);
  const [editing, edit] = useState<Account | null>(null),
    [proxy, change] = useState("");
  const [routes, setRoutes] = useState<Routes | null>(null);
  const [routeEdit, editRoute] = useState<Route | "new" | null>(null);
  const [routeError, routeFail] = useState("");
  const [testing, test] = useState<Account | null>(null);
  const [vault, setVault] = useState<VaultState | null>(null);
  const [vaultModal, setVaultModal] = useState(false);
  const [envStatus, setEnvStatus] = useState<EnvStatus | null>(null);
  const [envOpen, setEnvOpen] = useState(false);
  const modal = !!editing || !!routeEdit || !!testing || vaultModal || envOpen;
  const { instances } = data;
  const [checked, setChecked] = useState(0);
  const problems = instances.filter((a) => a.enabled && issue(a, routes));
  const [syncError, syncFail] = useState("");
  const usage = useUsage(instances, new Set(problems.map((a) => a.id)));
  const [query, search] = useState(""),
    [hidden, mask] = useState(false);
  const title = (a: Account) =>
    hidden
      ? label(a) + " · " + String(instances.indexOf(a) + 1).padStart(2, "0")
      : a.name;
  const filtered = instances.filter(
    (a) =>
      (page === 1 || filter === "全部" || label(a) === filter) &&
      [
        title(a),
        label(a),
        a.mode,
        address(a),
        routeFor(routes, a.proxy)?.host,
        routeFor(routes, a.proxy)?.label,
      ]
        .join(" ")
        .toLowerCase()
        .includes(query.trim().toLowerCase()),
  );
  const summary = ["Codex", "Antigravity", "出口已验证"];
  const assigned = routeFor(routes, proxy);
  const isDirectMode =
    routes?.proxyMode === "direct" || envStatus?.config.proxyMode === "direct";
  const frontPort = (
    routes?.frontProxy ||
    envStatus?.config.frontProxy ||
    "http://127.0.0.1:7897"
  )
    .split(":")
    .pop();
  useEffect(() => {
    if (!editing) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        edit(null);
        err("");
        tell("");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [editing, busy]);
  async function task(fn: () => Promise<void>) {
    setBusy(true);
    err("");
    tell("");
    try {
      await fn();
    } catch (e) {
      err(String(e));
    } finally {
      setBusy(false);
    }
  }
  async function readRoutes(action: "verify", next?: Catalog) {
    try {
      const result = await invoke<Routes>("static_routes", {
        request: { action },
      });
      setRoutes(result);
      if (next) setData(next);
      setChecked(Date.now());
      routeFail("");
      return result;
    } catch (e) {
      setRoutes(null);
      setChecked(0);
      if (next) setData(next);
      routeFail(String(e));
      return null;
    }
  }
  function syncFailed() {
    setRoutes(null);
    setChecked(0);
    syncFail("无法同步 T3 实例，当前显示上次读取的列表。已暂停额度查询。");
  }
  async function loadVault() {
    try {
      setVault(await invoke<VaultState>("vault_list"));
    } catch {
      // Keep previous vault state if unavailable
    }
  }
  async function loadEnv() {
    try {
      setEnvStatus(await invoke<EnvStatus>("get_env_status"));
    } catch {
      // Optional diagnostic
    }
  }
  async function load(next?: Catalog) {
    let catalogErr: unknown = null;
    try {
      next ??= await invoke<Catalog>("catalog");
    } catch (e) {
      catalogErr = e;
    }
    if (catalogErr) {
      // If T3 had already been synced before, keep existing fail-closed behavior for quota/binding.
      // On a fresh PC without T3 Code yet, still load routes & vault so local CLI and .t3pack work!
      if (data.instances.length > 0) {
        syncFailed();
        await Promise.all([loadVault(), loadEnv()]);
        throw catalogErr;
      }
      syncFail(
        "未检测到本机 T3 Code 配置，可先使用「账号管理」和「网络配置」（导入迁移包、切换本地 CLI）。",
      );
      await Promise.all([readRoutes("verify"), loadVault(), loadEnv()]);
      return;
    }
    await Promise.all([readRoutes("verify", next), loadVault(), loadEnv()]);
    syncFail("");
  }
  useEffect(() => {
    void task(load);
  }, []);
  useEffect(() => {
    if (busy || modal) return;
    let stopped = false;
    const timer = window.setInterval(async () => {
      try {
        const next = await invoke<Catalog>("catalog");
        if (stopped) return;
        if (next.revision !== data.revision || Date.now() - checked >= 120000) {
          void task(() => load(next));
        } else syncFail("");
      } catch {
        if (!stopped) syncFailed();
      }
    }, 15000);
    return () => {
      stopped = true;
      window.clearInterval(timer);
    };
  }, [busy, modal, data.revision, checked]);
  function go(i: number) {
    setPage(i);
    search("");
    err("");
    tell("");
  }
  function bind(a: Account) {
    edit(a);
    change(a.proxy || "");
    err("");
    tell("");
  }
  const info =
    error || note ? (
      <div role="status" className={error ? "warning" : "notice"}>
        {error ? <CircleAlert /> : <Check />}
        {error || note}
      </div>
    ) : null;
  return (
    <main className="app-shell">
      <aside inert={modal}>
        <div className="brand">
          <i>
            <ArrowLeftRight />
          </i>
          Account<span>Manager</span>
        </div>
        <nav>
          {[Boxes, Network, KeyRound].map((Icon, i) => (
            <button
              key={i}
              disabled={busy}
              aria-current={page === i ? "page" : undefined}
              onClick={() => go(i)}
            >
              <Icon />
              {tabs[i]}
            </button>
          ))}
        </nav>
        <div className="local">
          <ShieldCheck />
          {busy
            ? "核验中…"
            : checked
              ? "核验于 " +
                new Date(checked).toLocaleTimeString("zh-CN", { hour12: false })
              : "等待核验"}
        </div>
      </aside>
      <section key={page} className="workspace" inert={modal}>
        <header className="topbar">
          <div className="heading">
            <h1>{tabs[page]}</h1>
            <span className="tag">T3 CODE</span>
          </div>
          <div className="actions">
            <button
              className="eye"
              aria-pressed={hidden}
              title={hidden ? "显示账号名" : "隐藏账号名"}
              aria-label={hidden ? "显示账号名" : "隐藏账号名"}
              onClick={() => {
                search("");
                mask(!hidden);
              }}
            >
              {hidden ? <EyeOff /> : <Eye />}
            </button>
            <button disabled={busy} onClick={() => void task(load)}>
              <RefreshCw className={busy ? "spin" : ""} />
              {busy ? "处理中" : "刷新"}
            </button>
          </div>
        </header>
        {!editing && !routeEdit && info}
        {syncError && (
          <div role="alert" className="warning">
            {syncError}
          </div>
        )}
        {page === 0 && problems.length > 0 && !busy && !syncError && (
          <div role="alert" className="warning">
            <CircleAlert />
            {problems.length} 个实例的出口未通过核验，已暂停对应额度查询。
            {routes?.warning || "请检查代理绑定及线路。"}
            <button onClick={() => go(1)}>检查线路</button>
          </div>
        )}
        {routeError && <div className="warning">{routeError}</div>}
        {page === 0 && (
          <div className="stats">
            {summary.map((s, i) => (
              <button
                key={s}
                disabled={busy}
                className={"poster p" + i}
                onClick={() =>
                  i === 2 ? go(1) : setFilter(filter === s ? "全部" : s)
                }
                aria-label={i === 2 ? "打开网络配置" : "筛选 " + s}
                aria-pressed={i === 2 ? undefined : filter === s}
              >
                <span>
                  {s}
                  <ArrowUpRight />
                </span>
                <b>
                  {String(
                    instances.filter((a) =>
                      i === 2 ? a.enabled && !issue(a, routes) : label(a) === s,
                    ).length,
                  ).padStart(2, "0")}
                </b>
                <Artwork index={i} />
              </button>
            ))}
          </div>
        )}
        {page === 1 && (
          <RoutePanel
            routes={routes}
            envStatus={envStatus}
            proxies={instances.map((a) => a.proxy)}
            busy={busy}
            verify={() => void task(load)}
            openEnv={() => {
              err("");
              tell("");
              setEnvOpen(true);
            }}
            edit={(r) => {
              err("");
              tell("");
              editRoute(r);
            }}
          />
        )}
        {page === 2 && (
          <AccountsPanel
            vault={vault}
            routes={routes}
            envStatus={envStatus}
            t3Ids={new Set(instances.map((a) => a.id))}
            hidden={hidden}
            busy={busy}
            onVaultChange={setVault}
            onReloadAll={() => task(load)}
            onNotify={tell}
            onError={err}
            onModalChange={setVaultModal}
          />
        )}
        {page !== 2 && (
          <>
            <div className="filters">
              {page === 0 ? (
                ["全部", "Codex", "Antigravity"].map((f) => (
                  <button
                    key={f}
                    aria-pressed={filter === f}
                    onClick={() => setFilter(f)}
                  >
                    {f}
                  </button>
                ))
              ) : (
                <h2>实例网络</h2>
              )}
              <label className="search">
                <Search />
                <input
                  type="search"
                  placeholder="搜索账号或代理"
                  aria-label="搜索账号或代理"
                  value={query}
                  onChange={(e) => search(e.target.value)}
                />
              </label>
            </div>
            <div
              className={"panel directory" + (page === 0 ? " accounts" : "")}
            >
              <div className="row titles">
                <span>账号名称</span>
                {page === 0 && (
                  <span className="quota-heading">
                    模型剩余额度 · 重置倒计时
                    <small>悬停查看重置时间</small>
                  </span>
                )}
                <span>出口 IP · 状态</span>
                {page === 1 && <span>实例状态</span>}
                <span>操作</span>
              </div>
              {filtered.map((a) => (
                <article key={a.id} className={"row " + a.driver}>
                  <div className="identity">
                    <Logo account={a} />
                    <div className="name">
                      <strong title={title(a)}>{title(a)}</strong>
                      <small>
                        {page === 0 ? <Status account={a} /> : label(a)} ·{" "}
                        {a.mode}
                      </small>
                    </div>
                  </div>
                  {page === 0 && (
                    <Usage account={a} name={title(a)} usage={usage} />
                  )}
                  <Exit account={a} routes={routes} />
                  {page === 1 && <Status account={a} />}
                  <div className="row-actions">
                    {page === 0 && a.driver === "codex" && (
                      <button
                        className="gpt-action"
                        title={
                          issue(a, routes) ||
                          (a.mode === "共享会话"
                            ? "共享目录无法确认账号"
                            : "GPT 推理测试")
                        }
                        disabled={
                          busy ||
                          !a.enabled ||
                          !!issue(a, routes) ||
                          a.mode === "共享会话"
                        }
                        onClick={() => test(a)}
                      >
                        测 GPT
                      </button>
                    )}
                    <button
                      className="action"
                      disabled={busy || !!syncError || a.protected}
                      onClick={() => bind(a)}
                    >
                      绑定代理
                      {(page === 1 || a.driver !== "codex") && <ArrowUpRight />}
                    </button>
                  </div>
                </article>
              ))}
              {!filtered.length && !busy && (
                <div className="empty">
                  <Gauge />
                  {!instances.length
                    ? "未发现实例，请检查 T3 配置。"
                    : "没有符合条件的实例"}
                  {instances.length > 0 && (
                    <button
                      onClick={() => {
                        search("");
                        setFilter("全部");
                      }}
                    >
                      清除筛选
                    </button>
                  )}
                </div>
              )}
            </div>
            {page === 1 && (
              <p className="footnote">
                <LockKeyhole />
                启用状态来自本机配置。请在 T3 中确认登录状态。
              </p>
            )}
          </>
        )}
      </section>
      {testing && routes && (
        <GptTest
          name={title(testing)}
          exit={routeFor(routes, testing.proxy)?.host}
          request={{
            id: testing.id,
            proxy: testing.proxy,
            revision: data.revision,
            routeRevision: routes.revision,
          }}
          close={() => test(null)}
        />
      )}
      {envOpen && (
        <EnvSettingsModal
          envStatus={envStatus}
          busy={busy}
          close={() => setEnvOpen(false)}
          onSaved={async (next) => {
            setEnvStatus(next);
            setEnvOpen(false);
            await task(load);
            tell("已保存环境与代理模式配置，并重新核验出口。");
          }}
        />
      )}
      {routeEdit && routes && (
        <RouteEditor
          key={routeEdit === "new" ? "new" : routeEdit.key}
          route={routeEdit}
          inUseCount={
            routeEdit === "new"
              ? 0
              : instances.filter((a) => routeFor(routes, a.proxy) === routeEdit)
                  .length +
                (vault?.accounts.filter((a) => a.routeKey === routeEdit.key)
                  .length ?? 0)
          }
          busy={busy}
          error={error}
          close={() => {
            editRoute(null);
            err("");
          }}
          save={(params, renameOnly) =>
            void task(async () => {
              const next = await invoke<Routes>("static_routes", {
                request: {
                  ...params,
                  revision: routes.revision,
                  action: "save",
                },
              });
              if (renameOnly) {
                setRoutes({
                  ...next,
                  items: next.items.map((item) => {
                    const prev = routes.items.find((r) => r.key === item.key);
                    return prev?.results.length
                      ? { ...item, results: prev.results }
                      : item;
                  }),
                });
                editRoute(null);
                tell("已更新线路名称。");
              } else {
                setRoutes(next);
                await readRoutes("verify");
                editRoute(null);
                tell("已验证出口并加密保存。实例绑定保持不变。");
              }
            })
          }
          remove={(key) =>
            void task(async () => {
              const next = await invoke<Routes>("static_routes", {
                request: {
                  key,
                  revision: routes.revision,
                  action: "delete",
                },
              });
              setRoutes(next);
              await readRoutes("verify");
              editRoute(null);
              tell("已删除静态线路。");
            })
          }
        />
      )}
      {editing && (
        <div className="shade">
          <div role="dialog" className="panel form dialog">
            <header>
              <h2>绑定代理 · {title(editing)}</h2>
              <button
                aria-label="关闭"
                disabled={busy}
                onClick={() => {
                  edit(null);
                  err("");
                  tell("");
                }}
              >
                <X />
              </button>
            </header>
            <fieldset disabled={busy}>
              {routes && routes.items.length > 0 && (
                <label>
                  静态线路
                  <select
                    value={assigned?.key ?? ""}
                    onChange={(event) => {
                      const selected = routes.items.find(
                        (r) => r.key === event.target.value,
                      );
                      change(selected ? localAddress(selected) : "");
                      err("");
                      tell("");
                    }}
                  >
                    <option value="">自定义代理或继承环境</option>
                    {routes.items.map((r) => (
                      <option key={r.key} value={r.key}>
                        {routeName(r)} · {r.host}:{r.port}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              <label>
                HTTP 或 SOCKS5 地址
                <input
                  type="url"
                  autoComplete="off"
                  value={proxy}
                  onChange={(e) => {
                    change(e.target.value);
                    err("");
                    tell("");
                  }}
                  placeholder="http://127.0.0.1:8080"
                />
              </label>
              <p>
                {assigned
                  ? isDirectMode
                    ? "此入口直连静态 SOCKS5（无需前置代理），保存前将核验实际出口。"
                    : `此入口经前置代理（${frontPort || "7897"}）转发，保存前将核验实际出口。`
                  : "自定义代理和继承环境无法核验固定出口，将暂停额度查询。"}
                仅填写无密码的代理地址。留空将移除实例代理并继承环境。保留
                NO_PROXY。
              </p>
              {info}
              <div className="actions">
                <button
                  onClick={() => {
                    if (window.confirm("撤销最近一次针对该实例的网络修改？"))
                      void task(async () => {
                        await invoke("undo_proxy", {
                          id: editing.id,
                          expected: editing.proxy,
                        });
                        edit(null);
                        tell("已撤销最近的网络修改。");
                        await load();
                      });
                  }}
                >
                  撤销上次保存
                </button>
                <button
                  onClick={() =>
                    void task(async () =>
                      tell(await invoke<string>("test_proxy", { raw: proxy })),
                    )
                  }
                  disabled={!proxy}
                >
                  {bridge(proxy)
                    ? isDirectMode
                      ? "检查桥接端口"
                      : "检查两个端口"
                    : "测试端口"}
                </button>
                <button
                  className="primary"
                  disabled={proxy === (editing.proxy || "")}
                  onClick={() =>
                    void task(async () => {
                      if (bridge(proxy) && !proxy.includes(":18080")) {
                        const next = await readRoutes("verify");
                        const tested = routeFor(next, proxy);
                        if (
                          !tested ||
                          !assigned ||
                          next?.revision !== routes?.revision ||
                          tested.results.length !== 2 ||
                          !tested.results.every((ip) => ip === tested.host)
                        )
                          throw "静态线路变更或出口验证失败，未修改绑定。请刷新后重试。";
                      }
                      await invoke("save_proxy", {
                        id: editing.id,
                        expected: editing.proxy,
                        raw: proxy,
                      });
                      edit(null);
                      tell("已保存并回读配置。启动 T3 后请核实实际出口。");
                      await load();
                    })
                  }
                >
                  保存配置
                </button>
              </div>
            </fieldset>
          </div>
        </div>
      )}
    </main>
  );
}
createRoot(document.getElementById("root")!).render(<App />);

import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import {
  Check,
  CircleAlert,
  Copy,
  Download,
  ExternalLink,
  FolderOpen,
  KeyRound,
  Network,
  Pencil,
  Plus,
  RefreshCw,
  Search,
  ShieldCheck,
  Terminal,
  Trash2,
  Triangle,
  Undo2,
  Upload,
  X,
} from "lucide-react";
import { routeName, type EnvStatus, type Routes } from "./Routes";

export type VaultAccount = {
  id: string;
  driver: "codex" | "antigravity";
  name: string;
  routeKey: string;
  t3InstanceId: string;
  hint: string;
  identity: string;
  fingerprint: string;
  createdAt: number;
  updatedAt: number;
  localActive: boolean;
};

export type LocalCliInfo = {
  present: boolean;
  fingerprint: string;
  identity: string;
  hint: string;
  matchedAccountId: string | null;
  customAuthConfig?: boolean;
  keyringSynced?: boolean;
};

export type VaultState = {
  revision: string;
  accounts: VaultAccount[];
  localCli: {
    codex: LocalCliInfo;
    antigravity: LocalCliInfo;
  };
};

type BundlePreview = {
  exportedAt: number;
  accounts: {
    id: string;
    driver: "codex" | "antigravity";
    name: string;
    routeKey: string;
    hint: string;
    conflict: "none" | "id" | "identity";
    existingId: string;
    existingName: string;
  }[];
  routes: {
    key: string;
    label?: string;
    mappedKey: string;
    localPort: number;
    host: string;
    port: number;
    conflict: "none" | "same_upstream" | "port_taken";
  }[];
};

const isDefaultSlot = (id: string) => id === "codex" || id === "antigravity";
const driverLabel = (d: string) => (d === "codex" ? "Codex" : "Antigravity");

function useEscapeClose(enabled: boolean, close: () => void) {
  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [enabled, close]);
}

export function AccountsPanel({
  vault,
  routes,
  envStatus,
  t3Ids,
  hidden,
  busy,
  onVaultChange,
  onReloadAll,
  onNotify,
  onError,
  onModalChange,
}: {
  vault: VaultState | null;
  routes: Routes | null;
  envStatus: EnvStatus | null;
  t3Ids: Set<string>;
  hidden: boolean;
  busy: boolean;
  onVaultChange: (next: VaultState) => void;
  onReloadAll: () => Promise<void>;
  onNotify: (msg: string) => void;
  onError: (msg: string) => void;
  onModalChange: (open: boolean) => void;
}) {
  const [filter, setFilter] = useState("全部");
  const [query, setQuery] = useState("");
  const [working, setWorking] = useState(false);
  const [addOpen, setAddOpen] = useState(false);
  const [editTarget, setEditTarget] = useState<VaultAccount | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<VaultAccount | null>(null);
  const [exportOpen, setExportOpen] = useState(false);
  const [exportPresetIds, setExportPresetIds] = useState<string[] | undefined>(
    undefined,
  );
  const [importOpen, setImportOpen] = useState(false);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [lastClickedId, setLastClickedId] = useState<string | null>(null);
  const [batchRouteOpen, setBatchRouteOpen] = useState(false);
  const [batchDeleteOpen, setBatchDeleteOpen] = useState(false);
  const selectAllRef = useRef<HTMLInputElement>(null);
  const shiftClickRef = useRef(false);

  const disabled = busy || working;
  const accounts = vault?.accounts ?? [];
  const accountIdSet = new Set(accounts.map((a) => a.id));
  const activeSelectedIds = selectedIds.filter((id) => accountIdSet.has(id));
  const activeSelectedSet = new Set(activeSelectedIds);

  const anyModalOpen =
    addOpen ||
    Boolean(editTarget && vault) ||
    Boolean(deleteTarget && vault) ||
    Boolean(exportOpen && vault) ||
    importOpen ||
    Boolean(batchRouteOpen && vault && activeSelectedIds.length > 0) ||
    Boolean(batchDeleteOpen && vault && activeSelectedIds.length > 0);

  useEffect(() => {
    onModalChange(anyModalOpen);
    return () => onModalChange(false);
  }, [anyModalOpen, onModalChange]);

  function setModal(setter: () => void, _open: boolean) {
    setter();
  }

  async function run(fn: () => Promise<void>) {
    setWorking(true);
    onError("");
    onNotify("");
    try {
      await fn();
    } catch (e) {
      onError(String(e));
    } finally {
      setWorking(false);
    }
  }

  const displayName = (a: VaultAccount, idx: number) =>
    hidden
      ? `${driverLabel(a.driver)} · ${String(idx + 1).padStart(2, "0")}`
      : a.name;

  const displayHint = (a: VaultAccount) => (hidden ? "已隐藏" : a.hint);

  const routeInfo = (rk: string) =>
    routes?.items.find((r) => r.key === rk) ?? null;

  const filtered = accounts.filter(
    (a, idx) =>
      (filter === "全部" || driverLabel(a.driver) === filter) &&
      [
        displayName(a, idx),
        driverLabel(a.driver),
        a.id,
        displayHint(a),
        routeInfo(a.routeKey)?.host ?? a.routeKey,
        routeInfo(a.routeKey)?.label ?? "",
      ]
        .join(" ")
        .toLowerCase()
        .includes(query.trim().toLowerCase()),
  );

  const filteredIds = filtered.map((a) => a.id);
  const selectedInFilteredCount = filteredIds.filter((id) =>
    activeSelectedSet.has(id),
  ).length;
  const allFilteredSelected =
    filteredIds.length > 0 && selectedInFilteredCount === filteredIds.length;
  const someFilteredSelected =
    selectedInFilteredCount > 0 && !allFilteredSelected;

  useEffect(() => {
    if (selectAllRef.current) {
      selectAllRef.current.indeterminate = someFilteredSelected;
    }
  }, [someFilteredSelected]);

  function toggleSelectAllFiltered() {
    if (!filteredIds.length) return;
    setSelectedIds((prev) => {
      const next = new Set(prev.filter((id) => accountIdSet.has(id)));
      if (allFilteredSelected) {
        filteredIds.forEach((id) => next.delete(id));
      } else {
        filteredIds.forEach((id) => next.add(id));
      }
      return Array.from(next);
    });
  }

  function toggleSelectOne(id: string, shiftKey: boolean) {
    setSelectedIds((prev) => {
      const next = new Set(prev.filter((x) => accountIdSet.has(x)));
      const willSelect = !next.has(id);
      if (shiftKey && lastClickedId) {
        const a = filteredIds.indexOf(lastClickedId);
        const b = filteredIds.indexOf(id);
        if (a >= 0 && b >= 0) {
          const [start, end] = a < b ? [a, b] : [b, a];
          for (let i = start; i <= end; i++) {
            if (willSelect) next.add(filteredIds[i]);
            else next.delete(filteredIds[i]);
          }
          return Array.from(next);
        }
      }
      if (willSelect) next.add(id);
      else next.delete(id);
      return Array.from(next);
    });
    setLastClickedId(id);
  }

  const selectedAccounts = accounts.filter((a) => activeSelectedSet.has(a.id));

  const cliSummary = (driver: "codex" | "antigravity") => {
    const info = vault?.localCli?.[driver];
    if (!info || !info.present) return "未登录";
    const matched = accounts.find((a) => a.id === info.matchedAccountId);
    if (matched) {
      const idx = accounts.indexOf(matched);
      return displayName(matched, idx);
    }
    return hidden ? "未入库账号" : `未入库 (${info.hint || "本机"})`;
  };

  return (
    <>
      <div className="vault-banner">
        <div className="vault-banner-top">
          <div className="vault-banner-title">
            <KeyRound />
            <strong>账号库与 CLI 协同</strong>
            <span className="vault-chip">
              本地 Codex：{cliSummary("codex")}
            </span>
            <span className="vault-chip">
              本地 AGY：{cliSummary("antigravity")}
            </span>
          </div>
          <div className="vault-banner-actions">
            <button
              disabled={disabled}
              onClick={() =>
                void run(async () => {
                  const res = await invoke<{
                    imported: number;
                    skipped: number;
                    vault: VaultState;
                  }>("vault_capture_existing");
                  onVaultChange(res.vault);
                  onNotify(
                    `纳管完成：已收录 ${res.imported} 个账号` +
                      (res.skipped
                        ? `，跳过 ${res.skipped} 个未登录实例`
                        : "") +
                      "。",
                  );
                })
              }
            >
              <RefreshCw className={working ? "spin" : ""} />
              纳管本机
            </button>
            <button
              disabled={disabled}
              onClick={() => setModal(() => setAddOpen(true), true)}
            >
              <Plus />
              新增账号
            </button>
            <button
              disabled={disabled || accounts.length === 0}
              onClick={() => {
                setExportPresetIds(undefined);
                setModal(() => setExportOpen(true), true);
              }}
            >
              <Upload />
              导出
            </button>
            <button
              disabled={disabled}
              onClick={() => setModal(() => setImportOpen(true), true)}
            >
              <Download />
              导入
            </button>
          </div>
        </div>
        <p>
          凭据以 Windows DPAPI 加密保存于本机账号库。可一键切换本地 Codex / AGY
          CLI、同步增删 T3 Code 实例，或打包加密迁移到新电脑。
        </p>
      </div>

      {vault?.localCli?.codex?.customAuthConfig && (
        <div className="tip">
          <CircleAlert />
          检测到 ~/.codex/config.toml 设置了 requires_openai_auth =
          false。切换本地 Codex CLI 仅更新 auth.json，不会改动你的 config.toml。
        </div>
      )}

      <div className="filters">
        {["全部", "Codex", "Antigravity"].map((f) => (
          <button
            key={f}
            aria-pressed={filter === f}
            onClick={() => setFilter(f)}
          >
            {f}
          </button>
        ))}
        <button
          className="undo-t3"
          disabled={disabled}
          title="撤销最近一次通过账号管理写入的 T3 实例变更"
          onClick={() => {
            if (!window.confirm("撤销最近一次 T3 实例添加/移除操作？")) return;
            void run(async () => {
              const id = await invoke<string>("vault_undo_t3");
              await onReloadAll();
              onNotify(`已撤销 T3 实例 ${id} 的最近一次变更。`);
            });
          }}
        >
          <Undo2 />
          撤销上次 T3 变更
        </button>
        <label className="search">
          <Search />
          <input
            type="search"
            placeholder="搜索账号、标识或线路"
            aria-label="搜索账号、标识或线路"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </label>
      </div>

      {activeSelectedIds.length > 0 && (
        <div className="vault-batch-bar" role="region" aria-label="批量操作">
          <div className="vault-batch-info">
            <Check size={15} />
            <strong>已选 {activeSelectedIds.length} 个账号</strong>
            <button
              type="button"
              className="batch-clear"
              disabled={disabled}
              onClick={() => setSelectedIds([])}
            >
              取消选择
            </button>
          </div>
          <div className="vault-batch-actions">
            <button
              type="button"
              disabled={disabled}
              onClick={() => setModal(() => setBatchRouteOpen(true), true)}
            >
              <Network size={14} />
              批量设线路
            </button>
            <button
              type="button"
              disabled={disabled}
              onClick={() =>
                void run(async () => {
                  const res = await invoke<{
                    vault: VaultState;
                    syncedCount: number;
                    failed: { id: string; error: string }[];
                  }>("vault_batch_sync_to_t3", { ids: activeSelectedIds });
                  onVaultChange(res.vault);
                  await onReloadAll();
                  setSelectedIds([]);
                  const failTip = res.failed.length
                    ? `，${res.failed.length} 个未同步（${res.failed[0].error}）`
                    : "";
                  onNotify(
                    `已批量同步 ${res.syncedCount} 个账号到 T3 Code${failTip}。启动 T3 后生效。`,
                  );
                })
              }
            >
              <RefreshCw size={14} />
              批量同步 T3
            </button>
            <button
              type="button"
              disabled={disabled}
              onClick={() => {
                setExportPresetIds(activeSelectedIds);
                setModal(() => setExportOpen(true), true);
              }}
            >
              <Upload size={14} />
              批量导出
            </button>
            <button
              type="button"
              className="batch-danger"
              disabled={disabled}
              onClick={() => setModal(() => setBatchDeleteOpen(true), true)}
            >
              <Trash2 size={14} />
              批量删除
            </button>
          </div>
        </div>
      )}

      <div className="panel directory vault-list">
        <div className="row titles">
          <label className="row-check" title="全选 / 取消全选当前列表">
            <input
              ref={selectAllRef}
              type="checkbox"
              aria-label="全选当前列表"
              disabled={disabled || filteredIds.length === 0}
              checked={allFilteredSelected}
              onChange={toggleSelectAllFiltered}
            />
          </label>
          <span>账号名称</span>
          <span>绑定线路</span>
          <span>部署状态</span>
          <span>操作</span>
        </div>
        {filtered.map((a) => {
          const idx = accounts.indexOf(a);
          const name = displayName(a, idx);
          const rt = routeInfo(a.routeKey);
          const inT3 = !!a.t3InstanceId && t3Ids.has(a.t3InstanceId);
          const isSelected = activeSelectedSet.has(a.id);
          return (
            <article
              key={a.id}
              className={
                "row " + a.driver + (isSelected ? " row-selected" : "")
              }
            >
              <label className="row-check">
                <input
                  type="checkbox"
                  aria-label={"选择 " + name}
                  disabled={disabled}
                  checked={isSelected}
                  onClick={(e) => {
                    shiftClickRef.current = e.shiftKey;
                  }}
                  onChange={() => {
                    const useShift = shiftClickRef.current;
                    shiftClickRef.current = false;
                    toggleSelectOne(a.id, useShift);
                  }}
                />
              </label>
              <div className="identity">
                <div className={"logo " + a.driver}>
                  {a.driver === "codex" ? (
                    <Terminal size={20} />
                  ) : (
                    <Triangle size={18} />
                  )}
                </div>
                <div className="name">
                  <strong title={name}>{name}</strong>
                  <small>
                    {driverLabel(a.driver)} · {displayHint(a)}
                  </small>
                </div>
              </div>
              <div className="net">
                <span>
                  {rt
                    ? `${routeName(rt)}`
                    : a.routeKey
                      ? a.routeKey
                      : "未指定线路"}
                </span>
                <small>
                  {rt ? `${rt.host}:${rt.port}` : "可编辑绑定静态出口"}
                </small>
              </div>
              <div className="deploy-tags">
                <span
                  className={"pill " + (a.localActive ? "pill-active" : "")}
                >
                  {a.localActive ? "当前本地 CLI" : "本地未激活"}
                </span>
                <span className={"pill " + (inT3 ? "pill-t3" : "")}>
                  {inT3 ? `T3 · ${a.t3InstanceId}` : "未加入 T3"}
                </span>
              </div>
              <div className="vault-row-actions">
                <button
                  className="action cli-btn"
                  disabled={disabled || a.localActive}
                  title={
                    a.localActive
                      ? "已是当前本机 CLI 账号"
                      : `将本机 ${driverLabel(a.driver)} CLI 切换为此账号`
                  }
                  onClick={() =>
                    void run(async () => {
                      const res = await invoke<
                        VaultState & { backupSaved?: boolean; notice?: string }
                      >("vault_switch_cli", { id: a.id });
                      onVaultChange(res);
                      const portTip = rt
                        ? ` 建议本机终端配合代理 http://127.0.0.1:${rt.local} 使用。`
                        : "";
                      const backupTip = res.backupSaved
                        ? " 原登录凭据已加密备份。"
                        : "";
                      const extra = res.notice ? ` ${res.notice}` : "";
                      onNotify(
                        `已切换本机 ${driverLabel(a.driver)} CLI 到「${name}」。${backupTip}${portTip}${extra}`,
                      );
                    })
                  }
                >
                  {a.localActive ? "当前 CLI" : "切本地 CLI"}
                </button>
                <button
                  className="action"
                  disabled={disabled}
                  title={
                    inT3
                      ? "将账号库中的凭据、名称与线路同步更新到 T3 Code（需先退出 T3）"
                      : "将该账号添加到 T3 Code 实例列表（需先退出 T3）"
                  }
                  onClick={() =>
                    void run(async () => {
                      const next = await invoke<VaultState>(
                        "vault_sync_to_t3",
                        {
                          id: a.id,
                          targetInstanceId: a.t3InstanceId || null,
                        },
                      );
                      onVaultChange(next);
                      await onReloadAll();
                      onNotify(
                        inT3
                          ? `已同步更新 T3 实例「${name}」。启动 T3 后生效。`
                          : `已添加「${name}」到 T3 Code。启动 T3 后即可使用。`,
                      );
                    })
                  }
                >
                  {inT3 ? "同步 T3" : "加入 T3"}
                </button>
                <button
                  className="icon-btn"
                  disabled={disabled}
                  aria-label={"编辑 " + name}
                  title="编辑名称与线路"
                  onClick={() => setModal(() => setEditTarget(a), true)}
                >
                  <Pencil />
                </button>
                <button
                  className="icon-btn danger-btn"
                  disabled={disabled}
                  aria-label={"删除 " + name}
                  title="移除或删除账号"
                  onClick={() => setModal(() => setDeleteTarget(a), true)}
                >
                  <Trash2 />
                </button>
              </div>
            </article>
          );
        })}
        {!filtered.length && !disabled && (
          <div className="empty">
            <KeyRound />
            {!accounts.length
              ? "账号库暂无记录，可点击「纳管本机」收录已有 T3/CLI 账号，或「新增账号 / 导入」。"
              : "没有符合条件的账号"}
          </div>
        )}
      </div>

      <p className="footnote">
        <ShieldCheck />
        修改 T3 实例前请先完全退出 T3 桌面与后台服务。切换本地 AGY CLI
        会同步更新文件凭据与系统凭据管理器，确保普通终端立即生效。
      </p>

      {addOpen &&
        createPortal(
          <AddAccountModal
            routes={routes}
            envStatus={envStatus}
            busy={disabled}
            close={() => setModal(() => setAddOpen(false), false)}
            onDone={async (next, msg) => {
              onVaultChange(next);
              setModal(() => setAddOpen(false), false);
              onNotify(msg);
            }}
          />,
          document.body,
        )}

      {editTarget &&
        vault &&
        createPortal(
          <EditAccountModal
            account={editTarget}
            routes={routes}
            revision={vault.revision}
            busy={disabled}
            close={() => setModal(() => setEditTarget(null), false)}
            onDone={(next) => {
              onVaultChange(next);
              setModal(() => setEditTarget(null), false);
              onNotify(
                "已更新账号库记录。如已加入 T3，可点击「同步 T3」应用变更。",
              );
            }}
          />,
          document.body,
        )}

      {deleteTarget &&
        vault &&
        createPortal(
          <DeleteAccountModal
            account={deleteTarget}
            inT3={
              !!deleteTarget.t3InstanceId &&
              t3Ids.has(deleteTarget.t3InstanceId)
            }
            revision={vault.revision}
            busy={disabled}
            close={() => setModal(() => setDeleteTarget(null), false)}
            onDone={async (next, msg) => {
              onVaultChange(next);
              setModal(() => setDeleteTarget(null), false);
              await onReloadAll();
              onNotify(msg);
            }}
          />,
          document.body,
        )}

      {exportOpen &&
        vault &&
        createPortal(
          <ExportModal
            accounts={accounts}
            initialSelectedIds={exportPresetIds}
            routes={routes}
            t3Ids={t3Ids}
            hidden={hidden}
            busy={disabled}
            close={() => {
              setExportPresetIds(undefined);
              setModal(() => setExportOpen(false), false);
            }}
            onDone={async (msg) => {
              setExportPresetIds(undefined);
              setSelectedIds([]);
              setModal(() => setExportOpen(false), false);
              await onReloadAll();
              onNotify(msg);
            }}
          />,
          document.body,
        )}

      {batchRouteOpen &&
        vault &&
        activeSelectedIds.length > 0 &&
        createPortal(
          <BatchRouteModal
            selectedAccounts={selectedAccounts}
            routes={routes}
            t3Ids={t3Ids}
            revision={vault.revision}
            busy={disabled}
            close={() => setModal(() => setBatchRouteOpen(false), false)}
            onDone={async (next, msg) => {
              onVaultChange(next);
              setSelectedIds([]);
              setModal(() => setBatchRouteOpen(false), false);
              await onReloadAll();
              onNotify(msg);
            }}
          />,
          document.body,
        )}

      {batchDeleteOpen &&
        vault &&
        activeSelectedIds.length > 0 &&
        createPortal(
          <BatchDeleteModal
            selectedAccounts={selectedAccounts}
            t3Ids={t3Ids}
            revision={vault.revision}
            busy={disabled}
            close={() => setModal(() => setBatchDeleteOpen(false), false)}
            onDone={async (next, msg) => {
              onVaultChange(next);
              setSelectedIds([]);
              setModal(() => setBatchDeleteOpen(false), false);
              await onReloadAll();
              onNotify(msg);
            }}
          />,
          document.body,
        )}

      {importOpen &&
        createPortal(
          <ImportModal
            busy={disabled}
            close={() => setModal(() => setImportOpen(false), false)}
            onDone={async (next, msg) => {
              onVaultChange(next);
              setModal(() => setImportOpen(false), false);
              await onReloadAll();
              onNotify(msg);
            }}
          />,
          document.body,
        )}
    </>
  );
}

type LoginSessionInfo = {
  sessionId: string;
  status: string;
  authUrl: string;
  needsCode: boolean;
  browserMode: "chrome" | "edge";
  proxyAddress: string;
};

function AddAccountModal({
  routes,
  envStatus,
  busy,
  close,
  onDone,
}: {
  routes: Routes | null;
  envStatus: EnvStatus | null;
  busy: boolean;
  close: () => void;
  onDone: (next: VaultState, msg: string) => Promise<void>;
}) {
  const [mode, setMode] = useState<"login" | "file">("login");
  const [driver, setDriver] = useState<"codex" | "antigravity">("codex");
  const [name, setName] = useState("");
  const [routeKey, setRouteKey] = useState("");
  const [browserMode, setBrowserMode] = useState<"chrome" | "edge" | "system">(
    () =>
      envStatus?.chromeFound
        ? "chrome"
        : envStatus?.edgeFound !== false
          ? "edge"
          : "system",
  );
  const [loginSession, setLoginSession] = useState<LoginSessionInfo | null>(
    null,
  );
  const [authCode, setAuthCode] = useState("");
  const [codeSubmitting, setCodeSubmitting] = useState(false);
  const [codeSubmitted, setCodeSubmitted] = useState(false);
  const [copiedUrl, setCopiedUrl] = useState(false);
  const [filePath, setFilePath] = useState("");
  const [filePaths, setFilePaths] = useState<string[]>([]);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState("");

  useEscapeClose(!submitting && !busy && !loginSession, close);

  const sessionIdRef = useRef<string | null>(null);
  sessionIdRef.current = loginSession?.sessionId ?? null;

  useEffect(() => {
    return () => {
      if (sessionIdRef.current) {
        void invoke("vault_login_cancel", {
          sessionId: sessionIdRef.current,
        }).catch(() => {});
      }
    };
  }, []);

  useEffect(() => {
    if (!loginSession) return;
    let cancelled = false;
    const timer = window.setInterval(async () => {
      try {
        const res = await invoke<{
          status: "waiting" | "completed" | "error" | "cancelled";
          vault?: VaultState;
          error?: string;
        }>("vault_login_poll", { sessionId: loginSession.sessionId });
        if (cancelled) return;
        if (res.status === "completed" && res.vault) {
          sessionIdRef.current = null;
          setLoginSession(null);
          const bLabel =
            loginSession.browserMode === "chrome" ? "独立 Chrome" : "独立 Edge";
          await onDone(
            res.vault,
            `已通过${bLabel}完成登录并加密入库「${name.trim()}」，临时浏览器目录已自动清理。`,
          );
        } else if (res.status === "error") {
          sessionIdRef.current = null;
          setLoginSession(null);
          setCodeSubmitted(false);
          setError(res.error || "登录未完成或已取消");
        } else if (res.status === "cancelled") {
          sessionIdRef.current = null;
          setLoginSession(null);
        }
      } catch (e) {
        if (!cancelled) {
          sessionIdRef.current = null;
          setLoginSession(null);
          setError(String(e));
        }
      }
    }, 700);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [loginSession, name, onDone]);

  const multiSelected = filePaths.length > 1;
  const baseName = (p: string) => p.split(/[\\/]/).pop() || p;
  const chromeMissing = envStatus !== null && envStatus.chromeFound === false;
  const edgeMissing = envStatus !== null && envStatus.edgeFound === false;

  async function cancelLogin(closeAfter: boolean) {
    const sid = loginSession?.sessionId;
    sessionIdRef.current = null;
    setLoginSession(null);
    setAuthCode("");
    setCodeSubmitted(false);
    setCopiedUrl(false);
    if (sid) {
      await invoke("vault_login_cancel", { sessionId: sid }).catch(() => {});
    }
    if (closeAfter) close();
  }

  async function submitAuthCode() {
    if (!loginSession || codeSubmitting || !authCode.trim()) return;
    setCodeSubmitting(true);
    setError("");
    try {
      await invoke("vault_login_submit_code", {
        sessionId: loginSession.sessionId,
        code: authCode.trim(),
      });
      setCodeSubmitted(true);
    } catch (e) {
      setError(String(e));
    } finally {
      setCodeSubmitting(false);
    }
  }

  async function reopenBrowser() {
    if (!loginSession) return;
    setError("");
    try {
      await invoke("vault_login_reopen_browser", {
        sessionId: loginSession.sessionId,
      });
    } catch (e) {
      setError(String(e));
    }
  }

  async function copyAuthUrl() {
    if (!loginSession?.authUrl) return;
    try {
      await navigator.clipboard.writeText(loginSession.authUrl);
      setCopiedUrl(true);
      window.setTimeout(() => setCopiedUrl(false), 1800);
    } catch {
      setError("复制失败，请点击「重新打开浏览器」");
    }
  }

  async function pickFiles() {
    try {
      const picked = await invoke<string[]>("vault_pick_files", {
        filter:
          driver === "codex"
            ? "凭据文件 (auth.json / sub2api / CPA)\0*.json\0所有文件 (*.*)\0*.*\0"
            : "AGY 凭据 (*.json; antigravity-oauth-token)\0*.json;*\0所有文件 (*.*)\0*.*\0",
      });
      if (picked && picked.length > 0) {
        setFilePaths(picked);
        setFilePath(picked.length === 1 ? picked[0] : "");
      }
    } catch (e) {
      setError(String(e));
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (submitting || busy || loginSession) return;
    if (mode === "file" && !multiSelected && !filePath.trim()) {
      setError("请选择至少一个凭据文件");
      return;
    }
    setSubmitting(true);
    setError("");
    try {
      if (mode === "login" && browserMode !== "system") {
        const started = await invoke<LoginSessionInfo>("vault_login_start", {
          driver,
          name: name.trim(),
          routeKey,
          browserMode,
        });
        setAuthCode("");
        setCodeSubmitted(false);
        setLoginSession(started);
        return;
      }
      const next =
        mode === "login"
          ? await invoke<VaultState>("vault_login_new", {
              driver,
              name: name.trim(),
              routeKey,
            })
          : multiSelected
            ? await invoke<
                VaultState & {
                  importedIds?: string[];
                  fileCount?: number;
                  skippedCount?: number;
                  failedFiles?: { file: string; error: string }[];
                }
              >("vault_import_credential_files", {
                driver,
                name: "",
                routeKey,
                filePaths,
              })
            : await invoke<
                VaultState & { importedIds?: string[]; skippedCount?: number }
              >("vault_import_credential_file", {
                driver,
                name: name.trim(),
                routeKey,
                filePath: filePath.trim(),
              });
      const importedCount =
        "importedIds" in next && Array.isArray(next.importedIds)
          ? next.importedIds.length
          : 1;
      const skippedCount =
        "skippedCount" in next && typeof next.skippedCount === "number"
          ? next.skippedCount
          : 0;
      const failedCount =
        "failedFiles" in next && Array.isArray(next.failedFiles)
          ? next.failedFiles.length
          : 0;
      const extras: string[] = [];
      if (skippedCount) extras.push(`跳过 ${skippedCount} 个非 Codex/AGY 条目`);
      if (failedCount) extras.push(`${failedCount} 个文件无法解析已跳过`);
      const extraText = extras.length ? `（${extras.join("，")}）` : "";
      const importMsg = multiSelected
        ? `已从 ${filePaths.length} 个文件批量导入 ${importedCount} 个账号并加密入库${extraText}。`
        : importedCount > 1
          ? `已批量导入 ${importedCount} 个账号并加密入库${extraText}。`
          : `已导入凭据并加密入库${name.trim() ? `「${name.trim()}」` : ""}${extraText}。`;
      await onDone(
        next,
        mode === "login"
          ? `已完成登录并加密入库「${name.trim()}」。`
          : importMsg,
      );
    } catch (err) {
      setError(String(err));
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <div className="shade">
      <form
        role="dialog"
        className="panel form dialog"
        onSubmit={(e) => void submit(e)}
      >
        <header>
          <h2>新增账号</h2>
          <button
            type="button"
            aria-label="关闭"
            disabled={submitting}
            onClick={() =>
              loginSession ? void cancelLogin(true) : close()
            }
          >
            <X />
          </button>
        </header>
        {loginSession ? (
          <div className="login-session-box">
            <div className="login-session-head">
              <RefreshCw className="spin" />
              <div>
                <strong>
                  已启动独立{" "}
                  {loginSession.browserMode === "chrome" ? "Chrome" : "Edge"}{" "}
                  洁净实例
                </strong>
                <small>
                  {loginSession.proxyAddress
                    ? `浏览器与 CLI 全程走静态代理 ${loginSession.proxyAddress}`
                    : "未指定静态线路（当前走系统/直连网络）"}
                </small>
              </div>
            </div>
            <div className="login-session-tools">
              <button type="button" onClick={() => void reopenBrowser()}>
                <ExternalLink size={14} />
                重新打开独立浏览器
              </button>
              <button type="button" onClick={() => void copyAuthUrl()}>
                <Copy size={14} />
                {copiedUrl ? "已复制链接" : "复制登录链接"}
              </button>
            </div>
            {loginSession.needsCode ? (
              <div className="login-code-box">
                <label>
                  在独立浏览器完成 Google 授权后，粘贴页面授权码或完整回调 URL
                  <div className="file-row">
                    <input
                      value={authCode}
                      onChange={(e) => setAuthCode(e.target.value)}
                      placeholder="粘贴授权码或 https://antigravity.google/oauth-callback?..."
                      disabled={codeSubmitting || codeSubmitted}
                    />
                    <button
                      type="button"
                      className="primary"
                      disabled={
                        codeSubmitting || codeSubmitted || !authCode.trim()
                      }
                      onClick={() => void submitAuthCode()}
                    >
                      {codeSubmitted
                        ? "校验中…"
                        : codeSubmitting
                          ? "提交中…"
                          : "提交授权码"}
                    </button>
                  </div>
                </label>
              </div>
            ) : (
              <p>
                请在弹出的独立浏览器中完成登录；授权后会自动回调本地端口并加密入库，随后自动关闭并清理临时浏览器目录。
              </p>
            )}
            {error && (
              <div className="warning" role="alert">
                {error}
              </div>
            )}
            <div className="actions">
              <button
                type="button"
                className="danger-solid"
                onClick={() => void cancelLogin(false)}
              >
                取消登录
              </button>
            </div>
          </div>
        ) : (
          <fieldset disabled={submitting || busy}>
            <div className="mode-switch">
              <button
                type="button"
                aria-pressed={mode === "login"}
                onClick={() => {
                  setMode("login");
                  setError("");
                }}
              >
                启动 CLI 登录
              </button>
              <button
                type="button"
                aria-pressed={mode === "file"}
                onClick={() => {
                  setMode("file");
                  setError("");
                }}
              >
                导入凭据文件
              </button>
            </div>
            <label>
              账号类型
              <select
                value={driver}
                onChange={(e) =>
                  setDriver(e.target.value as "codex" | "antigravity")
                }
              >
                <option value="codex">Codex</option>
                <option value="antigravity">Antigravity (AGY)</option>
              </select>
            </label>
            <label>
              显示名称
              {mode === "file"
                ? multiSelected
                  ? "（多文件导入自动读取各凭据邮箱/名称）"
                  : "（可选，留空自动使用邮箱）"
                : ""}
              <input
                value={multiSelected ? "" : name}
                onChange={(e) => setName(e.target.value)}
                disabled={mode === "file" && multiSelected}
                placeholder={
                  mode === "file"
                    ? multiSelected
                      ? "多文件批量导入将自动使用各文件中的名称或邮箱"
                      : "留空则自动读取凭据中的邮箱"
                    : "例如：工作账号 · 01"
                }
                maxLength={80}
                required={mode === "login"}
              />
            </label>
            <label>
              绑定静态线路（可选）
              <select
                value={routeKey}
                onChange={(e) => setRouteKey(e.target.value)}
              >
                <option value="">暂不指定线路</option>
                {routes?.items.map((r) => (
                  <option key={r.key} value={r.key}>
                    {routeName(r)} · {r.host}:{r.port}
                  </option>
                ))}
              </select>
            </label>
            {mode === "login" && (
              <label>
                登录浏览器（独立实例防多账号串号）
                <select
                  value={browserMode}
                  onChange={(e) =>
                    setBrowserMode(
                      e.target.value as "chrome" | "edge" | "system",
                    )
                  }
                >
                  <option value="chrome" disabled={chromeMissing}>
                    独立洁净 Chrome
                    {chromeMissing ? "（未检测到）" : "（全新临时配置 · 推荐）"}
                  </option>
                  <option value="edge" disabled={edgeMissing}>
                    独立洁净 Edge
                    {edgeMissing ? "（未检测到）" : "（全新临时配置 · 系统自带）"}
                  </option>
                  <option value="system">系统默认浏览器（传统方式）</option>
                </select>
              </label>
            )}
            {mode === "file" && (
              <label>
                凭据文件路径（支持多选，原生 / sub2api / CPA / AGY 列表）
                <div className="file-row">
                  <input
                    value={
                      multiSelected
                        ? `已选 ${filePaths.length} 个文件：${filePaths
                            .slice(0, 3)
                            .map(baseName)
                            .join("、")}${filePaths.length > 3 ? " …" : ""}`
                        : filePath
                    }
                    readOnly={multiSelected}
                    onChange={(e) => {
                      setFilePath(e.target.value);
                      setFilePaths(
                        e.target.value.trim() ? [e.target.value] : [],
                      );
                    }}
                    placeholder="请选择一个或多个凭据文件"
                    required={!multiSelected}
                  />
                  {multiSelected && (
                    <button
                      type="button"
                      onClick={() => {
                        setFilePaths([]);
                        setFilePath("");
                      }}
                    >
                      清空
                    </button>
                  )}
                  <button type="button" onClick={() => void pickFiles()}>
                    <FolderOpen />
                    浏览（可多选）
                  </button>
                </div>
              </label>
            )}
            <p>
              {mode === "login"
                ? browserMode !== "system"
                  ? routeKey
                    ? "将启动全新临时浏览器（零 Cookie / 历史），并让浏览器与 CLI 全程走所选静态线路出口 IP；登录完成后自动加密入库并清理临时目录。"
                    : "将启动全新临时浏览器（零 Cookie / 历史，避免「设备登录账号过多」）；建议同时绑定静态线路，确保登录与使用出口 IP 一致。"
                  : "程序将在干净的临时目录注入所选代理并启动登录流程（AGY 自动启用文件存储模式），登录成功后立即加密入库并清理临时目录。"
                : "支持一次多选多个独立 JSON 文件，也支持单个批量导出文件（sub2api、CPA、AGY Tool JSON 列表及原生凭据），自动识别 Codex / AGY 平台、无损转换并按账号去重。"}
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
                {submitting
                  ? mode === "login"
                    ? "正在启动登录…"
                    : "导入中…"
                  : mode === "login"
                    ? browserMode === "chrome"
                      ? "用独立 Chrome 登录"
                      : browserMode === "edge"
                        ? "用独立 Edge 登录"
                        : "启动登录"
                    : "验证并入库"}
              </button>
            </div>
          </fieldset>
        )}
      </form>
    </div>
  );
}

function EditAccountModal({
  account,
  routes,
  revision,
  busy,
  close,
  onDone,
}: {
  account: VaultAccount;
  routes: Routes | null;
  revision: string;
  busy: boolean;
  close: () => void;
  onDone: (next: VaultState) => void;
}) {
  const [name, setName] = useState(account.name);
  const [routeKey, setRouteKey] = useState(account.routeKey);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  useEscapeClose(!saving && !busy, close);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (saving || busy) return;
    setSaving(true);
    setError("");
    try {
      const next = await invoke<VaultState>("vault_update_account", {
        id: account.id,
        driver: account.driver,
        name: name.trim(),
        routeKey,
        expectedRevision: revision,
      });
      onDone(next);
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="shade">
      <form
        role="dialog"
        className="panel form dialog"
        onSubmit={(e) => void submit(e)}
      >
        <header>
          <h2>编辑账号 · {account.name}</h2>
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
          <label>
            显示名称
            <input
              value={name}
              onChange={(e) => setName(e.target.value)}
              maxLength={80}
              required
            />
          </label>
          <label>
            绑定静态线路
            <select
              value={routeKey}
              onChange={(e) => setRouteKey(e.target.value)}
            >
              <option value="">未指定线路</option>
              {routes?.items.map((r) => (
                <option key={r.key} value={r.key}>
                  {routeName(r)} · {r.host}:{r.port}
                </option>
              ))}
            </select>
          </label>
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
              {saving ? "保存中…" : "保存修改"}
            </button>
          </div>
        </fieldset>
      </form>
    </div>
  );
}

function DeleteAccountModal({
  account,
  inT3,
  revision,
  busy,
  close,
  onDone,
}: {
  account: VaultAccount;
  inT3: boolean;
  revision: string;
  busy: boolean;
  close: () => void;
  onDone: (next: VaultState, msg: string) => Promise<void>;
}) {
  const [removeFromT3, setRemoveFromT3] = useState(
    inT3 && !isDefaultSlot(account.t3InstanceId),
  );
  const [working, setWorking] = useState(false);
  const [error, setError] = useState("");
  useEscapeClose(!working && !busy, close);
  const defaultProtected = inT3 && isDefaultSlot(account.t3InstanceId);

  async function onlyRemoveT3() {
    setWorking(true);
    setError("");
    try {
      const next = await invoke<VaultState>("vault_remove_from_t3", {
        id: account.id,
        t3InstanceId: account.t3InstanceId,
      });
      await onDone(
        next,
        `已从 T3 Code 移除实例「${account.t3InstanceId}」，账号库中仍保留备份。`,
      );
    } catch (e) {
      setError(String(e));
    } finally {
      setWorking(false);
    }
  }

  async function deleteCompletely() {
    setWorking(true);
    setError("");
    try {
      const next = await invoke<VaultState>("vault_delete_account", {
        id: account.id,
        removeFromT3: removeFromT3 && !defaultProtected,
        expectedRevision: revision,
      });
      await onDone(
        next,
        `已从账号库彻底删除「${account.name}」` +
          (removeFromT3 && !defaultProtected
            ? "，并已从 T3 Code 移除对应实例。"
            : "。"),
      );
    } catch (e) {
      setError(String(e));
    } finally {
      setWorking(false);
    }
  }

  return (
    <div className="shade">
      <section role="dialog" className="panel form dialog">
        <header>
          <h2>移除或删除 · {account.name}</h2>
          <button
            type="button"
            aria-label="关闭"
            disabled={working}
            onClick={close}
          >
            <X />
          </button>
        </header>
        <fieldset disabled={working || busy}>
          <p>
            你可以选择仅从 T3 Code
            注销该实例（保留在账号库中随时可重新加入），或从账号库中彻底删除加密凭据。此操作不会删除历史聊天数据库。
          </p>
          {defaultProtected && (
            <div className="tip">
              <CircleAlert />
              该账号关联了 T3 默认槽位（{account.t3InstanceId}），受保护不可从
              T3 删除，仅支持从账号库删除记录。
            </div>
          )}
          {inT3 && !defaultProtected && (
            <label className="check-row">
              <input
                type="checkbox"
                checked={removeFromT3}
                onChange={(e) => setRemoveFromT3(e.target.checked)}
              />
              <span>
                彻底删除时同时从 T3 Code 移除实例（{account.t3InstanceId}）
              </span>
            </label>
          )}
          {error && (
            <div className="warning" role="alert">
              {error}
            </div>
          )}
          <div className="actions">
            <button type="button" onClick={close}>
              取消
            </button>
            {inT3 && !defaultProtected && (
              <button type="button" onClick={() => void onlyRemoveT3()}>
                仅从 T3 移除
              </button>
            )}
            <button
              type="button"
              className="danger-solid"
              onClick={() => void deleteCompletely()}
            >
              {working ? "处理中…" : "彻底删除账号"}
            </button>
          </div>
        </fieldset>
      </section>
    </div>
  );
}

function BatchRouteModal({
  selectedAccounts,
  routes,
  t3Ids,
  revision,
  busy,
  close,
  onDone,
}: {
  selectedAccounts: VaultAccount[];
  routes: Routes | null;
  t3Ids: Set<string>;
  revision: string;
  busy: boolean;
  close: () => void;
  onDone: (next: VaultState, msg: string) => Promise<void>;
}) {
  const [routeKey, setRouteKey] = useState(routes?.items[0]?.key ?? "");
  const linkedCount = selectedAccounts.filter(
    (a) => !!a.t3InstanceId && t3Ids.has(a.t3InstanceId),
  ).length;
  const [syncT3, setSyncT3] = useState(linkedCount > 0);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  useEscapeClose(!saving && !busy, close);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (saving || busy) return;
    setSaving(true);
    setError("");
    try {
      const res = await invoke<{
        vault: VaultState;
        updatedCount: number;
        syncedT3: number;
        skippedT3: number;
        warning: string;
      }>("vault_batch_set_route", {
        ids: selectedAccounts.map((a) => a.id),
        routeKey,
        syncT3: syncT3 && linkedCount > 0,
        expectedRevision: revision,
      });
      const chosenRoute = routes?.items.find((r) => r.key === routeKey);
      const routeText = chosenRoute
        ? `线路「${routeName(chosenRoute)}」`
        : routeKey
          ? `线路「${routeKey}」`
          : "「未指定线路」";
      const t3Text = res.syncedT3
        ? `，并同步更新了 ${res.syncedT3} 个 T3 实例代理`
        : "";
      const warnText = res.warning ? `（${res.warning}）` : "";
      await onDone(
        res.vault,
        `已为 ${res.updatedCount} 个账号批量设置${routeText}${t3Text}${warnText}。`,
      );
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="shade">
      <form
        role="dialog"
        className="panel form dialog"
        onSubmit={(e) => void submit(e)}
      >
        <header>
          <h2>批量设置静态线路（{selectedAccounts.length} 个账号）</h2>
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
          <label>
            目标静态线路
            <select
              value={routeKey}
              onChange={(e) => setRouteKey(e.target.value)}
            >
              <option value="">清除线路绑定（未指定线路）</option>
              {routes?.items.map((r) => (
                <option key={r.key} value={r.key}>
                  {routeName(r)} · {r.host}:{r.port}
                </option>
              ))}
            </select>
          </label>
          {linkedCount > 0 && (
            <label className="check-row">
              <input
                type="checkbox"
                checked={syncT3}
                onChange={(e) => setSyncT3(e.target.checked)}
              />
              <span>
                同时同步更新已加入 T3 的 {linkedCount} 个实例代理（需先退出 T3）
              </span>
            </label>
          )}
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
              {saving ? "应用中…" : "应用到所选账号"}
            </button>
          </div>
        </fieldset>
      </form>
    </div>
  );
}

function BatchDeleteModal({
  selectedAccounts,
  t3Ids,
  revision,
  busy,
  close,
  onDone,
}: {
  selectedAccounts: VaultAccount[];
  t3Ids: Set<string>;
  revision: string;
  busy: boolean;
  close: () => void;
  onDone: (next: VaultState, msg: string) => Promise<void>;
}) {
  const removableT3Count = selectedAccounts.filter(
    (a) =>
      !!a.t3InstanceId &&
      t3Ids.has(a.t3InstanceId) &&
      !isDefaultSlot(a.t3InstanceId),
  ).length;
  const protectedDefaultCount = selectedAccounts.filter(
    (a) =>
      !!a.t3InstanceId &&
      t3Ids.has(a.t3InstanceId) &&
      isDefaultSlot(a.t3InstanceId),
  ).length;
  const [removeFromT3, setRemoveFromT3] = useState(removableT3Count > 0);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState("");
  useEscapeClose(!working && !busy, close);

  async function runDelete(mode: "t3_only" | "delete") {
    setWorking(true);
    setError("");
    try {
      const res = await invoke<{
        vault: VaultState;
        deletedCount: number;
        removedT3: number;
        skippedDefault: number;
        warning: string;
      }>("vault_batch_delete", {
        ids: selectedAccounts.map((a) => a.id),
        mode,
        removeFromT3: mode === "t3_only" || removeFromT3,
        expectedRevision: revision,
      });
      const notes: string[] = [];
      if (mode === "t3_only") {
        notes.push(`已从 T3 Code 批量移除 ${res.removedT3} 个实例（账号库已保留）`);
      } else {
        notes.push(`已从账号库批量删除 ${res.deletedCount} 个账号`);
        if (res.removedT3) notes.push(`同时移除 ${res.removedT3} 个 T3 实例`);
      }
      if (res.skippedDefault) {
        notes.push(`跳过 ${res.skippedDefault} 个受保护默认槽位`);
      }
      if (res.warning) notes.push(res.warning);
      await onDone(res.vault, `${notes.join("，")}。`);
    } catch (e) {
      setError(String(e));
    } finally {
      setWorking(false);
    }
  }

  return (
    <div className="shade">
      <section role="dialog" className="panel form dialog">
        <header>
          <h2>批量移除或删除（{selectedAccounts.length} 个账号）</h2>
          <button
            type="button"
            aria-label="关闭"
            disabled={working}
            onClick={close}
          >
            <X />
          </button>
        </header>
        <fieldset disabled={working || busy}>
          <p>
            已选择 {selectedAccounts.length} 个账号。可选择仅从 T3 Code
            移除自定义实例（保留账号库），或从账号库彻底删除这些加密凭据。此操作不会删除历史聊天数据库。
          </p>
          {protectedDefaultCount > 0 && (
            <div className="tip">
              <CircleAlert />
              所选账号中包含 {protectedDefaultCount} 个关联 T3 默认槽位（codex /
              antigravity）的记录，默认槽位受保护不会被从 T3 删除。
            </div>
          )}
          {removableT3Count > 0 && (
            <label className="check-row">
              <input
                type="checkbox"
                checked={removeFromT3}
                onChange={(e) => setRemoveFromT3(e.target.checked)}
              />
              <span>
                彻底删除时同时从 T3 Code 移除 {removableT3Count} 个非默认实例（需先退出
                T3）
              </span>
            </label>
          )}
          {error && (
            <div className="warning" role="alert">
              {error}
            </div>
          )}
          <div className="actions">
            <button type="button" onClick={close}>
              取消
            </button>
            {removableT3Count > 0 && (
              <button
                type="button"
                onClick={() => void runDelete("t3_only")}
              >
                仅从 T3 移除
              </button>
            )}
            <button
              type="button"
              className="danger-solid"
              onClick={() => void runDelete("delete")}
            >
              {working ? "处理中…" : `彻底删除 (${selectedAccounts.length})`}
            </button>
          </div>
        </fieldset>
      </section>
    </div>
  );
}

type ExportFormat = "t3pack" | "cpa" | "sub2api" | "agy_json";

function ExportModal({
  accounts,
  initialSelectedIds,
  routes,
  t3Ids,
  hidden,
  busy,
  close,
  onDone,
}: {
  accounts: VaultAccount[];
  initialSelectedIds?: string[];
  routes: Routes | null;
  t3Ids: Set<string>;
  hidden: boolean;
  busy: boolean;
  close: () => void;
  onDone: (msg: string) => Promise<void>;
}) {
  const [format, setFormat] = useState<ExportFormat>("t3pack");
  const [selected, setSelected] = useState<string[]>(() =>
    initialSelectedIds && initialSelectedIds.length > 0
      ? initialSelectedIds
      : accounts.map((a) => a.id),
  );
  const [includeRoutes, setIncludeRoutes] = useState(true);
  const [routeScope, setRouteScope] = useState<"linked" | "all">("linked");
  const [disableT3, setDisableT3] = useState(false);
  const [passphrase, setPassphrase] = useState("");
  const [confirmPass, setConfirmPass] = useState("");
  const [outputPath, setOutputPath] = useState("");
  const [working, setWorking] = useState(false);
  const [error, setError] = useState("");
  useEscapeClose(!working && !busy, close);

  function toggle(id: string) {
    setSelected((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id],
    );
  }

  function changeFormat(next: ExportFormat) {
    setFormat(next);
    setOutputPath("");
    setError("");
  }

  async function pickOutput() {
    try {
      const stamp = new Date().toISOString().slice(0, 10).replace(/-/g, "");
      if (format === "cpa") {
        const picked = await invoke<string | null>("vault_pick_folder", {
          title: "选择 CPA (CLIProxyAPI) 导出目标文件夹",
        });
        if (picked) setOutputPath(picked);
        return;
      }
      const cfg =
        format === "t3pack"
          ? {
              defaultName: `t3-accounts-${stamp}.t3pack`,
              filter: "T3 账号迁移包 (*.t3pack)\0*.t3pack\0",
            }
          : format === "sub2api"
            ? {
                defaultName: `sub2api-accounts-${stamp}.json`,
                filter: "sub2api 导出文件 (*.json)\0*.json\0",
              }
            : {
                defaultName: `antigravity-accounts-${stamp}.json`,
                filter: "AGY JSON 列表 (*.json)\0*.json\0",
              };
      const picked = await invoke<string | null>("vault_pick_file", {
        mode: "save",
        defaultName: cfg.defaultName,
        filter: cfg.filter,
      });
      if (picked) setOutputPath(picked);
    } catch (e) {
      setError(String(e));
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (working || busy) return;
    if (!selected.length) {
      setError("请至少勾选一个要导出的账号");
      return;
    }
    if (format === "t3pack") {
      if (passphrase.length < 6) {
        setError("请设置至少 6 位迁移口令");
        return;
      }
      if (passphrase !== confirmPass) {
        setError("两次输入的迁移口令不一致");
        return;
      }
    }
    if (!outputPath.trim()) {
      setError(format === "cpa" ? "请选择导出目标文件夹" : "请选择导出文件路径");
      return;
    }
    setWorking(true);
    setError("");
    try {
      if (format === "t3pack") {
        const res = await invoke<{
          path: string;
          accountCount: number;
          routeCount: number;
          disabledT3Count: number;
        }>("vault_export_bundle", {
          accountIds: selected,
          includeRoutes,
          routeScope,
          disableExportedT3: disableT3,
          passphrase,
          outputPath: outputPath.trim(),
        });
        await onDone(
          `已加密导出 ${res.accountCount} 个账号` +
            (res.routeCount ? `与 ${res.routeCount} 条静态代理线路` : "") +
            (res.disabledT3Count
              ? `，并已停用本机 ${res.disabledT3Count} 个 T3 实例`
              : "") +
            `。`,
        );
      } else {
        const res = await invoke<{
          format: string;
          path: string;
          exportedCount: number;
          skippedCount: number;
          files: string[];
          disabledT3Count: number;
        }>("vault_export_external", {
          format,
          accountIds: selected,
          disableExportedT3: disableT3,
          outputPath: outputPath.trim(),
        });
        const label =
          format === "cpa"
            ? "CPA 独立文件"
            : format === "sub2api"
              ? "sub2api 批量 JSON"
              : "AGY Tool 列表";
        await onDone(
          `已按 ${label} 导出 ${res.exportedCount} 个账号` +
            (res.skippedCount ? `（跳过 ${res.skippedCount} 个不适用账号）` : "") +
            (res.disabledT3Count
              ? `，并已停用本机 ${res.disabledT3Count} 个 T3 实例`
              : "") +
            `。`,
        );
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setWorking(false);
    }
  }

  const hasT3Linked = accounts.some(
    (a) =>
      selected.includes(a.id) && a.t3InstanceId && t3Ids.has(a.t3InstanceId),
  );

  return (
    <div className="shade">
      <form
        role="dialog"
        className="panel form dialog wide-dialog"
        autoComplete="off"
        onSubmit={(e) => void submit(e)}
      >
        <header>
          <h2>导出账号凭据</h2>
          <button
            type="button"
            aria-label="关闭"
            disabled={working}
            onClick={close}
          >
            <X />
          </button>
        </header>
        <fieldset disabled={working || busy}>
          <label>
            导出格式
            <select
              value={format}
              onChange={(e) => changeFormat(e.target.value as ExportFormat)}
            >
              <option value="t3pack">
                加密迁移包 (.t3pack · 本工具跨机，含静态代理)
              </option>
              <option value="cpa">
                CPA (CLIProxyAPI) 目录（每号一个 .json 文件）
              </option>
              <option value="sub2api">
                sub2api 批量 JSON（单文件含 accounts[]）
              </option>
              <option value="agy_json">
                AGY Tool 列表 JSON（仅 AGY · email / refresh_token）
              </option>
            </select>
          </label>
          <div className="select-header">
            <span>
              选择要导出的账号（{selected.length}/{accounts.length}）
            </span>
            <button
              type="button"
              onClick={() =>
                setSelected(
                  selected.length === accounts.length
                    ? []
                    : accounts.map((a) => a.id),
                )
              }
            >
              {selected.length === accounts.length ? "取消全选" : "全选"}
            </button>
          </div>
          <div className="pick-list">
            {accounts.map((a, i) => {
              const rt = routes?.items.find((r) => r.key === a.routeKey);
              return (
                <label key={a.id} className="check-row">
                  <input
                    type="checkbox"
                    checked={selected.includes(a.id)}
                    onChange={() => toggle(a.id)}
                  />
                  <span>
                    <b>
                      {hidden
                        ? `${driverLabel(a.driver)} · ${String(i + 1).padStart(2, "0")}`
                        : a.name}
                    </b>
                    <small>
                      {" "}
                      · {driverLabel(a.driver)}
                      {a.routeKey
                        ? ` · ${rt ? routeName(rt) : `线路 ${a.routeKey}`}`
                        : ""}
                    </small>
                  </span>
                </label>
              );
            })}
          </div>

          {format === "t3pack" && (
            <>
              <label className="check-row">
                <input
                  type="checkbox"
                  checked={includeRoutes}
                  disabled={!routes?.items.length}
                  onChange={(e) => setIncludeRoutes(e.target.checked)}
                />
                <span>
                  同时导出静态代理配置（SOCKS5
                  线路与加密凭据，新电脑导入后自动重建）
                </span>
              </label>
              {includeRoutes && (routes?.items.length ?? 0) > 0 && (
                <label>
                  代理配置导出范围
                  <select
                    value={routeScope}
                    onChange={(e) =>
                      setRouteScope(e.target.value as "linked" | "all")
                    }
                  >
                    <option value="linked">仅导出所选账号绑定的线路</option>
                    <option value="all">导出本机全部静态代理线路</option>
                  </select>
                </label>
              )}
            </>
          )}

          {hasT3Linked && (
            <label className="check-row">
              <input
                type="checkbox"
                checked={disableT3}
                onChange={(e) => setDisableT3(e.target.checked)}
              />
              <span>
                导出后在本机停用对应 T3 实例（推荐：避免多端同时刷新 OAuth
                互踢，需先退出 T3）
              </span>
            </label>
          )}

          {format === "t3pack" ? (
            <div className="route-fields">
              <label>
                迁移加密口令（至少 6 位）
                <input
                  type="password"
                  autoComplete="new-password"
                  value={passphrase}
                  onChange={(e) => setPassphrase(e.target.value)}
                  required
                />
              </label>
              <label>
                确认口令
                <input
                  type="password"
                  autoComplete="new-password"
                  value={confirmPass}
                  onChange={(e) => setConfirmPass(e.target.value)}
                  required
                />
              </label>
            </div>
          ) : (
            <div className="tip">
              <CircleAlert />
              外部格式导出的是明文 OAuth 凭据，便于给 CPA / sub2api / AGY Tool
              直接使用，请妥善保管并勿上传至公开仓库。
            </div>
          )}

          <label>
            {format === "cpa"
              ? "导出目标文件夹（将按账号生成独立 .json 文件）"
              : "保存位置"}
            <div className="file-row">
              <input
                value={outputPath}
                onChange={(e) => setOutputPath(e.target.value)}
                placeholder={
                  format === "cpa"
                    ? "请选择 CPA auths 等目标文件夹"
                    : format === "t3pack"
                      ? "请选择 .t3pack 保存路径"
                      : "请选择 .json 保存路径"
                }
                required
              />
              <button type="button" onClick={() => void pickOutput()}>
                <FolderOpen />
                {format === "cpa" ? "选文件夹" : "浏览"}
              </button>
            </div>
          </label>

          {format === "t3pack" && (
            <p>
              使用 Scrypt + AES-256-GCM
              独立口令加密，不含旧电脑绝对路径，可安全拷贝至新电脑导入。
            </p>
          )}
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
              {working
                ? "导出中…"
                : format === "t3pack"
                  ? "加密导出"
                  : format === "cpa"
                    ? "导出 CPA 文件"
                    : format === "sub2api"
                      ? "导出 sub2api JSON"
                      : "导出 AGY 列表"}
            </button>
          </div>
        </fieldset>
      </form>
    </div>
  );
}

function ImportModal({
  busy,
  close,
  onDone,
}: {
  busy: boolean;
  close: () => void;
  onDone: (next: VaultState, msg: string) => Promise<void>;
}) {
  const [inputPath, setInputPath] = useState("");
  const [passphrase, setPassphrase] = useState("");
  const [preview, setPreview] = useState<BundlePreview | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const [importRoutes, setImportRoutes] = useState(true);
  const [conflictMode, setConflictMode] = useState<
    "skip" | "overwrite" | "copy"
  >("skip");
  const [syncToT3, setSyncToT3] = useState(false);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState("");
  useEscapeClose(!working && !busy, close);

  async function pickInput() {
    try {
      const picked = await invoke<string | null>("vault_pick_file", {
        mode: "open",
        defaultName: null,
        filter: "T3 账号迁移包 (*.t3pack)\0*.t3pack\0所有文件 (*.*)\0*.*\0",
      });
      if (picked) {
        setInputPath(picked);
        setPreview(null);
      }
    } catch (e) {
      setError(String(e));
    }
  }

  async function inspect(e: React.FormEvent) {
    e.preventDefault();
    if (working || busy) return;
    setWorking(true);
    setError("");
    try {
      const res = await invoke<BundlePreview>("vault_inspect_bundle", {
        inputPath: inputPath.trim(),
        passphrase,
      });
      setPreview(res);
      setSelected(res.accounts.map((a) => a.id));
      setImportRoutes(res.routes.length > 0);
    } catch (err) {
      setError(String(err));
    } finally {
      setWorking(false);
    }
  }

  async function doImport() {
    if (working || busy || !preview) return;
    setWorking(true);
    setError("");
    try {
      const res = await invoke<{
        importedAccounts: string[];
        skippedAccounts: string[];
        importedRoutes: number;
        syncedT3: number;
        syncWarning: string;
        vault: VaultState;
      }>("vault_import_bundle", {
        inputPath: inputPath.trim(),
        passphrase,
        importRoutes: importRoutes && preview.routes.length > 0,
        conflictMode,
        syncToT3,
        selectedIds: selected,
      });
      const parts = [
        `已导入 ${res.importedAccounts.length} 个账号`,
        res.skippedAccounts.length
          ? `跳过 ${res.skippedAccounts.length} 个冲突账号`
          : "",
        res.importedRoutes ? `合并 ${res.importedRoutes} 条静态线路` : "",
        res.syncedT3 ? `已同步 ${res.syncedT3} 个实例到 T3 Code` : "",
        res.syncWarning ? `（T3 同步提示：${res.syncWarning}）` : "",
      ].filter(Boolean);
      await onDone(res.vault, parts.join("，") + "。");
    } catch (err) {
      setError(String(err));
    } finally {
      setWorking(false);
    }
  }

  return (
    <div className="shade">
      <section role="dialog" className="panel form dialog wide-dialog">
        <header>
          <h2>导入加密迁移包（.t3pack）</h2>
          <button
            type="button"
            aria-label="关闭"
            disabled={working}
            onClick={close}
          >
            <X />
          </button>
        </header>
        {!preview ? (
          <form autoComplete="off" onSubmit={(e) => void inspect(e)}>
            <fieldset disabled={working || busy}>
              <label>
                迁移包文件
                <div className="file-row">
                  <input
                    value={inputPath}
                    onChange={(e) => setInputPath(e.target.value)}
                    placeholder="请选择 .t3pack 文件"
                    required
                  />
                  <button type="button" onClick={() => void pickInput()}>
                    <FolderOpen />
                    浏览
                  </button>
                </div>
              </label>
              <label>
                迁移口令
                <input
                  type="password"
                  autoComplete="off"
                  value={passphrase}
                  onChange={(e) => setPassphrase(e.target.value)}
                  required
                />
              </label>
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
                  {working ? "解密中…" : "解密并预览"}
                </button>
              </div>
            </fieldset>
          </form>
        ) : (
          <fieldset disabled={working || busy}>
            <div className="select-header">
              <span>
                包内账号（已选 {selected.length}/{preview.accounts.length}）
              </span>
              <button type="button" onClick={() => setPreview(null)}>
                重新选择文件
              </button>
            </div>
            <div className="pick-list">
              {preview.accounts.map((a) => (
                <label key={a.id} className="check-row">
                  <input
                    type="checkbox"
                    checked={selected.includes(a.id)}
                    onChange={() =>
                      setSelected((prev) =>
                        prev.includes(a.id)
                          ? prev.filter((x) => x !== a.id)
                          : [...prev, a.id],
                      )
                    }
                  />
                  <span>
                    <b>{a.name}</b>
                    <small>
                      {" "}
                      · {driverLabel(a.driver)} · {a.hint}
                      {a.conflict !== "none"
                        ? ` · 冲突（已有 ${a.existingName}）`
                        : ""}
                    </small>
                  </span>
                </label>
              ))}
            </div>

            {preview.routes.length > 0 && (
              <>
                <label className="check-row">
                  <input
                    type="checkbox"
                    checked={importRoutes}
                    onChange={(e) => setImportRoutes(e.target.checked)}
                  />
                  <span>
                    同时导入静态代理配置（共 {preview.routes.length}{" "}
                    条，端口冲突自动重映射至空闲端口）
                  </span>
                </label>
                <div className="pick-list compact-list">
                  {preview.routes.map((r) => (
                    <div key={r.key} className="route-preview-item">
                      <span>
                        {r.label ? `${r.label}（${r.key}）` : r.key} →{" "}
                        {r.mappedKey || "端口已满"}（{r.host}:{r.port}）
                      </span>
                      <small>
                        {r.conflict === "same_upstream"
                          ? "复用已有同出口"
                          : r.conflict === "port_taken"
                            ? `重映射到 ${r.localPort}`
                            : `端口 ${r.localPort}`}
                      </small>
                    </div>
                  ))}
                </div>
              </>
            )}

            <label>
              已有同名/同身份账号冲突策略
              <select
                value={conflictMode}
                onChange={(e) =>
                  setConflictMode(
                    e.target.value as "skip" | "overwrite" | "copy",
                  )
                }
              >
                <option value="skip">跳过冲突账号（保留本机原有）</option>
                <option value="overwrite">覆盖已有账号凭据</option>
                <option value="copy">另存为新副本</option>
              </select>
            </label>

            <label className="check-row">
              <input
                type="checkbox"
                checked={syncToT3}
                onChange={(e) => setSyncToT3(e.target.checked)}
              />
              <span>导入后自动同步添加到本机 T3 Code（需先完全退出 T3）</span>
            </label>

            {error && (
              <div className="warning" role="alert">
                {error}
              </div>
            )}
            <div className="actions">
              <button type="button" onClick={close}>
                取消
              </button>
              <button
                type="button"
                className="primary"
                disabled={
                  selected.length === 0 &&
                  !(importRoutes && preview.routes.length > 0)
                }
                onClick={() => void doImport()}
              >
                <Check />
                {working ? "导入中…" : "确认导入"}
              </button>
            </div>
          </fieldset>
        )}
      </section>
    </div>
  );
}

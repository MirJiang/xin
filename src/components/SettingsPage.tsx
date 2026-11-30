import { useEffect, useState } from "react";
import {
  Bot,
  Copy,
  FolderOpen,
  Info,
  Keyboard,
  Monitor,
  Moon,
  RefreshCw,
  ShieldCheck,
  SlidersHorizontal,
  Sun,
  X,
} from "lucide-react";
import { api } from "../api";
import type { McpStatus } from "../api";
import { useApp } from "../store";
import { useUpdate } from "../update";
import { THEME_MODES, setThemeMode, useThemeState } from "../theme";
import LocalAgents from "./LocalAgents";
import ProjectPanel from "./ProjectPanel";
import McpPanel from "./McpPanel";
import { copyText } from "../clipboard";

type SecKey = "general" | "agents" | "projects" | "keys" | "mcp" | "about";

type UpdateLast = { ok: boolean; version: string; error: string | null; time: string };

const SECTIONS: { key: SecKey; label: string; icon: typeof SlidersHorizontal }[] = [
  { key: "general", label: "常规", icon: SlidersHorizontal },
  { key: "agents", label: "本地 Agent", icon: Bot },
  { key: "projects", label: "项目", icon: FolderOpen },
  { key: "keys", label: "快捷键", icon: Keyboard },
  { key: "mcp", label: "MCP 权限", icon: ShieldCheck },
  { key: "about", label: "关于", icon: Info },
];

/** 快捷键表：分组的「标签 + 组合键」 */
const SHORTCUTS: { title: string; items: [string, string[]][] }[] = [
  {
    title: "全局",
    items: [
      ["定位搜索框", ["Ctrl", "P"]],
      ["执行搜索", ["Enter"]],
      ["清空搜索 / 关闭浮层", ["Esc"]],
      ["菜单上下移动", ["↑", "↓"]],
      ["菜单选中", ["Enter"]],
      ["打开右键菜单", ["右键"]],
    ],
  },
  {
    title: "页面树",
    items: [
      ["移动页面 / 文件夹", ["拖动"]],
      ["多选页面", ["侧栏", "多选"]],
    ],
  },
  {
    title: "文档编辑",
    items: [
      ["插入命令（/ 菜单）", ["/"]],
      ["粗体", ["Ctrl", "B"]],
      ["斜体", ["Ctrl", "I"]],
      ["撤销", ["Ctrl", "Z"]],
      ["重做", ["Ctrl", "Shift", "Z"]],
    ],
  },
];

export default function SettingsPage({ onWorkspace }: { onWorkspace: () => void }) {
  const { config, ws, wsDefault, wsMissing, set } = useApp();
  const settingsSec = useApp((s) => s.settingsSec);
  const [msg, setMsg] = useState("");
  const [sec, setSec] = useState<SecKey>((settingsSec as SecKey) || "general");
  const theme = useThemeState();
  const [busy, setBusy] = useState<string | null>(null);
  const [appInfo, setAppInfo] = useState<{ version: string; build: string } | null>(null);
  const [lastUpdate, setLastUpdate] = useState<UpdateLast | null>(null);
  /** MCP 版本诊断：暂存副本 / 安装目录 / 运行中的进程 */
  const [mcp, setMcp] = useState<McpStatus | null>(null);
  const [updMsg, setUpdMsg] = useState("");
  const [updErr, setUpdErr] = useState(false);
  const [checking, setChecking] = useState(false);
  /** 自动检查/弹窗共用的状态：这里只用于「有新版本」提示 */
  const updInfo = useUpdate((s) => s.info);

  useEffect(() => {
    // app_paths 会顺带刷新暂存副本；先等它完成，mcp_status 才读得到最新 marker。
    api
      .appPaths()
      .then((p) => {
        setAppInfo({ version: p.version, build: p.build });
        return api.mcpStatus();
      })
      .then(setMcp)
      .catch(() => {});
    api.updateLastResult().then(setLastUpdate).catch(() => {});
  }, []);

  // 每次切到「关于」都重新看一眼：运行中的 MCP 可能在别处重连过。
  useEffect(() => {
    if (sec === "about") api.mcpStatus().then(setMcp).catch(() => {});
  }, [sec]);

  const close = () => set({ view: "editor", settingsSec: null });

  const requestClose = close;

  useEffect(() => {
    if (settingsSec) setSec(settingsSec as SecKey);
  }, [settingsSec]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") requestClose();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  });

  const flash = (text: string) => {
    setMsg(text);
    window.setTimeout(() => setMsg(""), 1800);
  };

  /** 手动检查：有新版本就打开左下角同一个更新弹窗，否则只提示已是最新 */
  const checkUpdate = async () => {
    setChecking(true);
    setUpdMsg("");
    setUpdErr(false);
    try {
      const info = await useUpdate.getState().check();
      if (info.available) useUpdate.getState().openDialog();
      else setUpdMsg(`已是最新版本（${info.current}）`);
    } catch (e) {
      setUpdErr(true);
      setUpdMsg(String(e));
    } finally {
      setChecking(false);
    }
  };

  const label = SECTIONS.find((s) => s.key === sec)!.label;
  const currentWs = config?.workspace ?? ws ?? wsDefault;

  const pickWorkspace = async () => {
    setBusy("ws");
    try {
      const dir = await api.vaultPick();
      if (!dir) return;
      await api.workspaceOpen(dir);
      const cur = useApp.getState().config;
      set({
        config: cur ? { ...cur, workspace: dir } : cur,
        wsMissing: null,
        view: "editor",
      });
      onWorkspace();
    } catch (e) {
      flash(`无法打开系统目录选择：${e}`);
    } finally {
      setBusy(null);
    }
  };

  const copyPath = async () => {
    flash((await copyText(currentWs)) ? "路径已复制" : "复制失败，请手动选中路径");
  };

  const rebuildExtCache = async () => {
    setBusy("extcache");
    try {
      const n = await api.extTextRebuild();
      flash(`已清空 ${n} 条外部文件缓存，下次搜索会自动重建`);
    } catch (e) {
      flash(String(e));
    } finally {
      setBusy(null);
    }
  };

  const general = (
    <>
      {wsMissing && (
        <div className="set-warn">
          原来的工作区不存在了：<code>{wsMissing}</code>
          <br />
          请重新选择一个本地目录。
        </div>
      )}

      <section className="set-card">
        <div className="set-card-head">
          <span>工作区</span>
        </div>
        <div className="set-row">
          <div className="set-path-display" title={currentWs}>
            {currentWs}
          </div>
          <button className="btn-primary" onClick={() => void pickWorkspace()} disabled={busy === "ws"}>
            <FolderOpen size={13} />
            {busy === "ws" ? "选择中…" : "选择目录"}
          </button>
          <button className="btn-ghost" onClick={copyPath} title="复制当前工作区路径">
            <Copy size={13} />
            复制
          </button>
        </div>
      </section>

      <section className="set-card">
        <div className="set-card-head">
          <span>外观</span>
        </div>
        <div className="set-row theme-row">
          <span className="set-label">主题</span>
          <div className="seg settings-seg theme-seg">
            {THEME_MODES.map((t) => (
              <button
                key={t.mode}
                className={"seg-btn" + (theme.mode === t.mode ? " on" : "")}
                onClick={() => setThemeMode(t.mode)}
              >
                {t.mode === "light" ? (
                  <Sun size={13} />
                ) : t.mode === "dark" ? (
                  <Moon size={13} />
                ) : (
                  <Monitor size={13} />
                )}
                {t.label}
              </button>
            ))}
          </div>
        </div>
      </section>

      <section className="set-card">
        <div className="set-card-head">
          <span>数据</span>
        </div>
        <div className="set-row">
          <button className="btn-ghost" onClick={rebuildExtCache} disabled={busy === "extcache"}>
            <RefreshCw size={13} />
            {busy === "extcache" ? "清理中…" : "清空外部文件搜索缓存"}
          </button>
        </div>
        <p className="set-note">
          页面搜索直接读 Markdown，没有索引需要重建；这里只清理文本类外部文件抽取的搜索文本
          （PDF/Office 目前不参与全文搜索）。下次搜索会按需重新抽取。
        </p>
      </section>
    </>
  );

  const keys = (
    <>
      {SHORTCUTS.map((g) => (
        <section className="set-card" key={g.title}>
          <div className="set-card-head">
            <span>{g.title}</span>
          </div>
          <div className="kbd-list">
            {g.items.map(([name, combo]) => (
              <div key={name}>
                <span>{name}</span>
                {combo.map((k) => (
                  <kbd className="kbd" key={k}>
                    {k}
                  </kbd>
                ))}
              </div>
            ))}
          </div>
        </section>
      ))}
    </>
  );

  const mcpVersionText = (b: McpStatus["staged"] | undefined) => {
    if (!b) return "…";
    if (b.version) return b.version;
    if (b.source === "missing") return "未找到";
    return b.error ? `未知（${b.error}）` : "未知";
  };
  const mcpRunningText = () => {
    if (!mcp) return "…";
    if (!mcp.running.length) return "未运行";
    const list = mcp.running
      .map((r) => `${r.version ?? "未知"}（pid ${r.pid ?? "?"}）`)
      .join("、");
    return `${mcp.running.length} 个进程：${list}`;
  };
  const mcpSkew = !!mcp?.staged.version && !!appInfo && mcp.staged.version !== appInfo.version;

  const about = (
    <>
      <section className="set-card">
        <div className="set-card-head">
          <span>版本</span>
        </div>
        <div className="kv-list">
          <div>
            <span>Xin</span>
            <b>{appInfo?.version ?? "0.1.0"}</b>
          </div>
          <div>
            <span>构建</span>
            <b>{appInfo?.build ?? "dev"}</b>
          </div>
          <div>
            <span>许可</span>
            <b>MIT（自有代码）</b>
          </div>
          <div>
            <span>技术栈</span>
            <b>Tauri 2 · React · BlockNote</b>
          </div>
        </div>
      </section>
      <section className="set-card">
        <div className="set-card-head">
          <span>MCP 服务</span>
          <span className="set-card-hint">独立进程 · 更新后新会话生效</span>
        </div>
        <div className="kv-list">
          <div>
            <span>暂存副本</span>
            <b>{mcpVersionText(mcp?.staged)}</b>
          </div>
          <div>
            <span>安装目录</span>
            <b>{mcpVersionText(mcp?.installed)}</b>
          </div>
          <div>
            <span>运行中</span>
            <b>{mcpRunningText()}</b>
          </div>
        </div>
        <p className="set-note">
          {mcp?.note ?? "正在读取 MCP 版本…"}
        </p>
        {mcpSkew && (
          <p className="set-note err">
            暂存副本 {mcp?.staged.version} 与主程序 {appInfo?.version} 不一致：重启 Xin 会自动刷新。
          </p>
        )}
      </section>
      <section className="set-card">
        <div className="set-card-head">
          <span>更新</span>
          <span className="set-card-hint">签名更新 · Windows 便携版</span>
        </div>
        <div className="set-row">
          <button className="btn-ghost" disabled={checking} onClick={() => void checkUpdate()}>
            <RefreshCw size={13} />
            {checking ? "检查中…" : "检查更新"}
          </button>
          {updInfo?.available && (
            <button className="btn-primary" onClick={() => useUpdate.getState().openDialog()}>
              查看更新 {updInfo.latest}
            </button>
          )}
        </div>
        {updInfo?.available && (
          <p className="set-note">
            有可用新版本 {updInfo.latest}（{(updInfo.size / 1024 / 1024).toFixed(1)} MB）：
            左下角的「有新版本」按钮里有更新内容、下载与重启安装。
          </p>
        )}
        {updMsg && <p className={"set-note" + (updErr ? " err" : "")}>{updMsg}</p>}
        {lastUpdate && !lastUpdate.ok && (
          <p className="set-note err">
            上次更新 {lastUpdate.version} 失败：{lastUpdate.error ?? "未知错误"}（已回滚到旧版本）
          </p>
        )}
        <p className="set-note">
          更新源与签名公钥由构建配置（XIN_UPDATE_ENDPOINT / XIN_UPDATE_PUBKEY）。
          安装目录需可写；Program Files 等受保护目录请用安装器更新。
        </p>
      </section>
      <section className="set-card">
        <div className="set-card-head">
          <span>当前工作区</span>
        </div>
        <code className="set-path">{ws ?? "（未打开）"}</code>
      </section>
    </>
  );

  return (
    <div className="settings-page" aria-label="设置">
      <aside className="set-nav">
        <div className="set-nav-head">设置</div>
        {SECTIONS.map((s) => (
          <button
            key={s.key}
            className={"set-nav-item" + (sec === s.key ? " on" : "")}
            onClick={() => setSec(s.key)}
          >
            <s.icon size={15} />
            <span>{s.label}</span>
          </button>
        ))}
        <div className="set-nav-foot">本地数据 · 不上云</div>
      </aside>

      <section className="set-pane">
        <header className="set-head">
          <div className="set-head-text">
            <h2>{label}</h2>
          </div>
          <button className="icon-btn" title="关闭（Esc）" onClick={requestClose}>
            <X size={16} />
          </button>
        </header>

        <div className="set-body">
          {sec === "general" && general}
          {sec === "agents" && <LocalAgents />}
          {sec === "projects" && <ProjectPanel />}
          {sec === "keys" && keys}
          {sec === "mcp" && <McpPanel />}
          {sec === "about" && about}
        </div>

      </section>

      {msg && <div className="set-toast">{msg}</div>}
    </div>
  );
}

import { useEffect, useState } from "react";
import {
  Copy,
  Eye,
  EyeOff,
  Info,
  Monitor,
  Moon,
  RefreshCw,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Sun,
  X,
} from "lucide-react";
import { api } from "../api";
import type { Config } from "../api";
import { useApp } from "../store";
import { THEME_MODES, setThemeMode, useThemeState } from "../theme";
import McpPanel from "./McpPanel";

type SecKey = "general" | "ai" | "mcp" | "about";

const SECTIONS: {
  key: SecKey;
  label: string;
  title: string;
  desc: string;
  icon: typeof SlidersHorizontal;
}[] = [
  { key: "general", label: "常规", title: "常规", desc: "工作区位置、界面主题和搜索快捷键。", icon: SlidersHorizontal },
  { key: "ai", label: "AI 助手", title: "AI 助手", desc: "接入 OpenAI 兼容服务（含 DeepSeek）或本机 Ollama。", icon: Sparkles },
  { key: "mcp", label: "MCP 权限", title: "MCP 权限", desc: "给外部 agent 开放的读写范围，以及写入审批队列。", icon: ShieldCheck },
 { key: "about", label: "关于", title: "关于 Xin", desc: "本地优先的单用户笔记与任务工具。", icon: Info },
];

export default function SettingsModal({ onWorkspace }: { onWorkspace: () => void }) {
  const { config, ws, wsDefault, wsMissing, set } = useApp();
  const [cfg, setCfg] = useState<Config | null>(config);
  const [wsPath, setWsPath] = useState(config?.workspace ?? wsDefault);
  const [msg, setMsg] = useState("");
  const [models, setModels] = useState<string[]>([]);
  const [sec, setSec] = useState<SecKey>("general");
  const theme = useThemeState();
  const [showKey, setShowKey] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);

  const close = () => set({ settingsOpen: false });

  // AI 分区有未保存改动时，Esc / 点遮罩不直接关（免得手输的 key 白丢）
  const dirtyNow = !!cfg && !!config && JSON.stringify(cfg.ai) !== JSON.stringify(config.ai);
  const requestClose = () => {
    if (sec === "ai" && dirtyNow) {
      flash("有未保存的改动，先保存或还原");
      return;
    }
    close();
  };

  useEffect(() => {
    setCfg(config);
    setWsPath(config?.workspace ?? wsDefault);
  }, [config, wsDefault]);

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

  if (!cfg) return null;
  const ai = cfg.ai;
  const dirty = dirtyNow;
  const patchAi = (p: Partial<typeof ai>) => setCfg({ ...cfg, ai: { ...ai, ...p } });
  const meta = SECTIONS.find((s) => s.key === sec)!;

  const saveAi = async () => {
    await api.aiSettingsSet(ai);
    set({ config: { ...cfg, workspace: wsPath } });
    flash("已保存");
  };

  const revertAi = () => {
    if (config) setCfg({ ...cfg, ai: config.ai });
  };

  const openWs = async () => {
    await api.workspaceOpen(wsPath);
    set({ config: { ...cfg, workspace: wsPath }, wsMissing: null, settingsOpen: false });
    onWorkspace();
  };

  const copyPath = async () => {
    const text = ws ?? wsPath;
    try {
      await navigator.clipboard.writeText(text);
      flash("路径已复制");
    } catch {
      flash("复制失败，请手动选中路径");
    }
  };

  const reindex = async () => {
    setBusy("reindex");
    try {
      await api.searchReindex();
      flash("搜索索引已重建");
    } catch (e) {
      flash(String(e));
    } finally {
      setBusy(null);
    }
  };

  const fetchModels = async () => {
    setBusy("models");
    try {
      const list = await api.aiModels();
      setModels(list);
      flash(`拉取到 ${list.length} 个模型`);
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
          已停止自动新建（避免以为数据丢了）。请在下面指定目录后点「打开 / 创建」。
        </div>
      )}

      <section className="set-card">
        <div className="set-card-head">
          <span>工作区</span>
          <span className="set-card-hint">页面存成 .md，索引在 .app/</span>
        </div>
        <div className="set-row">
          <input
            className="set-input"
            value={wsPath}
            spellCheck={false}
            onChange={(e) => setWsPath(e.target.value)}
            aria-label="工作区目录"
          />
          <button className="btn-primary" onClick={openWs}>
            打开 / 创建
          </button>
          <button className="btn-ghost" onClick={copyPath} title="复制当前工作区路径">
            <Copy size={13} />
            复制
          </button>
        </div>
        <p className="set-note">换目录等于换一个工作区，不会搬动旧数据。</p>
      </section>

      <section className="set-card">
        <div className="set-card-head">
          <span>外观</span>
          <span className="set-card-hint">只影响本机显示</span>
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
        <p className="set-note">
          浅色是近白底 + 白纸面板，深色是中性灰，不是纯黑。跟随系统会跟着 Windows 的深浅色实时切换。
界面不用强调色，选中态走墨色，靠层级不靠颜色。
        </p>
      </section>

      <section className="set-card">
        <div className="set-card-head">
          <span>搜索</span>
          <span className="set-card-hint">输入框留空时是提示，不是可点的文字</span>
        </div>
        <div className="kbd-list">
          <div>
            <span>聚焦搜索框</span>
            <kbd className="kbd">Ctrl</kbd>
            <kbd className="kbd">P</kbd>
          </div>
          <div>
            <span>搜索</span>
            <kbd className="kbd">Enter</kbd>
          </div>
          <div>
            <span>清空并退出搜索</span>
            <kbd className="kbd">Esc</kbd>
          </div>
        </div>
      </section>

      <section className="set-card">
        <div className="set-card-head">
          <span>数据</span>
          <span className="set-card-hint">搜索索引坏了就重建一次</span>
        </div>
        <div className="set-row">
          <button className="btn-ghost" onClick={reindex} disabled={busy === "reindex"}>
            <RefreshCw size={13} />
            {busy === "reindex" ? "重建中…" : "重建搜索索引"}
          </button>
        </div>
      </section>
    </>
  );

  const aiSec = (
    <>
      <section className="set-card">
        <div className="set-card-head">
          <span>服务</span>
        </div>
        <div className="seg settings-seg">
          <button
            className={"seg-btn" + (ai.provider === "openai" ? " on" : "")}
            onClick={() => patchAi({ provider: "openai" })}
          >
            OpenAI 兼容 / DeepSeek
          </button>
          <button
            className={"seg-btn" + (ai.provider === "ollama" ? " on" : "")}
            onClick={() => patchAi({ provider: "ollama" })}
          >
            Ollama 本地
          </button>
        </div>
      </section>

      <section className="set-card">
        <div className="set-card-head">
          <span>模型</span>
        </div>
        <div className="set-row">
          <input
            className="set-input"
            value={ai.model}
            spellCheck={false}
            placeholder={ai.provider === "ollama" ? "llama3.1" : "deepseek-chat"}
            onChange={(e) => patchAi({ model: e.target.value })}
            aria-label="模型"
          />
          <button className="btn-ghost" onClick={fetchModels} disabled={busy === "models"}>
            <RefreshCw size={13} />
            {busy === "models" ? "拉取中…" : "拉取模型"}
          </button>
        </div>
        {models.length > 0 && (
          <div className="model-chips">
            {models.slice(0, 24).map((m) => (
              <button
                key={m}
                className={"tb-chip" + (m === ai.model ? " on" : "")}
                onClick={() => patchAi({ model: m })}
              >
                {m}
              </button>
            ))}
          </div>
        )}
      </section>

      <section className="set-card">
        <div className="set-card-head">
          <span>连接</span>
        </div>
        {ai.provider === "openai" ? (
          <>
            <label className="set-field">
              <span>Base URL</span>
              <input
                value={ai.base_url}
                spellCheck={false}
                placeholder="https://api.deepseek.com/v1"
                onChange={(e) => patchAi({ base_url: e.target.value })}
              />
            </label>
            <label className="set-field">
              <span>API Key</span>
              <div className="set-inline">
                <input
                  type={showKey ? "text" : "password"}
                  value={ai.api_key}
                  spellCheck={false}
                  placeholder="sk-…"
                  onChange={(e) => patchAi({ api_key: e.target.value })}
                />
                <button
                  className="icon-btn"
                  title={showKey ? "隐藏" : "显示"}
                  onClick={() => setShowKey((v) => !v)}
                >
                  {showKey ? <EyeOff size={14} /> : <Eye size={14} />}
                </button>
              </div>
            </label>
            <p className="set-note">Key 只写在本机配置文件里，不会上传。</p>
          </>
        ) : (
          <label className="set-field">
            <span>Ollama URL</span>
            <input
              value={ai.ollama_url}
              spellCheck={false}
              placeholder="http://127.0.0.1:11434"
              onChange={(e) => patchAi({ ollama_url: e.target.value })}
            />
          </label>
        )}
      </section>
    </>
  );

  const about = (
    <>
      <section className="set-card">
        <div className="set-card-head">
          <span>版本</span>
        </div>
        <div className="kv-list">
          <div>
            <span>Xin</span>
            <b>0.1.0</b>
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
          <span>当前工作区</span>
        </div>
        <code className="set-path">{ws ?? "（未打开）"}</code>
        <p className="set-note">
          本地优先、单用户、离线可用。不联网也能写；AI 与 Git 同步要用时才会连。
        </p>
      </section>
    </>
  );

  return (
    <div className="modal-mask" onClick={requestClose}>
      <div className="settings" onClick={(e) => e.stopPropagation()} role="dialog" aria-modal="true">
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
              <h2>{meta.title}</h2>
              <p>{meta.desc}</p>
            </div>
            <button className="icon-btn" title="关闭（Esc）" onClick={requestClose}>
              <X size={16} />
            </button>
          </header>

          <div className="set-body">
            {sec === "general" && general}
            {sec === "ai" && aiSec}
            {sec === "mcp" && <McpPanel />}
           {sec === "about" && about}
          </div>

          {sec === "ai" && (
            <footer className="set-foot">
              <span className="set-foot-hint">{dirty ? "有未保存的改动" : "改动已保存到本机"}</span>
              <button className="btn-ghost" onClick={revertAi} disabled={!dirty}>
                还原
              </button>
              <button className="btn-primary" onClick={saveAi} disabled={!dirty}>
                保存
              </button>
            </footer>
          )}
        </section>

        {msg && <div className="set-toast">{msg}</div>}
      </div>
    </div>
  );
}

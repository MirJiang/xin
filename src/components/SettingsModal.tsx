import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { api } from "../api";
import type { Config } from "../api";
import { useApp } from "../store";

export default function SettingsModal({ onWorkspace }: { onWorkspace: () => void }) {
  const { config, wsDefault, set } = useApp();
  const [cfg, setCfg] = useState<Config | null>(config);
  const [wsPath, setWsPath] = useState(config?.workspace ?? wsDefault);
  const [msg, setMsg] = useState("");

  useEffect(() => {
    setCfg(config);
    setWsPath(config?.workspace ?? wsDefault);
  }, [config, wsDefault]);

  if (!cfg) return null;
  const ai = cfg.ai;
  const patchAi = (p: Partial<typeof ai>) => setCfg({ ...cfg, ai: { ...ai, ...p } });

  const save = async () => {
    await api.aiSettingsSet(ai);
    set({ config: { ...cfg, workspace: wsPath } });
    setMsg("AI 设置已保存");
    window.setTimeout(() => setMsg(""), 1500);
  };

  const openWs = async () => {
    await api.workspaceOpen(wsPath);
    set({ config: { ...cfg, workspace: wsPath } });
    onWorkspace();
    setMsg("工作区已切换");
    window.setTimeout(() => setMsg(""), 1500);
  };

  return (
    <div className="modal-mask" onClick={() => set({ settingsOpen: false })}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <span>设置</span>
          <button className="icon-btn" onClick={() => set({ settingsOpen: false })}>
            <X size={15} />
          </button>
        </div>
        <div className="modal-body">
          <label className="field">
            <span>工作区目录</span>
            <div className="field-row">
              <input value={wsPath} onChange={(e) => setWsPath(e.target.value)} />
              <button onClick={openWs}>打开/创建</button>
            </div>
          </label>
          <label className="field">
            <span>AI provider</span>
            <select value={ai.provider} onChange={(e) => patchAi({ provider: e.target.value })}>
              <option value="openai">OpenAI 兼容 / DeepSeek</option>
              <option value="ollama">Ollama 本地</option>
            </select>
          </label>
          <label className="field">
            <span>模型</span>
            <input value={ai.model} onChange={(e) => patchAi({ model: e.target.value })} />
          </label>
          {ai.provider === "openai" ? (
            <>
              <label className="field">
                <span>Base URL</span>
                <input value={ai.base_url} onChange={(e) => patchAi({ base_url: e.target.value })} />
              </label>
              <label className="field">
                <span>API Key</span>
                <input type="password" value={ai.api_key} onChange={(e) => patchAi({ api_key: e.target.value })} />
              </label>
            </>
          ) : (
            <label className="field">
              <span>Ollama URL</span>
              <input value={ai.ollama_url} onChange={(e) => patchAi({ ollama_url: e.target.value })} />
            </label>
          )}
          <div className="modal-foot">
            <span className="modal-msg">{msg}</span>
            <button className="primary" onClick={save}>
              保存 AI 设置
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
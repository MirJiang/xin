export type AgentTone = { bg: string; fg: string };

const TONES: Record<string, AgentTone> = {
  claude: { bg: "#F7EDE7", fg: "#C15F3C" },
  opencode: { bg: "#EAF0F4", fg: "#385463" },
  codex: { bg: "#E7F4F1", fg: "#0F766E" },
  gemini: { bg: "#E9F0FE", fg: "#2563EB" },
  cursor: { bg: "#EFECFB", fg: "#6D5BD0" },
  qwen: { bg: "#EDEEFF", fg: "#4F46E5" },
  aider: { bg: "#F2F2F0", fg: "#57534E" },
  dsh: { bg: "#EAF2FF", fg: "#2563EB" },
};

export function agentTone(kind: string): AgentTone {
  return TONES[kind] ?? { bg: "var(--field)", fg: "var(--ink-soft)" };
}

export function agentMark(kind: string): string {
  switch (kind) {
    case "claude":
      return "C";
    case "opencode":
      return "O";
    case "codex":
      return "X";
    case "gemini":
      return "G";
    case "cursor":
      return "⌖";
    case "qwen":
      return "Q";
    case "aider":
      return "A";
    case "dsh":
      return "D";
    default:
      return "AI";
  }
}

export function agentTagline(kind: string): string {  switch (kind) {
    case "claude":
      return "长任务 · 工具调用";
    case "opencode":
      return "开源 · 多模型";
    case "codex":
      return "OpenAI · 代码执行";
    case "gemini":
      return "Google · 长上下文";
    case "cursor":
      return "编辑器 agent";
    case "qwen":
      return "通义 · 代码";
    case "aider":
      return "终端结对编程";
    case "dsh":
      return "DeepSeek Harness";
    default:
      return "本机 CLI";
  }
}

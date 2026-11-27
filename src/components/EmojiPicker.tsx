import { useState } from "react";

const EMOJIS = [
  "📄", "📝", "📌", "📚", "🗂", "🗃", "📊", "📈", "📉", "📋",
  "🧭", "💡", "🎯", "✅", "🚀", "🧪", "🔖", "🌱", "🌿", "🍀",
  "⚙️", "🔧", "🔨", "🛠", "💻", "🖥", "⌨️", "🧠", "🔍", "🔎",
  "🏠", "🏢", "📅", "⏰", "⏳", "💰", "🎨", "🎬", "🎵", "☕",
  "❤️", "⭐", "🔥", "⚡", "🌈", "🍎", "🐱", "🐶", "🌙", "☀️",
];

/** Emoji picker for page icons: preset grid + free-form input (AppFlowy keeps a fixed set too). */
export default function EmojiPicker({
  icon,
  anchor,
  onPick,
  onClose,
}: {
  icon: string | null;
  anchor: { x: number; y: number };
  onPick: (emoji: string | null) => void;
  onClose: () => void;
}) {
  const [custom, setCustom] = useState("");
  const [wide, setWide] = useState(false);
  return (
    <>
      <div className="emoji-mask" onClick={onClose} />
      <div className={"emoji-pop" + (wide ? " wide" : "")} style={{ left: anchor.x, top: anchor.y }}>
        <div className="emoji-grid">
          {EMOJIS.map((e) => (
            <button key={e} className="emoji-cell" onClick={() => onPick(e)} title={e}>
              {e}
            </button>
          ))}
        </div>
        <div className="emoji-custom">
          <input
            placeholder="或输入任意字符/emoji"
            value={custom}
            maxLength={8}
            onChange={(e) => setCustom(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && custom.trim() && onPick(custom.trim())}
          />
          <button
            className="emoji-ok"
            disabled={!custom.trim()}
            onClick={() => onPick(custom.trim())}
          >
            用这个
          </button>
        </div>
        <div className="emoji-foot">
          <button
            className="emoji-more"
            onClick={() => setWide((w) => !w)}
            title="显示更多候选（同一批 emoji 换行展示）"
          >
            {wide ? "收起" : "更多"}
          </button>
          <button className="emoji-remove" onClick={() => onPick(null)}>
            移除图标{icon ? `（当前 ${icon}）` : ""}
          </button>
        </div>
      </div>
    </>
  );
}
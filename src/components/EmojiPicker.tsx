import { useState } from "react";

const EMOJIS = ["📄", "📝", "📌", "📚", "🗂", "🧭", "💡", "🎯", "✅", "🚀", "🧪", "🔖", "🌱", "⚙️"];

/** Small emoji picker for page icons (AppFlowy shows a page icon before the title). */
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
  const [hover, setHover] = useState<string | null>(null);
  return (
    <>
      <div className="emoji-mask" onClick={onClose} />
      <div className="emoji-pop" style={{ left: anchor.x, top: anchor.y }}>
        <div className="emoji-grid">
          {EMOJIS.map((e) => (
            <button
              key={e}
              className={"emoji-cell" + (hover === e ? " on" : "")}
              onMouseEnter={() => setHover(e)}
              onClick={() => onPick(e)}
            >
              {e}
            </button>
          ))}
        </div>
        <button className="emoji-remove" onClick={() => onPick(null)}>
          移除图标{icon ? `（当前 ${icon}）` : ""}
        </button>
      </div>
    </>
  );
}
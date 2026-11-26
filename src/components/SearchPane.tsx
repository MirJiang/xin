import { Search } from "lucide-react";
import { useApp } from "../store";

export default function SearchPane({ onOpen }: { onOpen: (id: number) => void }) {
  const { query, results } = useApp();
  return (
    <div className="search-pane">
      <div className="search-head">
        <Search size={16} />
        <span>
          「{query}」的搜索结果 · {results.length} 条
        </span>
      </div>
      {results.length === 0 && <div className="pane-empty">没有命中。换个词试试（支持中文 substring）。</div>}
      {results.map((h) => (
        <button key={h.id} className="hit" onClick={() => onOpen(h.id)}>
          <span className="hit-title">{h.title}</span>
          <span className="hit-snippet">{h.snippet}</span>
        </button>
      ))}
    </div>
  );
}
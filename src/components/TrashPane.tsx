import { useEffect, useState } from "react";
import { RotateCcw, Trash2, FileText, Table2 } from "lucide-react";
import { api } from "../api";
import type { TrashItem } from "../api";
import { confirmDialog } from "../confirm";

function when(ts: number) {
  if (!ts) return "";
  const d = new Date(ts * 1000);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")} ${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** Trash view (AppFlowy: sidebar footer "回收站" opens a trash plugin page). */
export default function TrashPane({ onChanged }: { onChanged: () => void }) {
  const [items, setItems] = useState<TrashItem[]>([]);
  const [busy, setBusy] = useState(false);

  const load = async () => setItems(await api.trashList());
  useEffect(() => {
    load();
  }, []);

  const restore = async (it: TrashItem) => {
    setBusy(true);
    await api.trashRestore(it.kind, it.id);
    await load();
    onChanged();
    setBusy(false);
  };

  const purge = async (it: TrashItem) => {
    if (!(await confirmDialog(`彻底删除「${it.title}」？不可恢复。`))) return;
    setBusy(true);
    await api.trashPurge(it.kind, it.id);
    await load();
    onChanged();
    setBusy(false);
  };

  return (
    <div className="trash-pane">
      <div className="trash-head">
        <Trash2 size={16} />
        <span>回收站 · {items.length} 项</span>
      </div>
      {items.length === 0 && <div className="pane-empty">回收站是空的。</div>}
      {items.map((it) => (
        <div key={it.kind + it.id} className="trash-item">
          <span className="trash-ico">
            {it.kind === "page" ? <FileText size={15} /> : <Table2 size={15} />}
          </span>
          <span className="trash-main">
            <span className="trash-title">{it.title}</span>
            <span className="trash-sub">
              {it.kind === "page" ? "页面" : "数据库"} · 删除于 {when(it.deleted_at)}
            </span>
          </span>
          <button className="small" disabled={busy} onClick={() => restore(it)}>
            <RotateCcw size={13} /> 还原
          </button>
          <button className="small danger" disabled={busy} onClick={() => purge(it)}>
            <Trash2 size={13} /> 彻底删除
          </button>
        </div>
      ))}
    </div>
  );
}
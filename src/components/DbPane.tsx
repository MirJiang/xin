import { useCallback, useEffect, useState } from "react";
import { Plus, Table2, KanbanSquare, Trash2 } from "lucide-react";
import { api } from "../api";
import type { Database, DbField, DbRow, FieldType } from "../api";
import { useApp } from "../store";
import GridView from "./GridView";
import BoardView from "./BoardView";

export default function DbPane({ id }: { id: number }) {
  const { set, selViewId } = useApp();
  const [db, setDb] = useState<Database | null>(null);
  const [rows, setRows] = useState<DbRow[]>([]);

  const load = useCallback(async () => {
    const r = await api.dbLoad(id);
    setDb(r.database);
    setRows(r.rows);
  }, [id]);

  useEffect(() => {
    load();
  }, [load]);

  if (!db) return <div className="pane-empty">加载中…</div>;

  const view = db.views.find((v) => v.id === selViewId) ?? db.views[0];
  const isBoard = view?.type === "board";

  const patch = async (rowId: number, fieldId: number, value: unknown) => {
    const row = rows.find((r) => r.id === rowId);
    if (!row) return;
    const data = { ...row.data, [String(fieldId)]: value };
    setRows((rs) => rs.map((r) => (r.id === rowId ? { ...r, data } : r)));
    await api.rowUpdate(rowId, data);
  };

  const addRow = async (data?: Record<string, unknown>) => {
    const r = await api.rowCreate(id, data ?? {});
    setRows((rs) => [...rs, r]);
  };

  const addField = async (name: string, ty: FieldType, options?: string[]) => {
    await api.fieldCreate(
      id,
      name,
      ty,
      options && options.length
        ? {
            options: options.map((n, i) => ({
              id: "opt" + i + "-" + Math.random().toString(36).slice(2, 7),
              name: n,
              color: ["#4f46e5", "#16a34a", "#f59e0b", "#dc2626", "#0ea5e9", "#64748b"][i % 6],
            })),
          }
        : undefined,
    );
    await load();
  };

  const deleteField = async (fieldId: number) => {
    if (!window.confirm("删除该字段？此列数据将不再显示。")) return;
    await api.fieldDelete(fieldId);
    await load();
  };

  const setName = async (name: string) => {
    if (!name.trim() || name === db.name) return;
    const d = await api.dbRename(id, name.trim());
    setDb({ ...db, name: d.name });
    set({ dbs: useApp.getState().dbs.map((x) => (x.id === id ? { ...x, name: d.name } : x)) });
  };

  const deleteDb = async () => {
    if (!window.confirm(`删除数据库「${db.name}」及其全部行？`)) return;
    await api.dbDelete(id);
    const s = useApp.getState();
    s.set({ selDb: null, dbs: s.dbs.filter((x) => x.id !== id) });
  };

  return (
    <div className="editor-wrap">
      <div className="editor-head">
        <div className="db-head-left">
          <span className="db-ico">{isBoard ? <KanbanSquare size={16} /> : <Table2 size={16} />}</span>
          <input
            className="db-title"
            defaultValue={db.name}
            key={db.name}
            onBlur={(e) => setName(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
          />
          <span className="muted small">{rows.length} 行 · {db.fields.length} 字段</span>
        </div>
        <div className="editor-meta">
          <div className="view-tabs">
            {db.views.map((v) => (
              <button
                key={v.id}
                className={"view-tab" + (v.id === view?.id ? " on" : "")}
                onClick={() => set({ selViewId: v.id })}
              >
                {v.type === "board" ? <KanbanSquare size={14} /> : <Table2 size={14} />}
                {v.name}
              </button>
            ))}
          </div>
          <button className="icon-btn" title="新建行" onClick={() => addRow()}>
            <Plus size={16} />
          </button>
          <button className="icon-btn" title="删除数据库" onClick={deleteDb}>
            <Trash2 size={15} />
          </button>
        </div>
      </div>
      <div className="db-body">
        {isBoard ? (
          <BoardView
            fields={db.fields}
            rows={rows}
            groupFieldId={view?.config?.groupBy ?? null}
            onPatch={patch}
            onAddRow={addRow}
            onOpenRow={() => {}}
          />
        ) : (
          <GridView
            fields={db.fields}
            rows={rows}
            onPatch={patch}
            onAddRow={() => addRow()}
            onAddField={addField}
            onDeleteField={deleteField}
          />
        )}
      </div>
    </div>
  );
}

export type { DbField };
import { useCallback, useEffect, useMemo, useState } from "react";
import { Plus, Table2, KanbanSquare, CalendarDays, Trash2 } from "lucide-react";
import { api } from "../api";
import type { Database, DbField, DbRow, FieldType } from "../api";
import { useApp } from "../store";
import GridView from "./GridView";
import BoardView from "./BoardView";
import CalendarView from "./CalendarView";
import DbToolbar, { type FilterSpec, type SortSpec } from "./DbToolbar";
import Dropdown from "./Dropdown";

function matchFilter(v: unknown, op: string, value?: string): boolean {
  const s = Array.isArray(v) ? v.join(",") : v == null ? "" : String(v);
  const needle = (value ?? "").trim();
  switch (op) {
    case "contains":
      return needle === "" || s.toLowerCase().includes(needle.toLowerCase());
    case "not_contains":
      return !s.toLowerCase().includes(needle.toLowerCase());
    case "is":
      return s === needle;
    case "is_not":
      return s !== needle;
    case "empty":
      return s === "";
    case "not_empty":
      return s !== "";
    default:
      return true;
  }
}

function cmp(a: unknown, b: unknown): number {
  if (a == null && b == null) return 0;
  if (a == null) return 1;
  if (b == null) return -1;
  if (typeof a === "number" && typeof b === "number") return a - b;
  if (typeof a === "boolean" && typeof b === "boolean") return Number(a) - Number(b);
  return String(a).localeCompare(String(b), "zh-Hans-CN");
}

export default function DbPane({ id }: { id: number }) {
  const { set, selViewId } = useApp();
  const [db, setDb] = useState<Database | null>(null);
  const [rows, setRows] = useState<DbRow[]>([]);
  const [hidden, setHidden] = useState<Set<number>>(new Set());
  const [sort, setSort] = useState<SortSpec | null>(null);
  const [filters, setFilters] = useState<FilterSpec[]>([]);
  const [rowHeight, setRowHeight] = useState<"compact" | "normal" | "tall">("normal");
  const [colWidths, setColWidths] = useState<Record<string, number>>({});
  const [addingField, setAddingField] = useState(false);

  const load = useCallback(async () => {
    const r = await api.dbLoad(id);
    setDb(r.database);
    setRows(r.rows);
  }, [id]);

  useEffect(() => {
    load();
  }, [load]);

  const view = db?.views.find((v) => v.id === selViewId) ?? db?.views[0];
  const isBoard = view?.type === "board";
  const isCalendar = view?.type === "calendar";

  // sort / filters / widths come from view.config so each view keeps its own
  useEffect(() => {
    const c = view?.config;
    const s = c?.sort;
    setSort(s && typeof s.fieldId === "number" ? { fieldId: s.fieldId, desc: !!s.desc } : null);
    setFilters(Array.isArray(c?.filters) ? (c!.filters as FilterSpec[]) : []);
    setRowHeight((c?.rowHeight as "compact" | "normal" | "tall") ?? "normal");
    setColWidths(c?.colWidths ?? {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view?.id]);

  const saveViewConfig = async (patch: Record<string, unknown>) => {
    if (!view) return;
    await api.viewUpdate(view.id, undefined, { ...(view.config ?? {}), ...patch });
    await load();
  };

  const persistSort = async (s: SortSpec | null) => {
    setSort(s);
    await saveViewConfig({ sort: s ? { fieldId: s.fieldId, desc: s.desc } : null });
  };

  const persistFilters = async (f: FilterSpec[]) => {
    setFilters(f);
    await saveViewConfig({ filters: f });
  };

  // hooks must run before any early return
  const visibleFields = useMemo(
    () => (db ? db.fields.filter((f) => !hidden.has(f.id)) : []),
    [db, hidden],
  );
  const sortedRows = useMemo(() => {
    let out = rows;
    if (filters.length) {
      out = out.filter((r) => filters.every((f) => matchFilter(r.data[String(f.fieldId)], f.op, f.value)));
    }
    if (!sort) return out;
    const key = String(sort.fieldId);
    const arr = [...out].sort((a, b) => cmp(a.data[key], b.data[key]));
    return sort.desc ? arr.reverse() : arr;
  }, [rows, sort, filters]);

  if (!db) return <div className="pane-empty">加载中…</div>;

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

  const renameField = async (fieldId: number, name: string) => {
    await api.fieldUpdate(fieldId, name, undefined);
    await load();
  };

  const moveField = async (fieldId: number, delta: number) => {
    await api.fieldMove(fieldId, delta);
    await load();
  };

  const reorder = async (ids: number[]) => {
    setRows((rs) => ids.map((id) => rs.find((r) => r.id === id)).filter(Boolean) as DbRow[]);
    const next = await api.rowsReorder(id, ids);
    setRows(next);
  };

  const groupBy = async (fieldId: number) => {
    if (!view) return;
    await api.viewUpdate(view.id, undefined, { ...(view.config ?? {}), groupBy: fieldId });
    await load();
  };

  const deleteDb = async () => {
    if (!window.confirm(`把数据库「${db.name}」移到回收站？（可在回收站还原）`)) return;
    await api.dbDelete(id);
    const s = useApp.getState();
    s.set({ selDb: null, dbs: s.dbs.filter((x) => x.id !== id) });
  };

  return (
    <div className="editor-wrap">
      <div className="editor-head">
        <div className="db-head-left">
          <span className="db-ico">
            {isBoard ? <KanbanSquare size={16} /> : isCalendar ? <CalendarDays size={16} /> : <Table2 size={16} />}
          </span>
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
                {v.type === "board" ? (
                  <KanbanSquare size={14} />
                ) : v.type === "calendar" ? (
                  <CalendarDays size={14} />
                ) : (
                  <Table2 size={14} />
                )}
                {v.name}
              </button>
            ))}
            <Dropdown
              label="新建视图"
              trigger={<Plus size={14} />}
              items={[
                {
                  key: "grid",
                  label: "表格视图",
                  onSelect: async () => {
                    await api.viewCreate(id, "表格 " + (db.views.length + 1), "grid");
                    await load();
                  },
                },
                {
                  key: "board",
                  label: "看板视图",
                  onSelect: async () => {
                    await api.viewCreate(id, "看板 " + (db.views.length + 1), "board");
                    await load();
                  },
                },
                {
                  key: "calendar",
                  label: "日历视图",
                  onSelect: async () => {
                    await api.viewCreate(id, "日历 " + (db.views.length + 1), "calendar");
                    await load();
                  },
                },
              ]}
            />
          </div>
          <button className="icon-btn" title="新建行" onClick={() => addRow()}>
            <Plus size={16} />
          </button>
          <button className="icon-btn" title="删除数据库" onClick={deleteDb}>
            <Trash2 size={15} />
          </button>
        </div>
      </div>
      <DbToolbar
        fields={db.fields}
        view={view}
        hidden={hidden}
        sort={sort}
        filters={filters}
        rowHeight={rowHeight}
        onToggleField={(fid) =>
          setHidden((h) => {
            const n = new Set(h);
            if (n.has(fid)) n.delete(fid);
            else n.add(fid);
            return n;
          })
        }
        onRenameField={renameField}
        onMoveField={moveField}
        onSort={persistSort}
        onFilters={persistFilters}
        onGroupBy={groupBy}
        onAddField={() => setAddingField(true)}
        onRowHeight={async (h) => {
          setRowHeight(h);
          await saveViewConfig({ rowHeight: h });
        }}
        onRenameView={async (name) => {
          if (!view) return;
          await api.viewUpdate(view.id, name, undefined);
          await load();
        }}
        onDeleteView={async () => {
          if (!view) return;
          if (!window.confirm(`删除视图「${view.name}」？`)) return;
          try {
            await api.viewDelete(view.id);
            set({ selViewId: null });
            await load();
          } catch (e) {
            window.alert(String(e));
          }
        }}
      />
      <div className="db-body">
        {isCalendar ? (
          <CalendarView
            fields={db.fields}
            rows={rows}
            dateFieldId={view?.config?.dateField ?? null}
            mode={view?.config?.calendarMode === "week" ? "week" : "month"}
            onPatch={patch}
            onAddRow={addRow}
            onReorder={(ids) => setRows((rs) => ids.map((i) => rs.find((r) => r.id === i)).filter(Boolean) as DbRow[])}
            onModeChange={async (m) => {
              if (!view) return;
              await api.viewUpdate(view.id, undefined, { ...(view.config ?? {}), calendarMode: m });
              await load();
            }}
            onPickDateField={async (fid) => {
              if (!view) return;
              await api.viewUpdate(view.id, undefined, { ...(view.config ?? {}), dateField: fid });
              await load();
            }}
          />
        ) : isBoard ? (
          <BoardView
            fields={visibleFields}
            rows={sortedRows}
            groupFieldId={view?.config?.groupBy ?? null}
            onPatch={patch}
            onAddRow={addRow}
            onOpenRow={() => {}}
            onReorder={reorder}
          />
        ) : (
          <GridView
            fields={visibleFields}
            rows={sortedRows}
            rowHeight={rowHeight}
            colWidths={colWidths}
            onResizeColumn={(fid, w) => {
              const next = { ...colWidths, [String(fid)]: w };
              setColWidths(next);
              void saveViewConfig({ colWidths: next });
            }}
            onPatch={patch}
            onAddRow={() => addRow()}
            onAddField={addField}
            onDeleteField={deleteField}
            forceAdding={addingField}
            onAddingDone={() => setAddingField(false)}
          />
        )}
      </div>
    </div>
  );
}

export type { DbField };
import { useCallback, useEffect, useMemo, useState } from "react";
import { CalendarDays, Copy, Eraser, KanbanSquare, Plus, Star, Table2, Trash2 } from "lucide-react";
import { api } from "../api";
import type { Database, DbField, DbRow, FieldType } from "../api";
import { useApp } from "../store";
import GridView from "./GridView";
import BoardView from "./BoardView";
import CalendarView from "./CalendarView";
import DbToolbar, { type FilterSpec, type SortSpec } from "./DbToolbar";
import Dropdown from "./Dropdown";
import { alertDialog, confirmDialog, promptDialog } from "../confirm";
import { ctxSep, openContextMenu, type CtxEntry } from "../contextmenu";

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
  const [frozen, setFrozen] = useState(0);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [addingField, setAddingField] = useState(false);

  const load = useCallback(async () => {
    const r = await api.dbLoad(id);
    setDb(r.database);
    setRows(r.rows);
  }, [id]);

  useEffect(() => {
    load();
  }, [load]);

  const toggleFav = async () => {
    if (!db) return;
    await api.dbSetFavorite(db.id, !db.favorite);
    await load();
  };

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
    setFrozen(typeof c?.frozen === "number" ? c.frozen : 0);
    setSelected(new Set());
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
    if (!(await confirmDialog("删除该字段？此列数据将不再显示。"))) return;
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

  const bulkDelete = async () => {
    const ids = [...selected];
    if (ids.length === 0) return;
    if (!(await confirmDialog(`删除选中的 ${ids.length} 行？`))) return;
    await api.rowsDelete(ids);
    setSelected(new Set());
    await load();
  };

  const bulkSet = async () => {
    const ids = [...selected];
    if (ids.length === 0) return;
    const fieldName = await promptDialog(
      `把选中 ${ids.length} 行的哪个字段设为？\n可用字段：${db?.fields.map((f) => f.name).join(" / ")}`,
      db?.fields[0]?.name ?? "",
    );
    const f = db?.fields.find((x) => x.name === fieldName?.trim());
    if (!f) return;
    let value: unknown = (await promptDialog(`「${f.name}」的新值（单选字段填选项名/空值填 -）`, "")) ?? "";
    if (value === "-" || value === "") value = null;
    else if (f.type === "checkbox") value = value === "true" || value === "1";
    else if (f.type === "number") value = Number(value);
    else if (f.type === "select") {
      const opt = (f.config.options ?? []).find((o) => o.name === value || o.id === value);
      value = opt ? opt.id : null;
    }
    await api.rowsPatch(ids, { [String(f.id)]: value });
    setSelected(new Set());
    await load();
  };

  const groupBy = async (fieldId: number) => {
    if (!view) return;
    await api.viewUpdate(view.id, undefined, { ...(view.config ?? {}), groupBy: fieldId });
    await load();
  };

  const deleteDb = async () => {
    if (!(await confirmDialog(`删除数据库「${db.name}」？其所有行与视图一并删除，不可恢复。`))) return;
    await api.dbDelete(id);
    const s = useApp.getState();
    s.set({ selDb: null, dbs: s.dbs.filter((x) => x.id !== id) });
  };

  // ---------- right-click menu for a row / card ----------

  const rowMenu = (row: DbRow, kind: "grid" | "board"): CtxEntry[] => {
    const duplicate = async () => {
      await api.rowCreate(id, row.data);
      await load();
    };
    const insertBelow = async () => {
      await api.rowCreate(id, {});
      await load();
    };
    const insertAbove = async () => {
      const fresh = await api.rowCreate(id, {});
      const ids = rows.map((x) => x.id);
      const at = ids.indexOf(row.id);
      const next = [...ids.slice(0, at), fresh.id, ...ids.slice(at)];
      setRows(await api.rowsReorder(id, next));
    };
    const clear = async () => {
      if (!(await confirmDialog("清空该行所有字段？"))) return;
      const patch: Record<string, unknown> = {};
      for (const f of db.fields) patch[String(f.id)] = null;
      await api.rowsPatch([row.id], patch);
      await load();
    };
    const remove = async () => {
      if (!(await confirmDialog(kind === "board" ? "删除该卡片？不可恢复。" : "删除该行？不可恢复。"))) return;
      await api.rowDelete(row.id);
      setRows((rs) => rs.filter((r) => r.id !== row.id));
      await load();
    };
    const title = String(
      row.data[String((db.fields.find((f) => f.type === "text") ?? db.fields[0])?.id)] ?? "",
    ).trim();
    const noun = kind === "board" ? "卡片" : "此行";
    return [
      {
        key: "dup",
        label: title ? `复制「${title}」` : `复制${noun}`,
        icon: <Copy size={13} />,
        onSelect: duplicate,
      },
      ...(kind === "grid"
        ? ([
            { key: "ins-above", label: "在上方插入空行", icon: <Plus size={13} />, onSelect: insertAbove },
            { key: "ins-below", label: "在下方插入空行", icon: <Plus size={13} />, onSelect: insertBelow },
          ] as CtxEntry[])
        : []),
      ctxSep,
      { key: "clear", label: kind === "board" ? "清空卡片" : "清空此行", icon: <Eraser size={13} />, onSelect: clear },
      {
        key: "del",
        label: kind === "board" ? "删除卡片" : "删除此行",
        icon: <Trash2 size={13} />,
        danger: true,
        onSelect: remove,
      },
    ];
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
          <button
            className={"icon-btn" + (db.favorite ? " on" : "")}
            title={db.favorite ? "取消收藏" : "收藏"}
            onClick={() => void toggleFav()}
          >
            <Star size={16} fill={db.favorite ? "currentColor" : "none"} />
          </button>
          <button className="icon-btn" title="新建行" onClick={() => addRow()}>
            <Plus size={16} />
          </button>
          <button className="icon-btn" title="删除数据库" onClick={deleteDb}>
            <Trash2 size={15} />
          </button>
        </div>
      </div>
      {selected.size > 0 && (
        <div className="bulk-bar">
          <span>已选 {selected.size} 行</span>
          <button className="small" onClick={bulkSet}>
            批量设置字段
          </button>
          <button className="small danger" onClick={bulkDelete}>
            批量删除
          </button>
          <button className="small" onClick={() => setSelected(new Set())}>
            取消选择
          </button>
        </div>
      )}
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
        frozen={frozen}
        onFreeze={async (n) => {
          setFrozen(n);
          await saveViewConfig({ frozen: n });
        }}
        onConvertField={async (fid, ty) => {
          if (!db) return;
          const f = db.fields.find((x) => x.id === fid);
          if (!f || f.type === ty) return;
          if (
            !(await confirmDialog(
              `把字段「${f.name}」从 ${f.type} 转成 ${ty}？\n可转换的值会保留，不能转换的会清空（如文本转数字遇到非数字）。`,
            ))
          )
            return;
          try {
            await api.fieldConvert(fid, ty as FieldType);
            await load();
          } catch (e) {
            await alertDialog(String(e));
          }
        }}
        onRenameView={async (name) => {
          if (!view) return;
          await api.viewUpdate(view.id, name, undefined);
          await load();
        }}
        onDeleteView={async () => {
          if (!view) return;
          if (!(await confirmDialog(`删除视图「${view.name}」？`))) return;
          try {
            await api.viewDelete(view.id);
            set({ selViewId: null });
            await load();
          } catch (e) {
            await alertDialog(String(e));
          }
        }}
        onExport={async (format) => {
          if (!db) return;
          try {
            const r = await api.dbExport(db.id, format);
            await alertDialog(`已导出 ${r.rows} 行到：\n${r.path}`);
          } catch (e) {
            if (String(e).includes("已取消")) return;
            await alertDialog(String(e));
          }
        }}
      />
      <div className="db-body">
        {isCalendar ? (
          <CalendarView
            fields={db.fields}
            rows={rows}
            dateFieldId={view?.config?.dateField ?? null}
            endFieldId={view?.config?.endField ?? null}
            mode={view?.config?.calendarMode === "week" ? "week" : "month"}
            weekStart={view?.config?.weekStart === 0 ? 0 : 1}
            onPatch={patch}
            onAddRow={addRow}
            onRepeat={async (rowId, rule) => {
              const row = rows.find((r) => r.id === rowId);
              if (!row) return;
              const data = { ...row.data } as Record<string, unknown>;
              if (rule) data.__repeat = rule;
              else delete data.__repeat;
              setRows((rs) => rs.map((r) => (r.id === rowId ? { ...r, data } : r)));
              await api.rowUpdate(rowId, data);
            }}
            onWeekStartChange={async (n) => {
              if (!view) return;
              await api.viewUpdate(view.id, undefined, { ...(view.config ?? {}), weekStart: n });
              await load();
            }}
            onPickEndField={async (fid) => {
              if (!view) return;
              await api.viewUpdate(view.id, undefined, { ...(view.config ?? {}), endField: fid });
              await load();
            }}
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
            onCardContext={(row, e) => openContextMenu(e, rowMenu(row, "board"))}
          />
        ) : (
          <GridView
            fields={visibleFields}
            rows={sortedRows}
            rowHeight={rowHeight}
            colWidths={colWidths}
            frozen={frozen}
            selected={selected}
            onSelect={setSelected}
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
            onRowContext={(row, e) => openContextMenu(e, rowMenu(row, "grid"))}
            onDeleteRow={async (rowId) => {
              await api.rowDelete(rowId);
              await load();
            }}
          />
        )}
      </div>
    </div>
  );
}

export type { DbField };
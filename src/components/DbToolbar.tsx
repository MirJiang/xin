import { useEffect, useRef, useState } from "react";
import { ArrowDownAZ, ArrowUpAZ, Check, ChevronLeft, ChevronRight, Columns3, ListFilter, Settings2 } from "lucide-react";
import type { DbField, DbView } from "../api";
import { typeMeta } from "./GridView";

export interface SortSpec {
  fieldId: number;
  desc: boolean;
}

/** Database view toolbar (AppFlowy: fields / sort / group controls above the view). */
export default function DbToolbar({
  fields,
  views,
  view,
  hidden,
  sort,
  onToggleField,
  onRenameField,
  onMoveField,
  onSort,
  onGroupBy,
  onAddField,
}: {
  fields: DbField[];
  views: DbView[];
  view: DbView | undefined;
  hidden: Set<number>;
  sort: SortSpec | null;
  onToggleField: (id: number) => void;
  onRenameField: (id: number, name: string) => void;
  onMoveField: (id: number, delta: number) => void;
  onSort: (s: SortSpec | null) => void;
  onGroupBy: (fieldId: number) => void;
  onAddField: () => void;
}) {
  const [open, setOpen] = useState<"fields" | "sort" | "group" | null>(null);
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDoc = (e: MouseEvent) => {
      if (box.current && !box.current.contains(e.target as Node)) setOpen(null);
    };
    document.addEventListener("mousedown", onDoc);
    return () => document.removeEventListener("mousedown", onDoc);
  }, [open]);

  const selectFields = fields.filter((f) => f.type === "select" || f.type === "multi_select");
  const sortField = sort ? fields.find((f) => f.id === sort.fieldId) : null;

  return (
    <div className="db-toolbar" ref={box}>
      <div className="tb-group">
        <button
          className={"tb-btn" + (open === "fields" ? " on" : "")}
          onClick={() => setOpen(open === "fields" ? null : "fields")}
        >
          <Columns3 size={14} /> 字段
        </button>
        <button
          className={"tb-btn" + (open === "sort" ? " on" : "")}
          onClick={() => setOpen(open === "sort" ? null : "sort")}
        >
          <ListFilter size={14} /> 排序{sortField ? ` · ${sortField.name}${sort?.desc ? " ↓" : " ↑"}` : ""}
        </button>
        {view?.type === "board" && (
          <button
            className={"tb-btn" + (open === "group" ? " on" : "")}
            onClick={() => setOpen(open === "group" ? null : "group")}
          >
            <Settings2 size={14} /> 分组
          </button>
        )}
      </div>

      {open === "fields" && (
        <div className="tb-pop">
          {fields.map((f) => (
            <div key={f.id} className="tb-row">
              <label className="tb-check">
                <input
                  type="checkbox"
                  checked={!hidden.has(f.id)}
                  onChange={() => onToggleField(f.id)}
                />
                <span className="tb-fname">
                  {typeMeta(f.type).icon}
                  {f.name}
                </span>
              </label>
              <button
                className="tb-link"
                onClick={() => {
                  const next = window.prompt("字段名", f.name);
                  if (next && next.trim()) onRenameField(f.id, next.trim());
                }}
              >
                重命名
              </button>
              <span className="tb-sort-actions">
                <button className="tb-icon" title="左移" onClick={() => onMoveField(f.id, -1)}>
                  <ChevronLeft size={13} />
                </button>
                <button className="tb-icon" title="右移" onClick={() => onMoveField(f.id, 1)}>
                  <ChevronRight size={13} />
                </button>
              </span>
            </div>
          ))}
          <button className="tb-add" onClick={onAddField}>
            ＋ 新建字段
          </button>
        </div>
      )}

      {open === "sort" && (
        <div className="tb-pop">
          {sort && (
            <button
              className="tb-row tb-clear"
              onClick={() => {
                onSort(null);
                setOpen(null);
              }}
            >
              清除排序
            </button>
          )}
          {fields.map((f) => (
            <div key={f.id} className="tb-row">
              <span className="tb-fname">
                {typeMeta(f.type).icon}
                {f.name}
              </span>
              <span className="tb-sort-actions">
                <button
                  className={"tb-icon" + (sort?.fieldId === f.id && !sort.desc ? " on" : "")}
                  title="升序"
                  onClick={() => {
                    onSort({ fieldId: f.id, desc: false });
                    setOpen(null);
                  }}
                >
                  <ArrowUpAZ size={14} />
                </button>
                <button
                  className={"tb-icon" + (sort?.fieldId === f.id && sort.desc ? " on" : "")}
                  title="降序"
                  onClick={() => {
                    onSort({ fieldId: f.id, desc: true });
                    setOpen(null);
                  }}
                >
                  <ArrowDownAZ size={14} />
                </button>
              </span>
            </div>
          ))}
        </div>
      )}

      {open === "group" && (
        <div className="tb-pop">
          {selectFields.length === 0 && <div className="tb-row muted">需要一个单选/多选字段才能分组</div>}
          {selectFields.map((f) => (
            <button
              key={f.id}
              className="tb-row tb-choice"
              onClick={() => {
                onGroupBy(f.id);
                setOpen(null);
              }}
            >
              <span className="tb-fname">
                {typeMeta(f.type).icon}
                {f.name}
              </span>
              {view?.config?.groupBy === f.id && <Check size={14} className="tb-ok" />}
            </button>
          ))}
          <div className="tb-hint">视图：{views.map((v) => v.name).join(" / ")}</div>
        </div>
      )}
    </div>
  );
}
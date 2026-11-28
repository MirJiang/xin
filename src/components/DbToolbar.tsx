import { useEffect, useRef, useState } from "react";
import {
  ArrowDownAZ,
  ArrowUpAZ,
  Check,
  ChevronLeft,
  ChevronRight,
  Columns3,
  Download,
  Filter,
  ListFilter,
  Settings2,
  Trash2,
} from "lucide-react";
import type { DbField, DbView } from "../api";
import { promptDialog } from "../confirm";
import { typeMeta } from "./GridView";

export interface SortSpec {
  fieldId: number;
  desc: boolean;
}

export type FilterOp = "contains" | "not_contains" | "is" | "is_not" | "empty" | "not_empty";
export interface FilterSpec {
  fieldId: number;
  op: FilterOp;
  value?: string;
}

export const FILTER_LABEL: Record<FilterOp, string> = {
  contains: "包含",
  not_contains: "不包含",
  is: "等于",
  is_not: "不等于",
  empty: "为空",
  not_empty: "不为空",
};

/** Database view toolbar (AppFlowy: fields / sort / filter / group controls above the view). */
export default function DbToolbar({
  fields,
  view,
  hidden,
  sort,
  filters,
  rowHeight,
  onToggleField,
  onRenameField,
  onMoveField,
  onSort,
  onFilters,
  onGroupBy,
  onAddField,
  onRowHeight,
  frozen,
  onFreeze,
  onConvertField,
  onRenameView,
  onDeleteView,
  onExport,
}: {
  fields: DbField[];
  view: DbView | undefined;
  hidden: Set<number>;
  sort: SortSpec | null;
  filters: FilterSpec[];
  rowHeight: "compact" | "normal" | "tall";
  onToggleField: (id: number) => void;
  onRenameField: (id: number, name: string) => void;
  onMoveField: (id: number, delta: number) => void;
  onSort: (s: SortSpec | null) => void;
  onFilters: (f: FilterSpec[]) => void;
  onGroupBy: (fieldId: number) => void;
  onAddField: () => void;
  onRowHeight: (h: "compact" | "normal" | "tall") => void;
  frozen: number;
  onFreeze: (n: number) => void;
  onConvertField: (fieldId: number, ty: string) => void;
  onRenameView: (name: string) => void;
  onDeleteView: () => void;
  onExport: (format: "csv" | "json") => void;
}) {
  const [open, setOpen] = useState<"fields" | "sort" | "filter" | "group" | "view" | "export" | null>(null);
  const [draft, setDraft] = useState<FilterSpec | null>(null);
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
        <button
          className={"tb-btn" + (filters.length ? " on" : "") + (open === "filter" ? " on" : "")}
          onClick={() => setOpen(open === "filter" ? null : "filter")}
        >
          <Filter size={14} /> 筛选{filters.length ? ` · ${filters.length}` : ""}
        </button>
        {view?.type === "board" && (
          <button
            className={"tb-btn" + (open === "group" ? " on" : "")}
            onClick={() => setOpen(open === "group" ? null : "group")}
          >
            <Settings2 size={14} /> 分组
          </button>
        )}
        <button
          className={"tb-btn" + (open === "view" ? " on" : "")}
          onClick={() => setOpen(open === "view" ? null : "view")}
        >
          视图：{view?.name ?? "—"}
        </button>
        <button
          className={"tb-btn" + (open === "export" ? " on" : "")}
          title="把整库导出为 CSV / JSON（不改动原数据）"
          onClick={() => setOpen(open === "export" ? null : "export")}
        >
          <Download size={14} /> 导出
        </button>
      </div>

      {open === "export" && (
        <div className="tb-pop">
          <button
            className="tb-row tb-clear"
            onClick={() => {
              setOpen(null);
              onExport("csv");
            }}
          >
            导出 CSV（Excel 可打开，含 BOM）
          </button>
          <button
            className="tb-row tb-clear"
            onClick={() => {
              setOpen(null);
              onExport("json");
            }}
          >
            导出 JSON（保留字段类型）
          </button>
        </div>
      )}

      {open === "fields" && (
        <div className="tb-pop">
          {fields.map((f) => (
            <div key={f.id} className="tb-row">
              <label className="tb-check">
                <input type="checkbox" checked={!hidden.has(f.id)} onChange={() => onToggleField(f.id)} />
                <span className="tb-fname">
                  {typeMeta(f.type).icon}
                  {f.name}
                </span>
              </label>
              <button
                className="tb-link"
                onClick={async () => {
                  const next = await promptDialog("字段名", f.name);
                  if (next && next.trim()) onRenameField(f.id, next.trim());
                }}
              >
                重命名
              </button>
              <span className="tb-sort-actions">
                <button
                  className="tb-icon"
                  title="转换类型"
                  onClick={async () => {
                    const ty = await promptDialog(
                      `把「${f.name}」转成什么类型？\n可选：text / number / select / multi_select / date / checkbox / url`,
                      f.type,
                    );
                    if (ty && ty.trim() && ty.trim() !== f.type) onConvertField(f.id, ty.trim());
                  }}
                >
                  ⇄
                </button>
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
          <div className="tb-hint">行高 / 冻结列：</div>
          <div className="tb-row tb-heights">
            {(["compact", "normal", "tall"] as const).map((h) => (
              <button
                key={h}
                className={"tb-chip" + (rowHeight === h ? " on" : "")}
                onClick={() => onRowHeight(h)}
              >
                {h === "compact" ? "紧凑" : h === "normal" ? "标准" : "宽松"}
              </button>
            ))}
          </div>
          <div className="tb-row tb-heights">
            {[0, 1, 2].map((n) => (
              <button
                key={n}
                className={"tb-chip" + (frozen === n ? " on" : "")}
                title="冻结前 N 个字段列（横向滚动时固定）"
                onClick={() => onFreeze(n)}
              >
                {n === 0 ? "不冻结" : `冻结 ${n} 列`}
              </button>
            ))}
          </div>
        </div>
      )}

      {open === "sort" && (
        <div className="tb-pop">
          {sort && (
            <button className="tb-row tb-clear" onClick={() => onSort(null)}>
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
                  onClick={() => onSort({ fieldId: f.id, desc: false })}
                >
                  <ArrowUpAZ size={14} />
                </button>
                <button
                  className={"tb-icon" + (sort?.fieldId === f.id && sort.desc ? " on" : "")}
                  title="降序"
                  onClick={() => onSort({ fieldId: f.id, desc: true })}
                >
                  <ArrowDownAZ size={14} />
                </button>
              </span>
            </div>
          ))}
        </div>
      )}

      {open === "filter" && (
        <div className="tb-pop wide">
          {filters.map((flt, i) => {
            const f = fields.find((x) => x.id === flt.fieldId);
            return (
              <div key={i} className="tb-row">
                <span className="tb-fname">
                  {f ? typeMeta(f.type).icon : null}
                  {f?.name ?? "?"} {FILTER_LABEL[flt.op]}
                  {flt.value ? `「${flt.value}」` : ""}
                </span>
                <button
                  className="tb-icon"
                  title="删除条件"
                  onClick={() => onFilters(filters.filter((_, j) => j !== i))}
                >
                  <Trash2 size={13} />
                </button>
              </div>
            );
          })}
          {draft ? (
            <div className="tb-filter-add">
              <select
                value={draft.fieldId}
                onChange={(e) => setDraft({ ...draft, fieldId: Number(e.target.value) })}
              >
                {fields.map((f) => (
                  <option key={f.id} value={f.id}>
                    {f.name}
                  </option>
                ))}
              </select>
              <select
                value={draft.op}
                onChange={(e) => setDraft({ ...draft, op: e.target.value as FilterOp })}
              >
                {(Object.keys(FILTER_LABEL) as FilterOp[]).map((op) => (
                  <option key={op} value={op}>
                    {FILTER_LABEL[op]}
                  </option>
                ))}
              </select>
              {draft.op !== "empty" && draft.op !== "not_empty" && (
                <input
                  placeholder="值"
                  value={draft.value ?? ""}
                  onChange={(e) => setDraft({ ...draft, value: e.target.value })}
                />
              )}
              <button
                className="tb-chip on"
                onClick={() => {
                  onFilters([...filters, draft]);
                  setDraft(null);
                }}
              >
                添加
              </button>
              <button className="tb-chip" onClick={() => setDraft(null)}>
                取消
              </button>
            </div>
          ) : (
            <button
              className="tb-add"
              onClick={() => {
                const f = fields[0];
                if (!f) return;
                setDraft({ fieldId: f.id, op: f.type === "text" ? "contains" : "is", value: "" });
              }}
            >
              ＋ 添加筛选条件
            </button>
          )}
          <div className="tb-hint">
            示例：{fields[0] ? `${fields[0].name} 包含 …` : "选字段"}；筛选会随视图保存。
          </div>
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
        </div>
      )}

      {open === "view" && (
        <div className="tb-pop">
          <button
            className="tb-row tb-choice"
            onClick={async () => {
              const next = await promptDialog("视图名", view?.name ?? "");
              if (next && next.trim()) onRenameView(next.trim());
              setOpen(null);
            }}
          >
            重命名当前视图
          </button>
          <button className="tb-row tb-clear" onClick={onDeleteView}>
            删除当前视图
          </button>
          <div className="tb-hint">
            当前类型：
            {view?.type === "board" ? "看板" : view?.type === "calendar" ? "日历" : "表格"}
          </div>
        </div>
      )}
    </div>
  );
}
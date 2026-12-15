import { useEffect, useRef, useState } from "react";
import {
  flexRender,
  getCoreRowModel,
  useReactTable,
  type ColumnDef,
} from "@tanstack/react-table";
import { Plus, Trash2, Type, Hash, List, Calendar, CheckSquare, Link2, Layers } from "lucide-react";
import type { DbField, DbRow, FieldOption, FieldType } from "../api";

const TYPE_META: Record<FieldType, { label: string; icon: React.ReactNode }> = {
  text: { label: "文本", icon: <Type size={14} /> },
  number: { label: "数字", icon: <Hash size={14} /> },
  select: { label: "单选", icon: <List size={14} /> },
  multi_select: { label: "多选", icon: <Layers size={14} /> },
  date: { label: "日期", icon: <Calendar size={14} /> },
  checkbox: { label: "勾选", icon: <CheckSquare size={14} /> },
  url: { label: "链接", icon: <Link2 size={14} /> },
};

export function typeMeta(t: FieldType) {
  return TYPE_META[t] ?? TYPE_META.text;
}

export function optionsOf(f: DbField): FieldOption[] {
  return f.config?.options ?? [];
}

/** Chip with the option color, used by grid + board. */
export function OptionChip({ opt }: { opt: FieldOption }) {
  return (
    <span className="chip" style={{ background: (opt.color ?? "#64748b") + "1f", color: opt.color ?? "#475569" }}>
      {opt.name}
    </span>
  );
}

function MultiSelectEditor({
  field,
  value,
  onChange,
  open,
  onOpen,
  onClose,
}: {
  field: DbField;
  value: string[];
  onChange: (v: string[]) => void;
  open: boolean;
  onOpen: () => void;
  onClose: () => void;
}) {
  const opts = optionsOf(field);
  return (
    <div className="ms-cell">
      <button className="ms-trigger" onClick={() => (open ? onClose() : onOpen())}>
        {value.length === 0 ? (
          <span className="muted">选择…</span>
        ) : (
          value.map((id) => {
            const o = opts.find((x) => x.id === id);
            return o ? <OptionChip key={id} opt={o} /> : null;
          })
        )}
      </button>
      {open && (
        <>
          <div className="ms-mask" onClick={onClose} />
          <div className="ms-pop">
            {opts.map((o) => {
              const on = value.includes(o.id);
              return (
                <label key={o.id} className="ms-opt">
                  <input
                    type="checkbox"
                    checked={on}
                    onChange={() =>
                      onChange(on ? value.filter((x) => x !== o.id) : [...value, o.id])
                    }
                  />
                  <OptionChip opt={o} />
                </label>
              );
            })}
            {opts.length === 0 && <div className="muted">该字段没有选项</div>}
          </div>
        </>
      )}
    </div>
  );
}

export default function GridView({
  fields,
  rows,
  onPatch,
  onAddRow,
  onAddField,
  onDeleteField,
  forceAdding = false,
  onAddingDone,
  rowHeight = "normal",
  colWidths = {},
  onResizeColumn,
  selected,
  onSelect,
  frozen = 0,
  onRowContext,
  onDeleteRow,
}: {
  fields: DbField[];
  rows: DbRow[];
  onPatch: (rowId: number, fieldId: number, value: unknown) => void;
  onAddRow: () => void;
  onAddField: (name: string, ty: FieldType, options?: string[]) => void;
  onDeleteField: (id: number) => void;
  forceAdding?: boolean;
  onAddingDone?: () => void;
  rowHeight?: "compact" | "normal" | "tall";
  colWidths?: Record<string, number>;
  onResizeColumn?: (fieldId: number, width: number) => void;
  selected?: Set<number>;
  onSelect?: (ids: Set<number>) => void;
  frozen?: number;
  onRowContext?: (row: DbRow, e: React.MouseEvent) => void;
  /** 删除单行；由 DbPane 实现（删完要重新加载，否则行还留在界面上） */
  onDeleteRow?: (id: number) => void;
}) {
  const [adding, setAdding] = useState<{ name: string; ty: FieldType; opts: string } | null>(null);
  const [msOpen, setMsOpen] = useState<string | null>(null);
  const [live, setLive] = useState<Record<string, number>>({});
  const addRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (forceAdding) setAdding({ name: "", ty: "text", opts: "" });
  }, [forceAdding]);

  const needsOptions = (t: FieldType) => t === "select" || t === "multi_select";
  const submit = () => {
    if (!adding || !adding.name.trim()) return;
    const options = needsOptions(adding.ty)
      ? adding.opts
          .split(/[,，]/)
          .map((s) => s.trim())
          .filter(Boolean)
      : undefined;
    onAddField(adding.name.trim(), adding.ty, options);
    setAdding(null);
    onAddingDone?.();
  };

  useEffect(() => {
    if (adding) addRef.current?.focus();
  }, [adding]);

  const columns: ColumnDef<DbRow>[] = [
    {
      id: "__sel",
      header: "",
      size: 34,
      cell: (c) => {
        const id = c.row.original.id;
        const on = !!selected?.has(id);
        return (
          <input
            type="checkbox"
            className="cb"
            checked={on}
            onChange={() => {
              const next = new Set(selected ?? []);
              if (on) next.delete(id);
              else next.add(id);
              onSelect?.(next);
            }}
          />
        );
      },
    },
    {
      id: "__idx",
      header: "",
      cell: (c) => <span className="row-idx">{c.row.index + 1}</span>,
      size: 40,
    },
    ...fields.map((f) => ({
      id: String(f.id),
      header: () => (
        <span className="th">
          {typeMeta(f.type).icon}
          {f.name}
        </span>
      ),
      size: live[String(f.id)] ?? colWidths[String(f.id)] ?? (f.type === "checkbox" ? 80 : 180),
      cell: (c: { row: { original: DbRow } }) => {
        const row = c.row.original;
        const v = row.data[String(f.id)];
        const key = row.id + ":" + f.id;
        return (
          <CellEditor
            field={f}
            value={v}
            onChange={(nv) => onPatch(row.id, f.id, nv)}
            open={msOpen === key}
            onOpen={() => setMsOpen(key)}
            onClose={() => setMsOpen(null)}
          />
        );
      },
    })),
    {
      id: "__del",
      header: "",
      size: 40,
      cell: (c) => (
        <button
          className="icon-btn tiny"
          title="删除行"
          onClick={() => onDeleteRow?.(c.row.original.id)}
        >
          <Trash2 size={13} />
        </button>
      ),
    },
  ];

  const table = useReactTable({
    data: rows,
    columns,
    getCoreRowModel: getCoreRowModel(),
  });

  // lightweight row virtualization: a 10k-row sheet only mounts the visible window
  const ROW_H = 34;
  const OVERSCAN = 8;
  const [scrollTop, setScrollTop] = useState(0);
  const [viewport, setViewport] = useState(600);
  const scrollRef = useRef<HTMLDivElement>(null);
  const allRows = table.getRowModel().rows;
  const total = allRows.length;
  const start = Math.max(0, Math.floor(scrollTop / ROW_H) - OVERSCAN);
  const end = Math.min(total, Math.ceil((scrollTop + viewport) / ROW_H) + OVERSCAN);
  const visible = allRows.slice(start, end);
  const padTop = start * ROW_H;
  const padBottom = Math.max(0, (total - end) * ROW_H);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const onScroll = () => setScrollTop(el.scrollTop);
    el.addEventListener("scroll", onScroll, { passive: true });
    const ro = new ResizeObserver(() => setViewport(el.clientHeight));
    ro.observe(el);
    setViewport(el.clientHeight);
    return () => {
      el.removeEventListener("scroll", onScroll);
      ro.disconnect();
    };
  }, []);

  const totalWidth =
    table.getTotalSize() || fields.length * 180 + 80;

  // sticky (frozen) columns: selection + index + first N data columns
  const order = ["__sel", "__idx", ...fields.map((f) => String(f.id))];
  const widthOf = (cid: string) =>
    cid === "__sel" ? 34 : cid === "__idx" ? 40 : live[cid] ?? colWidths[cid] ?? 180;
  const stickyLeft = (cid: string): number | null => {
    const i = order.indexOf(cid);
    if (i < 0) return null;
    // __sel(0) + __idx(1) are always pinned; `frozen` counts extra field columns after them
    const maxFieldIdx = 1 + frozen;
    if (!frozen || i > maxFieldIdx) return null;
    let left = 0;
    for (let k = 0; k < i; k++) left += widthOf(order[k]);
    return left;
  };
  const isSpecial = (cid: string) => cid === "__sel" || cid === "__idx" || cid === "__del";

  return (
    <div className="grid-wrap">
      <div className="grid-scroll" ref={scrollRef}>
        <table
          className="grid"
          data-rh={rowHeight}
          style={{ width: "100%", minWidth: totalWidth, tableLayout: "fixed" }}
        >
          <thead>
            {table.getHeaderGroups().map((hg) => (
              <tr key={hg.id}>
                {hg.headers.map((h) => (
                  <th
                    key={h.id}
                    style={{
                      width: h.getSize(),
                      ...(stickyLeft(h.column.id) != null
                        ? { position: "sticky", left: stickyLeft(h.column.id)!, zIndex: 3, background: "var(--panel)" }
                        : {}),
                    }}
                    className={
                      "th-resizable" + (stickyLeft(h.column.id) != null ? " th-frozen" : "")
                    }
                  >
                    <span className="th-wrap">
                      {flexRender(h.column.columnDef.header, h.getContext())}
                      {!isSpecial(h.column.id) && (
                        <button
                          className="icon-btn tiny th-del"
                          title="删除字段"
                          onClick={() => onDeleteField(Number(h.column.id))}
                        >
                          <Trash2 size={12} />
                        </button>
                      )}
                    </span>
                    {!isSpecial(h.column.id) && onResizeColumn && (
                      <span
                        className="th-grip"
                        title="拖动调整列宽"
                        onPointerDown={(e) => {
                          e.preventDefault();
                          e.stopPropagation();
                          const startX = e.clientX;
                          const startW = h.getSize();
                          const fid = Number(h.column.id);
                          const move = (ev: PointerEvent) => {
                            const w = Math.max(60, startW + (ev.clientX - startX));
                            setLive((s) => ({ ...s, [String(fid)]: w }));
                          };
                          const up = (ev: PointerEvent) => {
                            window.removeEventListener("pointermove", move);
                            window.removeEventListener("pointerup", up);
                            const w = Math.max(60, startW + (ev.clientX - startX));
                            setLive((s) => {
                              const n = { ...s };
                              delete n[String(fid)];
                              return n;
                            });
                            onResizeColumn(fid, w);
                          };
                          window.addEventListener("pointermove", move);
                          window.addEventListener("pointerup", up);
                        }}
                      />
                    )}
                  </th>
                ))}
              </tr>
            ))}
          </thead>
          <tbody>
            {padTop > 0 && (
              <tr aria-hidden style={{ height: padTop }}>
                <td colSpan={fields.length + 2} style={{ padding: 0, border: 0 }} />
              </tr>
            )}
            {visible.map((r) => (
              <tr
                key={r.id}
                style={{ height: ROW_H }}
                onContextMenu={(e) => onRowContext?.(r.original, e)}
              >
                {r.getVisibleCells().map((cell) => {
                  const sl = stickyLeft(cell.column.id);
                  return (
                    <td
                      key={cell.id}
                      style={sl != null ? { position: "sticky", left: sl, zIndex: 2, background: "var(--panel)" } : undefined}
                      className={sl != null ? "td-frozen" : undefined}
                    >
                      {flexRender(cell.column.columnDef.cell, cell.getContext())}
                    </td>
                  );
                })}
              </tr>
            ))}
            {padBottom > 0 && (
              <tr aria-hidden style={{ height: padBottom }}>
                <td colSpan={fields.length + 2} style={{ padding: 0, border: 0 }} />
              </tr>
            )}
            <tr className="add-row-tr">
              <td colSpan={fields.length + 2}>
                <button className="add-row" onClick={onAddRow}>
                  <Plus size={14} /> 新建行
                </button>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
      <div className="add-field">
        {adding ? (
          <div className="add-field-form">
            <input
              ref={addRef}
              placeholder="字段名"
              value={adding.name}
              onChange={(e) => setAdding({ ...adding, name: e.target.value })}
              onKeyDown={(e) => {
                if (e.key === "Enter") submit();
                if (e.key === "Escape") setAdding(null);
              }}
            />
            <select
              value={adding.ty}
              onChange={(e) => setAdding({ ...adding, ty: e.target.value as FieldType })}
            >
              {Object.entries(TYPE_META).map(([k, m]) => (
                <option key={k} value={k}>
                  {m.label}
                </option>
              ))}
            </select>
            {needsOptions(adding.ty) && (
              <input
                className="opts-input"
                placeholder="选项，用逗号分隔（如 高,中,低）"
                value={adding.opts}
                onChange={(e) => setAdding({ ...adding, opts: e.target.value })}
                onKeyDown={(e) => {
                  if (e.key === "Enter") submit();
                  if (e.key === "Escape") setAdding(null);
                }}
              />
            )}
            <button className="primary small" disabled={!adding.name.trim()} onClick={submit}>
              添加
            </button>
            <button className="small" onClick={() => setAdding(null)}>
              取消
            </button>
          </div>
        ) : (
          <button
            className="add-row"
            onClick={() => setAdding({ name: "", ty: "text", opts: "" })}
          >
            <Plus size={14} /> 新建字段
          </button>
        )}
      </div>
    </div>
  );
}

function CellEditor({
  field,
  value,
  onChange,
  open = false,
  onOpen = () => {},
  onClose = () => {},
}: {
  field: DbField;
  value: unknown;
  onChange: (v: unknown) => void;
  open?: boolean;
  onOpen?: () => void;
  onClose?: () => void;
}) {
  const [text, setText] = useState<string>(value == null ? "" : String(value));

  useEffect(() => {
    setText(value == null ? "" : String(value));
  }, [value]);

  if (field.type === "checkbox") {
    return (
      <input
        type="checkbox"
        className="cb"
        checked={value === true}
        onChange={(e) => onChange(e.target.checked)}
      />
    );
  }
  if (field.type === "select") {
    const opts = optionsOf(field);
    return (
      <select
        className="cell-select"
        value={typeof value === "string" ? value : ""}
        onChange={(e) => onChange(e.target.value || null)}
      >
        <option value="">—</option>
        {opts.map((o) => (
          <option key={o.id} value={o.id}>
            {o.name}
          </option>
        ))}
      </select>
    );
  }
  if (field.type === "multi_select") {
    const arr = Array.isArray(value) ? (value as string[]) : [];
    return (
      <MultiSelectEditor
        field={field}
        value={arr}
        onChange={onChange}
        open={open}
        onOpen={onOpen}
        onClose={onClose}
      />
    );
  }
  const inputType =
    field.type === "number" ? "number" : field.type === "date" ? "date" : "text";
  return (
    <input
      className="cell-input"
      type={inputType}
      value={text}
      placeholder={field.type === "url" ? "https://…" : ""}
      onChange={(e) => setText(e.target.value)}
      onBlur={() => {
        if (field.type === "number") {
          onChange(text === "" ? null : Number(text));
        } else {
          onChange(text === "" ? null : text);
        }
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter") (e.target as HTMLInputElement).blur();
      }}
    />
  );
}
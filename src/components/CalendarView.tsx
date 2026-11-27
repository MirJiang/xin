import { useMemo, useState } from "react";
import {
  DndContext,
  DragOverlay,
  PointerSensor,
  useDraggable,
  useDroppable,
  useSensor,
  useSensors,
  type DragEndEvent,
  type DragStartEvent,
} from "@dnd-kit/core";
import { ChevronLeft, ChevronRight } from "lucide-react";
import type { DbField, DbRow } from "../api";
import { OptionChip, optionsOf } from "./GridView";

function ymd(d: Date) {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

function parseDate(v: unknown): string | null {
  if (typeof v !== "string" || v.length < 10) return null;
  return v.slice(0, 10);
}

/** Day card, draggable onto another day (calendar date move). */
function DayItem({
  row,
  title,
  chip,
  overdue,
  onOpen,
}: {
  row: DbRow;
  title: string;
  chip?: { id: string; name: string; color?: string };
  overdue: boolean;
  onOpen: () => void;
}) {
  const { attributes, listeners, setNodeRef, isDragging } = useDraggable({ id: row.id });
  return (
    <div
      ref={setNodeRef}
      {...listeners}
      {...attributes}
      className={"cal-item" + (overdue ? " overdue" : "") + (isDragging ? " dragging" : "")}
      onClick={(e) => {
        e.stopPropagation();
        onOpen();
      }}
    >
      <span className="cal-item-title">{title}</span>
      {chip ? <OptionChip opt={chip} /> : null}
    </div>
  );
}

function DayCell({
  date,
  inMonth,
  isToday,
  rows,
  titleOf,
  chipOf,
  isOverdue,
  onAdd,
  onOpenRow,
}: {
  date: Date;
  inMonth: boolean;
  isToday: boolean;
  rows: DbRow[];
  titleOf: (r: DbRow) => string;
  chipOf: (r: DbRow) => { id: string; name: string; color?: string } | undefined;
  isOverdue: (r: DbRow) => boolean;
  onAdd: (dateKey: string) => void;
  onOpenRow: (r: DbRow) => void;
}) {
  const key = ymd(date);
  const { setNodeRef, isOver } = useDroppable({ id: "day:" + key });
  return (
    <div
      ref={setNodeRef}
      className={"cal-cell" + (inMonth ? "" : " out") + (isToday ? " today" : "") + (isOver ? " over" : "")}
      onClick={() => onAdd(key)}
      title="点击在此日期新建一行；可把卡片拖到别的日期"
    >
      <div className="cal-daynum">{date.getDate()}</div>
      <div className="cal-items">
        {rows.map((r) => (
          <DayItem
            key={r.id}
            row={r}
            title={titleOf(r)}
            chip={chipOf(r)}
            overdue={isOverdue(r)}
            onOpen={() => onOpenRow(r)}
          />
        ))}
      </div>
    </div>
  );
}

/** Calendar view: month/week grid over a date field, drag a card to another day to reschedule. */
export default function CalendarView({
  fields,
  rows,
  dateFieldId,
  mode,
  onPatch,
  onAddRow,
  onPickDateField,
  onModeChange,
  onReorder,
}: {
  fields: DbField[];
  rows: DbRow[];
  dateFieldId: number | null;
  mode: "month" | "week";
  onPatch: (rowId: number, fieldId: number, value: unknown) => void;
  onAddRow: (data?: Record<string, unknown>) => void;
  onPickDateField: (fieldId: number) => void;
  onModeChange: (m: "month" | "week") => void;
  onReorder: (ids: number[]) => void;
}) {
  const dateField =
    fields.find((f) => f.id === dateFieldId && f.type === "date") ??
    fields.find((f) => f.type === "date");
  const [cursor, setCursor] = useState(() => {
    const d = new Date();
    return new Date(d.getFullYear(), d.getMonth(), 1);
  });
  const [dragId, setDragId] = useState<number | null>(null);
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 5 } }));

  const titleField = fields.find((f) => f.type === "text") ?? fields[0];
  const statusField = fields.find((f) => f.type === "select");
  const today = ymd(new Date());

  const byDate = useMemo(() => {
    const map = new Map<string, DbRow[]>();
    if (!dateField) return map;
    for (const r of rows) {
      const key = parseDate(r.data[String(dateField.id)]);
      if (!key) continue;
      const arr = map.get(key) ?? [];
      arr.push(r);
      map.set(key, arr);
    }
    return map;
  }, [rows, dateField]);

  const cells = useMemo(() => {
    if (mode === "week") {
      // week containing the cursor day (monday-first)
      const offset = (cursor.getDay() + 6) % 7;
      const start = new Date(cursor);
      start.setDate(cursor.getDate() - offset);
      return Array.from({ length: 7 }, (_, i) => {
        const d = new Date(start);
        d.setDate(start.getDate() + i);
        return d;
      });
    }
    const first = new Date(cursor.getFullYear(), cursor.getMonth(), 1);
    const offset = (first.getDay() + 6) % 7;
    const start = new Date(first);
    start.setDate(first.getDate() - offset);
    return Array.from({ length: 42 }, (_, i) => {
      const d = new Date(start);
      d.setDate(start.getDate() + i);
      return d;
    });
  }, [cursor, mode]);

  if (!dateField) {
    return (
      <div className="pane-empty">
        这个库还没有「日期」字段，日历视图需要它。
        <br />
        先在表格视图里新建一个日期字段。
      </div>
    );
  }

  const shift = (n: number) => {
    const d = new Date(cursor);
    if (mode === "week") d.setDate(cursor.getDate() + n * 7);
    else d.setMonth(cursor.getMonth() + n);
    setCursor(d);
  };

  const label =
    mode === "week"
      ? `第 ${cells[0].getMonth() + 1}/${cells[0].getDate()} – ${cells[6].getMonth() + 1}/${cells[6].getDate()} 周`
      : `${cursor.getFullYear()} 年 ${cursor.getMonth() + 1} 月`;

  const titleOf = (r: DbRow) => String(r.data[String(titleField?.id)] ?? "未命名");
  const chipOf = (r: DbRow) => {
    if (!statusField) return undefined;
    const v = r.data[String(statusField.id)];
    return typeof v === "string" ? optionsOf(statusField).find((o) => o.id === v) : undefined;
  };
  const isOverdue = (r: DbRow) => {
    const key = parseDate(r.data[String(dateField.id)]);
    if (!key) return false;
    const done = statusField ? r.data[String(statusField.id)] === "done" : false;
    return key < today && !done;
  };

  const onDragStart = (e: DragStartEvent) => setDragId(Number(e.active.id));
  const onDragEnd = (e: DragEndEvent) => {
    setDragId(null);
    const over = e.over?.id?.toString();
    if (!over || !over.startsWith("day:")) return;
    const day = over.slice(4);
    const rowId = Number(e.active.id);
    const row = rows.find((r) => r.id === rowId);
    if (!row || parseDate(row.data[String(dateField.id)]) === day) return;
    onPatch(rowId, dateField.id, day);
    // keep the dragged row visible in its new day without an extra round trip
    onReorder(rows.map((r) => r.id));
  };

  const dragging = rows.find((r) => r.id === dragId);

  return (
    <div className="cal-wrap">
      <div className="cal-head">
        <div className="cal-nav">
          <button className="icon-btn" title={mode === "week" ? "上一周" : "上个月"} onClick={() => shift(-1)}>
            <ChevronLeft size={16} />
          </button>
          <button
            className="cal-today"
            onClick={() => setCursor(new Date(new Date().getFullYear(), new Date().getMonth(), 1))}
          >
            今天
          </button>
          <button className="icon-btn" title={mode === "week" ? "下一周" : "下个月"} onClick={() => shift(1)}>
            <ChevronRight size={16} />
          </button>
          <span className="cal-month">{label}</span>
          <div className="seg">
            <button className={"seg-btn" + (mode === "month" ? " on" : "")} onClick={() => onModeChange("month")}>
              月
            </button>
            <button className={"seg-btn" + (mode === "week" ? " on" : "")} onClick={() => onModeChange("week")}>
              周
            </button>
          </div>
        </div>
        <div className="cal-field">
          <span className="muted small">日期字段</span>
          <select value={dateField.id} onChange={(e) => onPickDateField(Number(e.target.value))}>
            {fields
              .filter((f) => f.type === "date")
              .map((f) => (
                <option key={f.id} value={f.id}>
                  {f.name}
                </option>
              ))}
          </select>
        </div>
      </div>

      <DndContext sensors={sensors} onDragStart={onDragStart} onDragEnd={onDragEnd}>
        <div className={"cal-grid" + (mode === "week" ? " week" : "")}>
          {["一", "二", "三", "四", "五", "六", "日"].map((w) => (
            <div key={w} className="cal-weekday">
              {w}
            </div>
          ))}
          {cells.map((d) => {
            const key = ymd(d);
            return (
              <DayCell
                key={key}
                date={d}
                inMonth={mode === "week" ? true : d.getMonth() === cursor.getMonth()}
                isToday={key === today}
                rows={byDate.get(key) ?? []}
                titleOf={titleOf}
                chipOf={chipOf}
                isOverdue={isOverdue}
                onAdd={(day) => onAddRow({ [String(dateField.id)]: day })}
                onOpenRow={(r) => onPatch(r.id, dateField.id, null)}
              />
            );
          })}
        </div>
        <DragOverlay>
          {dragging && <div className="cal-item overlay">{titleOf(dragging)}</div>}
        </DragOverlay>
      </DndContext>
    </div>
  );
}
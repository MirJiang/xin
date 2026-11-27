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
  span,
  onOpen,
  onRepeat,
}: {
  row: DbRow;
  title: string;
  chip?: { id: string; name: string; color?: string };
  overdue: boolean;
  span?: "single" | "start" | "mid" | "end";
  onOpen: () => void;
  onRepeat?: (rowId: number, rule: string) => void;
}) {
  const { attributes, listeners, setNodeRef, isDragging } = useDraggable({ id: row.id });
  const repeat = typeof row.data.__repeat === "string" ? (row.data.__repeat as string) : "";
  const next = repeat === "" ? "daily" : repeat === "daily" ? "weekly" : repeat === "weekly" ? "monthly" : "";
  const repeatLabel: Record<string, string> = { daily: "每天", weekly: "每周", monthly: "每月" };
  return (
    <div
      ref={setNodeRef}
      {...listeners}
      {...attributes}
      className={
        "cal-item" + (overdue ? " overdue" : "") + (isDragging ? " dragging" : "") + (span ? " span-" + span : "")
      }
      onClick={(e) => {
        e.stopPropagation();
        onOpen();
      }}
    >
      <span className="cal-item-title">{title}</span>
      {repeat && <span className="cal-repeat-tag">↻{repeatLabel[repeat] ?? repeat}</span>}
      {chip ? <OptionChip opt={chip} /> : null}
      {onRepeat && (
        <button
          className="cal-repeat"
          title={next ? `设为${repeatLabel[next]}重复` : "取消重复"}
          onPointerDown={(e) => e.stopPropagation()}
          onClick={(e) => {
            e.stopPropagation();
            onRepeat(row.id, next);
          }}
        >
          ↻
        </button>
      )}
    </div>
  );
}

function DayCell({
  date,
  inMonth,
  isToday,
  rows,
  spans,
  titleOf,
  chipOf,
  isOverdue,
  onAdd,
  onOpenRow,
  onRepeat,
}: {
  date: Date;
  inMonth: boolean;
  isToday: boolean;
  rows: DbRow[];
  spans: ("single" | "start" | "mid" | "end")[];
  titleOf: (r: DbRow) => string;
  chipOf: (r: DbRow) => { id: string; name: string; color?: string } | undefined;
  isOverdue: (r: DbRow) => boolean;
  onAdd: (dateKey: string) => void;
  onOpenRow: (r: DbRow) => void;
  onRepeat?: (rowId: number, rule: string) => void;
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
        {rows.map((r, i) => (
          <DayItem
            key={r.id + ":" + i}
            row={r}
            title={titleOf(r)}
            chip={chipOf(r)}
            overdue={isOverdue(r)}
            span={spans[i]}
            onOpen={() => onOpenRow(r)}
            onRepeat={onRepeat}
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
  endFieldId,
  mode,
  weekStart,
  onPatch,
  onAddRow,
  onPickDateField,
  onPickEndField,
  onModeChange,
  onWeekStartChange,
  onReorder,
  onRepeat,
}: {
  fields: DbField[];
  rows: DbRow[];
  dateFieldId: number | null;
  endFieldId?: number | null;
  mode: "month" | "week";
  weekStart?: 0 | 1;
  onPatch: (rowId: number, fieldId: number, value: unknown) => void;
  onAddRow: (data?: Record<string, unknown>) => void;
  onPickDateField: (fieldId: number) => void;
  onPickEndField?: (fieldId: number | null) => void;
  onModeChange: (m: "month" | "week") => void;
  onWeekStartChange?: (n: 0 | 1) => void;
  onReorder: (ids: number[]) => void;
  onRepeat?: (rowId: number, rule: string) => void;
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
    const map = new Map<string, { row: DbRow; span: "single" | "start" | "mid" | "end" }[]>();
    if (!dateField) return map;
    const endField = endFieldId ? fields.find((f) => f.id === endFieldId) : undefined;
    const addDays = (key: string, n: number) => {
      const [y, m, d] = key.split("-").map(Number);
      const dt = new Date(y, m - 1, d + n);
      return ymd(dt);
    };
    for (const r of rows) {
      const start = parseDate(r.data[String(dateField.id)]);
      if (!start) continue;
      const endRaw = endField ? parseDate(r.data[String(endField.id)]) : null;
      const end = endRaw && endRaw >= start ? endRaw : null;
      // 跨天事件：起始~结束之间每天各出现一次，端点标记 span 供样式区分
      const spanDays = end
        ? Math.min(60, Math.max(1, Math.round((Date.parse(end) - Date.parse(start)) / 86_400_000) + 1))
        : 1;
      const repeat = typeof r.data.__repeat === "string" ? (r.data.__repeat as string) : "";
      // 周期重复：只在显示层展开，不写多份数据
      const occ: string[] = [];
      let cur = start;
      const stepDays = repeat === "daily" ? 1 : repeat === "weekly" ? 7 : repeat === "monthly" ? 0 : -1;
      const limit = repeat ? 60 : 1;
      for (let i = 0; i < limit; i++) {
        occ.push(cur);
        if (stepDays === 0) {
          const [y, m, d] = cur.split("-").map(Number);
          const dt = new Date(y, m, d);
          dt.setMonth(dt.getMonth() + 1);
          cur = ymd(dt);
        } else if (stepDays > 0) {
          cur = addDays(cur, stepDays);
        } else break;
      }
      for (const occStart of occ) {
        for (let k = 0; k < spanDays; k++) {
          const key = addDays(occStart, k);
          const span: "single" | "start" | "mid" | "end" =
            spanDays === 1 ? "single" : k === 0 ? "start" : k === spanDays - 1 ? "end" : "mid";
          const arr = map.get(key) ?? [];
          arr.push({ row: r, span });
          map.set(key, arr);
        }
      }
    }
    return map;
  }, [rows, dateField, endFieldId, fields]);

  const cells = useMemo(() => {
    const ws = weekStart === 0 ? 0 : 1; // 0 = 周日开始, 1 = 周一开始
    if (mode === "week") {
      const offset = (cursor.getDay() - ws + 7) % 7;
      const start = new Date(cursor);
      start.setDate(cursor.getDate() - offset);
      return Array.from({ length: 7 }, (_, i) => {
        const d = new Date(start);
        d.setDate(start.getDate() + i);
        return d;
      });
    }
    const first = new Date(cursor.getFullYear(), cursor.getMonth(), 1);
    const offset = (first.getDay() - ws + 7) % 7;
    const start = new Date(first);
    start.setDate(first.getDate() - offset);
    return Array.from({ length: 42 }, (_, i) => {
      const d = new Date(start);
      d.setDate(start.getDate() + i);
      return d;
    });
  }, [cursor, mode, weekStart]);

  const WEEKDAYS = weekStart === 0 ? ["日", "一", "二", "三", "四", "五", "六"] : ["一", "二", "三", "四", "五", "六", "日"];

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
          {onWeekStartChange && (
            <select
              value={weekStart === 0 ? 0 : 1}
              title="每周从哪天开始"
              onChange={(e) => onWeekStartChange(Number(e.target.value) === 0 ? 0 : 1)}
            >
              <option value={1}>周一起</option>
              <option value={0}>周日起</option>
            </select>
          )}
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
          {fields.filter((f) => f.type === "date").length > 1 && (
            <select
              value={endFieldId ?? 0}
              title="结束日期字段（跨天事件）"
              onChange={(e) => onPickEndField?.(Number(e.target.value) || null)}
            >
              <option value={0}>无结束日期</option>
              {fields
                .filter((f) => f.type === "date" && f.id !== dateField.id)
                .map((f) => (
                  <option key={f.id} value={f.id}>
                    结束：{f.name}
                  </option>
                ))}
            </select>
          )}
        </div>
      </div>

      <DndContext sensors={sensors} onDragStart={onDragStart} onDragEnd={onDragEnd}>
        <div className={"cal-grid" + (mode === "week" ? " week" : "")}>
          {WEEKDAYS.map((w) => (
            <div key={w} className="cal-weekday">
              {w}
            </div>
          ))}
          {cells.map((d) => {
            const key = ymd(d);
            const items = byDate.get(key) ?? [];
            return (
              <DayCell
                key={key}
                date={d}
                inMonth={mode === "week" ? true : d.getMonth() === cursor.getMonth()}
                isToday={key === today}
                rows={items.map((i) => i.row)}
                spans={items.map((i) => i.span)}
                titleOf={titleOf}
                chipOf={chipOf}
                isOverdue={isOverdue}
                onAdd={(day) => onAddRow({ [String(dateField.id)]: day })}
                onOpenRow={(r) => onPatch(r.id, dateField.id, null)}
                onRepeat={onRepeat}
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
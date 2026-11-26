import { useMemo, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import type { DbField, DbRow } from "../api";
import { OptionChip, optionsOf } from "./GridView";

const WEEK = ["一", "二", "三", "四", "五", "六", "日"];

function ymd(d: Date) {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

function parseDate(v: unknown): string | null {
  if (typeof v !== "string" || v.length < 10) return null;
  return v.slice(0, 10);
}

/** Month calendar over a date field (AppFlowy-style Calendar view; drawn by hand, no extra dep). */
export default function CalendarView({
  fields,
  rows,
  dateFieldId,
  onPatch,
  onAddRow,
  onPickDateField,
}: {
  fields: DbField[];
  rows: DbRow[];
  dateFieldId: number | null;
  onPatch: (rowId: number, fieldId: number, value: unknown) => void;
  onAddRow: (data?: Record<string, unknown>) => void;
  onPickDateField: (fieldId: number) => void;
}) {
  const dateField =
    fields.find((f) => f.id === dateFieldId && f.type === "date") ??
    fields.find((f) => f.type === "date");

  const [cursor, setCursor] = useState(() => {
    const d = new Date();
    return new Date(d.getFullYear(), d.getMonth(), 1);
  });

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

  // monday-first 6x7 grid covering the visible month
  const cells = useMemo(() => {
    const first = new Date(cursor.getFullYear(), cursor.getMonth(), 1);
    const offset = (first.getDay() + 6) % 7;
    const start = new Date(first);
    start.setDate(first.getDate() - offset);
    return Array.from({ length: 42 }, (_, i) => {
      const d = new Date(start);
      d.setDate(start.getDate() + i);
      return d;
    });
  }, [cursor]);

  const monthLabel = `${cursor.getFullYear()} 年 ${cursor.getMonth() + 1} 月`;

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
    d.setMonth(cursor.getMonth() + n);
    setCursor(new Date(d.getFullYear(), d.getMonth(), 1));
  };

  return (
    <div className="cal-wrap">
      <div className="cal-head">
        <div className="cal-nav">
          <button className="icon-btn" title="上个月" onClick={() => shift(-1)}>
            <ChevronLeft size={16} />
          </button>
          <button className="cal-today" onClick={() => setCursor(new Date(new Date().getFullYear(), new Date().getMonth(), 1))}>
            今天
          </button>
          <button className="icon-btn" title="下个月" onClick={() => shift(1)}>
            <ChevronRight size={16} />
          </button>
          <span className="cal-month">{monthLabel}</span>
        </div>
        <div className="cal-field">
          <span className="muted small">日期字段</span>
          <select
            value={dateField.id}
            onChange={(e) => onPickDateField(Number(e.target.value))}
          >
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

      <div className="cal-grid">
        {WEEK.map((w) => (
          <div key={w} className="cal-weekday">
            {w}
          </div>
        ))}
        {cells.map((d) => {
          const key = ymd(d);
          const inMonth = d.getMonth() === cursor.getMonth();
          const dayRows = byDate.get(key) ?? [];
          return (
            <div
              key={key}
              className={
                "cal-cell" +
                (inMonth ? "" : " out") +
                (key === today ? " today" : "")
              }
              onClick={() => onAddRow({ [String(dateField.id)]: key })}
              title="点击在此日期新建一行"
            >
              <div className="cal-daynum">{d.getDate()}</div>
              <div className="cal-items">
                {dayRows.map((r) => {
                  const statusVal = statusField ? r.data[String(statusField.id)] : null;
                  const opt =
                    statusField && typeof statusVal === "string"
                      ? optionsOf(statusField).find((o) => o.id === statusVal)
                      : null;
                  const overdue =
                    key < today &&
                    !(statusField && r.data[String(statusField.id)] === "done");
                  return (
                    <div
                      key={r.id}
                      className={"cal-item" + (overdue ? " overdue" : "")}
                      onClick={(e) => {
                        e.stopPropagation();
                        onPatch(r.id, dateField.id, null);
                      }}
                      title={`${String(r.data[String(titleField?.id)] ?? "未命名")}（点一下移除日期）`}
                    >
                      <span className="cal-item-title">
                        {String(r.data[String(titleField?.id)] ?? "未命名")}
                      </span>
                      {opt ? <OptionChip opt={opt} /> : null}
                    </div>
                  );
                })}
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
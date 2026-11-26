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
import { Plus } from "lucide-react";
import type { DbField, DbRow, FieldOption } from "../api";
import { OptionChip, optionsOf, typeMeta } from "./GridView";

function Card({
  row,
  fields,
  groupField,
  onOpen,
}: {
  row: DbRow;
  fields: DbField[];
  groupField: DbField;
  onOpen: () => void;
}) {
  const { attributes, listeners, setNodeRef, isDragging } = useDraggable({ id: row.id });
  const titleField = fields.find((f) => f.type === "text") ?? fields[0];
  const title = String(row.data[String(titleField?.id)] ?? "未命名");
  const rest = fields.filter((f) => f.id !== groupField.id && f.id !== titleField?.id);
  return (
    <div
      ref={setNodeRef}
      {...listeners}
      {...attributes}
      className={"card" + (isDragging ? " dragging" : "")}
      onClick={onOpen}
    >
      <div className="card-title">{title}</div>
      <div className="card-meta">
        {rest.map((f) => {
          const v = row.data[String(f.id)];
          if (v == null || v === "" || v === false) return null;
          if (f.type === "select") {
            const o = optionsOf(f).find((x) => x.id === v);
            return o ? <OptionChip key={f.id} opt={o} /> : null;
          }
          if (f.type === "checkbox") return <span key={f.id} className="muted">✓</span>;
          if (f.type === "multi_select") {
            const ids = Array.isArray(v) ? (v as string[]) : [String(v)];
            return (
              <span key={f.id} className="card-chips">
                {ids.map((id) => {
                  const o = optionsOf(f).find((x) => x.id === id);
                  return o ? <OptionChip key={id} opt={o} /> : null;
                })}
              </span>
            );
          }
          return (
            <span key={f.id} className="muted">
              {String(v)}
            </span>
          );
        })}
      </div>
    </div>
  );
}

function Column({
  opt,
  rows,
  fields,
  groupField,
  onOpen,
  onAdd,
}: {
  opt: FieldOption | { id: string; name: string; color?: string };
  rows: DbRow[];
  fields: DbField[];
  groupField: DbField;
  onOpen: (row: DbRow) => void;
  onAdd: () => void;
}) {
  const { setNodeRef, isOver } = useDroppable({ id: "col:" + opt.id });
  return (
    <div ref={setNodeRef} className={"board-col" + (isOver ? " over" : "")}>
      <div className="board-col-head">
        <OptionChip opt={opt} />
        <span className="count">{rows.length}</span>
        <button className="icon-btn tiny" title="在此状态新建" onClick={onAdd}>
          <Plus size={13} />
        </button>
      </div>
      <div className="board-col-body">
        {rows.map((r) => (
          <Card key={r.id} row={r} fields={fields} groupField={groupField} onOpen={() => onOpen(r)} />
        ))}
        {rows.length === 0 && <div className="board-empty">拖到这里</div>}
      </div>
    </div>
  );
}

export default function BoardView({
  fields,
  rows,
  groupFieldId,
  onPatch,
  onAddRow,
  onOpenRow,
}: {
  fields: DbField[];
  rows: DbRow[];
  groupFieldId: number | null;
  onPatch: (rowId: number, fieldId: number, value: unknown) => void;
  onAddRow: (data?: Record<string, unknown>) => void;
  onOpenRow: (row: DbRow) => void;
}) {
  const groupField = useMemo(() => {
    const byId = fields.find((f) => f.id === groupFieldId);
    if (byId && byId.type !== "text") return byId;
    return (
      fields.find((f) => f.type === "select") ??
      fields.find((f) => f.type === "multi_select") ??
      fields[0]
    );
  }, [fields, groupFieldId]);

  const [dragId, setDragId] = useState<number | null>(null);
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 5 } }));

  const cols = optionsOf(groupField);
  const ungrouped = rows.filter((r) => {
    const v = r.data[String(groupField.id)];
    return v == null || v === "" || !cols.some((c) => c.id === v);
  });

  const onDragStart = (e: DragStartEvent) => setDragId(Number(e.active.id));
  const onDragEnd = (e: DragEndEvent) => {
    setDragId(null);
    const over = e.over?.id?.toString();
    if (!over || !over.startsWith("col:")) return;
    const optId = over.slice(4);
    const rowId = Number(e.active.id);
    const row = rows.find((r) => r.id === rowId);
    if (!row || row.data[String(groupField.id)] === optId) return;
    onPatch(rowId, groupField.id, optId === "" ? null : optId);
  };

  const dragged = rows.find((r) => r.id === dragId);

  return (
    <div className="board-wrap">
      <div className="board-groupby">
        <span className="muted">分组：</span>
        <span className="groupby-pill">
          {typeMeta(groupField.type).icon}
          {groupField.name}
        </span>
      </div>
      <DndContext sensors={sensors} onDragStart={onDragStart} onDragEnd={onDragEnd}>
        <div className="board">
          {cols.map((c) => (
            <Column
              key={c.id}
              opt={c}
              rows={rows.filter((r) => r.data[String(groupField.id)] === c.id)}
              fields={fields}
              groupField={groupField}
              onOpen={onOpenRow}
              onAdd={() => onAddRow({ [String(groupField.id)]: c.id })}
            />
          ))}
          {ungrouped.length > 0 && (
            <Column
              key="__none"
              opt={{ id: "", name: "未分组" }}
              rows={ungrouped}
              fields={fields}
              groupField={groupField}
              onOpen={onOpenRow}
              onAdd={() => onAddRow({})}
            />
          )}
        </div>
        <DragOverlay>
          {dragged && (
            <div className="card overlay">
              {String(dragged.data[String(fields.find((f) => f.type === "text")?.id ?? fields[0]?.id)] ?? "未命名")}
            </div>
          )}
        </DragOverlay>
      </DndContext>
    </div>
  );
}
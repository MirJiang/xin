import { useMemo, useState } from "react";
import {
  DndContext,
  DragOverlay,
  PointerSensor,
  closestCenter,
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
  onContext,
}: {
  row: DbRow;
  fields: DbField[];
  groupField: DbField;
  onOpen: () => void;
  onContext?: (e: React.MouseEvent) => void;
}) {
  const { attributes, listeners, setNodeRef, isDragging } = useDraggable({ id: row.id });
  // cards are drop targets too, so a card can be dropped *between* two cards in a column
  const { setNodeRef: setDropRef } = useDroppable({ id: "card:" + row.id });
  const titleField = fields.find((f) => f.type === "text") ?? fields[0];
  const title = String(row.data[String(titleField?.id)] ?? "未命名");
  const rest = fields.filter((f) => f.id !== groupField.id && f.id !== titleField?.id);
  return (
    <div
      ref={(el) => {
        setNodeRef(el);
        setDropRef(el);
      }}
      {...listeners}
      {...attributes}
      className={"card" + (isDragging ? " dragging" : "")}
      onClick={onOpen}
      onContextMenu={onContext}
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
  onCardContext,
}: {
  opt: FieldOption | { id: string; name: string; color?: string };
  rows: DbRow[];
  fields: DbField[];
  groupField: DbField;
  onOpen: (row: DbRow) => void;
  onAdd: () => void;
  onCardContext?: (row: DbRow, e: React.MouseEvent) => void;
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
          <Card
            key={r.id}
            row={r}
            fields={fields}
            groupField={groupField}
            onOpen={() => onOpen(r)}
            onContext={onCardContext ? (e) => onCardContext(r, e) : undefined}
          />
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
  onReorder,
  onCardContext,
}: {
  fields: DbField[];
  rows: DbRow[];
  groupFieldId: number | null;
  onPatch: (rowId: number, fieldId: number, value: unknown) => void;
  onAddRow: (data?: Record<string, unknown>) => void;
  onOpenRow: (row: DbRow) => void;
  onReorder: (ids: number[]) => void;
  onCardContext?: (row: DbRow, e: React.MouseEvent) => void;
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
    if (!over) return;
    const rowId = Number(e.active.id);
    const row = rows.find((r) => r.id === rowId);
    if (!row) return;

    const groupKey = String(groupField.id);
    const colOrder = cols.map((c) => c.id);
    const groupOf = (r: DbRow): string => {
      const v = r.data[groupKey];
      const s = typeof v === "string" ? v : "";
      return colOrder.includes(s) ? s : "";
    };
    // rows grouped in the same order the columns are rendered
    const buckets = new Map<string, number[]>();
    for (const g of [...colOrder, ""]) buckets.set(g, []);
    for (const r of rows) buckets.get(groupOf(r))?.push(r.id);

    let targetGroup: string;
    let insertAt: number;
    if (over.startsWith("card:")) {
      const overId = Number(over.slice(5));
      const overRow = rows.find((r) => r.id === overId);
      if (!overRow) return;
      targetGroup = groupOf(overRow);
      const arr = buckets.get(targetGroup) ?? [];
      const idx = arr.indexOf(overId);
      insertAt = idx < 0 ? arr.length : idx;
    } else if (over.startsWith("col:")) {
      targetGroup = over.slice(4);
      insertAt = (buckets.get(targetGroup) ?? []).length;
    } else {
      return;
    }

    // remove from its current bucket, then insert into the target position
    for (const [, arr] of buckets) {
      const i = arr.indexOf(rowId);
      if (i >= 0) arr.splice(i, 1);
    }
    const target = buckets.get(targetGroup) ?? [];
    target.splice(Math.min(insertAt, target.length), 0, rowId);

    const ids: number[] = [];
    for (const g of [...colOrder, ""]) ids.push(...(buckets.get(g) ?? []));
    if (groupOf(row) !== targetGroup) {
      onPatch(rowId, groupField.id, targetGroup === "" ? null : targetGroup);
    }
    onReorder(ids);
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
      <DndContext sensors={sensors} collisionDetection={closestCenter} onDragStart={onDragStart} onDragEnd={onDragEnd}>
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
              onCardContext={onCardContext}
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
              onCardContext={onCardContext}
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
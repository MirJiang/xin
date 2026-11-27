import { useEffect, useState } from "react";
import { AlarmClock, X } from "lucide-react";
import { api } from "../api";

export interface DueTask {
  database: string;
  database_id: number;
  row_id: number;
  title: string;
  date: string;
  overdue: boolean;
}

const NOTICE_KEY = "xin.dueNotified";

/** Reminder banner + system notification for tasks due today or overdue. */
export default function DueBanner({ onOpen }: { onOpen: (dbId: number) => void }) {
  const [tasks, setTasks] = useState<DueTask[]>([]);
  const [dismissed, setDismissed] = useState(false);

  const load = async () => {
    try {
      setTasks(await api.dueTasks());
    } catch {
      setTasks([]);
    }
  };

  useEffect(() => {
    load();
    const t = window.setInterval(load, 5 * 60 * 1000); // refresh every 5 minutes
    return () => window.clearInterval(t);
  }, []);

  // one system notification per day (Tauri only; the browser test route shows the banner)
  useEffect(() => {
    if (tasks.length === 0) return;
    const today = new Date().toISOString().slice(0, 10);
    const last = localStorage.getItem(NOTICE_KEY);
    if (last === today) return;
    localStorage.setItem(NOTICE_KEY, today);
    (async () => {
      try {
        const { isPermissionGranted, requestPermission, sendNotification } = await import(
          "@tauri-apps/plugin-notification"
        );
        let granted = await isPermissionGranted();
        if (!granted) granted = (await requestPermission()) === "granted";
        if (!granted) return;
        const overdue = tasks.filter((t) => t.overdue).length;
        const title = overdue > 0 ? `${overdue} 个任务已逾期` : "有任务今天截止";
        sendNotification({
          title: `Xin · ${title}`,
          body: tasks
            .slice(0, 3)
            .map((t) => `${t.title}（${t.date}）`)
            .join("\n"),
        });
      } catch {
        /* not running inside Tauri */
      }
    })();
  }, [tasks]);

  if (dismissed || tasks.length === 0) return null;
  const overdue = tasks.filter((t) => t.overdue);
  const todayTasks = tasks.filter((t) => !t.overdue);

  return (
    <div className="due-banner">
      <AlarmClock size={15} className="due-ico" />
      <div className="due-body">
        {overdue.length > 0 && (
          <div>
            <b className="due-over">{overdue.length} 个任务逾期</b>
            <span className="due-list">
              {overdue.slice(0, 3).map((t) => (
                <button key={t.row_id} className="due-item" onClick={() => onOpen(t.database_id)}>
                  {t.title}（{t.date}）
                </button>
              ))}
              {overdue.length > 3 && <span className="muted">…</span>}
            </span>
          </div>
        )}
        {todayTasks.length > 0 && (
          <div>
            <b>{todayTasks.length} 个任务今天截止</b>
            <span className="due-list">
              {todayTasks.slice(0, 3).map((t) => (
                <button key={t.row_id} className="due-item" onClick={() => onOpen(t.database_id)}>
                  {t.title}
                </button>
              ))}
            </span>
          </div>
        )}
      </div>
      <button className="icon-btn" title="今天不再提醒" onClick={() => setDismissed(true)}>
        <X size={14} />
      </button>
    </div>
  );
}
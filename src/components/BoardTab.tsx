import { useState } from "react";
import { GitBranch, Sparkles } from "lucide-react";
import type { Task } from "../lib/api";
import { useStore } from "../lib/store";
import { BOARD_COLUMNS, duration, STATUS } from "../lib/status";
import { cx, Empty, Select } from "./ui";

export function GoalFilter({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const goals = useStore((s) => s.goals);
  return (
    <div className="w-80 shrink-0">
    <Select value={value} onChange={(e) => onChange(e.target.value)}>
      <option value="">Todas las metas y tareas</option>
      <option value="__direct">Solo tareas directas</option>
      {goals.map((g) => (
        <option key={g.id} value={g.id}>
          {g.text.slice(0, 70)}
        </option>
      ))}
    </Select>
    </div>
  );
}

export function filterTasks(tasks: Task[], goal: string) {
  if (!goal) return tasks;
  if (goal === "__direct") return tasks.filter((t) => !t.goalId);
  return tasks.filter((t) => t.goalId === goal);
}

export function BoardTab() {
  const tasks = useStore((s) => s.tasks);
  const [goal, setGoal] = useState("");
  const visible = filterTasks(tasks, goal).filter((t) => t.status !== "draft");

  return (
    <div className="flex h-full flex-col px-5 py-4">
      <div className="mb-3 flex items-center gap-3">
        <GoalFilter value={goal} onChange={setGoal} />
        <span className="whitespace-nowrap text-[12px] text-faint">{visible.length} tareas</span>
      </div>
      {visible.length === 0 ? (
        <Empty title="Nada en el tablero">Cuando lances un plan o una tarea directa, aquí verás en qué está cada agente.</Empty>
      ) : (
        <div className="grid min-h-0 flex-1 auto-cols-[minmax(145px,1fr)] grid-flow-col gap-2.5 overflow-x-auto pb-2">
          {BOARD_COLUMNS.map((col) => {
            const items = visible.filter((t) => col.statuses.includes(t.status));
            const s = STATUS[col.statuses[0]];
            return (
              <div key={col.title} className="flex min-h-0 flex-col rounded-xl bg-panel/70 ring-1 ring-line">
                <div className="flex items-center gap-2 px-3 py-2.5">
                  <span className={cx("size-2 rounded-full", s.dot)} />
                  <span className="text-[12.5px] font-medium text-dim">{col.title}</span>
                  <span className="ml-auto text-[11.5px] text-faint">{items.length}</span>
                </div>
                <div className="min-h-0 flex-1 space-y-2 overflow-y-auto px-2 pb-2">
                  {items.map((t) => (
                    <Card key={t.id} task={t} all={tasks} />
                  ))}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

function Card({ task, all }: { task: Task; all: Task[] }) {
  const openTask = useStore((s) => s.openTask);
  const allApprovals = useStore((s) => s.approvals);
  const approvals = allApprovals.filter((a) => a.taskId === task.id);
  const waitingOn = all.filter((t) => task.dependsOn.includes(t.id) && t.status !== "done");
  const live = task.status === "running" || task.status === "awaiting_approval";

  return (
    <button
      onClick={() => openTask(task.id)}
      className={cx(
        "w-full rounded-lg bg-panel-2 p-2.5 text-left ring-1 ring-line hover:ring-[#3a404c]",
        task.status === "awaiting_approval" && "ring-amber-400/50 pulse-ring",
      )}
    >
      <div className="flex items-start gap-1.5">
        {task.kind === "plan" && <Sparkles className="mt-0.5 size-3.5 shrink-0 text-accent" />}
        <p className="line-clamp-3 text-[13px] leading-snug">{task.title}</p>
      </div>
      <div className="mt-2 flex items-center gap-1.5 text-[11px] text-faint">
        <span className="rounded bg-[#0f1115] px-1.5 py-0.5 font-mono text-dim ring-1 ring-line">{task.assignee}</span>
        {task.writesCode && <GitBranch className="size-3" />}
        {live && <span className="ml-auto">{duration(task.startedAt, null)}</span>}
        {!live && task.finishedAt && <span className="ml-auto">{duration(task.startedAt, task.finishedAt)}</span>}
      </div>
      {approvals.length > 0 && (
        <p className="mt-2 line-clamp-2 font-mono text-[11px] text-amber-200">⏳ {approvals[0].title}</p>
      )}
      {waitingOn.length > 0 && (
        <p className="mt-2 line-clamp-2 text-[11px] text-indigo-200/80">Espera a: {waitingOn.map((w) => w.title).join(", ")}</p>
      )}
      {task.status === "failed" && task.error && <p className="mt-2 line-clamp-2 text-[11px] text-rose-300">{task.error}</p>}
    </button>
  );
}

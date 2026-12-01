import { useMemo, useState } from "react";
import { Background, Controls, Handle, Position, ReactFlow, type Edge, type Node, type NodeProps } from "@xyflow/react";
import { GitBranch, Sparkles } from "lucide-react";
import type { Task } from "../lib/api";
import { useStore } from "../lib/store";
import { STATUS } from "../lib/status";
import { filterTasks, GoalFilter } from "./BoardTab";
import { cx, Empty, StatusChip } from "./ui";

type TaskNode = Node<{ task: Task }, "task">;

function TaskNodeView({ data }: NodeProps<TaskNode>) {
  const t = data.task;
  return (
    <div
      className={cx(
        "w-[230px] rounded-lg bg-panel-2 p-2.5 ring-1 ring-line",
        t.status === "draft" && "opacity-70 ring-dashed",
        t.status === "awaiting_approval" && "ring-amber-400/60 pulse-ring",
        t.status === "running" && "ring-sky-400/50",
      )}
    >
      <Handle type="target" position={Position.Left} className="!size-2 !border-0 !bg-[#3a404c]" />
      <div className="flex items-start gap-1.5">
        {t.kind === "plan" && <Sparkles className="mt-0.5 size-3.5 shrink-0 text-accent" />}
        <p className="line-clamp-2 text-[12.5px] leading-snug text-ink">{t.title}</p>
      </div>
      <div className="mt-2 flex items-center gap-1.5">
        <StatusChip status={t.status} />
        {t.writesCode && <GitBranch className="size-3 text-faint" />}
        <span className="ml-auto font-mono text-[10.5px] text-dim">{t.assignee}</span>
      </div>
      <Handle type="source" position={Position.Right} className="!size-2 !border-0 !bg-[#3a404c]" />
    </div>
  );
}

const nodeTypes = { task: TaskNodeView };

/** Columnas por profundidad de dependencias; el plan va primero. */
function layout(tasks: Task[]): { nodes: TaskNode[]; edges: Edge[] } {
  const byId = new Map(tasks.map((t) => [t.id, t]));
  const depth = new Map<string, number>();
  const visit = (t: Task, stack: Set<string>): number => {
    if (depth.has(t.id)) return depth.get(t.id)!;
    if (stack.has(t.id)) return 0;
    stack.add(t.id);
    const deps = t.dependsOn.map((d) => byId.get(d)).filter(Boolean) as Task[];
    const base = t.kind === "plan" ? 0 : 1;
    const d = deps.length ? Math.max(...deps.map((x) => visit(x, stack))) + 1 : base;
    stack.delete(t.id);
    depth.set(t.id, d);
    return d;
  };
  tasks.forEach((t) => visit(t, new Set()));
  const rows = new Map<number, number>();
  const nodes: TaskNode[] = tasks.map((t) => {
    const d = depth.get(t.id) ?? 0;
    const r = rows.get(d) ?? 0;
    rows.set(d, r + 1);
    return { id: t.id, type: "task", position: { x: d * 290, y: r * 120 }, data: { task: t } };
  });
  const edges: Edge[] = [];
  for (const t of tasks) {
    for (const d of t.dependsOn) {
      if (!byId.has(d)) continue;
      const active = t.status === "blocked" || t.status === "running";
      edges.push({
        id: `${d}->${t.id}`,
        source: d,
        target: t.id,
        animated: active,
        style: { stroke: active ? "#818cf8" : "#3a404c", strokeWidth: 1.5 },
      });
    }
    // El plan alimenta las tareas raíz de su meta.
    if (t.kind === "work" && t.dependsOn.length === 0 && t.goalId) {
      const plan = tasks.find((p) => p.kind === "plan" && p.goalId === t.goalId);
      if (plan) {
        edges.push({
          id: `${plan.id}->${t.id}`,
          source: plan.id,
          target: t.id,
          style: { stroke: "#f5b83d55", strokeDasharray: "4 4" },
        });
      }
    }
  }
  return { nodes, edges };
}

export function GraphTab() {
  const tasks = useStore((s) => s.tasks);
  const goals = useStore((s) => s.goals);
  const openTask = useStore((s) => s.openTask);
  const [goal, setGoal] = useState(goals[0]?.id ?? "");
  const visible = filterTasks(tasks, goal);
  const { nodes, edges } = useMemo(() => layout(visible), [visible]);

  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center gap-3 border-b border-line px-5 py-3">
        <GoalFilter value={goal} onChange={setGoal} />
        <div className="ml-auto flex flex-wrap items-center gap-3 text-[11px] text-faint">
          {(["blocked", "running", "awaiting_approval", "review", "done", "failed"] as const).map((s) => (
            <span key={s} className="flex items-center gap-1">
              <span className={cx("size-2 rounded-full", STATUS[s].dot)} /> {STATUS[s].label}
            </span>
          ))}
        </div>
      </div>
      <div className="min-h-0 flex-1">
        {visible.length === 0 ? (
          <div className="p-6">
            <Empty title="Sin tareas que mostrar" />
          </div>
        ) : (
          <ReactFlow
            nodes={nodes}
            edges={edges}
            nodeTypes={nodeTypes}
            fitView
            fitViewOptions={{ padding: 0.2, maxZoom: 1.1 }}
            nodesConnectable={false}
            onNodeClick={(_, n) => openTask(n.id)}
            proOptions={{ hideAttribution: true }}
          >
            <Background color="#262a32" gap={22} />
            <Controls showInteractive={false} />
          </ReactFlow>
        )}
      </div>
    </div>
  );
}

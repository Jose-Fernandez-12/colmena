import { useEffect, useMemo, useRef, useState } from "react";
import {
  ChevronDown, ChevronRight, GitBranch, GitMerge, LoaderCircle, MessageSquare, Pencil, Play, Plus, RotateCcw,
  ShieldCheck, ShieldQuestion, Sparkles, Trash2, UserRound,
} from "lucide-react";
import { api, errText, type Goal, type Settings, type Task } from "../lib/api";
import { agentFor, useAssignees, useStore } from "../lib/store";
import { duration, since } from "../lib/status";
import { Composer, Pill, SettingsPills } from "./Composer";
import { Markdown } from "./Markdown";
import { Avatar, Button, cx, Input, StatusChip, Textarea } from "./ui";

type Item = { kind: "goal"; at: number; goal: Goal } | { kind: "direct"; at: number; task: Task };

/** La pestaña Metas es el chat principal del proyecto: conversación arriba, caja de texto abajo. */
export function GoalTab() {
  const goals = useStore((s) => s.goals);
  const tasks = useStore((s) => s.tasks);
  const project = useStore((s) => s.projects.find((p) => p.id === s.projectId))!;
  const scroller = useRef<HTMLDivElement>(null);

  const items = useMemo<Item[]>(() => {
    const list: Item[] = [
      ...goals.map((g) => ({ kind: "goal" as const, at: g.createdAt, goal: g })),
      ...tasks.filter((t) => !t.goalId).map((t) => ({ kind: "direct" as const, at: t.createdAt, task: t })),
    ];
    return list.sort((a, b) => a.at - b.at);
  }, [goals, tasks]);

  useEffect(() => {
    const el = scroller.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [items.length]);

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto">
        {items.length === 0 ? (
          <div className="mx-auto flex h-full max-w-3xl flex-col justify-center px-6">
            <Sparkles className="size-7 text-accent" />
            <h2 className="mt-3 text-[22px] font-semibold tracking-tight">¿Qué hacemos en {project.name}?</h2>
            <p className="mt-2 max-w-xl text-[13.5px] leading-relaxed text-dim">
              Escribe abajo una meta, un plan o una idea. El orquestador decide si la hace un agente o la reparte en tareas, y tú
              revisas el plan antes de lanzarlo. También puedes hablar directamente con un agente o bot.
            </p>
          </div>
        ) : (
          <div className="mx-auto max-w-3xl space-y-10 px-6 py-8">
            {items.map((it) =>
              it.kind === "goal" ? (
                <GoalThread key={it.goal.id} goal={it.goal} tasks={tasks.filter((t) => t.goalId === it.goal.id)} />
              ) : (
                <DirectThread key={it.task.id} task={it.task} />
              ),
            )}
          </div>
        )}
      </div>
      <div className="mx-auto w-full max-w-3xl px-6 pb-5 pt-2">
        <NewWork />
      </div>
    </div>
  );
}

// ---------- Piezas comunes ----------

function UserBubble({ text, at }: { text: string; at: number }) {
  return (
    <div className="flex flex-col items-end gap-1">
      <div className="max-w-[88%] rounded-2xl rounded-br-md bg-[#232833] px-4 py-3 ring-1 ring-[#2f3542]">
        <p className="whitespace-pre-wrap text-[14px] leading-relaxed text-ink selectable">{text}</p>
      </div>
      <span className="pr-1 text-[11px] text-faint">hace {since(at)}</span>
    </div>
  );
}

function useLabel() {
  const agents = useStore((s) => s.agents);
  const bots = useStore((s) => s.bots);
  return (slug: string | null | undefined) => {
    const { agent, bot } = agentFor(slug, agents, bots);
    return bot?.name ?? agent?.name ?? slug ?? "sin asignar";
  };
}

/** Pasos del plan: cada tarea va en el paso siguiente al de sus dependencias. */
function phases(tasks: Task[]): Task[][] {
  const byId = new Map(tasks.map((t) => [t.id, t]));
  const depth = new Map<string, number>();
  const visit = (t: Task, stack: Set<string>): number => {
    if (depth.has(t.id)) return depth.get(t.id)!;
    if (stack.has(t.id)) return 0;
    stack.add(t.id);
    const deps = t.dependsOn.map((d) => byId.get(d)).filter(Boolean) as Task[];
    const d = deps.length ? Math.max(...deps.map((x) => visit(x, stack))) + 1 : 0;
    stack.delete(t.id);
    depth.set(t.id, d);
    return d;
  };
  tasks.forEach((t) => visit(t, new Set()));
  const out: Task[][] = [];
  for (const t of [...tasks].sort((a, b) => a.sort - b.sort)) {
    const d = depth.get(t.id) ?? 0;
    (out[d] ??= []).push(t);
  }
  return out.filter(Boolean);
}

function PhaseLabel({ index, count }: { index: number; count: number }) {
  return (
    <p className="mb-2 mt-5 flex items-center gap-2 text-[11px] font-semibold uppercase tracking-wider text-faint first:mt-0">
      Paso {index + 1}
      {count > 1 && <span className="font-normal normal-case tracking-normal text-faint">· {count} en paralelo</span>}
    </p>
  );
}

// ---------- Meta + respuesta del orquestador ----------

function GoalThread({ goal, tasks }: { goal: Goal; tasks: Task[] }) {
  const run = useStore((s) => s.run);
  const openTask = useStore((s) => s.openTask);
  const label = useLabel();
  const plan = tasks.find((t) => t.kind === "plan");
  const work = tasks.filter((t) => t.kind === "work");
  const drafts = work.filter((t) => t.status === "draft");
  const launched = work.filter((t) => t.status !== "draft");
  const planning = plan && ["queued", "running", "awaiting_approval"].includes(plan.status);
  const orchName = label(plan?.assignee);

  return (
    <section className="space-y-4">
      <UserBubble text={goal.text} at={goal.createdAt} />

      <div className="flex gap-3">
        <Avatar name={orchName} size={30} />
        <div className="min-w-0 flex-1 space-y-4">
          <div className="flex items-center gap-2 pt-1">
            <span className="text-[13px] font-medium">{orchName}</span>
            <span className="text-[12px] text-faint">orquestador</span>
            <div className="ml-auto flex items-center gap-1">
              {plan && (
                <Button size="sm" variant="ghost" onClick={() => openTask(plan.id)} title="Conversar con el orquestador sobre este plan">
                  <MessageSquare className="size-3.5" /> Conversación
                </Button>
              )}
              <Button
                size="sm"
                variant="ghost"
                title="Borrar meta"
                onClick={() => {
                  if (confirm("¿Borrar esta meta y sus tareas?")) void run(() => api.deleteGoal(goal.id, goal.projectId));
                }}
              >
                <Trash2 className="size-3.5" />
              </Button>
            </div>
          </div>

          {planning && (
            <p className="flex items-center gap-2 text-[13.5px] text-sky-300">
              <LoaderCircle className="size-4 animate-spin" /> Revisando la meta y preparando el plan…
            </p>
          )}
          {plan?.status === "failed" && (
            <div className="rounded-xl bg-rose-500/10 p-3 text-[13px] text-rose-200 ring-1 ring-rose-500/30">
              No pude preparar el plan: {plan.error?.split("\n")[0]}
              <div className="mt-2 flex gap-2">
                <Button size="sm" onClick={() => run(() => api.restartTask(plan.id))}>
                  <RotateCcw className="size-3.5" /> Reintentar
                </Button>
              </div>
            </div>
          )}
          {goal.rationale && <p className="text-[14px] leading-relaxed text-ink">{goal.rationale}</p>}

          {drafts.length > 0 && <PlanReview goal={goal} drafts={drafts} siblings={work} />}
          {launched.length > 0 && <PlanProgress tasks={launched} all={work} />}
        </div>
      </div>
    </section>
  );
}

// ---------- Revisión del plan (borrador) ----------

function PlanReview({ goal, drafts, siblings }: { goal: Goal; drafts: Task[]; siblings: Task[] }) {
  const run = useStore((s) => s.run);
  const project = useStore((s) => s.projects.find((p) => p.id === goal.projectId));
  const label = useLabel();
  const steps = phases(drafts);
  const agentsUsed = new Set(drafts.map((d) => d.assignee)).size;

  return (
    <div className="rounded-2xl bg-panel ring-1 ring-line">
      <div className="flex flex-wrap items-center gap-2 border-b border-line px-4 py-3">
        <div className="min-w-0 flex-1">
          <p className="text-[13.5px] font-semibold">Plan propuesto</p>
          <p className="text-[12px] text-faint">
            {drafts.length} tareas · {agentsUsed} {agentsUsed === 1 ? "agente" : "agentes"} · {steps.length} pasos — revísalo y lánzalo
          </p>
        </div>
        {project && (
          <button
            onClick={() => run(() => api.updateProject({ ...project, autoApprove: !project.autoApprove }))}
            title="Si está activo, los agentes no se detienen a pedirte permiso"
            className={cx(
              "flex h-7 items-center gap-1.5 rounded-lg px-2 text-[12px] ring-1",
              project.autoApprove ? "text-emerald-200 ring-emerald-400/30" : "text-amber-200 ring-amber-400/30",
            )}
          >
            {project.autoApprove ? <ShieldCheck className="size-3.5" /> : <ShieldQuestion className="size-3.5" />}
            {project.autoApprove ? "Permisos automáticos" : "Pedir permiso"}
          </button>
        )}
        <Button size="sm" onClick={() => run(() => api.addDraftTask(goal.id, goal.projectId))}>
          <Plus className="size-3.5" /> Tarea
        </Button>
        <Button size="sm" variant="primary" onClick={() => run(() => api.launchGoal(goal.id, goal.projectId))}>
          <Play className="size-3.5" /> Lanzar plan
        </Button>
      </div>
      <div className="p-4">
        {steps.map((group, i) => (
          <div key={i}>
            <PhaseLabel index={i} count={group.length} />
            <div className="space-y-2">
              {group.map((t) => (
                <DraftCard key={t.id} task={t} siblings={siblings} label={label} />
              ))}
            </div>
          </div>
        ))}
      </div>
    </div>
  );
}

function DraftCard({ task, siblings, label }: { task: Task; siblings: Task[]; label: (s: string | null) => string }) {
  const run = useStore((s) => s.run);
  const notify = useStore((s) => s.notify);
  const assignees = useAssignees();
  const [editing, setEditing] = useState(false);
  const [open, setOpen] = useState(false);
  const [t, setT] = useState(task);
  const serverKey = JSON.stringify([task.title, task.instructions, task.assignee, task.dependsOn, task.writesCode]);
  useEffect(() => setT(task), [serverKey]); // eslint-disable-line react-hooks/exhaustive-deps

  const save = async (next: Task) => {
    setT(next);
    try {
      await api.updateTask(next);
    } catch (e) {
      notify(errText(e));
      setT(task);
    }
  };
  const others = siblings.filter((s) => s.id !== task.id);
  const deps = others.filter((o) => t.dependsOn.includes(o.id));
  const people = assignees.map((a) => ({ value: a.slug, name: a.kind === "bot" ? `${a.label} (bot)` : a.label }));

  return (
    <div className="rounded-xl bg-panel-2 p-3.5 ring-1 ring-line">
      <div className="flex items-start gap-3">
        <Avatar name={label(t.assignee)} size={28} />
        <div className="min-w-0 flex-1">
          {editing ? (
            <Input value={t.title} onChange={(e) => setT({ ...t, title: e.target.value })} onBlur={() => save(t)} />
          ) : (
            <p className="text-[13.5px] font-medium leading-snug">{t.title}</p>
          )}
          <div className="mt-1 flex flex-wrap items-center gap-1">
            <Pill value={t.assignee ?? ""} onChange={(v) => save({ ...t, assignee: v })} options={people} title="Quién la hace" />
            <button
              onClick={() => save({ ...t, writesCode: !t.writesCode })}
              title="Si modifica archivos, trabaja en su propio git worktree"
              className={cx(
                "flex h-7 items-center gap-1 rounded-lg px-2 text-[12px] hover:bg-[#262a33]",
                t.writesCode ? "text-violet-200" : "text-faint",
              )}
            >
              <GitBranch className="size-3.5" /> {t.writesCode ? "Modifica archivos" : "Solo lectura"}
            </button>
          </div>
        </div>
        <div className="flex shrink-0 gap-0.5">
          <Button size="sm" variant={editing ? "subtle" : "ghost"} onClick={() => setEditing((v) => !v)} title="Editar">
            <Pencil className="size-3.5" />
          </Button>
          <Button size="sm" variant="ghost" onClick={() => run(() => api.deleteTask(task.id))} title="Quitar del plan">
            <Trash2 className="size-3.5" />
          </Button>
        </div>
      </div>

      <div className="ml-10 mt-2.5">
        {editing ? (
          <>
            <Textarea rows={5} value={t.instructions} onChange={(e) => setT({ ...t, instructions: e.target.value })} onBlur={() => save(t)} />
            {others.length > 0 && (
              <div className="mt-2.5 flex flex-wrap items-center gap-1.5">
                <span className="text-[11.5px] text-faint">Empieza después de:</span>
                {others.map((o) => {
                  const on = t.dependsOn.includes(o.id);
                  return (
                    <button
                      key={o.id}
                      onClick={() => save({ ...t, dependsOn: on ? t.dependsOn.filter((d) => d !== o.id) : [...t.dependsOn, o.id] })}
                      className={cx(
                        "rounded-full px-2 py-0.5 text-[11.5px] ring-1",
                        on ? "bg-indigo-400/20 text-indigo-100 ring-indigo-400/40" : "text-faint ring-line hover:text-dim",
                      )}
                    >
                      {o.title}
                    </button>
                  );
                })}
              </div>
            )}
            <div className="mt-2.5 flex justify-end">
              <Button size="sm" onClick={() => setEditing(false)}>
                Listo
              </Button>
            </div>
          </>
        ) : (
          <>
            <button onClick={() => setOpen((v) => !v)} className="block w-full text-left">
              <p className={cx("whitespace-pre-wrap text-[13px] leading-relaxed text-dim", !open && "line-clamp-3")}>
                {t.instructions || "Sin instrucciones todavía. Pulsa el lápiz para escribirlas."}
              </p>
            </button>
            {deps.length > 0 && (
              <p className="mt-2 text-[12px] text-indigo-200/80">Empieza después de: {deps.map((d) => d.title).join(", ")}</p>
            )}
          </>
        )}
      </div>
    </div>
  );
}

// ---------- Progreso del plan lanzado ----------

function PlanProgress({ tasks, all }: { tasks: Task[]; all: Task[] }) {
  const done = tasks.filter((t) => t.status === "done").length;
  const steps = phases(tasks);
  return (
    <div className="rounded-2xl bg-panel ring-1 ring-line">
      <div className="flex items-center gap-3 border-b border-line px-4 py-3">
        <p className="text-[13.5px] font-semibold">Progreso</p>
        <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-[#262a33]">
          <div className="h-full rounded-full bg-emerald-400/80 transition-all" style={{ width: `${(done / tasks.length) * 100}%` }} />
        </div>
        <span className="text-[12px] text-faint">
          {done}/{tasks.length} hechas
        </span>
      </div>
      <div className="p-3">
        {steps.map((group, i) => (
          <div key={i}>
            <div className="px-1">
              <PhaseLabel index={i} count={group.length} />
            </div>
            <div className="space-y-1">
              {group.map((t) => (
                <TaskRow key={t.id} task={t} all={all} />
              ))}
            </div>
          </div>
        ))}
      </div>
    </div>
  );
}

function TaskRow({ task, all }: { task: Task; all: Task[] }) {
  const run = useStore((s) => s.run);
  const openTask = useStore((s) => s.openTask);
  const approvals = useStore((s) => s.approvals);
  const label = useLabel();
  const [open, setOpen] = useState(false);
  const waitingOn = all.filter((t) => task.dependsOn.includes(t.id) && t.status !== "done");
  const pending = approvals.filter((a) => a.taskId === task.id);
  const live = task.status === "running" || task.status === "awaiting_approval";

  return (
    <div className={cx("rounded-xl", open ? "bg-panel-2 ring-1 ring-line" : "hover:bg-panel-2/60")}>
      <button onClick={() => setOpen((v) => !v)} className="flex w-full items-center gap-3 px-3 py-2.5 text-left">
        {open ? <ChevronDown className="size-3.5 shrink-0 text-faint" /> : <ChevronRight className="size-3.5 shrink-0 text-faint" />}
        <Avatar name={label(task.assignee)} size={24} />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[13.5px]">{task.title}</span>
          <span className="block truncate text-[11.5px] text-faint">
            {label(task.assignee)}
            {task.startedAt ? ` · ${duration(task.startedAt, live ? null : task.finishedAt)}` : ""}
            {pending.length > 0 ? ` · pide permiso: ${pending[0].title}` : ""}
            {task.status === "blocked" && waitingOn.length > 0 ? ` · espera a ${waitingOn.map((w) => w.title).join(", ")}` : ""}
          </span>
        </span>
        <StatusChip status={task.status} />
      </button>
      {open && (
        <div className="space-y-4 px-4 pb-4 pl-[3.25rem]">
          <div>
            <p className="mb-1 text-[11px] font-semibold uppercase tracking-wider text-faint">Qué tiene que hacer</p>
            <p className="whitespace-pre-wrap text-[13px] leading-relaxed text-dim selectable">{task.instructions || "—"}</p>
          </div>
          {task.summary && (
            <div>
              <p className="mb-1 text-[11px] font-semibold uppercase tracking-wider text-emerald-200/70">Resultado</p>
              <Markdown text={task.summary} />
            </div>
          )}
          {task.error && task.status === "failed" && (
            <p className="whitespace-pre-wrap rounded-lg bg-rose-500/10 p-2.5 font-mono text-[12px] text-rose-200 ring-1 ring-rose-500/30">
              {task.error.split("\n").slice(0, 4).join("\n")}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            <Button size="sm" onClick={() => openTask(task.id)}>
              <MessageSquare className="size-3.5" /> Abrir chat
            </Button>
            {task.status === "review" && (
              <Button size="sm" variant="primary" onClick={() => run(() => api.mergeTask(task.id))}>
                <GitMerge className="size-3.5" /> Fusionar cambios
              </Button>
            )}
            {(task.status === "failed" || task.status === "cancelled") && (
              <Button size="sm" onClick={() => run(() => api.restartTask(task.id))}>
                <RotateCcw className="size-3.5" /> Reanudar
              </Button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

// ---------- Tarea directa ----------

function DirectThread({ task }: { task: Task }) {
  const openTask = useStore((s) => s.openTask);
  const label = useLabel();
  const name = label(task.assignee);
  const live = task.status === "running" || task.status === "awaiting_approval";
  return (
    <section className="space-y-4">
      <UserBubble text={task.instructions || task.title} at={task.createdAt} />
      <div className="flex gap-3">
        <Avatar name={name} size={30} />
        <div className="min-w-0 flex-1 space-y-2.5">
          <div className="flex items-center gap-2 pt-1">
            <span className="text-[13px] font-medium">{name}</span>
            <StatusChip status={task.status} />
            <Button size="sm" variant="ghost" className="ml-auto" onClick={() => openTask(task.id)}>
              <MessageSquare className="size-3.5" /> Abrir chat
            </Button>
          </div>
          {live && (
            <p className="flex items-center gap-2 text-[13px] text-sky-300">
              <LoaderCircle className="size-3.5 animate-spin" /> Trabajando…
            </p>
          )}
          {task.summary && <Markdown text={task.summary} />}
          {task.status === "failed" && task.error && <p className="text-[12.5px] text-rose-300">{task.error.split("\n")[0]}</p>}
        </div>
      </div>
    </section>
  );
}

// ---------- Caja de texto ----------

function NewWork() {
  const project = useStore((s) => s.projects.find((p) => p.id === s.projectId))!;
  const agents = useStore((s) => s.agents);
  const bots = useStore((s) => s.bots);
  const run = useStore((s) => s.run);
  const openTask = useStore((s) => s.openTask);
  const assignees = useAssignees();
  const [mode, setMode] = useState<"goal" | "direct">("goal");
  const [text, setText] = useState("");
  const [assignee, setAssignee] = useState<string | null>(null);
  const [writes, setWrites] = useState(true);
  const [settings, setSettings] = useState<Settings>({});
  const [busy, setBusy] = useState(false);

  const orch = project.orchestrator ?? agents.find((a) => a.enabled)?.slug ?? "";
  const target = assignee ?? orch;
  const { agent, bot } = agentFor(target, agents, bots);
  const inherited: Settings = { ...(agent?.model ? { model: agent.model } : {}), ...(bot?.settings ?? {}) };
  const people = assignees.map((a) => ({ value: a.slug, name: a.kind === "bot" ? `${a.label} (bot)` : a.label }));

  const submit = async () => {
    if (!text.trim()) return;
    setBusy(true);
    if (mode === "goal") {
      const ok = await run(() => api.createGoal(project.id, text));
      if (ok) setText("");
    } else {
      const t = await run(() => api.createTask(project.id, "", text, target, writes, settings));
      if (t) {
        setText("");
        openTask(t.id);
      }
    }
    setBusy(false);
  };

  return (
    <Composer
      value={text}
      onChange={setText}
      onSubmit={submit}
      busy={busy}
      placeholder={mode === "goal" ? "Describe una meta, un plan o una idea…" : `Pídele algo a ${agent?.name ?? "un agente"}…`}
      commands={mode === "direct" ? (agent?.meta?.commands ?? []) : []}
      footer={
        <>
          <Pill
            value={mode}
            onChange={(v) => setMode(v as "goal" | "direct")}
            icon={mode === "goal" ? <Sparkles className="size-3.5 text-accent" /> : <UserRound className="size-3.5" />}
            options={[
              { value: "goal", name: "Meta para el orquestador" },
              { value: "direct", name: "Tarea directa" },
            ]}
          />
          <span className="mx-1 h-4 w-px bg-line" />
          {mode === "goal" ? (
            <Pill
              title="Orquestador del proyecto"
              value={orch}
              onChange={(v) => run(() => api.updateProject({ ...project, orchestrator: v }))}
              options={people}
              icon={<span className="text-[11px] text-faint">orquesta</span>}
            />
          ) : (
            <>
              <Pill
                title="Quién hace la tarea"
                value={target}
                onChange={(v) => {
                  setAssignee(v);
                  setSettings({});
                }}
                options={people}
              />
              <SettingsPills options={agent?.meta?.options} value={settings} inherited={inherited} onChange={setSettings} />
              <button
                onClick={() => setWrites((w) => !w)}
                title="Si modifica archivos, trabaja en su propio git worktree y luego apruebas la fusión"
                className={cx(
                  "flex h-7 items-center gap-1 rounded-lg px-2 text-[12.5px] hover:bg-[#262a33]",
                  writes ? "text-violet-200" : "text-faint hover:text-dim",
                )}
              >
                <GitBranch className="size-3.5" /> {writes ? "Modifica archivos" : "Solo lectura"}
              </button>
            </>
          )}
        </>
      }
    />
  );
}

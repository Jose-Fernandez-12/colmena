import { useEffect, useState } from "react";
import { BookOpen, Brain, ChevronDown, ChevronRight, Pencil, Save } from "lucide-react";
import { api, type ProjectMemory, type Task } from "../lib/api";
import { agentFor, useStore } from "../lib/store";
import { since } from "../lib/status";
import { Markdown } from "./Markdown";
import { Avatar, Button, cx, StatusChip, Textarea } from "./ui";

/** Equipo del proyecto: qué hizo cada agente y, si quieres verla, su memoria. */
export function MemoryTab() {
  const projectId = useStore((s) => s.projectId)!;
  const tasks = useStore((s) => s.tasks);
  const agents = useStore((s) => s.agents);
  const bots = useStore((s) => s.bots);
  const run = useStore((s) => s.run);
  const [mem, setMem] = useState<ProjectMemory | null>(null);

  const load = async () => setMem((await run(() => api.readMemory(projectId))) ?? null);
  useEffect(() => {
    void load();
  }, [projectId, tasks.filter((t) => t.status === "done").length]); // eslint-disable-line react-hooks/exhaustive-deps

  if (!mem) return null;

  const slugs = Array.from(
    new Set([...tasks.filter((t) => t.assignee && t.status !== "draft").map((t) => t.assignee!), ...mem.agents.map((a) => a.slug)]),
  );
  const members = slugs
    .map((slug) => {
      const work = tasks
        .filter((t) => t.assignee === slug && t.status !== "draft")
        .sort((a, b) => (b.finishedAt ?? b.startedAt ?? b.createdAt) - (a.finishedAt ?? a.startedAt ?? a.createdAt));
      const last = work[0] ? (work[0].lastActivity ?? work[0].finishedAt ?? work[0].createdAt) : 0;
      return { slug, work, last, memory: mem.agents.find((a) => a.slug === slug)?.content ?? "" };
    })
    .sort((a, b) => b.last - a.last);

  return (
    <div className="mx-auto max-w-4xl space-y-6 px-6 py-6">
      <ProjectContext mem={mem} projectId={projectId} onSaved={load} />

      <div>
        <h2 className="text-[15px] font-semibold">Equipo</h2>
        <p className="text-[12.5px] text-dim">
          Quién ha trabajado en este proyecto y qué hizo. Cada agente guarda un resumen de cada tarea en su memoria y lo lee en la
          siguiente.
        </p>
      </div>
      {members.length === 0 && <p className="text-[13px] text-faint">Aún no ha trabajado ningún agente en este proyecto.</p>}
      <div className="space-y-4">
        {members.map((m) => {
          const { agent, bot } = agentFor(m.slug, agents, bots);
          return (
            <MemberCard
              key={m.slug}
              slug={m.slug}
              name={bot?.name ?? agent?.name ?? m.slug}
              subtitle={bot ? `bot sobre ${agents.find((a) => a.id === bot.agentId)?.name ?? "?"} · ${bot.role}` : agent ? `agente ${agent.kind === "claude" ? "Claude Code" : "ACP"}` : "ya no está registrado"}
              work={m.work}
              memory={m.memory}
              projectId={projectId}
              onSaved={load}
            />
          );
        })}
      </div>
    </div>
  );
}

function ProjectContext({ mem, projectId, onSaved }: { mem: ProjectMemory; projectId: string; onSaved: () => void }) {
  const run = useStore((s) => s.run);
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  return (
    <section className="rounded-2xl bg-panel ring-1 ring-line">
      <button onClick={() => setOpen((v) => !v)} className="flex w-full items-center gap-3 px-4 py-3 text-left">
        <BookOpen className="size-4 text-accent" />
        <span className="flex-1">
          <span className="block text-[13.5px] font-semibold">Contexto del proyecto</span>
          <span className="block text-[12px] text-faint">Lo que todos los agentes leen antes de cada tarea (PROJECT.md)</span>
        </span>
        {open ? <ChevronDown className="size-4 text-faint" /> : <ChevronRight className="size-4 text-faint" />}
      </button>
      {open && (
        <div className="border-t border-line px-4 py-4">
          {editing ? (
            <Editor
              initial={mem.projectMd}
              rows={16}
              onSave={async (c) => {
                await run(() => api.writeProjectMemory(projectId, c));
                setEditing(false);
                onSaved();
              }}
              onCancel={() => setEditing(false)}
            />
          ) : (
            <>
              <Markdown text={mem.projectMd || "_Vacío._"} />
              <div className="mt-3 flex justify-end">
                <Button size="sm" onClick={() => setEditing(true)}>
                  <Pencil className="size-3.5" /> Editar
                </Button>
              </div>
            </>
          )}
        </div>
      )}
    </section>
  );
}

function MemberCard({
  slug, name, subtitle, work, memory, projectId, onSaved,
}: {
  slug: string;
  name: string;
  subtitle: string;
  work: Task[];
  memory: string;
  projectId: string;
  onSaved: () => void;
}) {
  const run = useStore((s) => s.run);
  const openTask = useStore((s) => s.openTask);
  const [showAll, setShowAll] = useState(false);
  const [showMemory, setShowMemory] = useState(false);
  const [editing, setEditing] = useState(false);
  const done = work.filter((t) => t.status === "done").length;
  const active = work.filter((t) => ["running", "awaiting_approval", "queued", "blocked"].includes(t.status)).length;
  const shown = showAll ? work : work.slice(0, 4);

  return (
    <section className="rounded-2xl bg-panel ring-1 ring-line">
      <div className="flex items-center gap-3 px-4 py-3.5">
        <Avatar name={name} size={38} />
        <div className="min-w-0 flex-1">
          <p className="text-[14px] font-semibold">
            {name} <span className="font-mono text-[11.5px] font-normal text-faint">{slug}</span>
          </p>
          <p className="truncate text-[12px] text-faint">{subtitle}</p>
        </div>
        <div className="flex gap-4 text-right">
          <Stat value={done} label="hechas" />
          <Stat value={active} label="en curso" highlight={active > 0} />
        </div>
      </div>

      {work.length > 0 && (
        <div className="border-t border-line px-2 py-2">
          {shown.map((t) => (
            <button
              key={t.id}
              onClick={() => openTask(t.id)}
              className="flex w-full items-start gap-3 rounded-lg px-2.5 py-2 text-left hover:bg-panel-2"
            >
              <span className="min-w-0 flex-1">
                <span className="block truncate text-[13px]">{t.title}</span>
                {t.summary && <span className="mt-0.5 line-clamp-2 block text-[12px] leading-relaxed text-dim">{plain(t.summary)}</span>}
              </span>
              <span className="flex shrink-0 flex-col items-end gap-1">
                <StatusChip status={t.status} />
                <span className="text-[11px] text-faint">hace {since(t.finishedAt ?? t.startedAt ?? t.createdAt)}</span>
              </span>
            </button>
          ))}
          {work.length > 4 && (
            <button onClick={() => setShowAll((v) => !v)} className="px-2.5 py-1.5 text-[12px] text-dim hover:text-ink">
              {showAll ? "Ver menos" : `Ver las ${work.length} tareas`}
            </button>
          )}
        </div>
      )}

      <div className="border-t border-line">
        <button onClick={() => setShowMemory((v) => !v)} className="flex w-full items-center gap-2 px-4 py-2.5 text-left text-[12.5px] text-dim hover:text-ink">
          <Brain className="size-3.5" />
          Memoria guardada
          <span className="text-faint">{memory ? `· ${memory.split("\n### ").length - 1} entradas` : "· vacía"}</span>
          <span className="ml-auto">{showMemory ? <ChevronDown className="size-3.5" /> : <ChevronRight className="size-3.5" />}</span>
        </button>
        {showMemory && (
          <div className="px-4 pb-4">
            {editing ? (
              <Editor
                initial={memory || `# Memoria de ${slug}\n`}
                rows={12}
                onSave={async (c) => {
                  await run(() => api.writeAgentMemory(projectId, slug, c));
                  setEditing(false);
                  onSaved();
                }}
                onCancel={() => setEditing(false)}
              />
            ) : (
              <>
                <div className="max-h-96 overflow-y-auto rounded-xl bg-[#0f1115] p-3 ring-1 ring-line">
                  <Markdown text={memory || "_Aún no ha guardado nada._"} />
                </div>
                <div className="mt-2 flex justify-end">
                  <Button size="sm" variant="ghost" onClick={() => setEditing(true)}>
                    <Pencil className="size-3.5" /> Editar memoria
                  </Button>
                </div>
              </>
            )}
          </div>
        )}
      </div>
    </section>
  );
}

function Stat({ value, label, highlight }: { value: number; label: string; highlight?: boolean }) {
  return (
    <div>
      <p className={cx("text-[16px] font-semibold leading-none", highlight ? "text-sky-300" : "text-ink")}>{value}</p>
      <p className="mt-1 text-[11px] text-faint">{label}</p>
    </div>
  );
}

/** Texto plano breve a partir de Markdown, para listados. */
function plain(md: string) {
  return md.replace(/[#*`>_-]+/g, " ").replace(/\s+/g, " ").trim();
}

function Editor({ initial, rows, onSave, onCancel }: { initial: string; rows: number; onSave: (c: string) => Promise<void>; onCancel: () => void }) {
  const [value, setValue] = useState(initial);
  return (
    <div>
      <Textarea
        rows={rows}
        value={value}
        autoFocus
        onChange={(e) => setValue(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "s" && (e.metaKey || e.ctrlKey)) {
            e.preventDefault();
            void onSave(value);
          }
        }}
        className="font-mono text-[12.5px]"
      />
      <div className="mt-2 flex justify-end gap-2">
        <Button size="sm" variant="ghost" onClick={onCancel}>
          Cancelar
        </Button>
        <Button size="sm" variant="primary" onClick={() => onSave(value)}>
          <Save className="size-3.5" /> Guardar <span className="opacity-60">⌘S</span>
        </Button>
      </div>
    </div>
  );
}

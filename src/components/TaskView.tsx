import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowLeft, Ban, Check, ChevronDown, ChevronRight, CircleAlert, CircleCheck, CircleDashed, FileDiff, FileText,
  FolderOpen, GitBranch, GitMerge, LoaderCircle, PanelRightClose, PanelRightOpen, Play, RotateCcw, Sparkles, Trash2,
  Wrench, X,
} from "lucide-react";
import { api, type AgentEvent, type FileContent, type Settings, type TaskFile } from "../lib/api";
import { agentFor, useStore } from "../lib/store";
import { duration, since } from "../lib/status";
import { Composer, SettingsPills, UsageRing } from "./Composer";
import { UrlButton } from "./TerminalsTab";
import { Markdown } from "./Markdown";
import { Button, cx, StatusChip } from "./ui";

const STALE_MS = 8 * 60_000;

function useNow(every: number) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), every);
    return () => clearInterval(id);
  }, [every]);
  return now;
}

type Tool = { id: string; title: string; status: string; kind: string | null };
type Row =
  | { k: "user"; text: string }
  | { k: "text"; text: string }
  | { k: "thought"; text: string }
  | { k: "tools"; items: Tool[] }
  | { k: "info"; text: string }
  | { k: "error"; text: string };

/** Convierte el registro de eventos en filas de chat. */
function toRows(events: AgentEvent[]): Row[] {
  const rows: Row[] = [];
  const tools = new Map<string, Tool>();
  for (const e of events) {
    const last = rows[rows.length - 1];
    switch (e.type) {
      case "text":
      case "thought":
        if (last && last.k === e.type) last.text += e.text;
        else rows.push({ k: e.type, text: e.text });
        break;
      case "user":
        rows.push({ k: "user", text: e.text });
        break;
      case "tool": {
        const prev = e.id ? tools.get(e.id) : undefined;
        if (prev) {
          if (e.title) prev.title = e.title;
          if (e.status) prev.status = e.status;
          break;
        }
        const t: Tool = { id: e.id, title: e.title ?? "herramienta", status: e.status ?? "", kind: e.kind };
        if (e.id) tools.set(e.id, t);
        if (last && last.k === "tools") last.items.push(t);
        else rows.push({ k: "tools", items: [t] });
        break;
      }
      case "info":
        // Los avisos de permiso ya se ven como tarjetas; el resto, discreto.
        if (!e.text.startsWith("Pide permiso:")) rows.push({ k: "info", text: e.text });
        break;
      case "error":
        rows.push({ k: "error", text: e.text });
        break;
      case "usage":
        break;
    }
  }
  return rows;
}

export function TaskView({ taskId }: { taskId: string }) {
  const task = useStore((s) => s.tasks.find((t) => t.id === taskId));
  const all = useStore((s) => s.tasks);
  const allApprovals = useStore((s) => s.approvals);
  const agents = useStore((s) => s.agents);
  const projects = useStore((s) => s.projects);
  const terms = useStore((s) => s.terms);
  const setView = useStore((s) => s.setView);
  const bots = useStore((s) => s.bots);
  const live = useStore((s) => s.live);
  const openTask = useStore((s) => s.openTask);
  const run = useStore((s) => s.run);

  const [events, setEvents] = useState<AgentEvent[]>([]);
  const [draft, setDraft] = useState("");
  const [showFiles, setShowFiles] = useState(false);
  const [diff, setDiff] = useState<string | null>(null);
  const lastSeq = useRef(useStore.getState().liveTick);
  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const now = useNow(30_000);

  const status = task?.status;
  useEffect(() => {
    let alive = true;
    lastSeq.current = useStore.getState().liveTick;
    void api.taskEvents(taskId).then((evs) => {
      if (alive) setEvents(evs.map((e) => e.data));
    });
    return () => {
      alive = false;
    };
  }, [taskId, status]);

  useEffect(() => {
    const fresh = live.filter((l) => l.seq > lastSeq.current && l.taskId === taskId);
    if (live.length) lastSeq.current = Math.max(lastSeq.current, live[live.length - 1].seq);
    if (fresh.length) setEvents((prev) => [...prev, ...fresh.map((f) => f.event)]);
  }, [live, taskId]);

  const rows = useMemo(() => toRows(events), [events]);
  useEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [rows, allApprovals.length]);

  if (!task) {
    return (
      <div className="p-8 text-dim">
        La tarea ya no existe.{" "}
        <button className="underline" onClick={() => openTask(null)}>
          Volver
        </button>
      </div>
    );
  }

  const approvals = allApprovals.filter((a) => a.taskId === task.id);
  const deps = all.filter((t) => task.dependsOn.includes(t.id));
  const active = task.status === "running" || task.status === "awaiting_approval";
  const waiting = task.status === "queued" || task.status === "blocked";
  const { agent, bot } = agentFor(task.assignee, agents, bots);
  const project = projects.find((p) => p.id === task.projectId);
  const servers = terms.filter((t) => t.taskId === task.id);
  const inherited: Settings = { ...(agent?.model ? { model: agent.model } : {}), ...(bot?.model ? { model: bot.model } : {}), ...(bot?.settings ?? {}) };
  const canChat = !active && !waiting && task.status !== "draft";
  const stale = task.status === "running" && !!task.lastActivity && now - task.lastActivity > STALE_MS;

  const send = async () => {
    const text = draft.trim();
    if (!text) return;
    setDraft("");
    stick.current = true;
    const ok = await run(() => api.sendMessage(task.id, text).then(() => true));
    if (!ok) setDraft(text);
  };

  return (
    <div className="flex h-full min-h-0">
      <div className="flex min-w-0 flex-1 flex-col">
        {/* Cabecera */}
        <div className="flex items-start gap-3 border-b border-line px-5 py-3">
          <button onClick={() => openTask(null)} className="mt-0.5 rounded-md p-1 text-dim hover:bg-panel-2 hover:text-ink" title="Volver">
            <ArrowLeft className="size-4" />
          </button>
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2">
              {task.kind === "plan" && <Sparkles className="size-3.5 shrink-0 text-accent" />}
              <h2 className="truncate text-[14.5px] font-semibold selectable">{task.title}</h2>
            </div>
            <div className="mt-1 flex flex-wrap items-center gap-2 text-[12px] text-dim">
              <StatusChip status={task.status} />
              <span className="rounded bg-panel-2 px-1.5 py-0.5 font-mono text-[11px] ring-1 ring-line">{task.assignee}</span>
              {agent && <span className="text-faint">{agent.name}</span>}
              {task.startedAt && <span className="text-faint">· {duration(task.startedAt, active ? null : task.finishedAt)}</span>}
              {task.branch && (
                <span
                  className="flex items-center gap-1 text-[11.5px] text-violet-200"
                  title={`Esta tarea trabaja en su propia rama «${task.branch}» dentro del repo de ${project?.name ?? "este proyecto"}. Al fusionar, sus cambios pasan a tu rama principal.`}
                >
                  <GitBranch className="size-3" />
                  rama propia en {project?.name ?? "el proyecto"}
                  <span className="font-mono text-[10.5px] text-violet-200/60">{task.branch.replace(/^colmena\//, "")}</span>
                </span>
              )}
              {deps.length > 0 && <span className="truncate text-faint">· después de {deps.map((d) => d.title).join(", ")}</span>}
              {servers.map((s) => (
                <span key={s.id} className="flex items-center gap-1">
                  <button
                    onClick={() => setView({ kind: "project", tab: "terminals" })}
                    title="Ver en Terminales"
                    className={cx("font-mono text-[11px] hover:underline", s.running ? "text-emerald-200" : "text-faint")}
                  >
                    $ {s.command}
                  </button>
                  {s.urls.map((u) => (
                    <UrlButton key={u} url={u} />
                  ))}
                </span>
              ))}
            </div>
          </div>
          <div className="flex shrink-0 flex-wrap items-center justify-end gap-1.5">
            {task.status === "review" && (
              <Button size="sm" variant="primary" onClick={() => run(() => api.mergeTask(task.id))}>
                <GitMerge className="size-3.5" /> Fusionar
              </Button>
            )}
            {task.branch && (
              <Button size="sm" onClick={async () => setDiff((await run(() => api.taskDiff(task.id))) ?? null)}>
                <FileDiff className="size-3.5" /> Diff
              </Button>
            )}
            {(task.status === "failed" || task.status === "cancelled") && (
              <>
                {task.sessionId && (
                  <Button size="sm" variant="primary" onClick={() => run(() => api.restartTask(task.id))} title="Continuar la misma sesión del agente donde lo dejó">
                    <Play className="size-3.5" /> Reanudar
                  </Button>
                )}
                <Button size="sm" onClick={() => run(() => api.retryTask(task.id))} title="Empezar de cero">
                  <RotateCcw className="size-3.5" /> Desde cero
                </Button>
              </>
            )}
            {(waiting || task.status === "draft") && (
              <Button size="sm" variant="danger" onClick={() => run(() => api.cancelTask(task.id))}>
                <Ban className="size-3.5" /> Cancelar
              </Button>
            )}
            {task.worktree && !active && (
              <Button
                size="sm"
                variant="ghost"
                title="Descartar cambios (borra worktree y rama)"
                onClick={() => {
                  if (confirm("¿Descartar los cambios de esta tarea? Se borra su worktree y su rama.")) void run(() => api.discardTask(task.id));
                }}
              >
                <Trash2 className="size-3.5" />
              </Button>
            )}
            {!active && !task.worktree && task.kind === "work" && (
              <Button
                size="sm"
                variant="ghost"
                title="Borrar tarea"
                onClick={async () => {
                  if (!confirm("¿Borrar esta tarea?")) return;
                  await run(() => api.deleteTask(task.id));
                  openTask(null);
                }}
              >
                <Trash2 className="size-3.5" />
              </Button>
            )}
            <Button size="sm" variant={showFiles ? "subtle" : "ghost"} onClick={() => setShowFiles((v) => !v)} title="Archivos y artefactos">
              {showFiles ? <PanelRightClose className="size-3.5" /> : <PanelRightOpen className="size-3.5" />} Archivos
            </Button>
          </div>
        </div>

        {/* Conversación */}
        <div
          ref={scroller}
          onScroll={(e) => {
            const el = e.currentTarget;
            stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
          }}
          className="min-h-0 flex-1 overflow-y-auto"
        >
          <div className="mx-auto max-w-3xl space-y-4 px-6 py-6">
            <UserBubble text={task.instructions || task.title} label={task.kind === "plan" ? "Meta" : "Tarea"} />
            {rows.map((r, i) => (
              <RowView key={i} row={r} />
            ))}
            {task.error && task.status === "failed" && (
              <pre className="whitespace-pre-wrap rounded-xl bg-rose-500/10 p-3 font-mono text-[12px] text-rose-200 ring-1 ring-rose-500/30 selectable">
                {task.error}
              </pre>
            )}
            {task.status === "review" && (
              <div className="rounded-xl bg-violet-400/[0.07] p-3 text-[13px] text-violet-100 ring-1 ring-violet-400/30">
                Los cambios están listos en la rama propia de esta tarea dentro de {project?.name ?? "el proyecto"} (<span className="font-mono">{task.branch}</span>). Revísalos en «Archivos» o «Diff» y pulsa
                «Fusionar» para llevarlos al proyecto, o pídele ajustes al agente aquí abajo.
              </div>
            )}
            {approvals.map((a) => (
              <div key={a.id} className="rounded-xl bg-amber-400/[0.07] p-3.5 ring-1 ring-amber-400/40">
                <p className="text-[12px] font-medium text-amber-200">{agent?.name ?? "El agente"} pide permiso</p>
                <p className="mt-1 break-words font-mono text-[12.5px] text-ink selectable">{a.title}</p>
                {a.detail && a.detail !== "null" && a.detail !== "{}" && (
                  <pre className="mt-2 max-h-48 overflow-auto rounded-lg bg-[#0b0c0f] p-2 font-mono text-[11.5px] text-dim ring-1 ring-line">
                    {a.detail}
                  </pre>
                )}
                <div className="mt-3 flex gap-2">
                  <Button size="sm" variant="primary" onClick={() => run(() => api.resolveApproval(a.id, true))}>
                    <Check className="size-3.5" /> Aprobar
                  </Button>
                  <Button size="sm" variant="danger" onClick={() => run(() => api.resolveApproval(a.id, false))}>
                    <X className="size-3.5" /> Rechazar
                  </Button>
                </div>
              </div>
            ))}
            {stale && (
              <div className="flex items-center gap-3 rounded-xl bg-amber-400/[0.07] p-3 ring-1 ring-amber-400/30">
                <p className="flex-1 text-[13px] text-amber-100">
                  Sin actividad desde hace {since(task.lastActivity)}. Puede que el agente se haya quedado colgado.
                </p>
                <Button size="sm" onClick={() => run(() => api.restartTask(task.id))}>
                  <RotateCcw className="size-3.5" /> Reanudar
                </Button>
              </div>
            )}
            {active && approvals.length === 0 && (
              <p className="flex items-center gap-2 text-[12.5px] text-sky-300">
                <LoaderCircle className="size-3.5 animate-spin" /> {agent?.name ?? "El agente"} está trabajando…
              </p>
            )}
            {waiting && (
              <p className="text-[12.5px] text-faint">
                {task.status === "blocked" ? "Esperando a que terminen las tareas de las que depende." : "En cola: empezará cuando haya un hueco."}
              </p>
            )}
          </div>
        </div>

        {/* Composer */}
        <div className="mx-auto w-full max-w-3xl px-6 pb-4">
          <Composer
            value={draft}
            onChange={setDraft}
            onSubmit={send}
            onStop={() => run(() => api.cancelTask(task.id))}
            busy={active}
            disabled={!canChat && !active}
            placeholder={
              active
                ? "El agente está trabajando…"
                : waiting
                  ? "La tarea aún no ha empezado"
                  : task.status === "draft"
                    ? "Lanza el plan para conversar con esta tarea"
                    : `Responde a ${agent?.name ?? "el agente"}… (/ para comandos)`
            }
            commands={agent?.meta?.commands ?? []}
            footer={
              <SettingsPills
                options={agent?.meta?.options}
                value={task.settings ?? {}}
                inherited={inherited}
                onChange={(next) => run(() => api.setTaskSettings(task.id, next))}
              />
            }
            right={<UsageRing usage={task.usage} />}
          />
          <p className="mt-1.5 px-2 text-[11px] text-faint">
            ↵ enviar · ⇧↵ salto de línea · los cambios de modelo/effort se aplican en el siguiente mensaje
          </p>
        </div>
      </div>

      {showFiles && <FilesPanel taskId={task.id} status={task.status} />}
      {diff !== null && <DiffModal diff={diff} onClose={() => setDiff(null)} />}
    </div>
  );
}

function UserBubble({ text, label }: { text: string; label?: string }) {
  return (
    <div className="flex justify-end">
      <div className="max-w-[85%] rounded-2xl rounded-br-md bg-[#232833] px-4 py-2.5 ring-1 ring-[#2f3542]">
        {label && <p className="mb-0.5 text-[10.5px] uppercase tracking-wider text-faint">{label}</p>}
        <p className="whitespace-pre-wrap text-[13.5px] leading-relaxed text-ink selectable">{text}</p>
      </div>
    </div>
  );
}

function RowView({ row }: { row: Row }) {
  const [open, setOpen] = useState(false);
  switch (row.k) {
    case "user":
      return <UserBubble text={row.text} />;
    case "text":
      return <Markdown text={row.text} />;
    case "thought":
      return (
        <button onClick={() => setOpen((v) => !v)} className="block w-full text-left">
          <p className={cx("whitespace-pre-wrap border-l-2 border-line pl-3 text-[12.5px] italic text-faint", !open && "line-clamp-2")}>
            {row.text.trim()}
          </p>
        </button>
      );
    case "tools": {
      const running = row.items.filter((t) => t.status === "in_progress" || t.status === "pending").length;
      const failed = row.items.filter((t) => t.status === "failed").length;
      const last = row.items[row.items.length - 1];
      return (
        <div className="rounded-xl bg-panel/80 ring-1 ring-line">
          <button onClick={() => setOpen((v) => !v)} className="flex w-full items-center gap-2 px-3 py-2 text-left">
            {open ? <ChevronDown className="size-3.5 text-faint" /> : <ChevronRight className="size-3.5 text-faint" />}
            {running ? (
              <LoaderCircle className="size-3.5 animate-spin text-sky-400" />
            ) : failed ? (
              <CircleAlert className="size-3.5 text-rose-400" />
            ) : (
              <Wrench className="size-3.5 text-faint" />
            )}
            <span className="text-[12px] text-dim">
              {row.items.length === 1 ? "1 acción" : `${row.items.length} acciones`}
            </span>
            {!open && <span className="min-w-0 flex-1 truncate font-mono text-[11.5px] text-faint">{last.title}</span>}
          </button>
          {open && (
            <div className="space-y-1 border-t border-line px-3 py-2">
              {row.items.map((t, i) => (
                <ToolLine key={t.id || i} tool={t} />
              ))}
            </div>
          )}
        </div>
      );
    }
    case "info":
      return <p className="text-center text-[11.5px] text-faint selectable">{row.text}</p>;
    case "error":
      return <pre className="whitespace-pre-wrap font-mono text-[11.5px] text-rose-300 selectable">{row.text}</pre>;
  }
}

function ToolLine({ tool }: { tool: Tool }) {
  const Icon =
    tool.status === "completed" ? CircleCheck : tool.status === "failed" ? CircleAlert : tool.status === "in_progress" ? LoaderCircle : CircleDashed;
  return (
    <div className="flex items-start gap-2">
      <Icon
        className={cx(
          "mt-0.5 size-3.5 shrink-0",
          tool.status === "completed" && "text-emerald-400",
          tool.status === "failed" && "text-rose-400",
          tool.status === "in_progress" && "animate-spin text-sky-400",
          !["completed", "failed", "in_progress"].includes(tool.status) && "text-faint",
        )}
      />
      <span className="break-all font-mono text-[11.5px] text-dim selectable">{tool.title}</span>
    </div>
  );
}

// ---------- Artefactos ----------

const STATUS_LABEL: Record<string, string> = { A: "nuevo", M: "modificado", D: "borrado", R: "renombrado", informe: "informe" };

function FilesPanel({ taskId, status }: { taskId: string; status: string }) {
  const run = useStore((s) => s.run);
  const [files, setFiles] = useState<TaskFile[] | null>(null);
  const [sel, setSel] = useState<TaskFile | null>(null);
  const [content, setContent] = useState<FileContent | null>(null);
  const [raw, setRaw] = useState(false);

  useEffect(() => {
    void run(() => api.taskFiles(taskId)).then((f) => setFiles(f ?? []));
  }, [taskId, status, run]);

  useEffect(() => {
    if (!sel) return setContent(null);
    setRaw(false);
    void run(() => api.readTaskFile(taskId, sel.abs)).then((c) => setContent(c ?? null));
  }, [sel, taskId, run]);

  return (
    <aside className="flex w-[min(560px,45vw)] shrink-0 flex-col border-l border-line bg-panel">
      <div className="border-b border-line px-4 py-3">
        <p className="text-[12.5px] font-semibold">Archivos de la tarea</p>
        <p className="text-[11.5px] text-faint">Lo que el agente creó o cambió, más su informe.</p>
      </div>
      <div className="max-h-[38%] overflow-y-auto border-b border-line py-1">
        {files === null && <p className="px-4 py-2 text-[12px] text-faint">Cargando…</p>}
        {files?.length === 0 && <p className="px-4 py-2 text-[12px] text-faint">Aún no hay archivos.</p>}
        {files?.map((f) => (
          <button
            key={f.abs}
            onClick={() => setSel(f)}
            className={cx("flex w-full items-center gap-2 px-4 py-1.5 text-left hover:bg-panel-2", sel?.abs === f.abs && "bg-panel-2")}
          >
            <FileText className="size-3.5 shrink-0 text-faint" />
            <span className="min-w-0 flex-1 truncate font-mono text-[12px]">{f.path}</span>
            <span
              className={cx(
                "text-[10.5px]",
                f.status === "A" && "text-emerald-300",
                f.status === "D" && "text-rose-300",
                f.status === "informe" && "text-accent",
                !["A", "D", "informe"].includes(f.status) && "text-faint",
              )}
            >
              {STATUS_LABEL[f.status] ?? f.status}
            </span>
          </button>
        ))}
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        {sel && (
          <div className="flex items-center gap-2 border-b border-line px-4 py-2">
            <span className="min-w-0 flex-1 truncate font-mono text-[11.5px] text-dim">{sel.path}</span>
            {content?.kind === "text" && (content.mime === "text/markdown" || content.mime === "text/html") && (
              <Button size="sm" variant="ghost" onClick={() => setRaw((v) => !v)}>
                {raw ? "Vista" : "Código"}
              </Button>
            )}
            <Button size="sm" variant="ghost" onClick={() => run(() => api.revealPath(sel.abs))} title="Mostrar en Finder">
              <FolderOpen className="size-3.5" />
            </Button>
          </div>
        )}
        {sel && content && <Preview content={content} raw={raw} />}
        {!sel && <p className="p-4 text-[12px] text-faint">Elige un archivo para verlo.</p>}
      </div>
    </aside>
  );
}

function Preview({ content, raw }: { content: FileContent; raw: boolean }) {
  if (content.kind === "image") {
    return <img src={`data:${content.mime};base64,${content.content}`} className="m-4 max-w-[calc(100%-2rem)] rounded-lg ring-1 ring-line" />;
  }
  if (content.kind === "binary") return <p className="p-4 text-[12px] text-faint">Archivo binario: no se puede previsualizar.</p>;
  if (!raw && content.mime === "text/markdown") {
    return (
      <div className="p-4">
        <Markdown text={content.content} />
      </div>
    );
  }
  if (!raw && content.mime === "text/html") {
    return <iframe sandbox="" srcDoc={content.content} className="h-full min-h-[420px] w-full bg-white" />;
  }
  return (
    <pre className="p-4 font-mono text-[11.5px] leading-relaxed text-dim selectable">
      {content.content}
      {content.truncated && "\n… (recortado)"}
    </pre>
  );
}

function DiffModal({ diff, onClose }: { diff: string; onClose: () => void }) {
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-8" onClick={onClose}>
      <div className="flex max-h-full w-full max-w-5xl flex-col rounded-xl bg-panel ring-1 ring-line" onClick={(e) => e.stopPropagation()}>
        <div className="flex items-center justify-between border-b border-line px-4 py-2.5">
          <span className="text-[13px] font-medium">Cambios de la tarea</span>
          <button onClick={onClose} className="rounded p-1 text-dim hover:text-ink">
            <X className="size-4" />
          </button>
        </div>
        <pre className="min-h-0 flex-1 overflow-auto p-4 font-mono text-[11.5px] leading-relaxed selectable">
          {diff.trim() === ""
            ? "Sin diferencias."
            : diff.split("\n").map((l, i) => (
                <div
                  key={i}
                  className={cx(
                    l.startsWith("+") && !l.startsWith("+++") && "bg-emerald-500/10 text-emerald-200",
                    l.startsWith("-") && !l.startsWith("---") && "bg-rose-500/10 text-rose-200",
                    l.startsWith("@@") && "text-sky-300",
                    l.startsWith("diff ") && "mt-3 font-semibold text-ink",
                  )}
                >
                  {l || " "}
                </div>
              ))}
        </pre>
      </div>
    </div>
  );
}

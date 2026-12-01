import { useEffect, useState } from "react";
import { Bell, Bot, Check, FolderPlus, Hexagon, Layers, MessagesSquare, Network, Settings2, SquareTerminal, Target, TerminalSquare, Users, X } from "lucide-react";
import { open } from "@tauri-apps/plugin-dialog";
import { useStore, type ProjectTab } from "./lib/store";
import { api } from "./lib/api";
import { Button, cx } from "./components/ui";
import { GoalTab } from "./components/GoalTab";
import { BoardTab } from "./components/BoardTab";
import { GraphTab } from "./components/GraphTab";
import { MemoryTab } from "./components/MemoryTab";
import { SettingsTab } from "./components/SettingsTab";
import { AgentsPage } from "./components/AgentsPage";
import { BotsPage } from "./components/BotsPage";
import { TaskView } from "./components/TaskView";
import { TerminalsTab } from "./components/TerminalsTab";
import { ErrorBoundary } from "./components/ErrorBoundary";

const TABS: { id: ProjectTab; label: string; icon: typeof Target }[] = [
  { id: "goal", label: "Chat", icon: MessagesSquare },
  { id: "board", label: "Tablero", icon: Layers },
  { id: "graph", label: "Grafo", icon: Network },
  { id: "terminals", label: "Terminales", icon: SquareTerminal },
  { id: "memory", label: "Equipo", icon: Users },
  { id: "settings", label: "Ajustes", icon: Settings2 },
];

export default function App() {
  const init = useStore((s) => s.init);
  const toast = useStore((s) => s.toast);
  const view = useStore((s) => s.view);
  const projectId = useStore((s) => s.projectId);
  const setView = useStore((s) => s.setView);
  const viewKey = view.kind === "task" ? `task:${view.taskId}` : view.kind === "project" ? `p:${projectId}:${view.tab}` : view.kind;

  useEffect(() => {
    void init();
  }, [init]);

  return (
    <div className="flex h-full">
      <Sidebar />
      <main className="flex min-w-0 flex-1 flex-col">
        <TopBar />
        <div className="min-h-0 flex-1 overflow-auto">
          <ErrorBoundary key={viewKey} onReset={() => setView({ kind: "project", tab: "board" })}>
          {view.kind === "task" && <TaskView taskId={view.taskId} />}
          {view.kind === "agents" && <AgentsPage />}
          {view.kind === "bots" && <BotsPage />}
          {view.kind === "project" && !projectId && <Welcome />}
          {view.kind === "project" && projectId && (
            <>
              {view.tab === "goal" && <GoalTab />}
              {view.tab === "board" && <BoardTab />}
              {view.tab === "graph" && <GraphTab />}
              {view.tab === "terminals" && <TerminalsTab key={projectId} />}
              {view.tab === "memory" && <MemoryTab key={projectId} />}
              {view.tab === "settings" && <SettingsTab key={projectId} />}
            </>
          )}
          </ErrorBoundary>
        </div>
      </main>
      {toast && (
        <div className="fixed bottom-4 left-1/2 z-50 max-w-xl -translate-x-1/2 rounded-lg bg-rose-950/95 px-4 py-2.5 text-[13px] text-rose-100 shadow-2xl ring-1 ring-rose-500/40 selectable">
          {toast}
        </div>
      )}
    </div>
  );
}

function Sidebar() {
  const projects = useStore((s) => s.projects);
  const projectId = useStore((s) => s.projectId);
  const view = useStore((s) => s.view);
  const approvals = useStore((s) => s.approvals);
  const selectProject = useStore((s) => s.selectProject);
  const setView = useStore((s) => s.setView);
  const run = useStore((s) => s.run);
  const refreshGlobal = useStore((s) => s.refreshGlobal);

  const addProject = async () => {
    const dir = await open({ directory: true, title: "Carpeta del proyecto" });
    if (typeof dir !== "string") return;
    const p = await run(() => api.createProject("", dir));
    if (p) {
      await refreshGlobal();
      selectProject(p.id);
      setView({ kind: "project", tab: "memory" });
    }
  };

  return (
    <aside className="flex w-60 shrink-0 flex-col border-r border-line bg-panel">
      <div data-tauri-drag-region className="flex h-12 items-center gap-2 px-4 pt-1">
        <Hexagon className="size-5 fill-accent/20 text-accent" />
        <span className="font-semibold tracking-tight">Colmena</span>
      </div>
      <div className="flex items-center justify-between px-4 pb-1 pt-3">
        <span className="text-[11px] font-semibold uppercase tracking-wider text-faint">Proyectos</span>
        <button onClick={addProject} className="rounded p-1 text-dim hover:bg-panel-2 hover:text-ink" title="Añadir proyecto">
          <FolderPlus className="size-4" />
        </button>
      </div>
      <nav className="min-h-0 flex-1 space-y-0.5 overflow-auto px-2">
        {projects.map((p) => {
          const waiting = approvals.filter((a) => a.projectId === p.id).length;
          const active = (view.kind === "project" || view.kind === "task") && p.id === projectId;
          return (
            <button
              key={p.id}
              onClick={() => {
                selectProject(p.id);
                if (view.kind !== "project") setView({ kind: "project", tab: "board" });
              }}
              className={cx(
                "flex w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-[13px]",
                active ? "bg-panel-2 text-ink ring-1 ring-line" : "text-dim hover:bg-panel-2/60 hover:text-ink",
              )}
            >
              <span className="truncate">{p.name}</span>
              {waiting > 0 && (
                <span className="ml-auto rounded-full bg-amber-400 px-1.5 text-[10.5px] font-bold text-amber-950">{waiting}</span>
              )}
            </button>
          );
        })}
        {projects.length === 0 && <p className="px-2.5 py-2 text-xs text-faint">Aún no hay proyectos.</p>}
      </nav>
      <div className="space-y-0.5 border-t border-line p-2">
        <SideLink active={view.kind === "agents"} onClick={() => setView({ kind: "agents" })} icon={TerminalSquare} label="Agentes" />
        <SideLink active={view.kind === "bots"} onClick={() => setView({ kind: "bots" })} icon={Bot} label="Bots" />
      </div>
    </aside>
  );
}

function SideLink({ active, onClick, icon: Icon, label }: { active: boolean; onClick: () => void; icon: typeof Bot; label: string }) {
  return (
    <button
      onClick={onClick}
      className={cx(
        "flex w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-[13px]",
        active ? "bg-panel-2 text-ink ring-1 ring-line" : "text-dim hover:bg-panel-2/60 hover:text-ink",
      )}
    >
      <Icon className="size-4" />
      {label}
    </button>
  );
}

function TopBar() {
  const view = useStore((s) => s.view);
  const setView = useStore((s) => s.setView);
  const project = useStore((s) => s.projects.find((p) => p.id === s.projectId));
  const tasks = useStore((s) => s.tasks);
  const liveTerms = useStore((s) => s.terms.filter((t) => t.running).length);

  const title = view.kind === "agents" ? "Agentes" : view.kind === "bots" ? "Bots" : (project?.name ?? "Colmena");
  const tab = view.kind === "project" ? view.tab : view.kind === "task" && view.back.kind === "project" ? view.back.tab : null;
  const running = tasks.filter((t) => t.status === "running" || t.status === "awaiting_approval").length;

  return (
    <header data-tauri-drag-region className="flex h-12 shrink-0 items-center gap-4 border-b border-line px-5">
      <div className="min-w-0">
        <h1 className="truncate text-[14px] font-semibold">{title}</h1>
      </div>
      {(view.kind === "project" || view.kind === "task") && project && (
        <nav className="flex items-center gap-0.5">
          {TABS.map((t) => (
            <button
              key={t.id}
              onClick={() => setView({ kind: "project", tab: t.id })}
              className={cx(
                "flex h-8 items-center gap-1.5 rounded-md px-2.5 text-[13px]",
                view.kind === "project" && tab === t.id ? "bg-panel-2 text-ink ring-1 ring-line" : "text-dim hover:text-ink",
              )}
            >
              <t.icon className="size-3.5" />
              {t.label}
              {t.id === "board" && running > 0 && (
                <span className="rounded-full bg-sky-400/20 px-1.5 text-[10.5px] text-sky-200">{running}</span>
              )}
              {t.id === "terminals" && liveTerms > 0 && (
                <span className="rounded-full bg-emerald-400/20 px-1.5 text-[10.5px] text-emerald-200">{liveTerms}</span>
              )}
            </button>
          ))}
        </nav>
      )}
      <div className="ml-auto">
        <ApprovalsButton />
      </div>
    </header>
  );
}

function ApprovalsButton() {
  const approvals = useStore((s) => s.approvals);
  const projects = useStore((s) => s.projects);
  const openTask = useStore((s) => s.openTask);
  const selectProject = useStore((s) => s.selectProject);
  const run = useStore((s) => s.run);
  const [show, setShow] = useState(false);

  return (
    <div className="relative">
      <Button
        variant={approvals.length ? "primary" : "ghost"}
        size="sm"
        onClick={() => setShow((v) => !v)}
        className={approvals.length ? "pulse-ring" : ""}
      >
        <Bell className="size-3.5" />
        {approvals.length ? `${approvals.length} por aprobar` : "Sin aprobaciones"}
      </Button>
      {show && (
        <div className="absolute right-0 top-10 z-40 w-[440px] rounded-xl bg-panel p-2 shadow-2xl ring-1 ring-line">
          {approvals.length === 0 && <p className="p-3 text-[13px] text-dim">Ningún agente está esperando tu aprobación.</p>}
          <div className="max-h-[60vh] space-y-2 overflow-auto">
            {approvals.map((a) => (
              <div key={a.id} className="rounded-lg bg-panel-2 p-3 ring-1 ring-line">
                <button
                  className="text-left text-[11.5px] text-dim hover:text-ink"
                  onClick={() => {
                    selectProject(a.projectId);
                    openTask(a.taskId);
                    setShow(false);
                  }}
                >
                  {projects.find((p) => p.id === a.projectId)?.name} · {a.taskTitle}
                </button>
                <p className="mt-1 break-words font-mono text-[12px] text-ink selectable">{a.title}</p>
                <div className="mt-2 flex gap-2">
                  <Button size="sm" variant="primary" onClick={() => run(() => api.resolveApproval(a.id, true))}>
                    <Check className="size-3.5" /> Aprobar
                  </Button>
                  <Button size="sm" variant="danger" onClick={() => run(() => api.resolveApproval(a.id, false))}>
                    <X className="size-3.5" /> Rechazar
                  </Button>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

function Welcome() {
  const agents = useStore((s) => s.agents);
  return (
    <div className="mx-auto max-w-2xl px-8 py-16">
      <Hexagon className="size-10 fill-accent/20 text-accent" />
      <h2 className="mt-4 text-2xl font-semibold tracking-tight">Orquesta a tus agentes desde un solo lugar</h2>
      <p className="mt-2 text-dim">
        Crea un proyecto apuntando a una carpeta. Escribe una meta: el orquestador decide si la hace un agente o la reparte en
        tareas con dependencias. Tú apruebas lo que haga falta desde aquí.
      </p>
      <ol className="mt-6 space-y-2 text-[13.5px] text-dim">
        <li>
          1. <span className="text-ink">Agentes detectados:</span>{" "}
          {agents.length ? agents.map((a) => a.name).join(", ") : "ninguno todavía; revisa la sección Agentes."}
        </li>
        <li>
          2. Pulsa <FolderPlus className="inline size-3.5" /> junto a «Proyectos» y elige la carpeta del proyecto.
        </li>
        <li>3. Describe el proyecto en Memoria (PROJECT.md) y escribe tu primera meta.</li>
      </ol>
    </div>
  );
}

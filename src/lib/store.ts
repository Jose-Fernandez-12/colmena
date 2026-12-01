import { create } from "zustand";
import { listen } from "@tauri-apps/api/event";
import { api, errText, type Agent, type AgentEvent, type Approval, type Bot, type Goal, type Project, type Task, type TermInfo } from "./api";

type BaseView = { kind: "project"; tab: ProjectTab } | { kind: "agents" } | { kind: "bots" };
export type View = BaseView | { kind: "task"; taskId: string; back: BaseView };
export type ProjectTab = "goal" | "board" | "graph" | "terminals" | "memory" | "settings";

export interface Live {
  seq: number;
  taskId: string;
  projectId: string;
  event: AgentEvent;
}

interface State {
  projects: Project[];
  agents: Agent[];
  bots: Bot[];
  approvals: Approval[];
  projectId: string | null;
  view: View;
  goals: Goal[];
  tasks: Task[];
  terms: TermInfo[];
  toast: string | null;
  /** Contador de eventos en vivo; cada evento lleva su `seq`. */
  liveTick: number;
  live: Live[];

  init: () => Promise<void>;
  refreshGlobal: () => Promise<void>;
  refreshProject: () => Promise<void>;
  refreshTerms: () => Promise<void>;
  selectProject: (id: string | null) => void;
  setView: (v: View) => void;
  /** Abre la vista de chat de una tarea (null vuelve a la vista anterior). */
  openTask: (id: string | null) => void;
  notify: (msg: string) => void;
  run: <T>(fn: () => Promise<T>) => Promise<T | undefined>;
}

export const useStore = create<State>((set, get) => ({
  projects: [],
  agents: [],
  bots: [],
  approvals: [],
  projectId: null,
  view: { kind: "project", tab: "goal" },
  goals: [],
  tasks: [],
  terms: [],
  toast: null,
  liveTick: 0,
  live: [],

  init: async () => {
    await get().refreshGlobal();
    const saved = safeGet("colmena.project");
    const projects = get().projects;
    const pick = projects.find((p) => p.id === saved)?.id ?? projects[0]?.id ?? null;
    if (pick) get().selectProject(pick);
    else if (projects.length === 0) set({ view: { kind: "project", tab: "goal" } });

    let pending: ReturnType<typeof setTimeout> | null = null;
    await listen<{ projectId: string | null }>("colmena://changed", () => {
      // Agrupar ráfagas de cambios en una sola recarga.
      if (pending) return;
      pending = setTimeout(() => {
        pending = null;
        void get().refreshGlobal();
        void get().refreshProject();
      }, 120);
    });
    await listen<string>("colmena://terms-changed", () => {
      void get().refreshTerms();
    });
    await listen<Omit<Live, "seq">>("colmena://task-event", (e) => {
      const live = get().live;
      const seq = get().liveTick + 1;
      const next = live.length > 600 ? live.slice(-300) : live.slice();
      next.push({ ...e.payload, seq });
      set({ live: next, liveTick: seq });
    });
  },

  refreshGlobal: async () => {
    try {
      const [projects, agents, bots, approvals] = await Promise.all([
        api.listProjects(),
        api.listAgents(),
        api.listBots(),
        api.pendingApprovals(),
      ]);
      set({ projects, agents, bots, approvals });
    } catch (e) {
      get().notify(errText(e));
    }
  },

  refreshProject: async () => {
    const id = get().projectId;
    if (!id) return set({ goals: [], tasks: [] });
    try {
      const [goals, tasks] = await Promise.all([api.listGoals(id), api.listTasks(id)]);
      if (get().projectId === id) set({ goals, tasks });
    } catch (e) {
      get().notify(errText(e));
    }
  },

  refreshTerms: async () => {
    const id = get().projectId;
    if (!id) return set({ terms: [] });
    try {
      const terms = await api.termList(id);
      if (get().projectId === id) set({ terms });
    } catch {
      /* sin terminales */
    }
  },

  selectProject: (id) => {
    safeSet("colmena.project", id ?? "");
    const view = get().view;
    set({
      projectId: id,
      goals: [],
      tasks: [],
      view: view.kind === "project" ? view : { kind: "project", tab: "board" },
    });
    void get().refreshProject();
    void get().refreshTerms();
  },

  setView: (v) => set({ view: v }),
  openTask: (id) => {
    const view = get().view;
    if (id === null) {
      if (view.kind === "task") set({ view: view.back });
      return;
    }
    const back = view.kind === "task" ? view.back : view;
    set({ view: { kind: "task", taskId: id, back } });
  },

  notify: (msg) => {
    set({ toast: msg });
    setTimeout(() => {
      if (get().toast === msg) set({ toast: null });
    }, 6000);
  },

  run: async (fn) => {
    try {
      return await fn();
    } catch (e) {
      get().notify(errText(e));
      return undefined;
    }
  },
}));

function safeGet(k: string): string | null {
  try {
    return localStorage.getItem(k);
  } catch {
    return null;
  }
}

function safeSet(k: string, v: string) {
  try {
    localStorage.setItem(k, v);
  } catch {
    /* sin almacenamiento: no pasa nada */
  }
}

/** Agente real detrás de un identificador (agente o bot). */
export function agentFor(slug: string | null | undefined, agents: Agent[], bots: Bot[]) {
  if (!slug) return { agent: undefined, bot: undefined };
  const bot = bots.find((b) => b.slug === slug);
  const agent = bot ? agents.find((a) => a.id === bot.agentId) : agents.find((a) => a.slug === slug);
  return { agent, bot };
}

/** Todos los identificadores asignables: agentes activos y bots. */
export function useAssignees() {
  const agents = useStore((s) => s.agents);
  const bots = useStore((s) => s.bots);
  return [
    ...agents.filter((a) => a.enabled).map((a) => ({ slug: a.slug, label: a.name, kind: "agente" as const })),
    ...bots
      .filter((b) => agents.some((a) => a.id === b.agentId && a.enabled))
      .map((b) => ({ slug: b.slug, label: b.name, kind: "bot" as const })),
  ];
}

import { invoke } from "@tauri-apps/api/core";

export type TaskStatus =
  | "draft"
  | "queued"
  | "blocked"
  | "running"
  | "awaiting_approval"
  | "review"
  | "done"
  | "failed"
  | "cancelled";

export interface Project {
  id: string;
  name: string;
  path: string;
  orchestrator: string | null;
  maxParallel: number;
  autoMerge: boolean;
  createdAt: number;
  autoApprove: boolean;
}

export interface OptionValue {
  value: string;
  name: string;
}

/** Ajuste que el agente permite cambiar: modelo, effort (thought_level), modo… */
export interface AgentOption {
  id: string;
  name: string;
  category: string;
  current: string | null;
  options: OptionValue[];
}

export interface AgentCommand {
  name: string;
  description: string;
}

export interface Agent {
  id: string;
  slug: string;
  name: string;
  kind: "claude" | "acp";
  command: string;
  args: string[];
  model: string | null;
  enabled: boolean;
  meta: { options?: AgentOption[]; commands?: AgentCommand[] } | null;
}

export type Settings = Record<string, string>;

export interface Usage {
  used?: number;
  size?: number;
  inputTokens?: number;
  outputTokens?: number;
  costUsd?: number;
}

export interface DetectedAgent {
  slug: string;
  name: string;
  kind: "claude" | "acp";
  command: string;
  args: string[];
  registered: boolean;
}

export interface Bot {
  id: string;
  slug: string;
  name: string;
  role: string;
  agentId: string;
  systemPrompt: string;
  model: string | null;
  autoApprove: boolean;
  memorySeed: string;
  settings: Settings;
}

export interface Goal {
  id: string;
  projectId: string;
  text: string;
  rationale: string | null;
  createdAt: number;
}

export interface Task {
  id: string;
  projectId: string;
  goalId: string | null;
  kind: "plan" | "work";
  title: string;
  instructions: string;
  assignee: string | null;
  dependsOn: string[];
  writesCode: boolean;
  status: TaskStatus;
  worktree: string | null;
  branch: string | null;
  resultText: string | null;
  summary: string | null;
  error: string | null;
  sort: number;
  createdAt: number;
  startedAt: number | null;
  finishedAt: number | null;
  sessionId: string | null;
  pendingPrompt: string | null;
  settings: Settings;
  usage: Usage | null;
  lastActivity: number | null;
}

export type AgentEvent =
  | { type: "text"; text: string }
  | { type: "thought"; text: string }
  | { type: "tool"; id: string; title: string | null; status: string | null; kind: string | null; paths?: string[] }
  | { type: "user"; text: string }
  | {
      type: "usage";
      used: number | null;
      size: number | null;
      input_tokens: number | null;
      output_tokens: number | null;
      cost_usd: number | null;
    }
  | { type: "info"; text: string }
  | { type: "error"; text: string };

export interface TaskEvent {
  id: number;
  taskId: string;
  ts: number;
  kind: string;
  data: AgentEvent;
}

export interface Approval {
  id: string;
  taskId: string;
  taskTitle: string;
  projectId: string;
  title: string;
  detail: string;
  status: string;
  createdAt: number;
}

export interface TaskFile {
  path: string;
  abs: string;
  status: string;
}

export interface FileContent {
  kind: "text" | "image" | "binary";
  mime: string;
  content: string;
  truncated: boolean;
}

export interface TermInfo {
  id: string;
  projectId: string;
  title: string;
  command: string | null;
  cwd: string;
  running: boolean;
  exitCode: number | null;
  urls: string[];
  taskId: string | null;
  startedAt: number;
}

export interface ProjectMemory {
  projectMd: string;
  projectMdPath: string;
  agents: { slug: string; content: string }[];
}

export const api = {
  appInfo: () => invoke<{ dataDir: string; path: string }>("app_info"),
  revealPath: (path: string) => invoke<void>("reveal_path", { path }),

  listProjects: () => invoke<Project[]>("list_projects"),
  createProject: (name: string, path: string) => invoke<Project>("create_project", { name, path }),
  updateProject: (project: Project) => invoke<void>("update_project", { project }),
  deleteProject: (id: string) => invoke<void>("delete_project", { id }),

  listAgents: () => invoke<Agent[]>("list_agents"),
  detectAgents: () => invoke<DetectedAgent[]>("detect_agents"),
  saveAgent: (agent: Agent) => invoke<Agent>("save_agent", { agent }),
  deleteAgent: (id: string) => invoke<void>("delete_agent", { id }),

  listBots: () => invoke<Bot[]>("list_bots"),
  saveBot: (bot: Bot) => invoke<Bot>("save_bot", { bot }),
  deleteBot: (id: string) => invoke<void>("delete_bot", { id }),

  createGoal: (projectId: string, text: string) => invoke<Goal>("create_goal", { projectId, text }),
  listGoals: (projectId: string) => invoke<Goal[]>("list_goals", { projectId }),
  deleteGoal: (id: string, projectId: string) => invoke<void>("delete_goal", { id, projectId }),
  launchGoal: (goalId: string, projectId: string) => invoke<void>("launch_goal", { goalId, projectId }),

  listTasks: (projectId: string) => invoke<Task[]>("list_tasks", { projectId }),
  createTask: (projectId: string, title: string, instructions: string, assignee: string, writesCode: boolean, settings: Settings = {}) =>
    invoke<Task>("create_task", { projectId, title, instructions, assignee, writesCode, settings }),
  addDraftTask: (goalId: string, projectId: string) => invoke<Task>("add_draft_task", { goalId, projectId }),
  updateTask: (task: Task) => invoke<void>("update_task", { task }),
  deleteTask: (id: string) => invoke<void>("delete_task", { id }),
  cancelTask: (id: string) => invoke<void>("cancel_task", { id }),
  retryTask: (id: string) => invoke<void>("retry_task", { id }),
  restartTask: (id: string) => invoke<void>("restart_task", { id }),
  mergeTask: (id: string) => invoke<void>("merge_task", { id }),
  discardTask: (id: string) => invoke<void>("discard_task", { id }),
  taskDiff: (id: string) => invoke<string>("task_diff", { id }),
  taskEvents: (id: string) => invoke<TaskEvent[]>("task_events", { id }),

  sendMessage: (taskId: string, text: string) => invoke<void>("send_message", { taskId, text }),
  setTaskSettings: (taskId: string, settings: Settings) => invoke<void>("set_task_settings", { taskId, settings }),
  probeAgent: (id: string) => invoke<Agent>("probe_agent", { id }),
  taskFiles: (id: string) => invoke<TaskFile[]>("task_files", { id }),
  readTaskFile: (id: string, abs: string) => invoke<FileContent>("read_task_file", { id, abs }),

  termList: (projectId: string) => invoke<TermInfo[]>("term_list", { projectId }),
  termSpawn: (projectId: string, command: string | null, cwd: string | null = null) =>
    invoke<TermInfo>("term_spawn", { projectId, command, cwd }),
  termBuffer: (id: string) => invoke<string>("term_buffer", { id }),
  termWrite: (id: string, data: string) => invoke<void>("term_write", { id, data }),
  termResize: (id: string, rows: number, cols: number) => invoke<void>("term_resize", { id, rows, cols }),
  termKill: (id: string) => invoke<void>("term_kill", { id }),
  termClose: (id: string) => invoke<void>("term_close", { id }),
  openUrl: (url: string) => invoke<void>("open_url", { url }),

  pendingApprovals: () => invoke<Approval[]>("pending_approvals"),
  resolveApproval: (id: string, allow: boolean) => invoke<void>("resolve_approval", { id, allow }),

  readMemory: (projectId: string) => invoke<ProjectMemory>("read_memory", { projectId }),
  writeProjectMemory: (projectId: string, content: string) =>
    invoke<void>("write_project_memory", { projectId, content }),
  writeAgentMemory: (projectId: string, slug: string, content: string) =>
    invoke<void>("write_agent_memory", { projectId, slug, content }),
};

export function errText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}

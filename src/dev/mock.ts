/**
 * Solo desarrollo: datos de ejemplo para previsualizar la interfaz en un
 * navegador normal (fuera de Tauri). No se incluye en la app compilada.
 */
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { Agent, Approval, Bot, Goal, Project, Task, TaskEvent } from "../lib/api";

const now = Date.now();
const project: Project = {
  id: "p1",
  name: "OrquestaFlow",
  path: "/Users/demo/OrquestaFlow",
  orchestrator: "claude",
  maxParallel: 3,
  autoMerge: false,
  createdAt: now - 86_400_000,
  autoApprove: true,
};

const claudeOptions = [
  { id: "model", name: "Modelo", category: "model", current: null, options: ["fable", "opus", "sonnet", "haiku"].map((v) => ({ value: v, name: v[0].toUpperCase() + v.slice(1) })) },
  { id: "thought_level", name: "Effort", category: "thought_level", current: null, options: ["low", "medium", "high", "xhigh", "max"].map((v) => ({ value: v, name: v[0].toUpperCase() + v.slice(1) })) },
  { id: "mode", name: "Modo", category: "mode", current: null, options: [{ value: "manual", name: "Preguntar" }, { value: "acceptEdits", name: "Aceptar ediciones" }, { value: "plan", name: "Plan" }] },
];
const agyOptions = [
  { id: "model", name: "Model", category: "model", current: "gemini-4-neon", options: [{ value: "gemini-4-neon", name: "Gemini 4 Neon" }, { value: "gemini-4-carbon", name: "Gemini 4 Carbon" }] },
  { id: "thought_level", name: "Thinking", category: "thought_level", current: "high", options: ["low", "medium", "high", "xhigh"].map((v) => ({ value: v, name: v })) },
  { id: "mode", name: "Mode", category: "mode", current: "default", options: [{ value: "default", name: "Default" }, { value: "auto", name: "Auto" }, { value: "plan", name: "Plan" }] },
];

const agents: Agent[] = [
  { id: "a1", slug: "claude", name: "Claude Code", kind: "claude", command: "/opt/homebrew/bin/claude", args: [], model: null, enabled: true, meta: { options: claudeOptions, commands: [{ name: "compact", description: "Compacta la conversación" }, { name: "review", description: "Revisa los cambios" }] } },
  { id: "a2", slug: "agy", name: "Antigravity", kind: "acp", command: "/Users/demo/.local/bin/agy", args: ["acp"], model: null, enabled: true, meta: { options: agyOptions, commands: [{ name: "goal", description: "Run until the goal is finished" }, { name: "compact", description: "Compact the conversation" }, { name: "plan", description: "Plan mode" }] } },
  { id: "a3", slug: "hermes", name: "Hermes", kind: "acp", command: "/Users/demo/.local/bin/hermes", args: ["acp"], model: null, enabled: true, meta: null },
];

const bots: Bot[] = [
  { id: "b1", slug: "revisor", name: "Revisor de código", role: "Revisa cambios buscando bugs, regresiones y problemas de seguridad.", agentId: "a1", systemPrompt: "Prioriza errores reales.", model: null, autoApprove: false, memorySeed: "", settings: { model: "opus", thought_level: "high" } },
  { id: "b2", slug: "tester", name: "Tester", role: "Escribe y ejecuta pruebas automatizadas.", agentId: "a2", systemPrompt: "", model: null, autoApprove: true, memorySeed: "", settings: {} },
];

const goals: Goal[] = [
  { id: "g2", projectId: "p1", text: "Quiero una aplicación web personal para organizar mi vida: finanzas, tareas y recordatorios, con un dashboard general y paneles de control por área.", rationale: "La base va primero; los tres módulos son independientes entre sí y pueden ir en paralelo; el dashboard y los ajustes necesitan los tres, y la revisión cierra.", createdAt: now - 600_000 },
  { id: "g1", projectId: "p1", text: "Añadir exportación a PDF de los informes y documentarla en el README.", rationale: "Dos piezas independientes: el exportador y la documentación, que depende de él.", createdAt: now - 3_600_000 },
];

function task(p: Partial<Task> & Pick<Task, "id" | "title" | "status">): Task {
  return {
    projectId: "p1", goalId: "g1", kind: "work", instructions: "", assignee: "claude", dependsOn: [], writesCode: true,
    worktree: null, branch: null, resultText: null, summary: null, error: null, sort: 0, createdAt: now - 3_000_000,
    startedAt: now - 120_000, finishedAt: null, sessionId: null, pendingPrompt: null, settings: {}, usage: null, lastActivity: now - 30_000, ...p,
  };
}

const tasks: Task[] = [
  task({ id: "d0", goalId: "g2", kind: "plan", title: "Planificar: Quiero una aplicación web…", status: "done", writesCode: false, finishedAt: now - 500_000 }),
  task({ id: "d1", goalId: "g2", title: "Base del proyecto", status: "draft", assignee: "claude", sort: 1, instructions: "En la raíz crea el proyecto con React + TypeScript + Vite, Tailwind, Recharts, react-router-dom y Vitest. Layout con barra lateral, tema oscuro por defecto, capa de datos sobre localStorage y tipos compartidos." }),
  task({ id: "d2", goalId: "g2", title: "Módulo Finanzas", status: "draft", assignee: "claude", dependsOn: ["d1"], sort: 2, instructions: "Formulario de ingresos y gastos, presupuesto mensual por categoría con barra de progreso y aviso, gráfico de dona por categoría y barras de evolución mensual, filtros y exportación CSV." }),
  task({ id: "d3", goalId: "g2", title: "Módulo Tareas", status: "draft", assignee: "hermes", dependsOn: ["d1"], sort: 3, instructions: "Tareas con prioridad, fecha límite y etiquetas; vistas lista y kanban; búsqueda y filtros." }),
  task({ id: "d4", goalId: "g2", title: "Módulo Recordatorios", status: "draft", assignee: "agy", dependsOn: ["d1"], sort: 4, instructions: "Recordatorios con fecha, hora y repetición; notificaciones del navegador; próximos y vencidos." }),
  task({ id: "d5", goalId: "g2", title: "Dashboard y Ajustes", status: "draft", assignee: "claude", dependsOn: ["d2", "d3", "d4"], sort: 5, instructions: "Tarjetas resumen, mini gráfico, accesos rápidos; página de ajustes con categorías, presupuestos, moneda, tema e import/export JSON." }),
  task({ id: "d6", goalId: "g2", title: "Revisión final y README", status: "draft", assignee: "revisor", writesCode: false, dependsOn: ["d5"], sort: 6, instructions: "Ejecuta build y pruebas, corrige lo que falle y escribe el README." }),
  task({ id: "t0", kind: "plan", title: "Planificar: Añadir exportación a PDF…", status: "done", assignee: "claude", writesCode: false, instructions: goals[0].text, finishedAt: now - 3_000_000 }),
  task({ id: "t1", title: "Exportador PDF de informes", status: "awaiting_approval", assignee: "agy", instructions: "Implementa la exportación a PDF en backend/src/engine con pruebas.", worktree: "/tmp/wt/t1", branch: "colmena/t1", usage: { used: 182_000, size: 1_048_576, inputTokens: 240_000, outputTokens: 5_100 } }),
  task({ id: "t2", title: "Documentar exportación en README", status: "blocked", assignee: "revisor", dependsOn: ["t1"], writesCode: true, startedAt: null }),
  task({ id: "t4", title: "Pruebas de exportación", status: "running", assignee: "tester", dependsOn: [], lastActivity: now - 12 * 60_000, instructions: "Escribe pruebas para el exportador." }),
  task({ id: "t3", title: "analiza todo el proyecto y actualiza la memoria", goalId: null, status: "done", summary: "- Escribí `.colmena/PROJECT.md` (stack, pruebas, zonas prohibidas).\n- Pendiente: documentar el exportador a Python.", instructions: "analiza todo el proyecto y actualiza la memoria del proyecto", assignee: "claude", writesCode: false, sessionId: "s3", finishedAt: now - 60_000, usage: { used: 61_000, size: 1_000_000, inputTokens: 90_000, outputTokens: 2_400, costUsd: 0.21 } }),
];

const events: Record<string, TaskEvent[]> = {
  t3: [
    { type: "info", text: "Asignada a `claude` (Claude Code). Directorio: /Users/demo/OrquestaFlow" },
    { type: "thought", text: "Voy a recorrer la estructura del proyecto y leer el README antes de escribir PROJECT.md." },
    { type: "tool", id: "x1", title: "Bash: ls -la && git log --oneline -5", status: "completed", kind: "Bash" },
    { type: "tool", id: "x2", title: "Read: README.md", status: "completed", kind: "Read" },
    { type: "tool", id: "x3", title: "Write: /Users/demo/OrquestaFlow/.colmena/PROJECT.md", status: "completed", kind: "Write", paths: ["/Users/demo/OrquestaFlow/.colmena/PROJECT.md"] },
    { type: "text", text: "Actualicé **PROJECT.md** con el contexto del proyecto:\n\n- Stack: React 19 + Vite en `frontend/`, Fastify + SQLite en `backend/`.\n- Pruebas: `npm test` (vitest).\n- No tocar `backend/data/secret.key`.\n\n```bash\nnpm run dev\n```\n\n## Resumen\n- Escribí `.colmena/PROJECT.md` (stack, pruebas, zonas prohibidas).\n- Pendiente: documentar el exportador a Python." },
    { type: "info", text: "Turno terminado (end_turn)." },
    { type: "user", text: "Añade también cómo se despliega." },
    { type: "text", text: "Hecho: añadí una sección **Despliegue** con los pasos de `npm run build`." },
  ].map((data, i) => ({ id: i, taskId: "t3", ts: now, kind: data.type, data: data as TaskEvent["data"] })),
  t1: [
    { type: "info", text: "Asignada a `agy` (Antigravity). Directorio: /tmp/wt/t1" },
    { type: "tool", id: "y1", title: "find backend/src/engine -name '*.ts'", status: "completed", kind: "execute" },
    { type: "text", text: "Voy a crear `pdfExport.ts` y sus pruebas." },
    { type: "tool", id: "y2", title: "npm install pdfkit", status: "pending", kind: "execute" },
  ].map((data, i) => ({ id: i, taskId: "t1", ts: now, kind: data.type, data: data as TaskEvent["data"] })),
};

const approvals: Approval[] = [
  { id: "ap1", taskId: "t1", taskTitle: "Exportador PDF de informes", projectId: "p1", title: "npm install pdfkit", detail: "[execute]\n{\n  \"CommandLine\": \"npm install pdfkit\"\n}", status: "pending", createdAt: now - 20_000 },
];

const terms = [
  { id: "term1", projectId: "p1", title: "Exportador PDF · npm run dev", command: "npm run dev", cwd: "/tmp/wt/t1", running: true, exitCode: null, urls: ["http://localhost:5173"], taskId: "t1", startedAt: now - 90_000 },
  { id: "term2", projectId: "p1", title: "Terminal", command: null, cwd: "/Users/demo/OrquestaFlow", running: true, exitCode: null, urls: [], taskId: null, startedAt: now - 30_000 },
];

function b64(text: string) {
  return btoa(String.fromCharCode(...new TextEncoder().encode(text)));
}

export function installMock() {
  mockWindows("main");
  mockIPC(
    (cmd, args) => {
      const a = (args ?? {}) as Record<string, unknown>;
      switch (cmd) {
        case "list_projects": return [project];
        case "list_agents": return agents;
        case "list_bots": return bots;
        case "pending_approvals": return approvals;
        case "list_goals": return goals;
        case "list_tasks": return tasks;
        case "task_events": return events[a.id as string] ?? [];
        case "detect_agents": return [];
        case "read_memory": return { projectMd: "# OrquestaFlow\n\nPlataforma visual de pipelines.", projectMdPath: "/Users/demo/OrquestaFlow/.colmena/PROJECT.md", agents: [{ slug: "claude", content: "# Memoria de claude\n\n### 2026-12-01 · Análisis\n- Escribí PROJECT.md" }] };
        case "task_files": return [
          { path: "backend/src/engine/pdfExport.ts", abs: "/tmp/wt/t1/backend/src/engine/pdfExport.ts", status: "A" },
          { path: "tasks/t3.md", abs: "/Users/demo/OrquestaFlow/.colmena/tasks/t3.md", status: "informe" },
        ];
        case "read_task_file": return String(a.abs).endsWith(".md")
          ? { kind: "text", mime: "text/markdown", content: "# Análisis\n\n- Agente: `claude`\n\n## Resumen\nEscribí PROJECT.md.", truncated: false }
          : { kind: "text", mime: "text/plain", content: "export function exportPdf(report: Report) {\n  // …\n}\n", truncated: false };
        case "app_info": return { dataDir: "/tmp", path: "" };
        case "term_list": return terms;
        case "term_buffer": return b64(a.id === "term1"
          ? "\r\n> vida-app@0.0.0 dev\r\n> vite\r\n\r\n  \x1b[32mVITE v6.3.5\x1b[0m  ready in 312 ms\r\n\r\n  \x1b[32m➜\x1b[0m  \x1b[1mLocal\x1b[0m:   \x1b[36mhttp://localhost:5173/\x1b[0m\r\n  ➜  Network: use --host to expose\r\n"
          : "demo@mac vida-app % ls\r\nREADME.md  node_modules  package.json  src  vite.config.ts\r\ndemo@mac vida-app % ");
        case "term_spawn": return { ...terms[1], id: "term" + Math.random(), command: a.command ?? null };
        case "open_url": case "term_write": case "term_resize": case "term_kill": case "term_close": return null;
        default:
          console.info("[mock] sin datos para", cmd, a);
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}

import type { TaskStatus } from "./api";

export const STATUS: Record<TaskStatus, { label: string; dot: string; chip: string }> = {
  draft: { label: "Borrador", dot: "bg-zinc-500", chip: "bg-zinc-500/15 text-zinc-300 ring-zinc-500/30" },
  queued: { label: "En cola", dot: "bg-slate-400", chip: "bg-slate-400/15 text-slate-200 ring-slate-400/30" },
  blocked: { label: "Esperando a otra", dot: "bg-indigo-400", chip: "bg-indigo-400/15 text-indigo-200 ring-indigo-400/30" },
  running: { label: "Trabajando", dot: "bg-sky-400", chip: "bg-sky-400/15 text-sky-200 ring-sky-400/30" },
  awaiting_approval: {
    label: "Espera aprobación",
    dot: "bg-amber-400",
    chip: "bg-amber-400/15 text-amber-200 ring-amber-400/40",
  },
  review: { label: "Revisar cambios", dot: "bg-violet-400", chip: "bg-violet-400/15 text-violet-200 ring-violet-400/30" },
  done: { label: "Hecha", dot: "bg-emerald-400", chip: "bg-emerald-400/15 text-emerald-200 ring-emerald-400/30" },
  failed: { label: "Falló", dot: "bg-rose-500", chip: "bg-rose-500/15 text-rose-200 ring-rose-500/30" },
  cancelled: { label: "Cancelada", dot: "bg-zinc-600", chip: "bg-zinc-600/20 text-zinc-400 ring-zinc-600/30" },
};

export const BOARD_COLUMNS: { title: string; statuses: TaskStatus[] }[] = [
  { title: "En cola", statuses: ["queued"] },
  { title: "Esperando a otra", statuses: ["blocked"] },
  { title: "Trabajando", statuses: ["running"] },
  { title: "Espera aprobación", statuses: ["awaiting_approval"] },
  { title: "Revisar cambios", statuses: ["review"] },
  { title: "Hechas", statuses: ["done"] },
  { title: "Falladas / canceladas", statuses: ["failed", "cancelled"] },
];

export function since(ms: number | null | undefined): string {
  if (!ms) return "";
  const s = Math.max(0, Math.round((Date.now() - ms) / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m} min`;
  const h = Math.round(m / 60);
  if (h < 48) return `${h} h`;
  return `${Math.round(h / 24)} d`;
}

export function duration(a: number | null, b: number | null): string {
  if (!a) return "";
  const s = Math.round(((b ?? Date.now()) - a) / 1000);
  if (s < 60) return `${s}s`;
  return `${Math.floor(s / 60)}m ${s % 60}s`;
}

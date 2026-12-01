import { twMerge } from "tailwind-merge";
import type { ButtonHTMLAttributes, InputHTMLAttributes, ReactNode, SelectHTMLAttributes, TextareaHTMLAttributes } from "react";
import type { TaskStatus } from "../lib/api";
import { STATUS } from "../lib/status";
import { useAssignees } from "../lib/store";

/** Une clases y resuelve conflictos de Tailwind (la última gana: w-56 sobre w-full). */
export function cx(...c: (string | false | null | undefined)[]) {
  return twMerge(c.filter(Boolean).join(" "));
}

type Variant = "primary" | "ghost" | "danger" | "subtle";

export function Button({
  variant = "subtle",
  size = "md",
  className,
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant; size?: "sm" | "md" }) {
  return (
    <button
      {...props}
      className={cx(
        "inline-flex items-center justify-center gap-1.5 rounded-md font-medium transition-colors disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer whitespace-nowrap",
        size === "sm" ? "h-7 px-2.5 text-xs" : "h-8 px-3 text-[13px]",
        variant === "primary" && "bg-accent text-accent-ink hover:brightness-110",
        variant === "subtle" && "bg-panel-2 text-ink ring-1 ring-line hover:bg-[#232731]",
        variant === "ghost" && "text-dim hover:text-ink hover:bg-panel-2",
        variant === "danger" && "bg-rose-500/10 text-rose-300 ring-1 ring-rose-500/30 hover:bg-rose-500/20",
        className,
      )}
    />
  );
}

const fieldBase =
  "w-full rounded-md bg-[#0f1115] ring-1 ring-line px-2.5 text-[13px] text-ink placeholder:text-faint outline-none focus:ring-accent/60";

export function Input(props: InputHTMLAttributes<HTMLInputElement>) {
  return <input {...props} className={cx(fieldBase, "h-8", props.className)} />;
}

export function Textarea(props: TextareaHTMLAttributes<HTMLTextAreaElement>) {
  return <textarea {...props} className={cx(fieldBase, "py-2 leading-relaxed resize-y", props.className)} />;
}

export function Select(props: SelectHTMLAttributes<HTMLSelectElement>) {
  return <select {...props} className={cx(fieldBase, "h-8 pr-6", props.className)} />;
}

export function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <label className="block space-y-1">
      <span className="text-xs font-medium text-dim">{label}</span>
      {children}
      {hint && <span className="block text-[11.5px] text-faint">{hint}</span>}
    </label>
  );
}

export function StatusChip({ status }: { status: TaskStatus }) {
  const s = STATUS[status];
  return (
    <span className={cx("inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-[11px] font-medium ring-1", s.chip)}>
      <span
        className={cx(
          "size-1.5 rounded-full",
          s.dot,
          (status === "running" || status === "awaiting_approval") && "animate-pulse",
        )}
      />
      {s.label}
    </span>
  );
}

export function AssigneeSelect({
  value,
  onChange,
  className,
  allowEmpty,
}: {
  value: string | null;
  onChange: (v: string) => void;
  className?: string;
  allowEmpty?: string;
}) {
  const options = useAssignees();
  const known = options.some((o) => o.slug === value);
  return (
    <Select value={value ?? ""} onChange={(e) => onChange(e.target.value)} className={className}>
      {allowEmpty !== undefined && <option value="">{allowEmpty}</option>}
      {value && !known && <option value={value}>{value} (no disponible)</option>}
      <optgroup label="Agentes">
        {options
          .filter((o) => o.kind === "agente")
          .map((o) => (
            <option key={o.slug} value={o.slug}>
              {o.label} · {o.slug}
            </option>
          ))}
      </optgroup>
      {options.some((o) => o.kind === "bot") && (
        <optgroup label="Bots">
          {options
            .filter((o) => o.kind === "bot")
            .map((o) => (
              <option key={o.slug} value={o.slug}>
                {o.label} · {o.slug}
              </option>
            ))}
        </optgroup>
      )}
    </Select>
  );
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="flex flex-col items-center justify-center rounded-xl border border-dashed border-line px-6 py-12 text-center">
      <p className="text-sm font-medium text-ink">{title}</p>
      {children && <div className="mt-1.5 max-w-md text-[13px] text-dim">{children}</div>}
    </div>
  );
}

export function SectionTitle({ children, right }: { children: ReactNode; right?: ReactNode }) {
  return (
    <div className="mb-3 flex items-center justify-between">
      <h2 className="text-[13px] font-semibold uppercase tracking-wide text-dim">{children}</h2>
      {right}
    </div>
  );
}

const HUES = ["#f5b83d", "#60a5fa", "#a78bfa", "#34d399", "#f472b6", "#fb923c", "#22d3ee", "#a3e635"];
function hue(s: string) {
  let h = 0;
  for (const c of s) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return HUES[h % HUES.length];
}

export function Avatar({ name, size = 36 }: { name: string; size?: number }) {
  const color = hue(name || "?");
  const initials = (name || "?")
    .split(/\s+/)
    .map((w) => w[0])
    .join("")
    .slice(0, 2)
    .toUpperCase();
  return (
    <svg width={size} height={size} viewBox="0 0 40 40" className="shrink-0">
      <polygon points="20,2 36,11 36,29 20,38 4,29 4,11" fill={`${color}22`} stroke={color} strokeWidth="2" />
      <text x="20" y="24.5" textAnchor="middle" fontSize="12" fontWeight="600" fill={color} fontFamily="Inter, system-ui">
        {initials}
      </text>
    </svg>
  );
}


import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ArrowUp, ChevronDown, Square } from "lucide-react";
import type { AgentCommand, AgentOption, Settings, Usage } from "../lib/api";
import { cx } from "./ui";

/** Caja de mensaje al estilo chat: texto que crece, comandos con "/", enviar o detener. */
export function Composer({
  value,
  onChange,
  onSubmit,
  onStop,
  busy,
  disabled,
  placeholder,
  commands = [],
  footer,
  right,
  autoFocus,
}: {
  value: string;
  onChange: (v: string) => void;
  onSubmit: () => void;
  onStop?: () => void;
  busy?: boolean;
  disabled?: boolean;
  placeholder: string;
  commands?: AgentCommand[];
  footer?: ReactNode;
  right?: ReactNode;
  autoFocus?: boolean;
}) {
  const ref = useRef<HTMLTextAreaElement>(null);
  const [pick, setPick] = useState(0);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.style.height = "0px";
    el.style.height = `${Math.min(el.scrollHeight, 280)}px`;
  }, [value]);

  const slash = /^\/[^\s]*$/.test(value) ? value.slice(1).toLowerCase() : null;
  const matches = useMemo(
    () => (slash === null ? [] : commands.filter((c) => c.name.toLowerCase().includes(slash)).slice(0, 8)),
    [slash, commands],
  );
  useEffect(() => setPick(0), [slash]);

  const choose = (c: AgentCommand) => {
    onChange(`/${c.name} `);
    ref.current?.focus();
  };
  const canSend = !disabled && !busy && value.trim().length > 0;

  return (
    <div className="relative">
      {matches.length > 0 && (
        <div className="absolute bottom-full left-0 right-0 z-20 mb-2 overflow-hidden rounded-xl bg-panel shadow-2xl ring-1 ring-line">
          <p className="px-3 pt-2 text-[11px] uppercase tracking-wider text-faint">Comandos del agente</p>
          {matches.map((c, i) => (
            <button
              key={c.name}
              onMouseDown={(e) => {
                e.preventDefault();
                choose(c);
              }}
              className={cx("flex w-full items-baseline gap-3 px-3 py-1.5 text-left", i === pick && "bg-panel-2")}
            >
              <span className="font-mono text-[12.5px] text-accent">/{c.name}</span>
              <span className="truncate text-[12px] text-dim">{c.description}</span>
            </button>
          ))}
        </div>
      )}
      <div
        className={cx(
          "rounded-2xl bg-panel-2 ring-1 ring-line transition-shadow focus-within:ring-[#3a404c]",
          disabled && "opacity-70",
        )}
      >
        <textarea
          ref={ref}
          rows={1}
          autoFocus={autoFocus}
          value={value}
          disabled={disabled}
          placeholder={placeholder}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={(e) => {
            if (matches.length) {
              if (e.key === "ArrowDown") {
                e.preventDefault();
                setPick((p) => (p + 1) % matches.length);
                return;
              }
              if (e.key === "ArrowUp") {
                e.preventDefault();
                setPick((p) => (p - 1 + matches.length) % matches.length);
                return;
              }
              if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
                e.preventDefault();
                choose(matches[pick]);
                return;
              }
            }
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              if (canSend) onSubmit();
            }
          }}
          className="block max-h-[280px] w-full resize-none bg-transparent px-4 pt-3.5 pb-1 text-[14px] leading-relaxed text-ink outline-none placeholder:text-faint"
        />
        <div className="flex items-center gap-1 px-2.5 pb-2.5 pt-1">
          <div className="flex min-w-0 flex-1 flex-wrap items-center gap-0.5">{footer}</div>
          {right}
          {busy && onStop ? (
            <button
              onClick={onStop}
              title="Detener"
              className="ml-1 flex size-8 items-center justify-center rounded-full bg-ink text-bg hover:opacity-90"
            >
              <Square className="size-3 fill-current" />
            </button>
          ) : (
            <button
              onClick={() => canSend && onSubmit()}
              disabled={!canSend}
              title="Enviar (↵)"
              className="ml-1 flex size-8 items-center justify-center rounded-full bg-accent text-accent-ink transition-opacity disabled:opacity-30"
            >
              <ArrowUp className="size-4" strokeWidth={2.5} />
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

/** Selector compacto sin borde, como los de modelo/effort de un chat. */
export function Pill({
  value,
  onChange,
  options,
  placeholder,
  title,
  icon,
}: {
  value: string;
  onChange: (v: string) => void;
  options: { value: string; name: string }[];
  placeholder?: string;
  title?: string;
  icon?: ReactNode;
}) {
  const current = options.find((o) => o.value === value);
  return (
    <label
      title={title}
      className="relative flex h-7 cursor-pointer items-center gap-1 rounded-lg px-2 text-[12.5px] text-dim hover:bg-[#262a33] hover:text-ink"
    >
      {icon}
      <span className="max-w-[180px] truncate">{current?.name ?? placeholder ?? value}</span>
      <ChevronDown className="size-3 opacity-60" />
      <select
        value={value}
        onChange={(e) => onChange(e.target.value)}
        className="absolute inset-0 cursor-pointer opacity-0"
      >
        {placeholder !== undefined && <option value="">{placeholder}</option>}
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.name}
          </option>
        ))}
      </select>
    </label>
  );
}

const CATEGORY_ORDER = ["model", "thought_level", "mode"];
const CATEGORY_LABEL: Record<string, string> = { model: "Modelo", thought_level: "Effort", mode: "Modo" };

/** Modelo, effort y modo según lo que anuncia el agente. */
export function SettingsPills({
  options,
  value,
  inherited,
  onChange,
}: {
  options: AgentOption[] | undefined;
  value: Settings;
  /** Lo que pondría el bot o el agente si no se elige nada. */
  inherited?: Settings;
  onChange: (next: Settings) => void;
}) {
  if (!options?.length) return null;
  const shown = options
    .filter((o) => CATEGORY_ORDER.includes(o.category) && o.options.length > 0)
    .sort((a, b) => CATEGORY_ORDER.indexOf(a.category) - CATEGORY_ORDER.indexOf(b.category));
  return (
    <>
      {shown.map((o) => {
        const fallback = inherited?.[o.category] ?? o.current ?? "";
        const fallbackName = o.options.find((x) => x.value === fallback)?.name ?? fallback;
        return (
          <Pill
            key={o.id}
            title={CATEGORY_LABEL[o.category] ?? o.name}
            value={value[o.category] ?? ""}
            placeholder={fallbackName ? `${fallbackName}` : (CATEGORY_LABEL[o.category] ?? o.name)}
            options={o.options}
            onChange={(v) => {
              const next = { ...value };
              if (v) next[o.category] = v;
              else delete next[o.category];
              onChange(next);
            }}
          />
        );
      })}
    </>
  );
}

function fmt(n: number) {
  return n >= 1_000_000 ? `${(n / 1_000_000).toFixed(1)}M` : n >= 1000 ? `${Math.round(n / 1000)}k` : String(n);
}

/** Anillo de uso de contexto con el detalle de tokens y coste. */
export function UsageRing({ usage }: { usage: Usage | null | undefined }) {
  if (!usage || (usage.used == null && usage.inputTokens == null)) return null;
  const pct = usage.used != null && usage.size ? Math.min(1, usage.used / usage.size) : null;
  const r = 7;
  const c = 2 * Math.PI * r;
  const lines = [
    usage.used != null && usage.size ? `Contexto: ${fmt(usage.used)} / ${fmt(usage.size)} (${Math.round((pct ?? 0) * 100)}%)` : null,
    usage.used != null && !usage.size ? `Contexto usado: ${fmt(usage.used)}` : null,
    usage.inputTokens != null ? `Tokens entrada: ${fmt(usage.inputTokens)}` : null,
    usage.outputTokens != null ? `Tokens salida: ${fmt(usage.outputTokens)}` : null,
    usage.costUsd ? `Coste: $${usage.costUsd.toFixed(3)}` : null,
  ].filter(Boolean);
  return (
    <span title={lines.join("\n")} className="flex h-7 items-center gap-1.5 rounded-lg px-1.5 text-[11.5px] text-faint hover:bg-[#262a33]">
      <svg viewBox="0 0 18 18" className="size-4 -rotate-90">
        <circle cx="9" cy="9" r={r} fill="none" stroke="#2c313b" strokeWidth="2.2" />
        <circle
          cx="9"
          cy="9"
          r={r}
          fill="none"
          stroke={pct != null && pct > 0.8 ? "#fb7185" : "#9aa1ad"}
          strokeWidth="2.2"
          strokeDasharray={c}
          strokeDashoffset={c * (1 - (pct ?? 0.04))}
          strokeLinecap="round"
        />
      </svg>
      {pct != null ? `${Math.round(pct * 100)}%` : usage.used != null ? fmt(usage.used) : fmt((usage.inputTokens ?? 0) + (usage.outputTokens ?? 0))}
    </span>
  );
}

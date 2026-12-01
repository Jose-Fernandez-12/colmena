import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { ExternalLink, Play, Plus, RotateCcw, Square, SquareTerminal, X } from "lucide-react";
import { api, type TermInfo } from "../lib/api";
import { useStore } from "../lib/store";
import { Button, cx } from "./ui";

function decode(b64: string) {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

function shortPath(p: string) {
  const parts = p.split("/").filter(Boolean);
  return parts.length > 2 ? `…/${parts.slice(-2).join("/")}` : p;
}

export function UrlButton({ url }: { url: string }) {
  const run = useStore((s) => s.run);
  return (
    <button
      onClick={(e) => {
        e.stopPropagation();
        void run(() => api.openUrl(url));
      }}
      title={`Abrir ${url} en el navegador`}
      className="inline-flex items-center gap-1 rounded-md bg-emerald-400/10 px-1.5 py-0.5 font-mono text-[11px] text-emerald-200 ring-1 ring-emerald-400/30 hover:bg-emerald-400/20"
    >
      {url.replace(/^https?:\/\//, "")}
      <ExternalLink className="size-3" />
    </button>
  );
}

/** Terminales del proyecto: shells y servidores que lanzas tú o tus agentes. */
export function TerminalsTab() {
  const projectId = useStore((s) => s.projectId)!;
  const terms = useStore((s) => s.terms);
  const tasks = useStore((s) => s.tasks);
  const refreshTerms = useStore((s) => s.refreshTerms);
  const run = useStore((s) => s.run);
  const [sel, setSel] = useState<string | null>(null);
  const [cmd, setCmd] = useState("");

  useEffect(() => {
    void refreshTerms();
  }, [projectId, refreshTerms]);
  useEffect(() => {
    if (!sel || !terms.some((t) => t.id === sel)) setSel(terms[terms.length - 1]?.id ?? null);
  }, [terms, sel]);

  const spawn = async (command: string | null, cwd: string | null = null) => {
    const t = await run(() => api.termSpawn(projectId, command, cwd));
    if (t) {
      await refreshTerms();
      setSel(t.id);
    }
  };
  const current = terms.find((t) => t.id === sel);

  return (
    <div className="flex h-full min-h-0">
      <aside className="flex w-80 shrink-0 flex-col border-r border-line">
        <div className="space-y-2 p-3">
          <form
            onSubmit={(e) => {
              e.preventDefault();
              if (!cmd.trim()) return;
              void spawn(cmd.trim());
              setCmd("");
            }}
            className="flex items-center gap-1.5 rounded-xl bg-panel-2 px-2.5 ring-1 ring-line focus-within:ring-[#3a404c]"
          >
            <span className="font-mono text-[12px] text-accent">$</span>
            <input
              value={cmd}
              onChange={(e) => setCmd(e.target.value)}
              placeholder="npm run dev"
              className="h-9 min-w-0 flex-1 bg-transparent font-mono text-[12.5px] outline-none placeholder:text-faint"
            />
            <button type="submit" disabled={!cmd.trim()} title="Ejecutar" className="text-dim hover:text-ink disabled:opacity-30">
              <Play className="size-3.5" />
            </button>
          </form>
          <Button size="sm" className="w-full" onClick={() => spawn(null)}>
            <Plus className="size-3.5" /> Nueva terminal
          </Button>
        </div>
        <div className="min-h-0 flex-1 space-y-1 overflow-y-auto px-2 pb-3">
          {terms.length === 0 && (
            <p className="px-2 py-2 text-[12px] leading-relaxed text-faint">
              Aquí aparecen las terminales que abras y los servidores que lancen tus agentes (por ejemplo `npm run dev`), con sus
              puertos.
            </p>
          )}
          {[...terms].reverse().map((t) => {
            const task = tasks.find((x) => x.id === t.taskId);
            return (
              <div
                key={t.id}
                role="button"
                tabIndex={0}
                onClick={() => setSel(t.id)}
                onKeyDown={(e) => e.key === "Enter" && setSel(t.id)}
                className={cx(
                  "cursor-pointer",
                  "block w-full rounded-lg px-2.5 py-2 text-left outline-none",
                  t.id === sel ? "bg-panel-2 ring-1 ring-line" : "hover:bg-panel-2/60",
                )}
              >
                <span className="flex items-center gap-2">
                  <span className={cx("size-2 shrink-0 rounded-full", t.running ? "bg-emerald-400 animate-pulse" : "bg-zinc-600")} />
                  <span className="min-w-0 flex-1 truncate font-mono text-[12.5px]">{t.command ?? "shell"}</span>
                  {!t.running && <span className="text-[10.5px] text-faint">salió {t.exitCode ?? ""}</span>}
                </span>
                <span className="mt-0.5 block truncate pl-4 text-[11px] text-faint">
                  {task ? `lanzado por ${task.assignee} · ${task.title}` : shortPath(t.cwd)}
                </span>
                {t.urls.length > 0 && (
                  <span className="mt-1.5 flex flex-wrap gap-1 pl-4">
                    {t.urls.map((u) => (
                      <UrlButton key={u} url={u} />
                    ))}
                  </span>
                )}
              </div>
            );
          })}
        </div>
      </aside>

      <div className="flex min-w-0 flex-1 flex-col">
        {current ? (
          <>
            <div className="flex items-center gap-2 border-b border-line px-4 py-2">
              <SquareTerminal className="size-4 text-faint" />
              <div className="min-w-0 flex-1">
                <p className="truncate font-mono text-[12.5px]">{current.command ?? "shell"}</p>
                <p className="truncate text-[11px] text-faint" title={current.cwd}>
                  {current.cwd}
                </p>
              </div>
              {current.urls.map((u) => (
                <UrlButton key={u} url={u} />
              ))}
              {current.running ? (
                <Button size="sm" variant="danger" onClick={() => run(() => api.termKill(current.id))}>
                  <Square className="size-3 fill-current" /> Detener
                </Button>
              ) : (
                current.command && (
                  <Button
                    size="sm"
                    onClick={async () => {
                      await run(() => api.termClose(current.id));
                      await spawn(current.command, current.cwd);
                    }}
                  >
                    <RotateCcw className="size-3.5" /> Reiniciar
                  </Button>
                )
              )}
              <Button size="sm" variant="ghost" title="Cerrar (detiene el proceso)" onClick={() => run(() => api.termClose(current.id))}>
                <X className="size-3.5" />
              </Button>
            </div>
            <XtermView key={current.id} term={current} />
          </>
        ) : (
          <div className="flex flex-1 flex-col items-center justify-center text-center">
            <SquareTerminal className="size-8 text-faint" />
            <p className="mt-3 text-[14px] font-medium">Sin terminales abiertas</p>
            <p className="mt-1 max-w-sm text-[13px] text-dim">
              Escribe un comando a la izquierda o abre una terminal. Los servidores que pidan tus agentes aparecerán aquí solos.
            </p>
          </div>
        )}
      </div>
    </div>
  );
}

function XtermView({ term }: { term: TermInfo }) {
  const box = useRef<HTMLDivElement>(null);
  const running = useRef(term.running);
  running.current = term.running;

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const xterm = new Terminal({
      fontFamily: '"JetBrains Mono", ui-monospace, "SF Mono", Menlo, monospace',
      fontSize: 12.5,
      lineHeight: 1.25,
      cursorBlink: true,
      scrollback: 10_000,
      allowProposedApi: false,
      theme: {
        background: "#0b0c0f",
        foreground: "#d7dae0",
        cursor: "#f5b83d",
        selectionBackground: "#3a404c",
        black: "#1b1e24",
        brightBlack: "#5c6370",
      },
    });
    const fit = new FitAddon();
    xterm.loadAddon(fit);
    xterm.open(el);
    let alive = true;
    const doFit = () => {
      try {
        fit.fit();
        void api.termResize(term.id, xterm.rows, xterm.cols).catch(() => {});
      } catch {
        /* contenedor sin tamaño todavía */
      }
    };
    doFit();
    const ro = new ResizeObserver(doFit);
    ro.observe(el);

    // Primero lo que ya imprimió, luego lo nuevo en vivo.
    let unlisten: (() => void) | null = null;
    void api.termBuffer(term.id).then(async (b64) => {
      if (!alive) return;
      xterm.write(decode(b64));
      unlisten = await listen<{ id: string; data: string }>("colmena://term-output", (e) => {
        if (e.payload.id === term.id) xterm.write(decode(e.payload.data));
      });
      if (!alive) unlisten();
    });
    const sub = xterm.onData((d) => {
      if (running.current) void api.termWrite(term.id, d).catch(() => {});
    });
    xterm.focus();

    return () => {
      alive = false;
      unlisten?.();
      sub.dispose();
      ro.disconnect();
      // xterm deja un temporizador pendiente tras abrir; liberar después evita su error.
      setTimeout(() => xterm.dispose(), 100);
    };
  }, [term.id]);

  return <div ref={box} className="min-h-0 flex-1 bg-[#0b0c0f] px-3 py-2" />;
}

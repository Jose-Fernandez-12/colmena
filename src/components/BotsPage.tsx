import { useState } from "react";
import {
  BookOpenText, Bot as BotIcon, Compass, FlaskConical, LayoutTemplate, Plus, RefreshCw, Save, SearchCode, ShieldCheck,
  Trash2, Workflow, type LucideIcon,
} from "lucide-react";
import { api, type Bot, type Settings } from "../lib/api";
import { useStore } from "../lib/store";
import { Avatar, Button, cx, Field, Input, Select, Textarea } from "./ui";

type Template = { name: string; icon: LucideIcon; role: string; systemPrompt: string; memorySeed?: string; settings?: Settings };

const TEMPLATES: Template[] = [
  {
    name: "Revisor de código",
    icon: SearchCode,
    role: "Revisa cambios buscando bugs, regresiones y problemas de seguridad. No reescribe: reporta y sugiere.",
    systemPrompt:
      "Lee el diff o los archivos indicados. Prioriza errores reales sobre estilo. Para cada hallazgo da archivo, línea, por qué falla y cómo arreglarlo.",
  },
  {
    name: "Tester",
    icon: FlaskConical,
    role: "Escribe y ejecuta pruebas automatizadas para el código indicado y reporta qué falla.",
    systemPrompt: "Usa el framework de pruebas que ya tenga el proyecto. Corre las pruebas antes de terminar y reporta el resultado exacto.",
  },
  {
    name: "Arquitecto",
    icon: Compass,
    role: "Planifica: divide metas en tareas concretas con dependencias y elige al agente adecuado para cada una. Ideal como orquestador.",
    systemPrompt: "Piensa en el orden real de trabajo y en qué se puede hacer en paralelo. Prefiere pocas tareas bien definidas.",
    settings: { thought_level: "high" },
  },
  {
    name: "Frontend",
    icon: LayoutTemplate,
    role: "Construye y ajusta interfaces: componentes, estilos, accesibilidad y estados de carga/error.",
    systemPrompt: "Respeta el sistema de diseño existente. Comprueba que compila antes de terminar.",
  },
  {
    name: "Documentador",
    icon: BookOpenText,
    role: "Escribe y actualiza documentación (README, guías, comentarios de API) clara y breve.",
    systemPrompt: "Escribe para alguien que llega nuevo al proyecto. Ejemplos concretos antes que teoría.",
  },
  {
    name: "Investigador",
    icon: Workflow,
    role: "Investiga opciones, librerías o enfoques y entrega una recomendación con pros y contras. No modifica archivos.",
    systemPrompt: "Compara como máximo 3 opciones. Termina con una recomendación clara y por qué.",
  },
];

type Selection = { kind: "bot"; id: string } | { kind: "new"; seed: Bot; key: number } | null;

export function BotsPage() {
  const bots = useStore((s) => s.bots);
  const agents = useStore((s) => s.agents);
  const [sel, setSel] = useState<Selection>(bots[0] ? { kind: "bot", id: bots[0].id } : null);
  const [counter, setCounter] = useState(0);

  const blank = (t?: Template): Bot => ({
    id: "",
    slug: "",
    name: t?.name ?? "",
    role: t?.role ?? "",
    agentId: agents.find((a) => a.enabled)?.id ?? "",
    systemPrompt: t?.systemPrompt ?? "",
    model: null,
    autoApprove: false,
    memorySeed: t?.memorySeed ?? "",
    settings: { ...(t?.settings ?? {}) },
  });
  const startNew = (t?: Template) => {
    setCounter((c) => c + 1);
    setSel({ kind: "new", seed: blank(t), key: counter + 1 });
  };

  const current = sel?.kind === "bot" ? bots.find((b) => b.id === sel.id) : sel?.kind === "new" ? sel.seed : undefined;
  const editorKey = sel?.kind === "bot" ? sel.id : sel?.kind === "new" ? `new-${sel.key}` : "none";

  return (
    <div className="flex h-full min-h-0">
      <aside className="flex w-80 shrink-0 flex-col border-r border-line">
        <div className="flex items-center justify-between px-4 py-3">
          <div>
            <p className="text-[13px] font-semibold">Bots especializados</p>
            <p className="text-[11.5px] text-faint">Plantillas con rol sobre tus agentes</p>
          </div>
          <Button size="sm" variant="primary" disabled={!agents.length} onClick={() => startNew()}>
            <Plus className="size-3.5" /> Nuevo
          </Button>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-4">
          {bots.map((b) => {
            const agent = agents.find((a) => a.id === b.agentId);
            const active = sel?.kind === "bot" && sel.id === b.id;
            return (
              <button
                key={b.id}
                onClick={() => setSel({ kind: "bot", id: b.id })}
                className={cx(
                  "flex w-full items-start gap-3 rounded-lg px-2.5 py-2 text-left",
                  active ? "bg-panel-2 ring-1 ring-line" : "hover:bg-panel-2/60",
                )}
              >
                <Avatar name={b.name} />
                <span className="min-w-0 flex-1">
                  <span className="flex items-center gap-1.5">
                    <span className="truncate text-[13px] font-medium">{b.name}</span>
                    {b.autoApprove && <ShieldCheck className="size-3 shrink-0 text-amber-300" />}
                  </span>
                  <span className="block truncate text-[11.5px] text-faint">
                    {agent?.name ?? "sin agente"} · <span className="font-mono">{b.slug}</span>
                  </span>
                  <span className="mt-0.5 line-clamp-2 block text-[11.5px] text-dim">{b.role}</span>
                </span>
              </button>
            );
          })}
          {bots.length === 0 && <p className="px-3 py-2 text-[12px] text-faint">Aún no tienes bots. Empieza con una plantilla.</p>}

          <p className="mt-5 px-3 pb-2 text-[11px] font-semibold uppercase tracking-wider text-faint">Plantillas</p>
          <div className="grid grid-cols-2 gap-1.5 px-1">
            {TEMPLATES.map((t) => (
              <button
                key={t.name}
                disabled={!agents.length}
                onClick={() => startNew(t)}
                className={cx(
                  "flex flex-col items-start gap-1.5 rounded-lg bg-panel p-2.5 text-left ring-1 ring-line hover:ring-[#3a404c] disabled:opacity-40",
                  sel?.kind === "new" && sel.seed.name === t.name && "ring-accent/50",
                )}
              >
                <t.icon className="size-4 text-accent" />
                <span className="text-[12px] font-medium">{t.name}</span>
              </button>
            ))}
          </div>
        </div>
      </aside>

      <div className="min-w-0 flex-1 overflow-y-auto">
        {current ? (
          <BotEditor
            key={editorKey}
            bot={current}
            onSaved={(b) => setSel({ kind: "bot", id: b.id })}
            onDeleted={() => setSel(null)}
          />
        ) : (
          <div className="flex h-full flex-col items-center justify-center px-8 text-center">
            <BotIcon className="size-8 text-faint" />
            <p className="mt-3 text-[14px] font-medium">Crea un bot para cada especialidad</p>
            <p className="mt-1 max-w-md text-[13px] text-dim">
              Un bot es un agente con rol, instrucciones, modelo y effort propios, memoria inicial y su política de permisos. El
              orquestador lee su rol para decidir qué asignarle.
            </p>
            {!agents.length && <p className="mt-3 text-[12.5px] text-amber-200">Primero registra un agente en la sección Agentes.</p>}
          </div>
        )}
      </div>
    </div>
  );
}

function BotEditor({ bot, onSaved, onDeleted }: { bot: Bot; onSaved: (b: Bot) => void; onDeleted: () => void }) {
  const agents = useStore((s) => s.agents);
  const run = useStore((s) => s.run);
  const [b, setB] = useState<Bot>(() => ({
    ...bot,
    settings: { ...(bot.model ? { model: bot.model } : {}), ...(bot.settings ?? {}) },
    model: null,
  }));
  const [probing, setProbing] = useState(false);
  const isNew = !bot.id;
  const agent = agents.find((a) => a.id === b.agentId);
  const options = (agent?.meta?.options ?? []).filter((o) => ["model", "thought_level", "mode"].includes(o.category));

  const setSetting = (cat: string, v: string) => {
    const next = { ...b.settings };
    if (v) next[cat] = v;
    else delete next[cat];
    setB({ ...b, settings: next });
  };

  return (
    <div className="mx-auto max-w-3xl px-8 py-7">
      <div className="flex items-center gap-4">
        <Avatar name={b.name || "?"} size={52} />
        <div className="min-w-0 flex-1">
          <input
            value={b.name}
            onChange={(e) => setB({ ...b, name: e.target.value })}
            placeholder="Nombre del bot"
            className="w-full bg-transparent text-[20px] font-semibold tracking-tight outline-none placeholder:text-faint"
          />
          <p className="text-[12px] text-faint">{isNew ? "Nuevo bot" : `Identificador: ${bot.slug}`}</p>
        </div>
      </div>

      <div className="mt-6 grid grid-cols-2 gap-4">
        <Field label="Agente base" hint="La CLI que ejecuta el trabajo de este bot.">
          <Select value={b.agentId} onChange={(e) => setB({ ...b, agentId: e.target.value, settings: {} })}>
            {agents.map((a) => (
              <option key={a.id} value={a.id}>
                {a.name} · {a.slug}
              </option>
            ))}
          </Select>
        </Field>
        <Field label="Identificador" hint="Así lo nombra el orquestador. Vacío = se genera del nombre.">
          <Input value={b.slug} onChange={(e) => setB({ ...b, slug: e.target.value })} placeholder="auto" className="font-mono" />
        </Field>
      </div>

      <section className="mt-6 rounded-xl bg-panel p-4 ring-1 ring-line">
        <div className="mb-3 flex items-center justify-between">
          <p className="text-[12.5px] font-medium text-dim">Modelo, effort y modo por defecto</p>
          {agent && (
            <Button
              size="sm"
              variant="ghost"
              disabled={probing}
              onClick={async () => {
                setProbing(true);
                await run(() => api.probeAgent(agent.id));
                setProbing(false);
              }}
            >
              <RefreshCw className={cx("size-3.5", probing && "animate-spin")} /> {options.length ? "Actualizar" : `Cargar opciones de ${agent.name}`}
            </Button>
          )}
        </div>
        {options.length === 0 ? (
          <p className="text-[12.5px] text-faint">
            Aún no conozco los modelos de {agent?.name ?? "este agente"}. Pulsa «Cargar opciones»; también se detectan solos la
            primera vez que el agente trabaja.
          </p>
        ) : (
          <div className="grid grid-cols-3 gap-3">
            {options.map((o) => (
              <Field key={o.id} label={o.category === "thought_level" ? "Effort" : o.category === "model" ? "Modelo" : o.name}>
                <Select value={b.settings[o.category] ?? ""} onChange={(e) => setSetting(o.category, e.target.value)}>
                  <option value="">Del agente{o.current ? ` (${o.options.find((x) => x.value === o.current)?.name ?? o.current})` : ""}</option>
                  {o.options.map((x) => (
                    <option key={x.value} value={x.value}>
                      {x.name}
                    </option>
                  ))}
                </Select>
              </Field>
            ))}
          </div>
        )}
      </section>

      <div className="mt-6 space-y-4">
        <Field label="Rol" hint="Una o dos frases. Es lo que lee el orquestador para decidir qué tareas darle.">
          <Textarea rows={2} value={b.role} onChange={(e) => setB({ ...b, role: e.target.value })} />
        </Field>
        <Field label="Instrucciones" hint="Se añaden al principio de cada tarea del bot.">
          <Textarea rows={5} value={b.systemPrompt} onChange={(e) => setB({ ...b, systemPrompt: e.target.value })} />
        </Field>
        <Field label="Memoria inicial" hint="Se copia a su MEMORY.md la primera vez que trabaja en un proyecto.">
          <Textarea rows={3} value={b.memorySeed} onChange={(e) => setB({ ...b, memorySeed: e.target.value })} />
        </Field>
        <label className="flex items-start gap-2.5 rounded-xl bg-panel p-3 ring-1 ring-line">
          <input type="checkbox" className="mt-0.5" checked={b.autoApprove} onChange={(e) => setB({ ...b, autoApprove: e.target.checked })} />
          <span>
            <span className="flex items-center gap-1.5 text-[13px]">
              <ShieldCheck className="size-3.5 text-amber-300" /> Aprobar sus permisos automáticamente
            </span>
            <span className="block text-[12px] text-faint">
              El bot no se detendrá a pedirte permiso para comandos o ediciones. Úsalo solo con bots de confianza.
            </span>
          </span>
        </label>
      </div>

      <div className="mt-7 flex items-center justify-between border-t border-line pt-5">
        {isNew ? (
          <span />
        ) : (
          <Button
            variant="danger"
            onClick={async () => {
              if (!confirm(`¿Borrar el bot ${bot.name}?`)) return;
              await run(() => api.deleteBot(bot.id));
              onDeleted();
            }}
          >
            <Trash2 className="size-3.5" /> Borrar
          </Button>
        )}
        <Button
          variant="primary"
          onClick={async () => {
            const saved = await run(() => api.saveBot(b));
            if (saved) onSaved(saved);
          }}
        >
          <Save className="size-3.5" /> {isNew ? "Crear bot" : "Guardar cambios"}
        </Button>
      </div>
    </div>
  );
}

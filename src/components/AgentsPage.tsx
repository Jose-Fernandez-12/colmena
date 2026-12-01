import { useEffect, useState } from "react";
import { Plus, Radar, RefreshCw, Save, Trash2 } from "lucide-react";
import { api, type Agent, type DetectedAgent } from "../lib/api";
import { useStore } from "../lib/store";
import { Button, cx, Field, Input, SectionTitle, Select } from "./ui";

const BLANK: Agent = { id: "", slug: "", name: "", kind: "acp", command: "", args: ["acp"], model: null, enabled: true, meta: null };

export function AgentsPage() {
  const agents = useStore((s) => s.agents);
  const run = useStore((s) => s.run);
  const [detected, setDetected] = useState<DetectedAgent[]>([]);
  const [adding, setAdding] = useState(false);

  const detect = async () => setDetected((await run(() => api.detectAgents())) ?? []);
  useEffect(() => {
    void detect();
  }, [agents.length]); // eslint-disable-line react-hooks/exhaustive-deps

  const fresh = detected.filter((d) => !d.registered);

  return (
    <div className="mx-auto max-w-4xl space-y-8 px-6 py-6">
      <section>
        <SectionTitle
          right={
            <div className="flex gap-2">
              <Button size="sm" onClick={detect}>
                <Radar className="size-3.5" /> Detectar
              </Button>
              <Button size="sm" variant="primary" onClick={() => setAdding(true)}>
                <Plus className="size-3.5" /> Agente manual
              </Button>
            </div>
          }
        >
          Agentes registrados
        </SectionTitle>
        <p className="mb-4 text-[12.5px] text-dim">
          Cada agente es una CLI que Colmena lanza por su cuenta. Las que hablan <b>ACP</b> (Hermes, Antigravity, Gemini…) usan
          un único driver; Claude Code usa su modo stream-json. Los permisos que pidan llegan a Colmena para que los apruebes.
        </p>
        {fresh.length > 0 && (
          <div className="mb-4 rounded-xl bg-accent/[0.06] p-3 ring-1 ring-accent/30">
            <p className="mb-2 text-[12.5px] text-accent">Encontradas en tu sistema:</p>
            <div className="flex flex-wrap gap-2">
              {fresh.map((d) => (
                <Button
                  key={d.command}
                  size="sm"
                  onClick={() =>
                    run(() => api.saveAgent({ ...BLANK, slug: d.slug, name: d.name, kind: d.kind, command: d.command, args: d.args }))
                  }
                >
                  <Plus className="size-3.5" /> {d.name} <span className="font-mono text-faint">{d.command}</span>
                </Button>
              ))}
            </div>
          </div>
        )}
        <div className="space-y-3">
          {adding && <AgentForm agent={BLANK} onDone={() => setAdding(false)} />}
          {agents.map((a) => (
            <AgentForm key={a.id} agent={a} />
          ))}
          {agents.length === 0 && !adding && (
            <p className="text-[12.5px] text-faint">No hay agentes. Pulsa «Detectar» o añade uno manualmente.</p>
          )}
        </div>
      </section>
    </div>
  );
}

function AgentForm({ agent, onDone }: { agent: Agent; onDone?: () => void }) {
  const run = useStore((s) => s.run);
  const [a, setA] = useState(agent);
  const [args, setArgs] = useState(agent.args.join(" "));
  const [probing, setProbing] = useState(false);
  const isNew = !agent.id;
  const models = agent.meta?.options?.find((o) => o.category === "model");
  const nOptions = agent.meta?.options?.length ?? 0;
  const nCommands = agent.meta?.commands?.length ?? 0;

  const save = async () => {
    const ok = await run(() => api.saveAgent({ ...a, args: args.split(/\s+/).filter(Boolean), model: a.model || null }));
    if (ok) onDone?.();
  };

  return (
    <div className={cx("rounded-xl bg-panel p-4 ring-1", isNew ? "ring-accent/40" : "ring-line", !a.enabled && "opacity-60")}>
      <div className="grid grid-cols-6 gap-3">
        <div className="col-span-2">
          <Field label="Nombre">
            <Input value={a.name} onChange={(e) => setA({ ...a, name: e.target.value })} placeholder="Claude Code" />
          </Field>
        </div>
        <div className="col-span-2">
          <Field label="Identificador" hint="Así lo nombra el orquestador al asignar.">
            <Input value={a.slug} onChange={(e) => setA({ ...a, slug: e.target.value })} placeholder="claude" className="font-mono" />
          </Field>
        </div>
        <div className="col-span-2">
          <Field label="Protocolo">
            <Select
              value={a.kind}
              onChange={(e) => {
                const kind = e.target.value as Agent["kind"];
                setA({ ...a, kind });
                if (kind === "claude" && args.trim() === "acp") setArgs("");
              }}
            >
              <option value="acp">ACP (Hermes, agy, Gemini…)</option>
              <option value="claude">Claude Code (stream-json)</option>
            </Select>
          </Field>
        </div>
        <div className="col-span-3">
          <Field label="Ejecutable" hint="Ruta absoluta o nombre en el PATH de tu shell.">
            <Input value={a.command} onChange={(e) => setA({ ...a, command: e.target.value })} className="font-mono text-[12px]" />
          </Field>
        </div>
        <div className="col-span-2">
          <Field label={a.kind === "acp" ? "Argumentos (modo ACP)" : "Argumentos extra"}>
            <Input value={args} onChange={(e) => setArgs(e.target.value)} className="font-mono text-[12px]" placeholder={a.kind === "acp" ? "acp" : "--add-dir …"} />
          </Field>
        </div>
        <div className="col-span-1">
          <Field label="Modelo">
            {models ? (
              <Select value={a.model ?? ""} onChange={(e) => setA({ ...a, model: e.target.value || null })}>
                <option value="">Por defecto</option>
                {models.options.map((m) => (
                  <option key={m.value} value={m.value}>
                    {m.name}
                  </option>
                ))}
              </Select>
            ) : (
              <Input value={a.model ?? ""} onChange={(e) => setA({ ...a, model: e.target.value })} placeholder="por defecto" />
            )}
          </Field>
        </div>
      </div>
      <div className="mt-3 flex items-center gap-3">
        <label className="flex items-center gap-1.5 text-[12.5px] text-dim">
          <input type="checkbox" checked={a.enabled} onChange={(e) => setA({ ...a, enabled: e.target.checked })} /> Activo
        </label>
        {!isNew && (
          <>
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
              <RefreshCw className={cx("size-3.5", probing && "animate-spin")} /> Descubrir modelos y comandos
            </Button>
            <span className="text-[11.5px] text-faint">
              {nOptions || nCommands ? `${nOptions} ajustes · ${nCommands} comandos` : "sin descubrir todavía"}
            </span>
          </>
        )}
        <div className="ml-auto flex gap-2">
          {isNew ? (
            <Button size="sm" variant="ghost" onClick={onDone}>
              Cancelar
            </Button>
          ) : (
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                if (confirm(`¿Quitar el agente ${agent.name}? Sus bots también se borran.`)) void run(() => api.deleteAgent(agent.id));
              }}
            >
              <Trash2 className="size-3.5" />
            </Button>
          )}
          <Button size="sm" variant="primary" onClick={save}>
            <Save className="size-3.5" /> {isNew ? "Añadir" : "Guardar"}
          </Button>
        </div>
      </div>
    </div>
  );
}

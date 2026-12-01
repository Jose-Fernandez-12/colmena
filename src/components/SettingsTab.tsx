import { useState } from "react";
import { FolderOpen, Save, Trash2 } from "lucide-react";
import { api, type Project } from "../lib/api";
import { useStore } from "../lib/store";
import { AssigneeSelect, Button, Field, Input } from "./ui";

export function SettingsTab() {
  const project = useStore((s) => s.projects.find((p) => p.id === s.projectId))!;
  const run = useStore((s) => s.run);
  const selectProject = useStore((s) => s.selectProject);
  const refreshGlobal = useStore((s) => s.refreshGlobal);
  const [p, setP] = useState<Project>(project);

  return (
    <div className="mx-auto max-w-2xl space-y-5 px-6 py-6">
      <Field label="Nombre">
        <Input value={p.name} onChange={(e) => setP({ ...p, name: e.target.value })} />
      </Field>
      <Field label="Carpeta">
        <div className="flex gap-2">
          <Input value={p.path} readOnly className="font-mono text-[12px] text-dim" />
          <Button onClick={() => run(() => api.revealPath(p.path))}>
            <FolderOpen className="size-3.5" />
          </Button>
        </div>
      </Field>
      <Field
        label="Orquestador"
        hint="El agente o bot que lee cada meta y decide si la hace uno solo o la reparte. Puede ser cualquiera de los registrados."
      >
        <AssigneeSelect value={p.orchestrator} onChange={(v) => setP({ ...p, orchestrator: v })} />
      </Field>
      <Field label="Tareas en paralelo" hint="Cuántos agentes pueden trabajar a la vez en este proyecto.">
        <Input
          type="number"
          min={1}
          max={32}
          value={p.maxParallel}
          onChange={(e) => setP({ ...p, maxParallel: Number(e.target.value) || 1 })}
          className="w-28"
        />
      </Field>
      <label className="flex items-start gap-2 text-[13px]">
        <input type="checkbox" className="mt-1" checked={p.autoApprove} onChange={(e) => setP({ ...p, autoApprove: e.target.checked })} />
        <span>
          Aprobar permisos automáticamente
          <span className="block text-[12px] text-faint">
            Los agentes no se detienen a pedirte permiso para comandos o ediciones. Al activarlo también se aprueba lo que esté pendiente.
          </span>
        </span>
      </label>
      <label className="flex items-start gap-2 text-[13px]">
        <input type="checkbox" className="mt-1" checked={p.autoMerge} onChange={(e) => setP({ ...p, autoMerge: e.target.checked })} />
        <span>
          Fusionar automáticamente
          <span className="block text-[12px] text-faint">
            Si está apagado, cada tarea que cambia archivos queda en «Revisar cambios» hasta que apruebes la fusión de su rama.
          </span>
        </span>
      </label>
      <div className="flex items-center justify-between border-t border-line pt-5">
        <Button
          variant="danger"
          onClick={async () => {
            if (!confirm(`¿Quitar «${project.name}» de Colmena? Los archivos del proyecto no se tocan.`)) return;
            await run(() => api.deleteProject(project.id));
            await refreshGlobal();
            selectProject(useStore.getState().projects[0]?.id ?? null);
          }}
        >
          <Trash2 className="size-3.5" /> Quitar proyecto
        </Button>
        <Button variant="primary" onClick={() => run(() => api.updateProject(p))}>
          <Save className="size-3.5" /> Guardar
        </Button>
      </div>
    </div>
  );
}

//! Memoria por proyecto, igual para todas las CLIs.
//!
//! <proyecto>/.colmena/PROJECT.md              contexto del proyecto (lo editas tú)
//! <proyecto>/.colmena/agents/<slug>/MEMORY.md  memoria de cada agente o bot
//! <proyecto>/.colmena/tasks/<id>.md            entrega de cada tarea

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::Serialize;

use crate::util::{stamp, tail};

pub fn root(project: &Path) -> PathBuf {
    project.join(".colmena")
}

pub fn project_md(project: &Path) -> PathBuf {
    root(project).join("PROJECT.md")
}

pub fn agent_md(project: &Path, slug: &str) -> PathBuf {
    root(project).join("agents").join(slug).join("MEMORY.md")
}

pub fn ensure_project(project: &Path, name: &str) -> Result<()> {
    let p = project_md(project);
    if !p.exists() {
        fs::create_dir_all(p.parent().unwrap())?;
        fs::write(
            &p,
            format!(
                "# {name}\n\n\
                 Describe aquí el proyecto: qué es, stack, convenciones, cómo se prueba y qué no se debe tocar.\n\
                 Todos los agentes leen este archivo antes de empezar cualquier tarea.\n"
            ),
        )?;
    }
    Ok(())
}

pub fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

pub fn write(path: &Path, content: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, content)?;
    Ok(())
}

/// Crea MEMORY.md con la memoria inicial del bot si aún no existe.
pub fn ensure_agent(project: &Path, slug: &str, seed: &str) -> Result<()> {
    let p = agent_md(project, slug);
    if !p.exists() {
        let mut body = format!("# Memoria de {slug}\n");
        if !seed.trim().is_empty() {
            body.push_str(&format!("\n{}\n", seed.trim()));
        }
        write(&p, &body)?;
    }
    Ok(())
}

pub fn append_agent(project: &Path, slug: &str, title: &str, summary: &str) -> Result<()> {
    ensure_agent(project, slug, "")?;
    let p = agent_md(project, slug);
    let mut body = read(&p);
    body.push_str(&format!("\n### {} · {}\n{}\n", stamp(), title, summary.trim()));
    write(&p, &body)
}

pub fn write_task_file(
    project: &Path,
    task_id: &str,
    title: &str,
    assignee: &str,
    summary: &str,
    full: &str,
) -> Result<()> {
    let p = root(project).join("tasks").join(format!("{task_id}.md"));
    write(
        &p,
        &format!(
            "# {title}\n\n- Agente: `{assignee}`\n- Fecha: {}\n\n## Resumen\n{}\n\n## Respuesta completa\n{}\n",
            stamp(),
            summary.trim(),
            full.trim()
        ),
    )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentMemory {
    pub slug: String,
    pub content: String,
}

pub fn list_agents(project: &Path) -> Vec<AgentMemory> {
    let dir = root(project).join("agents");
    let mut out = vec![];
    if let Ok(entries) = fs::read_dir(&dir) {
        for e in entries.flatten() {
            let slug = e.file_name().to_string_lossy().to_string();
            let content = read(&e.path().join("MEMORY.md"));
            out.push(AgentMemory { slug, content });
        }
    }
    out.sort_by(|a, b| a.slug.cmp(&b.slug));
    out
}

/// Lo que se inyecta en el prompt: PROJECT.md completo (acotado) y lo más
/// reciente de la memoria del agente.
pub fn context_for(project: &Path, slug: &str) -> (String, String) {
    let project_ctx = crate::util::clip(&read(&project_md(project)), 12_000);
    let agent_ctx = tail(&read(&agent_md(project, slug)), 8_000);
    (project_ctx, agent_ctx)
}

/// Extrae la sección "## Resumen" de la respuesta del agente. Si no la hay,
/// usa el final de la respuesta.
pub fn extract_summary(text: &str) -> String {
    let lower = text.to_lowercase();
    for marker in ["## resumen", "# resumen", "**resumen**", "resumen:", "## summary"] {
        if let Some(pos) = lower.rfind(marker) {
            // `pos` es un índice de byte de `lower`; las mayúsculas/minúsculas de
            // estos marcadores ASCII tienen la misma longitud, así que vale en `text`.
            if text.is_char_boundary(pos + marker.len()) {
                let body = text[pos + marker.len()..].trim();
                if !body.is_empty() {
                    return crate::util::clip(body, 2_000);
                }
            }
        }
    }
    tail(text.trim(), 1_200)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resumen_por_seccion() {
        let t = "Hice cosas.\n\n## Resumen\n- Cambié a.rs\n- Falta test";
        assert_eq!(extract_summary(t), "- Cambié a.rs\n- Falta test");
    }

    #[test]
    fn resumen_sin_seccion_usa_el_final() {
        assert_eq!(extract_summary("  solo texto "), "solo texto");
    }

    #[test]
    fn memoria_se_crea_y_anexa() {
        let dir = std::env::temp_dir().join(format!("colmena-mem-{}", crate::util::new_id()));
        fs::create_dir_all(&dir).unwrap();
        ensure_project(&dir, "Demo").unwrap();
        ensure_agent(&dir, "tester", "Siempre corre los tests.").unwrap();
        append_agent(&dir, "tester", "Tarea 1", "hecho").unwrap();
        let (p, a) = context_for(&dir, "tester");
        assert!(p.starts_with("# Demo"));
        assert!(a.contains("Siempre corre los tests."));
        assert!(a.contains("Tarea 1"));
        fs::remove_dir_all(&dir).unwrap();
    }
}

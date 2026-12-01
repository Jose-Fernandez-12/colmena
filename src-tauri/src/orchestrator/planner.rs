//! Meta → plan. El orquestador del proyecto (cualquier agente o bot) recibe la
//! meta, el contexto y la plantilla de agentes disponibles, y devuelve un plan
//! en JSON que aquí se valida antes de convertirlo en tareas borrador.

use std::collections::{HashMap, HashSet};

use anyhow::{bail, Context, Result};
use serde::Deserialize;

#[derive(Deserialize, Debug, Clone)]
pub struct PlanTask {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub assignee: Option<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub writes_code: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Plan {
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub rationale: String,
    pub tasks: Vec<PlanTask>,
}

/// Una entrada de la plantilla de agentes que ve el orquestador.
pub struct RosterEntry {
    pub slug: String,
    pub description: String,
}

pub fn build_prompt(project_name: &str, project_ctx: &str, roster: &[RosterEntry], goal: &str) -> String {
    let roster_txt: Vec<String> = roster
        .iter()
        .map(|r| format!("- `{}`: {}", r.slug, r.description))
        .collect();
    format!(
        r#"Eres el ORQUESTADOR del proyecto "{project_name}" dentro de Colmena, una app que coordina varios agentes de IA.
Tu único trabajo ahora es PLANIFICAR. No modifiques archivos ni ejecutes comandos que cambien nada; puedes leer archivos del proyecto si te ayuda a planificar mejor.

## Contexto del proyecto (PROJECT.md)
{project_ctx}

## Agentes y bots disponibles
{roster}

## Meta
{goal}

## Cómo planificar
- Si la meta es pequeña o muy acoplada, usa mode "single" con UNA sola tarea para el agente más adecuado.
- Si conviene repartir, usa mode "split": tareas concretas, cada una con instrucciones autosuficientes (el agente que la reciba no ve esta conversación).
- Usa depends_on solo cuando una tarea necesite el resultado de otra; las tareas independientes corren en paralelo.
- writes_code = true si la tarea crea o modifica archivos del proyecto (correrá en su propio git worktree).
- assignee debe ser exactamente uno de los identificadores de la lista de arriba. Elige según el rol de cada uno.
- Máximo 8 tareas.

## Formato de respuesta
Responde con un único bloque ```json y nada más importante fuera de él, con esta forma exacta:
```json
{{"mode": "single", "rationale": "por qué este reparto, en 1-3 frases", "tasks": [{{"id": "t1", "title": "título corto", "instructions": "qué hacer, criterios de aceptación", "assignee": "slug", "depends_on": [], "writes_code": true}}]}}
```"#,
        roster = roster_txt.join("\n"),
    )
}

/// Extrae el JSON del plan: el último bloque ```json, o el objeto más externo.
pub fn extract_json(text: &str) -> Option<String> {
    let mut best: Option<String> = None;
    let mut rest = text;
    while let Some(start) = rest.find("```") {
        let after = &rest[start + 3..];
        let body_start = after.find('\n').map(|i| i + 1).unwrap_or(0);
        let Some(end) = after[body_start..].find("```") else { break };
        let block = after[body_start..body_start + end].trim();
        if block.starts_with('{') && block.contains("\"tasks\"") {
            best = Some(block.to_string());
        }
        rest = &after[body_start + end + 3..];
    }
    if best.is_some() {
        return best;
    }
    let first = text.find('{')?;
    let last = text.rfind('}')?;
    (last > first).then(|| text[first..=last].to_string())
}

/// Parsea y valida el plan. `known` son los slugs válidos; los desconocidos
/// se reasignan a `fallback`.
pub fn parse(text: &str, known: &HashSet<String>, fallback: &str) -> Result<Plan> {
    let json = extract_json(text).context("El orquestador no devolvió un bloque JSON con el plan")?;
    let mut plan: Plan = serde_json::from_str(&json).context("El JSON del plan no tiene el formato esperado")?;
    if plan.tasks.is_empty() {
        bail!("El plan no tiene tareas");
    }
    if plan.tasks.len() > 20 {
        plan.tasks.truncate(20);
    }
    let mut seen = HashSet::new();
    for t in &mut plan.tasks {
        t.id = t.id.trim().to_string();
        if t.id.is_empty() || !seen.insert(t.id.clone()) {
            bail!("El plan tiene ids de tarea vacíos o repetidos ({})", t.id);
        }
        if t.title.trim().is_empty() {
            t.title = t.instructions.chars().take(60).collect();
        }
        let ok = t.assignee.as_ref().is_some_and(|a| known.contains(a.trim()));
        t.assignee = Some(if ok {
            t.assignee.as_ref().unwrap().trim().to_string()
        } else {
            fallback.to_string()
        });
    }
    for t in &mut plan.tasks {
        t.depends_on.retain(|d| seen.contains(d) && d != &t.id);
        t.depends_on.dedup();
    }
    if has_cycle(&plan.tasks) {
        bail!("El plan tiene dependencias circulares");
    }
    Ok(plan)
}

fn has_cycle(tasks: &[PlanTask]) -> bool {
    let deps: HashMap<&str, Vec<&str>> = tasks
        .iter()
        .map(|t| (t.id.as_str(), t.depends_on.iter().map(|d| d.as_str()).collect()))
        .collect();
    // 0 = sin visitar, 1 = en la pila, 2 = terminado
    let mut state: HashMap<&str, u8> = HashMap::new();
    fn visit<'a>(n: &'a str, deps: &HashMap<&'a str, Vec<&'a str>>, state: &mut HashMap<&'a str, u8>) -> bool {
        match state.get(n) {
            Some(1) => return true,
            Some(2) => return false,
            _ => {}
        }
        state.insert(n, 1);
        for d in deps.get(n).into_iter().flatten() {
            if visit(d, deps, state) {
                return true;
            }
        }
        state.insert(n, 2);
        false
    }
    tasks.iter().any(|t| visit(&t.id, &deps, &mut state))
}

/// Ciclos en dependencias entre tareas ya creadas (edición manual del plan).
pub fn ids_have_cycle(edges: &[(String, Vec<String>)]) -> bool {
    let tasks: Vec<PlanTask> = edges
        .iter()
        .map(|(id, deps)| PlanTask {
            id: id.clone(),
            title: String::new(),
            instructions: String::new(),
            assignee: None,
            depends_on: deps.clone(),
            writes_code: false,
        })
        .collect();
    has_cycle(&tasks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> HashSet<String> {
        ["claude", "tester"].iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parsea_bloque_json() {
        let text = "Aquí va:\n```json\n{\"mode\":\"split\",\"rationale\":\"r\",\"tasks\":[{\"id\":\"t1\",\"title\":\"A\",\"instructions\":\"x\",\"assignee\":\"claude\",\"depends_on\":[],\"writes_code\":true},{\"id\":\"t2\",\"title\":\"B\",\"assignee\":\"nadie\",\"depends_on\":[\"t1\",\"t9\"]}]}\n```\nlisto";
        let p = parse(text, &known(), "claude").unwrap();
        assert_eq!(p.tasks.len(), 2);
        assert_eq!(p.tasks[1].assignee.as_deref(), Some("claude"));
        assert_eq!(p.tasks[1].depends_on, vec!["t1".to_string()]);
        assert!(p.tasks[0].writes_code);
    }

    #[test]
    fn rechaza_ciclos() {
        let text = r#"{"tasks":[{"id":"a","title":"A","depends_on":["b"]},{"id":"b","title":"B","depends_on":["a"]}]}"#;
        assert!(parse(text, &known(), "claude").is_err());
    }

    #[test]
    fn rechaza_sin_json() {
        assert!(parse("no sé", &known(), "claude").is_err());
    }

    #[test]
    fn objeto_sin_bloque() {
        let text = r#"Plan: {"mode":"single","tasks":[{"id":"t1","title":"Todo","assignee":"tester"}]} fin"#;
        let p = parse(text, &known(), "claude").unwrap();
        assert_eq!(p.tasks[0].assignee.as_deref(), Some("tester"));
    }
}

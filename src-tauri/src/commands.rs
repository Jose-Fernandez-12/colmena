//! Comandos Tauri que usa la interfaz.

use std::fmt::Display;
use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::db::{self, Agent, Approval, Bot, Goal, Project, Task, TaskEvent};
use crate::env::KNOWN_AGENTS;
use crate::memory::{self, AgentMemory};
use crate::orchestrator::{self, planner, worktree, ACTIVE};
use crate::state::{changed, Shared};
use crate::util::{clip, slugify};

type R<T> = Result<T, String>;

fn err<E: Display>(e: E) -> String {
    format!("{e:#}")
}

fn anyerr(e: anyhow::Error) -> String {
    format!("{e:#}")
}

// ---------- App ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    data_dir: String,
    path: String,
}

#[tauri::command]
pub fn app_info(state: State<'_, Shared>) -> AppInfo {
    AppInfo {
        data_dir: state.data_dir.to_string_lossy().into(),
        path: state.env.vars.get("PATH").cloned().unwrap_or_default(),
    }
}

#[tauri::command]
pub fn reveal_path(path: String) -> R<()> {
    std::process::Command::new("open").arg("-R").arg(&path).spawn().map_err(err)?;
    Ok(())
}

// ---------- Proyectos ----------

#[tauri::command]
pub fn list_projects(state: State<'_, Shared>) -> R<Vec<Project>> {
    db::list_projects(&state.db.lock().unwrap()).map_err(anyerr)
}

#[tauri::command]
pub fn create_project(app: AppHandle, state: State<'_, Shared>, name: String, path: String) -> R<Project> {
    let dir = PathBuf::from(&path);
    if !dir.is_dir() {
        return Err(format!("La carpeta no existe: {path}"));
    }
    let name = if name.trim().is_empty() {
        dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Proyecto".into())
    } else {
        name.trim().to_string()
    };
    memory::ensure_project(&dir, &name).map_err(anyerr)?;
    let c = state.db.lock().unwrap();
    let orch = db::list_agents(&c).map_err(anyerr)?.into_iter().find(|a| a.enabled).map(|a| a.slug);
    let p = db::insert_project(&c, &name, &path, orch).map_err(anyerr)?;
    drop(c);
    changed(&app, Some(&p.id));
    Ok(p)
}

#[tauri::command]
pub fn update_project(app: AppHandle, state: State<'_, Shared>, project: Project) -> R<()> {
    db::update_project(&state.db.lock().unwrap(), &project).map_err(anyerr)?;
    if project.auto_approve {
        orchestrator::approve_all_pending(&app, &state, &project.id).map_err(anyerr)?;
    }
    state.wake.notify_one();
    changed(&app, Some(&project.id));
    Ok(())
}

#[tauri::command]
pub fn delete_project(app: AppHandle, state: State<'_, Shared>, id: String) -> R<()> {
    let c = state.db.lock().unwrap();
    let busy = db::list_tasks(&c, &id).map_err(anyerr)?.iter().any(|t| ACTIVE.contains(&t.status.as_str()));
    if busy {
        return Err("Hay tareas en marcha en este proyecto; cancélalas primero.".into());
    }
    db::delete_project(&c, &id).map_err(anyerr)?;
    drop(c);
    changed(&app, None);
    Ok(())
}

// ---------- Agentes ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedAgent {
    slug: String,
    name: String,
    kind: String,
    command: String,
    args: Vec<String>,
    registered: bool,
}

pub fn detect(state: &Shared) -> Vec<DetectedAgent> {
    let registered = db::list_agents(&state.db.lock().unwrap()).unwrap_or_default();
    KNOWN_AGENTS
        .iter()
        .filter_map(|(bin, name, kind, args)| {
            let path = state.env.which(bin)?;
            let command = path.to_string_lossy().to_string();
            Some(DetectedAgent {
                slug: bin.to_string(),
                name: name.to_string(),
                kind: kind.to_string(),
                registered: registered.iter().any(|a| a.command == command || a.slug == *bin),
                command,
                args: args.iter().map(|s| s.to_string()).collect(),
            })
        })
        .collect()
}

/// En el primer arranque, registra solas las CLIs encontradas.
pub fn auto_register(state: &Shared) {
    let empty = db::list_agents(&state.db.lock().unwrap()).map(|a| a.is_empty()).unwrap_or(false);
    if !empty {
        return;
    }
    for d in detect(state) {
        let a = Agent {
            id: String::new(),
            slug: d.slug,
            name: d.name,
            kind: d.kind,
            command: d.command,
            args: d.args,
            model: None,
            enabled: true,
            meta: serde_json::Value::Null,
        };
        let _ = db::upsert_agent(&state.db.lock().unwrap(), &a);
    }
}

#[tauri::command]
pub fn list_agents(state: State<'_, Shared>) -> R<Vec<Agent>> {
    db::list_agents(&state.db.lock().unwrap()).map_err(anyerr)
}

#[tauri::command]
pub fn detect_agents(state: State<'_, Shared>) -> Vec<DetectedAgent> {
    detect(&state)
}

#[tauri::command]
pub fn save_agent(app: AppHandle, state: State<'_, Shared>, agent: Agent) -> R<Agent> {
    let mut agent = agent;
    agent.slug = slugify(if agent.slug.trim().is_empty() { &agent.name } else { &agent.slug });
    if agent.slug.is_empty() || agent.name.trim().is_empty() {
        return Err("El agente necesita nombre".into());
    }
    if !["claude", "acp"].contains(&agent.kind.as_str()) {
        return Err("Tipo de agente no válido".into());
    }
    let cmd = Path::new(&agent.command);
    if !cmd.is_absolute() {
        match state.env.which(&agent.command) {
            Some(p) => agent.command = p.to_string_lossy().into(),
            None => return Err(format!("No encuentro el ejecutable «{}»", agent.command)),
        }
    } else if !cmd.exists() {
        return Err(format!("No existe {}", agent.command));
    }
    let c = state.db.lock().unwrap();
    if db::slug_taken(&c, &agent.slug, &agent.id).map_err(anyerr)? {
        return Err(format!("Ya hay un agente o bot con el identificador «{}»", agent.slug));
    }
    let a = db::upsert_agent(&c, &agent).map_err(anyerr)?;
    drop(c);
    changed(&app, None);
    Ok(a)
}

#[tauri::command]
pub fn delete_agent(app: AppHandle, state: State<'_, Shared>, id: String) -> R<()> {
    db::delete_agent(&state.db.lock().unwrap(), &id).map_err(anyerr)?;
    changed(&app, None);
    Ok(())
}

// ---------- Bots ----------

#[tauri::command]
pub fn list_bots(state: State<'_, Shared>) -> R<Vec<Bot>> {
    db::list_bots(&state.db.lock().unwrap()).map_err(anyerr)
}

#[tauri::command]
pub fn save_bot(app: AppHandle, state: State<'_, Shared>, bot: Bot) -> R<Bot> {
    let mut bot = bot;
    bot.slug = slugify(if bot.slug.trim().is_empty() { &bot.name } else { &bot.slug });
    if bot.slug.is_empty() || bot.name.trim().is_empty() {
        return Err("El bot necesita nombre".into());
    }
    let c = state.db.lock().unwrap();
    if db::get_agent(&c, &bot.agent_id).map_err(anyerr)?.is_none() {
        return Err("Elige el agente base del bot".into());
    }
    if db::slug_taken(&c, &bot.slug, &bot.id).map_err(anyerr)? {
        return Err(format!("Ya hay un agente o bot con el identificador «{}»", bot.slug));
    }
    let b = db::upsert_bot(&c, &bot).map_err(anyerr)?;
    drop(c);
    changed(&app, None);
    Ok(b)
}

#[tauri::command]
pub fn delete_bot(app: AppHandle, state: State<'_, Shared>, id: String) -> R<()> {
    db::delete_bot(&state.db.lock().unwrap(), &id).map_err(anyerr)?;
    changed(&app, None);
    Ok(())
}

// ---------- Metas y tareas ----------

#[tauri::command]
pub fn create_goal(app: AppHandle, state: State<'_, Shared>, project_id: String, text: String) -> R<Goal> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("Escribe la meta".into());
    }
    let c = state.db.lock().unwrap();
    let p = db::get_project(&c, &project_id).map_err(anyerr)?;
    let orch = orchestrator::orchestrator_slug(&c, &p).map_err(anyerr)?;
    let g = db::insert_goal(&c, &project_id, &text).map_err(anyerr)?;
    let mut t = db::new_task(&project_id, Some(&g.id), "plan", &format!("Planificar: {}", clip(&text, 60)), "queued");
    t.instructions = text;
    t.assignee = Some(orch);
    db::insert_task(&c, &t).map_err(anyerr)?;
    drop(c);
    state.wake.notify_one();
    changed(&app, Some(&project_id));
    Ok(g)
}

#[tauri::command]
pub fn list_goals(state: State<'_, Shared>, project_id: String) -> R<Vec<Goal>> {
    db::list_goals(&state.db.lock().unwrap(), &project_id).map_err(anyerr)
}

#[tauri::command]
pub fn delete_goal(app: AppHandle, state: State<'_, Shared>, id: String, project_id: String) -> R<()> {
    let c = state.db.lock().unwrap();
    let busy = db::list_tasks(&c, &project_id)
        .map_err(anyerr)?
        .iter()
        .any(|t| t.goal_id.as_deref() == Some(&id) && (ACTIVE.contains(&t.status.as_str()) || t.worktree.is_some()));
    if busy {
        return Err("La meta tiene tareas en marcha o con cambios sin fusionar.".into());
    }
    db::delete_goal(&c, &id).map_err(anyerr)?;
    drop(c);
    changed(&app, Some(&project_id));
    Ok(())
}

#[tauri::command]
pub fn list_tasks(state: State<'_, Shared>, project_id: String) -> R<Vec<Task>> {
    db::list_tasks(&state.db.lock().unwrap(), &project_id).map_err(anyerr)
}

/// Tarea directa: tú eliges el agente, sin pasar por el orquestador.
#[tauri::command]
pub fn create_task(
    app: AppHandle,
    state: State<'_, Shared>,
    project_id: String,
    title: String,
    instructions: String,
    assignee: String,
    writes_code: bool,
    settings: Option<std::collections::HashMap<String, String>>,
) -> R<Task> {
    let c = state.db.lock().unwrap();
    orchestrator::resolve(&c, &assignee).map_err(anyerr)?;
    let title = if title.trim().is_empty() { clip(instructions.trim(), 60) } else { title.trim().to_string() };
    let mut t = db::new_task(&project_id, None, "work", &title, "queued");
    t.instructions = instructions.trim().to_string();
    t.assignee = Some(assignee);
    t.writes_code = writes_code;
    t.settings = settings.unwrap_or_default();
    db::insert_task(&c, &t).map_err(anyerr)?;
    drop(c);
    state.wake.notify_one();
    changed(&app, Some(&project_id));
    Ok(t)
}

#[tauri::command]
pub fn add_draft_task(app: AppHandle, state: State<'_, Shared>, goal_id: String, project_id: String) -> R<Task> {
    let c = state.db.lock().unwrap();
    let p = db::get_project(&c, &project_id).map_err(anyerr)?;
    let mut t = db::new_task(&project_id, Some(&goal_id), "work", "Nueva tarea", "draft");
    t.assignee = orchestrator::orchestrator_slug(&c, &p).ok();
    db::insert_task(&c, &t).map_err(anyerr)?;
    drop(c);
    changed(&app, Some(&project_id));
    Ok(t)
}

#[tauri::command]
pub fn update_task(app: AppHandle, state: State<'_, Shared>, task: Task) -> R<()> {
    let c = state.db.lock().unwrap();
    let current = db::get_task(&c, &task.id).map_err(anyerr)?;
    if !["draft", "queued", "blocked", "failed", "cancelled"].contains(&current.status.as_str()) {
        return Err("Solo se editan tareas que aún no han empezado o que fallaron".into());
    }
    if let Some(a) = &task.assignee {
        orchestrator::resolve(&c, a).map_err(anyerr)?;
    }
    let all = db::list_tasks(&c, &task.project_id).map_err(anyerr)?;
    let edges: Vec<(String, Vec<String>)> = all
        .iter()
        .map(|t| (t.id.clone(), if t.id == task.id { task.depends_on.clone() } else { t.depends_on.clone() }))
        .collect();
    if planner::ids_have_cycle(&edges) {
        return Err("Esa dependencia crearía un ciclo".into());
    }
    db::update_task_plan_fields(&c, &task).map_err(anyerr)?;
    drop(c);
    state.wake.notify_one();
    changed(&app, Some(&task.project_id));
    Ok(())
}

#[tauri::command]
pub fn delete_task(app: AppHandle, state: State<'_, Shared>, id: String) -> R<()> {
    let c = state.db.lock().unwrap();
    let t = db::get_task(&c, &id).map_err(anyerr)?;
    if ACTIVE.contains(&t.status.as_str()) || t.worktree.is_some() {
        return Err("Cancela la tarea o descarta sus cambios antes de borrarla".into());
    }
    db::delete_task(&c, &id).map_err(anyerr)?;
    drop(c);
    changed(&app, Some(&t.project_id));
    Ok(())
}

#[tauri::command]
pub fn launch_goal(app: AppHandle, state: State<'_, Shared>, goal_id: String, project_id: String) -> R<()> {
    let c = state.db.lock().unwrap();
    let drafts: Vec<Task> = db::list_tasks(&c, &project_id)
        .map_err(anyerr)?
        .into_iter()
        .filter(|t| t.goal_id.as_deref() == Some(&goal_id) && t.status == "draft")
        .collect();
    if drafts.is_empty() {
        return Err("No hay tareas en borrador para lanzar".into());
    }
    for t in &drafts {
        let slug = t.assignee.clone().unwrap_or_default();
        orchestrator::resolve(&c, &slug).map_err(|e| format!("«{}»: {e:#}", t.title))?;
    }
    for t in &drafts {
        db::set_status(&c, &t.id, "queued").map_err(anyerr)?;
    }
    drop(c);
    state.wake.notify_one();
    changed(&app, Some(&project_id));
    Ok(())
}

#[tauri::command]
pub fn cancel_task(app: AppHandle, state: State<'_, Shared>, id: String) -> R<()> {
    orchestrator::cancel_task(&app, &state, &id).map_err(anyerr)?;
    let pid = db::get_task(&state.db.lock().unwrap(), &id).map(|t| t.project_id).ok();
    changed(&app, pid.as_deref());
    Ok(())
}

#[tauri::command]
pub fn retry_task(app: AppHandle, state: State<'_, Shared>, id: String) -> R<()> {
    orchestrator::retry_task(&state, &id).map_err(anyerr)?;
    let pid = db::get_task(&state.db.lock().unwrap(), &id).map(|t| t.project_id).ok();
    changed(&app, pid.as_deref());
    Ok(())
}

#[tauri::command]
pub async fn merge_task(app: AppHandle, state: State<'_, Shared>, id: String) -> R<()> {
    let st = state.inner().clone();
    let res = orchestrator::merge_task(&app, &st, &id).await;
    let pid = db::get_task(&st.db.lock().unwrap(), &id).map(|t| t.project_id).ok();
    changed(&app, pid.as_deref());
    res.map_err(anyerr)
}

#[tauri::command]
pub async fn discard_task(app: AppHandle, state: State<'_, Shared>, id: String) -> R<()> {
    let st = state.inner().clone();
    let res = orchestrator::discard_task(&st, &id).await;
    let pid = db::get_task(&st.db.lock().unwrap(), &id).map(|t| t.project_id).ok();
    changed(&app, pid.as_deref());
    res.map_err(anyerr)
}

#[tauri::command]
pub async fn task_diff(state: State<'_, Shared>, id: String) -> R<String> {
    let (t, p) = {
        let c = state.db.lock().unwrap();
        let t = db::get_task(&c, &id).map_err(anyerr)?;
        let p = db::get_project(&c, &t.project_id).map_err(anyerr)?;
        (t, p)
    };
    let branch = t.branch.ok_or("La tarea no tiene rama propia")?;
    tokio::task::spawn_blocking(move || worktree::diff(Path::new(&p.path), &branch))
        .await
        .map_err(err)?
        .map_err(anyerr)
}

#[tauri::command]
pub fn task_events(state: State<'_, Shared>, id: String) -> R<Vec<TaskEvent>> {
    db::list_events(&state.db.lock().unwrap(), &id).map_err(anyerr)
}

// ---------- Aprobaciones ----------

#[tauri::command]
pub fn pending_approvals(state: State<'_, Shared>) -> R<Vec<Approval>> {
    db::pending_approvals(&state.db.lock().unwrap()).map_err(anyerr)
}

#[tauri::command]
pub fn resolve_approval(app: AppHandle, state: State<'_, Shared>, id: String, allow: bool) -> R<()> {
    orchestrator::resolve_approval(&app, &state, &id, allow).map_err(anyerr)?;
    changed(&app, None);
    Ok(())
}

// ---------- Memoria ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMemory {
    project_md: String,
    project_md_path: String,
    agents: Vec<AgentMemory>,
}

fn project_dir(state: &Shared, project_id: &str) -> R<PathBuf> {
    let p = db::get_project(&state.db.lock().unwrap(), project_id).map_err(anyerr)?;
    Ok(PathBuf::from(p.path))
}

#[tauri::command]
pub fn read_memory(state: State<'_, Shared>, project_id: String) -> R<ProjectMemory> {
    let dir = project_dir(&state, &project_id)?;
    Ok(ProjectMemory {
        project_md: memory::read(&memory::project_md(&dir)),
        project_md_path: memory::project_md(&dir).to_string_lossy().into(),
        agents: memory::list_agents(&dir),
    })
}

#[tauri::command]
pub fn write_project_memory(state: State<'_, Shared>, project_id: String, content: String) -> R<()> {
    let dir = project_dir(&state, &project_id)?;
    memory::write(&memory::project_md(&dir), &content).map_err(anyerr)
}

#[tauri::command]
pub fn write_agent_memory(state: State<'_, Shared>, project_id: String, slug: String, content: String) -> R<()> {
    let dir = project_dir(&state, &project_id)?;
    let slug = slugify(&slug);
    if slug.is_empty() {
        return Err("Identificador vacío".into());
    }
    memory::write(&memory::agent_md(&dir, &slug), &content).map_err(anyerr)
}

// ---------- Chat con una tarea ----------

/// Mensaje de seguimiento a una tarea: continúa la sesión del agente.
#[tauri::command]
pub fn send_message(app: AppHandle, state: State<'_, Shared>, task_id: String, text: String) -> R<()> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("Mensaje vacío".into());
    }
    let c = state.db.lock().unwrap();
    let t = db::get_task(&c, &task_id).map_err(anyerr)?;
    if ACTIVE.contains(&t.status.as_str()) || t.status == "queued" || t.status == "blocked" {
        return Err("El agente sigue trabajando en esta tarea; espera a que termine o cancélala.".into());
    }
    if t.status == "draft" {
        return Err("Lanza el plan antes de conversar con esta tarea.".into());
    }
    let ev = crate::agents::AgentEvent::User { text: text.clone() };
    db::insert_event(&c, &task_id, "user", &serde_json::to_value(&ev).map_err(err)?).map_err(anyerr)?;
    db::queue_followup(&c, &task_id, &text).map_err(anyerr)?;
    drop(c);
    state.wake.notify_one();
    changed(&app, Some(&t.project_id));
    Ok(())
}

#[tauri::command]
pub fn set_task_settings(
    app: AppHandle,
    state: State<'_, Shared>,
    task_id: String,
    settings: std::collections::HashMap<String, String>,
) -> R<()> {
    let c = state.db.lock().unwrap();
    let t = db::get_task(&c, &task_id).map_err(anyerr)?;
    db::set_task_settings(&c, &task_id, &settings).map_err(anyerr)?;
    drop(c);
    changed(&app, Some(&t.project_id));
    Ok(())
}

/// Conecta con el agente para descubrir sus modelos, effort, modos y comandos.
#[tauri::command]
pub async fn probe_agent(app: AppHandle, state: State<'_, Shared>, id: String) -> R<db::Agent> {
    let st = state.inner().clone();
    let agent = db::get_agent(&st.db.lock().unwrap(), &id).map_err(anyerr)?.ok_or("No existe el agente")?;
    let (options, commands) = if agent.kind == "claude" {
        let prev = agent.meta.get("commands").cloned().unwrap_or(serde_json::json!([]));
        (
            serde_json::to_value(crate::agents::claude::static_options(&Default::default())).map_err(err)?,
            prev,
        )
    } else {
        let spec = crate::agents::RunSpec {
            program: PathBuf::from(&agent.command),
            args: agent.args.clone(),
            cwd: st.data_dir.clone(),
            env: st.env.vars.clone(),
            prompt: String::new(),
            settings: Default::default(),
            resume: None,
            fresh_prompt: None,
        };
        let (o, c) = crate::agents::acp::probe(&spec).await.map_err(anyerr)?;
        (serde_json::to_value(o).map_err(err)?, serde_json::to_value(c).map_err(err)?)
    };
    let meta = serde_json::json!({"options": options, "commands": commands});
    db::set_agent_meta(&st.db.lock().unwrap(), &id, &meta).map_err(anyerr)?;
    changed(&app, None);
    db::get_agent(&st.db.lock().unwrap(), &id).map_err(anyerr)?.ok_or("No existe el agente".into())
}

// ---------- Artefactos ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskFile {
    /// Ruta relativa a la raíz donde vive (proyecto o worktree).
    path: String,
    abs: String,
    status: String,
}

#[tauri::command]
pub async fn task_files(state: State<'_, Shared>, id: String) -> R<Vec<TaskFile>> {
    let (t, p, events) = {
        let c = state.db.lock().unwrap();
        let t = db::get_task(&c, &id).map_err(anyerr)?;
        let p = db::get_project(&c, &t.project_id).map_err(anyerr)?;
        let ev = db::list_events(&c, &id).map_err(anyerr)?;
        (t, p, ev)
    };
    let project = PathBuf::from(&p.path);
    let mut out: Vec<TaskFile> = vec![];
    let push = |root: &Path, rel: String, status: &str, out: &mut Vec<TaskFile>| {
        let abs = root.join(&rel);
        if !out.iter().any(|f| f.abs == abs.to_string_lossy()) {
            out.push(TaskFile { path: rel, abs: abs.to_string_lossy().into(), status: status.into() });
        }
    };

    if let (Some(wt), Some(branch)) = (t.worktree.clone(), t.branch.clone()) {
        let wt = PathBuf::from(wt);
        let (pp, w2) = (project.clone(), wt.clone());
        let changes = tokio::task::spawn_blocking(move || worktree::changed_files(&pp, &w2, &branch))
            .await
            .map_err(err)?
            .map_err(anyerr)?;
        for (status, rel) in changes {
            push(&wt, rel, &status, &mut out);
        }
    }
    // Archivos que nombran las herramientas de edición (tareas sin worktree, o fuera de él).
    for e in events.iter().filter(|e| e.kind == "tool") {
        let kind = e.data.get("kind").and_then(|k| k.as_str()).unwrap_or("");
        let edits = ["edit", "delete", "move", "Write", "Edit", "MultiEdit", "NotebookEdit"].contains(&kind);
        if !edits {
            continue;
        }
        for path in e.data.get("paths").and_then(|p| p.as_array()).into_iter().flatten().filter_map(|p| p.as_str()) {
            let abs = PathBuf::from(path);
            if !abs.is_file() {
                continue;
            }
            let (root, rel) = match (t.worktree.as_ref().map(PathBuf::from), abs.strip_prefix(&project)) {
                (Some(w), _) if abs.starts_with(&w) => (w.clone(), abs.strip_prefix(&w).unwrap().to_string_lossy().to_string()),
                (_, Ok(r)) => (project.clone(), r.to_string_lossy().to_string()),
                _ => (abs.parent().unwrap_or(Path::new("/")).to_path_buf(), abs.file_name().unwrap_or_default().to_string_lossy().to_string()),
            };
            push(&root, rel, "M", &mut out);
        }
    }
    let report = memory::root(&project).join("tasks").join(format!("{}.md", crate::util::short(&t.id)));
    if report.is_file() {
        push(&memory::root(&project), format!("tasks/{}.md", crate::util::short(&t.id)), "informe", &mut out);
    }
    Ok(out)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileContent {
    kind: String,
    mime: String,
    content: String,
    truncated: bool,
}

#[tauri::command]
pub fn read_task_file(state: State<'_, Shared>, id: String, abs: String) -> R<FileContent> {
    use base64::Engine;
    let (t, p) = {
        let c = state.db.lock().unwrap();
        let t = db::get_task(&c, &id).map_err(anyerr)?;
        let p = db::get_project(&c, &t.project_id).map_err(anyerr)?;
        (t, p)
    };
    let file = PathBuf::from(&abs).canonicalize().map_err(err)?;
    let mut roots = vec![PathBuf::from(&p.path)];
    if let Some(w) = &t.worktree {
        roots.push(PathBuf::from(w));
    }
    let allowed = roots
        .iter()
        .filter_map(|r| r.canonicalize().ok())
        .any(|r| file.starts_with(&r));
    if !allowed {
        return Err("Solo se pueden abrir archivos del proyecto o del worktree de la tarea".into());
    }
    let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let image_mime = match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "svg" => Some("image/svg+xml"),
        _ => None,
    };
    let bytes = std::fs::read(&file).map_err(err)?;
    if let Some(mime) = image_mime {
        if bytes.len() > 8 * 1024 * 1024 {
            return Err("Imagen demasiado grande para previsualizar".into());
        }
        return Ok(FileContent {
            kind: "image".into(),
            mime: mime.into(),
            content: base64::engine::general_purpose::STANDARD.encode(&bytes),
            truncated: false,
        });
    }
    let limit = 1024 * 1024;
    let truncated = bytes.len() > limit;
    let slice = &bytes[..bytes.len().min(limit)];
    if slice.iter().take(8000).any(|b| *b == 0) {
        return Ok(FileContent { kind: "binary".into(), mime: "application/octet-stream".into(), content: String::new(), truncated: false });
    }
    let mime = match ext.as_str() {
        "md" | "markdown" => "text/markdown",
        "html" | "htm" => "text/html",
        _ => "text/plain",
    };
    Ok(FileContent {
        kind: "text".into(),
        mime: mime.into(),
        content: String::from_utf8_lossy(slice).into(),
        truncated,
    })
}

#[tauri::command]
pub async fn restart_task(app: AppHandle, state: State<'_, Shared>, id: String) -> R<()> {
    let st = state.inner().clone();
    let res = orchestrator::restart_task(&app, &st, &id).await;
    let pid = db::get_task(&st.db.lock().unwrap(), &id).map(|t| t.project_id).ok();
    changed(&app, pid.as_deref());
    res.map_err(anyerr)
}

// ---------- Terminales ----------

#[tauri::command]
pub fn term_list(state: State<'_, Shared>, project_id: String) -> Vec<crate::terminal::TermInfo> {
    state.terms.list(&project_id)
}

/// Abre una shell interactiva (sin `command`) o lanza un comando largo.
#[tauri::command]
pub fn term_spawn(
    app: AppHandle,
    state: State<'_, Shared>,
    project_id: String,
    command: Option<String>,
    cwd: Option<String>,
) -> R<crate::terminal::TermInfo> {
    let p = db::get_project(&state.db.lock().unwrap(), &project_id).map_err(anyerr)?;
    let command = command.map(|c| c.trim().to_string()).filter(|c| !c.is_empty());
    let cwd = PathBuf::from(cwd.unwrap_or(p.path));
    if !cwd.is_dir() {
        return Err(format!("La carpeta no existe: {}", cwd.display()));
    }
    let title = command.clone().unwrap_or_else(|| "Terminal".into());
    state
        .terms
        .spawn(
            &app,
            crate::terminal::SpawnSpec { project_id, cwd, title, command, task_id: None, env: state.env.vars.clone() },
        )
        .map_err(anyerr)
}

#[tauri::command]
pub fn term_buffer(state: State<'_, Shared>, id: String) -> R<String> {
    state.terms.buffer(&id).map_err(anyerr)
}

#[tauri::command]
pub fn term_write(state: State<'_, Shared>, id: String, data: String) -> R<()> {
    state.terms.write(&id, &data).map_err(anyerr)
}

#[tauri::command]
pub fn term_resize(state: State<'_, Shared>, id: String, rows: u16, cols: u16) -> R<()> {
    state.terms.resize(&id, rows, cols).map_err(anyerr)
}

#[tauri::command]
pub async fn term_kill(state: State<'_, Shared>, id: String) -> R<()> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || st.terms.kill(&id)).await.map_err(err)?.map_err(anyerr)
}

#[tauri::command]
pub async fn term_close(app: AppHandle, state: State<'_, Shared>, id: String) -> R<()> {
    use tauri::Emitter;
    let st = state.inner().clone();
    let pid = tokio::task::spawn_blocking(move || st.terms.close(&id)).await.map_err(err)?.map_err(anyerr)?;
    if let Some(pid) = pid {
        let _ = app.emit("colmena://terms-changed", pid);
    }
    Ok(())
}

/// Abre una URL local (servidor de desarrollo) en el navegador del sistema.
#[tauri::command]
pub fn open_url(url: String) -> R<()> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("Solo se abren direcciones http(s)".into());
    }
    std::process::Command::new("open").arg(&url).spawn().map_err(err)?;
    Ok(())
}

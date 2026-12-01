//! Dispatcher: decide qué tareas arrancan (dependencias, límite de paralelismo,
//! aislamiento), ejecuta cada una con su agente y gestiona aprobaciones.

pub mod planner;
pub mod worktree;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};
use tokio::sync::{oneshot, watch};

use crate::agents::{self, AgentEvent, BoxFut, Decision, PermissionRequest, RunSpec, SessionHost, SessionMeta};
use crate::db::{self, Agent, Bot, Project, Task};
use crate::memory;
use crate::state::{changed, refresh_badge, Shared};
use crate::util::{clip, new_id};

pub const ACTIVE: &[&str] = &["running", "awaiting_approval"];

// ---------- Decisión pura del dispatcher ----------

#[derive(Debug, Default, PartialEq)]
pub struct TickPlan {
    pub start: Vec<String>,
    pub set_status: Vec<(String, &'static str)>,
}

/// Qué hacer con las tareas de un proyecto en este instante.
/// `serialize_writers`: si el proyecto no es git, las tareas que escriben
/// código van de una en una.
pub fn plan_tick(tasks: &[Task], max_parallel: i64, serialize_writers: bool) -> TickPlan {
    let status: HashMap<&str, &str> = tasks.iter().map(|t| (t.id.as_str(), t.status.as_str())).collect();
    let mut active = tasks.iter().filter(|t| ACTIVE.contains(&t.status.as_str())).count() as i64;
    let mut writer_active = tasks
        .iter()
        .any(|t| t.writes_code && ACTIVE.contains(&t.status.as_str()));
    let mut out = TickPlan::default();
    let mut candidates: Vec<&Task> = tasks
        .iter()
        .filter(|t| t.status == "queued" || t.status == "blocked")
        .collect();
    candidates.sort_by_key(|t| (t.sort, t.created_at));
    for t in candidates {
        let deps: Vec<&str> = t
            .depends_on
            .iter()
            .filter_map(|d| status.get(d.as_str()).copied())
            .collect();
        let ready = deps.iter().all(|s| *s == "done");
        let want: &'static str = if !ready {
            "blocked"
        } else if active < max_parallel && !(serialize_writers && t.writes_code && writer_active) {
            out.start.push(t.id.clone());
            active += 1;
            writer_active |= t.writes_code;
            continue;
        } else {
            "queued"
        };
        if t.status != want {
            out.set_status.push((t.id.clone(), want));
        }
    }
    out
}

// ---------- Bucle del dispatcher ----------

pub fn spawn_dispatcher<R: Runtime>(app: AppHandle<R>, st: Shared) {
    tauri::async_runtime::spawn(async move {
        loop {
            if let Err(e) = tick(&app, &st) {
                eprintln!("[colmena] dispatcher: {e:#}");
            }
            tokio::select! {
                _ = st.wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(3)) => {}
            }
        }
    });
}

fn tick<R: Runtime>(app: &AppHandle<R>, st: &Shared) -> Result<()> {
    let projects = db::list_projects(&st.db.lock().unwrap())?;
    for p in projects {
        let tasks = db::list_tasks(&st.db.lock().unwrap(), &p.id)?;
        let needs_git_check = tasks
            .iter()
            .any(|t| t.writes_code && (t.status == "queued" || t.status == "blocked"));
        let serialize = needs_git_check && !worktree::is_git_repo(Path::new(&p.path));
        let plan = plan_tick(&tasks, p.max_parallel, serialize);
        if plan.start.is_empty() && plan.set_status.is_empty() {
            continue;
        }
        {
            let c = st.db.lock().unwrap();
            for (id, s) in &plan.set_status {
                db::set_status(&c, id, s)?;
            }
            for id in &plan.start {
                db::mark_started(&c, id)?;
            }
        }
        for id in plan.start {
            if let Some(task) = tasks.iter().find(|t| t.id == id).cloned() {
                let (app, st, p) = (app.clone(), st.clone(), p.clone());
                tauri::async_runtime::spawn(async move { run_task(app, st, task, p).await });
            }
        }
        changed(app, Some(&p.id));
    }
    Ok(())
}

// ---------- Ejecución de una tarea ----------

pub struct Resolved {
    pub slug: String,
    pub agent: Agent,
    pub bot: Option<Bot>,
}

pub fn resolve(c: &rusqlite::Connection, slug: &str) -> Result<Resolved> {
    if let Some(bot) = db::bot_by_slug(c, slug)? {
        let agent = db::get_agent(c, &bot.agent_id)?
            .with_context(|| format!("El bot {slug} apunta a un agente que ya no existe"))?;
        if !agent.enabled {
            bail!("El agente base del bot {slug} ({}) está desactivado", agent.slug);
        }
        return Ok(Resolved { slug: slug.into(), agent, bot: Some(bot) });
    }
    let agent = db::agent_by_slug(c, slug)?.with_context(|| format!("No existe el agente o bot «{slug}»"))?;
    if !agent.enabled {
        bail!("El agente {slug} está desactivado");
    }
    Ok(Resolved { slug: slug.into(), agent, bot: None })
}

/// El orquestador del proyecto, o el primer agente activo.
pub fn orchestrator_slug(c: &rusqlite::Connection, p: &Project) -> Result<String> {
    if let Some(s) = p.orchestrator.as_ref().filter(|s| !s.is_empty()) {
        if resolve(c, s).is_ok() {
            return Ok(s.clone());
        }
    }
    db::list_agents(c)?
        .into_iter()
        .find(|a| a.enabled)
        .map(|a| a.slug)
        .context("No hay agentes registrados. Añade uno en la sección Agentes.")
}

pub fn roster(c: &rusqlite::Connection) -> Result<Vec<planner::RosterEntry>> {
    let agents = db::list_agents(c)?;
    let mut out = vec![];
    for a in agents.iter().filter(|a| a.enabled) {
        out.push(planner::RosterEntry {
            slug: a.slug.clone(),
            description: format!(
                "agente {} (CLI general{})",
                a.name,
                a.model.as_ref().map(|m| format!(", modelo {m}")).unwrap_or_default()
            ),
        });
    }
    for b in db::list_bots(c)? {
        if let Some(a) = agents.iter().find(|a| a.id == b.agent_id && a.enabled) {
            let role = if b.role.trim().is_empty() { "sin rol descrito".to_string() } else { b.role.clone() };
            out.push(planner::RosterEntry {
                slug: b.slug.clone(),
                description: format!("bot «{}» (usa {}): {}", b.name, a.name, clip(&role, 300)),
            });
        }
    }
    Ok(out)
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct LiveEvent {
    task_id: String,
    project_id: String,
    event: AgentEvent,
}

/// La app como host de la sesión: guarda eventos, emite en vivo y gestiona aprobaciones.
pub struct TaskHost<R: Runtime> {
    app: AppHandle<R>,
    st: Shared,
    task_id: String,
    project_id: String,
    task_title: String,
    agent_id: String,
    auto_approve: bool,
    buf: Mutex<Option<AgentEvent>>,
    usage: Mutex<serde_json::Value>,
}

impl<R: Runtime> TaskHost<R> {
    fn persist(&self, ev: &AgentEvent) {
        let data = serde_json::to_value(ev).unwrap_or_default();
        let c = self.st.db.lock().unwrap();
        let _ = db::insert_event(&c, &self.task_id, ev.kind(), &data);
    }

    fn emit_live(&self, ev: AgentEvent) {
        let _ = self.app.emit(
            "colmena://task-event",
            LiveEvent { task_id: self.task_id.clone(), project_id: self.project_id.clone(), event: ev },
        );
    }

    /// Guarda el texto acumulado (los fragmentos se agrupan en un solo evento).
    pub fn flush(&self) {
        if let Some(ev) = self.buf.lock().unwrap().take() {
            self.persist(&ev);
        }
    }

    pub fn note(&self, ev: AgentEvent) {
        self.flush();
        self.persist(&ev);
        self.emit_live(ev);
    }
}

impl<R: Runtime> SessionHost for TaskHost<R> {
    fn event(&self, ev: AgentEvent) {
        match &ev {
            AgentEvent::Text { text } | AgentEvent::Thought { text } => {
                let prev = {
                    let mut buf = self.buf.lock().unwrap();
                    match (buf.as_mut(), &ev) {
                        (Some(AgentEvent::Text { text: acc }), AgentEvent::Text { .. })
                        | (Some(AgentEvent::Thought { text: acc }), AgentEvent::Thought { .. }) => {
                            acc.push_str(text);
                            None
                        }
                        _ => buf.replace(ev.clone()),
                    }
                };
                if let Some(p) = prev {
                    self.persist(&p);
                }
                self.emit_live(ev);
            }
            AgentEvent::Usage { used, size, input_tokens, output_tokens, cost_usd } => {
                let snapshot = {
                    let mut u = self.usage.lock().unwrap();
                    if !u.is_object() {
                        *u = serde_json::json!({});
                    }
                    let o = u.as_object_mut().unwrap();
                    if let Some(v) = used {
                        o.insert("used".into(), (*v).into());
                    }
                    if let Some(v) = size {
                        o.insert("size".into(), (*v).into());
                    }
                    let add_i = |o: &mut serde_json::Map<String, serde_json::Value>, k: &str, v: &Option<i64>| {
                        if let Some(v) = v {
                            let prev = o.get(k).and_then(|x| x.as_i64()).unwrap_or(0);
                            o.insert(k.into(), (prev + v).into());
                        }
                    };
                    add_i(o, "inputTokens", input_tokens);
                    add_i(o, "outputTokens", output_tokens);
                    if let Some(c) = cost_usd {
                        let prev = o.get("costUsd").and_then(|x| x.as_f64()).unwrap_or(0.0);
                        o.insert("costUsd".into(), (prev + c).into());
                    }
                    u.clone()
                };
                let _ = db::set_usage(&self.st.db.lock().unwrap(), &self.task_id, &snapshot);
                self.emit_live(ev);
            }
            _ => self.note(ev),
        }
    }

    fn meta(&self, m: SessionMeta) {
        let c = self.st.db.lock().unwrap();
        if let Some(sid) = &m.session_id {
            let _ = db::set_session_id(&c, &self.task_id, sid);
        }
        if m.options.is_some() || m.commands.is_some() {
            if let Ok(Some(agent)) = db::get_agent(&c, &self.agent_id) {
                let mut meta = if agent.meta.is_object() { agent.meta.clone() } else { serde_json::json!({}) };
                if let Some(o) = &m.options {
                    meta["options"] = serde_json::to_value(o).unwrap_or_default();
                }
                if let Some(cmds) = &m.commands {
                    meta["commands"] = serde_json::to_value(cmds).unwrap_or_default();
                }
                let _ = db::set_agent_meta(&c, &self.agent_id, &meta);
            }
        }
        drop(c);
        changed(&self.app, Some(&self.project_id));
    }

    fn permission(&self, req: PermissionRequest) -> BoxFut<Decision> {
        let project_auto = db::get_project(&self.st.db.lock().unwrap(), &self.project_id)
            .map(|p| p.auto_approve)
            .unwrap_or(false);
        if self.auto_approve || project_auto {
            self.note(AgentEvent::Info { text: format!("Aprobado automáticamente: {}", req.title) });
            return Box::pin(async { Decision::Allow });
        }
        let (app, st) = (self.app.clone(), self.st.clone());
        let (task_id, project_id, task_title) =
            (self.task_id.clone(), self.project_id.clone(), self.task_title.clone());
        self.note(AgentEvent::Info { text: format!("Pide permiso: {}", req.title) });
        Box::pin(async move {
            let id = new_id();
            let (tx, rx) = oneshot::channel();
            {
                let c = st.db.lock().unwrap();
                let _ = db::insert_approval(&c, &id, &task_id, &req.title, &req.detail);
                if db::get_task(&c, &task_id).map(|t| t.status == "running").unwrap_or(false) {
                    let _ = db::set_status(&c, &task_id, "awaiting_approval");
                }
            }
            st.approvals.lock().unwrap().insert(id.clone(), (task_id.clone(), tx));
            refresh_badge(&app, &st);
            changed(&app, Some(&project_id));
            {
                use tauri_plugin_notification::NotificationExt;
                let _ = app
                    .notification()
                    .builder()
                    .title(format!("Aprobación pendiente · {}", clip(&task_title, 40)))
                    .body(clip(&req.title, 120))
                    .show();
            }
            let decision = rx.await.unwrap_or(Decision::Deny);
            {
                let c = st.db.lock().unwrap();
                let still_waiting = db::pending_approvals_for_task(&c, &task_id).unwrap_or(0) > 0;
                if !still_waiting
                    && db::get_task(&c, &task_id).map(|t| t.status == "awaiting_approval").unwrap_or(false)
                {
                    let _ = db::set_status(&c, &task_id, "running");
                }
            }
            refresh_badge(&app, &st);
            changed(&app, Some(&project_id));
            decision
        })
    }
}

/// Ajustes efectivos: los del agente, luego los del bot y por último los de la tarea.
pub fn effective_settings(r: &Resolved, task: &Task) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    if let Some(m) = r.agent.model.as_ref().filter(|m| !m.trim().is_empty()) {
        out.insert("model".to_string(), m.clone());
    }
    if let Some(b) = &r.bot {
        if let Some(m) = b.model.as_ref().filter(|m| !m.trim().is_empty()) {
            out.insert("model".to_string(), m.clone());
        }
        for (k, v) in &b.settings {
            if !v.trim().is_empty() {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    for (k, v) in &task.settings {
        if !v.trim().is_empty() {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

pub fn work_prompt(
    project_ctx: &str,
    agent_ctx: &str,
    bot: Option<&Bot>,
    goal: Option<&str>,
    deps: &[(String, String, String)],
    task: &Task,
    cwd_note: &str,
) -> String {
    let mut s = String::from(
        "Trabajas dentro de Colmena, una app que coordina varios agentes de IA en un mismo proyecto.\n",
    );
    if let Some(b) = bot {
        s.push_str(&format!("\n## Tu rol: {}\n", b.name));
        if !b.role.trim().is_empty() {
            s.push_str(&format!("{}\n", b.role.trim()));
        }
        if !b.system_prompt.trim().is_empty() {
            s.push_str(&format!("\n{}\n", b.system_prompt.trim()));
        }
    }
    s.push_str(&format!("\n## Contexto del proyecto (PROJECT.md)\n{}\n", project_ctx.trim()));
    if !agent_ctx.trim().is_empty() {
        s.push_str(&format!("\n## Tu memoria en este proyecto (MEMORY.md)\n{}\n", agent_ctx.trim()));
    }
    if let Some(g) = goal {
        s.push_str(&format!("\n## Meta general a la que contribuye esta tarea\n{}\n", g.trim()));
    }
    if !deps.is_empty() {
        s.push_str("\n## Resultados de las tareas de las que dependes\n");
        for (title, who, summary) in deps {
            s.push_str(&format!("### {title} (hecha por {who})\n{}\n\n", summary.trim()));
        }
    }
    s.push_str(&format!("\n## Tu tarea: {}\n{}\n", task.title, task.instructions.trim()));
    s.push_str(&format!("\n## Directorio de trabajo\n{cwd_note}\n"));
    s.push_str(
        "\n## Servidores y procesos que no terminan\nNo ejecutes tú comandos que se quedan corriendo (servidores de desarrollo, \
         watchers, `npm run dev`…): bloquearían la tarea. Si hace falta dejar algo corriendo, añade al final de tu respuesta \
         un bloque así y Colmena lo lanzará en una terminal del proyecto, en tu directorio de trabajo, donde el usuario verá \
         la salida y el puerto:\n```colmena-run\nnpm run dev\n```\n",
    );
    s.push_str(
        "\n## Al terminar\nTermina tu respuesta con una sección `## Resumen` de 3 a 10 líneas: qué hiciste, \
         archivos tocados y qué queda pendiente. Ese resumen se guarda en tu memoria del proyecto y se pasa a \
         las tareas que dependen de esta.\n",
    );
    s
}

async fn run_task<R: Runtime>(app: AppHandle<R>, st: Shared, task: Task, project: Project) {
    let (cancel_tx, cancel_rx) = watch::channel(false);
    st.running.lock().unwrap().insert(task.id.clone(), cancel_tx);
    let res = execute(&app, &st, &task, &project, cancel_rx).await;
    st.running.lock().unwrap().remove(&task.id);
    if let Err(e) = res {
        let c = st.db.lock().unwrap();
        let cancelled = db::get_task(&c, &task.id).map(|t| t.status == "cancelled").unwrap_or(true);
        if !cancelled {
            let msg = format!("{e:#}");
            let _ = db::mark_finished(&c, &task.id, "failed", Some(&msg));
            let _ = db::insert_event(
                &c,
                &task.id,
                "error",
                &serde_json::json!({"type": "error", "text": msg}),
            );
        }
    }
    st.wake.notify_one();
    changed(&app, Some(&project.id));
}

async fn execute<R: Runtime>(
    app: &AppHandle<R>,
    st: &Shared,
    task: &Task,
    project: &Project,
    cancel: watch::Receiver<bool>,
) -> Result<()> {
    let project_path = PathBuf::from(&project.path);
    let is_plan = task.kind == "plan";

    // Resolver agente, contexto y dependencias con la base de datos.
    let (resolved, prompt_parts) = {
        let c = st.db.lock().unwrap();
        let slug = match (&task.assignee, is_plan) {
            (Some(s), _) if !s.is_empty() => s.clone(),
            _ => orchestrator_slug(&c, project)?,
        };
        let resolved = resolve(&c, &slug)?;
        let goal = task.goal_id.as_ref().and_then(|g| db::get_goal_text(&c, g).ok().flatten());
        let all = db::list_tasks(&c, &project.id)?;
        let deps: Vec<(String, String, String)> = task
            .depends_on
            .iter()
            .filter_map(|d| all.iter().find(|t| &t.id == d))
            .map(|t| {
                (
                    t.title.clone(),
                    t.assignee.clone().unwrap_or_default(),
                    t.summary.clone().unwrap_or_default(),
                )
            })
            .collect();
        let roster = if is_plan { roster(&c)? } else { vec![] };
        (resolved, (goal, deps, roster))
    };
    let (goal, deps, roster) = prompt_parts;

    memory::ensure_project(&project_path, &project.name)?;
    if let Some(b) = &resolved.bot {
        memory::ensure_agent(&project_path, &resolved.slug, &b.memory_seed)?;
    }

    // Directorio de trabajo: worktree propio si escribe código en un repo git.
    let mut cwd = project_path.clone();
    let mut cwd_note = format!("{} (raíz del proyecto).", project_path.display());
    let mut wt: Option<(PathBuf, String)> = None;
    if !is_plan && task.writes_code && worktree::is_git_repo(&project_path) {
        let base = st.data_dir.join("worktrees").join(&project.id);
        let (pp, tid) = (project_path.clone(), task.id.clone());
        let (path, branch) = tokio::task::spawn_blocking(move || worktree::create(&pp, &base, &tid)).await??;
        {
            let c = st.db.lock().unwrap();
            db::set_worktree(&c, &task.id, Some(&path.to_string_lossy()), Some(&branch))?;
        }
        cwd_note = format!(
            "{} — es un git worktree aislado en la rama `{branch}`. Trabaja solo aquí; no hagas merge ni cambies de rama: Colmena fusionará tus cambios cuando el usuario los apruebe.",
            path.display()
        );
        cwd_note.push_str(&format!(
            "\nLa memoria del proyecto NO está en el worktree: vive en {} (PROJECT.md y agents/<slug>/MEMORY.md). Si te piden actualizarla, edita esos archivos ahí.",
            memory::root(&project_path).display()
        ));
        cwd = path.clone();
        wt = Some((path, branch));
    }

    if wt.is_none() {
        cwd_note.push_str(&format!(
            "\nLa memoria del proyecto vive en {} (PROJECT.md y agents/<slug>/MEMORY.md).",
            memory::root(&project_path).display()
        ));
    }
    let (project_ctx, agent_ctx) = memory::context_for(&project_path, &resolved.slug);
    let full_prompt = if is_plan {
        planner::build_prompt(&project.name, &project_ctx, &roster, goal.as_deref().unwrap_or(&task.instructions))
    } else {
        work_prompt(&project_ctx, &agent_ctx, resolved.bot.as_ref(), goal.as_deref(), &deps, task, &cwd_note)
    };

    // Seguimiento desde el chat: se continúa la sesión del agente con el mensaje nuevo.
    let followup = task.pending_prompt.clone().filter(|p| !p.trim().is_empty());
    let (prompt, fresh_prompt, resume) = match &followup {
        Some(msg) => {
            let msg = if is_plan {
                format!("{msg}\n\n(Responde de nuevo con el plan COMPLETO en un único bloque ```json con el mismo formato.)")
            } else {
                msg.clone()
            };
            let previous = crate::util::tail(task.result_text.as_deref().unwrap_or(""), 6_000);
            let fresh = format!(
                "{full_prompt}\n\n## Lo que respondiste antes en esta tarea\n{previous}\n\n## Nuevo mensaje del usuario\n{msg}"
            );
            let resume = task.session_id.clone();
            if resume.is_some() { (msg, Some(fresh), resume) } else { (fresh, None, None) }
        }
        None => (full_prompt, None, None),
    };

    let host = Arc::new(TaskHost {
        app: app.clone(),
        st: st.clone(),
        task_id: task.id.clone(),
        project_id: project.id.clone(),
        task_title: task.title.clone(),
        agent_id: resolved.agent.id.clone(),
        auto_approve: resolved.bot.as_ref().is_some_and(|b| b.auto_approve),
        buf: Mutex::new(None),
        usage: Mutex::new(task.usage.clone()),
    });
    if followup.is_none() {
        host.note(AgentEvent::Info {
            text: format!(
                "Asignada a `{}` ({}). Directorio: {}",
                resolved.slug,
                resolved.agent.name,
                cwd.display()
            ),
        });
    }

    let spec = RunSpec {
        program: PathBuf::from(&resolved.agent.command),
        args: resolved.agent.args.clone(),
        cwd,
        env: st.env.vars.clone(),
        prompt,
        settings: effective_settings(&resolved, task),
        resume,
        fresh_prompt,
    };
    let outcome = agents::run(&resolved.agent.kind, spec, host.clone(), cancel).await;
    host.flush();
    if followup.is_some() {
        db::set_pending_prompt(&st.db.lock().unwrap(), &task.id, None)?;
    }
    let outcome = outcome?;
    host.note(AgentEvent::Info { text: format!("Turno terminado ({}).", outcome.stop_reason) });

    // Si la cancelaron mientras terminaba, no la marques como hecha.
    if db::get_task(&st.db.lock().unwrap(), &task.id)?.status == "cancelled" {
        return Ok(());
    }

    if is_plan {
        return finish_plan(app, st, task, project, &resolved.slug, &outcome.text);
    }

    let summary = memory::extract_summary(&outcome.text);
    {
        let c = st.db.lock().unwrap();
        db::set_result(&c, &task.id, &outcome.text, &summary)?;
    }
    let entry_title = if followup.is_some() { format!("{} (seguimiento)", task.title) } else { task.title.clone() };
    memory::append_agent(&project_path, &resolved.slug, &entry_title, &summary)?;
    memory::write_task_file(
        &project_path,
        crate::util::short(&task.id),
        &task.title,
        &resolved.slug,
        &summary,
        &outcome.text,
    )?;

    let mut final_status = "done";
    let mut final_error: Option<String> = None;
    if let Some((path, branch)) = wt {
        let (pp, title) = (project_path.clone(), task.title.clone());
        let (p2, b2) = (path.clone(), branch.clone());
        let has_changes = tokio::task::spawn_blocking(move || {
            worktree::commit_all(&pp, &p2, &b2, &format!("colmena: {title}"))
        })
        .await??;
        if !has_changes {
            let (pp, p2, b2) = (project_path.clone(), path.clone(), branch.clone());
            tokio::task::spawn_blocking(move || worktree::remove(&pp, &p2, &b2, true)).await??;
            db::set_worktree(&st.db.lock().unwrap(), &task.id, None, None)?;
            host.note(AgentEvent::Info { text: "Sin cambios en archivos; worktree eliminado.".into() });
        } else if project.auto_merge {
            match merge_worktree(&project_path, &path, &branch, &task.title).await {
                Ok(()) => {
                    db::set_worktree(&st.db.lock().unwrap(), &task.id, None, None)?;
                    host.note(AgentEvent::Info { text: format!("Cambios fusionados automáticamente desde {branch}.") });
                }
                Err(e) => {
                    final_status = "review";
                    final_error = Some(format!("{e:#}"));
                }
            }
        } else {
            final_status = "review";
            host.note(AgentEvent::Info {
                text: format!("Cambios listos en la rama {branch} del repo de {}. Revísalos y aprueba la fusión.", project.name),
            });
        }
    }
    db::mark_finished(&st.db.lock().unwrap(), &task.id, final_status, final_error.as_deref())?;

    // Procesos largos que el agente pidió dejar corriendo.
    let runs = crate::terminal::parse_run_blocks(&outcome.text);
    if !runs.is_empty() {
        let wt_now = db::get_task(&st.db.lock().unwrap(), &task.id)?.worktree.map(PathBuf::from);
        let run_cwd = wt_now.filter(|p| p.exists()).unwrap_or_else(|| project_path.clone());
        for cmd in runs {
            let spec = crate::terminal::SpawnSpec {
                project_id: project.id.clone(),
                cwd: run_cwd.clone(),
                title: format!("{} · {}", clip(&task.title, 30), cmd),
                command: Some(cmd.clone()),
                task_id: Some(task.id.clone()),
                env: st.env.vars.clone(),
            };
            match st.terms.spawn(app, spec) {
                Ok(_) => host.note(AgentEvent::Info { text: format!("Lanzado en Terminales: `{cmd}` ({})", run_cwd.display()) }),
                Err(e) => host.note(AgentEvent::Info { text: format!("No se pudo lanzar `{cmd}`: {e:#}") }),
            }
        }
    }
    Ok(())
}

fn finish_plan<R: Runtime>(
    app: &AppHandle<R>,
    st: &Shared,
    task: &Task,
    project: &Project,
    orchestrator: &str,
    text: &str,
) -> Result<()> {
    let c = st.db.lock().unwrap();
    let known: HashSet<String> = roster(&c)?.into_iter().map(|r| r.slug).collect();
    let plan = planner::parse(text, &known, orchestrator)?;
    let goal_id = task.goal_id.clone().ok_or_else(|| anyhow!("La tarea de plan no tiene meta"))?;
    // Un plan nuevo (por ejemplo tras pedir cambios en el chat) reemplaza al borrador anterior.
    for other in db::list_tasks(&c, &project.id)? {
        if other.goal_id.as_deref() == Some(goal_id.as_str()) && other.kind == "work" && other.status == "draft" {
            db::delete_task(&c, &other.id)?;
        }
    }
    let ids: HashMap<String, String> = plan.tasks.iter().map(|t| (t.id.clone(), new_id())).collect();
    let base = crate::util::now_ms();
    for (i, pt) in plan.tasks.iter().enumerate() {
        let mut t = db::new_task(&project.id, Some(&goal_id), "work", pt.title.trim(), "draft");
        t.id = ids[&pt.id].clone();
        t.instructions = pt.instructions.trim().to_string();
        t.assignee = pt.assignee.clone();
        t.depends_on = pt.depends_on.iter().map(|d| ids[d].clone()).collect();
        t.writes_code = pt.writes_code;
        t.sort = base + i as i64;
        db::insert_task(&c, &t)?;
    }
    let rationale = if plan.rationale.trim().is_empty() {
        format!("Plan {} con {} tarea(s).", plan.mode, plan.tasks.len())
    } else {
        plan.rationale.trim().to_string()
    };
    db::set_goal_rationale(&c, &goal_id, &rationale)?;
    db::set_result(&c, &task.id, text, &rationale)?;
    db::mark_finished(&c, &task.id, "done", None)?;
    drop(c);
    changed(app, Some(&project.id));
    Ok(())
}

async fn merge_worktree(project: &Path, wt: &Path, branch: &str, title: &str) -> Result<()> {
    let (p, w, b, t) = (project.to_path_buf(), wt.to_path_buf(), branch.to_string(), title.to_string());
    tokio::task::spawn_blocking(move || {
        worktree::merge(&p, &b, &t)?;
        worktree::remove(&p, &w, &b, true)
    })
    .await?
}

// ---------- Acciones del usuario ----------

pub fn resolve_approval<R: Runtime>(app: &AppHandle<R>, st: &Shared, approval_id: &str, allow: bool) -> Result<()> {
    let entry = st.approvals.lock().unwrap().remove(approval_id);
    {
        let c = st.db.lock().unwrap();
        db::resolve_approval(&c, approval_id, if entry.is_some() { if allow { "allowed" } else { "denied" } } else { "expired" })?;
    }
    if let Some((_, tx)) = entry {
        let _ = tx.send(if allow { Decision::Allow } else { Decision::Deny });
    }
    refresh_badge(app, st);
    Ok(())
}

pub fn cancel_task<R: Runtime>(app: &AppHandle<R>, st: &Shared, task_id: &str) -> Result<()> {
    let t = db::get_task(&st.db.lock().unwrap(), task_id)?;
    match t.status.as_str() {
        "running" | "awaiting_approval" | "queued" | "blocked" | "draft" => {
            db::mark_finished(&st.db.lock().unwrap(), task_id, "cancelled", Some("Cancelada por el usuario"))?;
        }
        other => bail!("No se puede cancelar una tarea en estado {other}"),
    }
    if let Some(tx) = st.running.lock().unwrap().get(task_id) {
        let _ = tx.send(true);
    }
    // Rechazar sus aprobaciones pendientes para que el agente no se quede colgado.
    let pending: Vec<String> = st
        .approvals
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, (tid, _))| tid == task_id)
        .map(|(id, _)| id.clone())
        .collect();
    for id in pending {
        resolve_approval(app, st, &id, false)?;
    }
    st.wake.notify_one();
    Ok(())
}

/// Reanuda una tarea atascada, fallida o cancelada: si sigue en marcha la detiene,
/// y después continúa su sesión (o la reinicia si el agente no tenía sesión).
pub async fn restart_task<R: Runtime>(app: &AppHandle<R>, st: &Shared, task_id: &str) -> Result<()> {
    let t = db::get_task(&st.db.lock().unwrap(), task_id)?;
    if ACTIVE.contains(&t.status.as_str()) {
        cancel_task(app, st, task_id)?;
        for _ in 0..100 {
            if !st.running.lock().unwrap().contains_key(task_id) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    } else if !["failed", "cancelled"].contains(&t.status.as_str()) {
        bail!("Solo se reanudan tareas en marcha, fallidas o canceladas");
    }
    let c = st.db.lock().unwrap();
    let t = db::get_task(&c, task_id)?;
    db::insert_event(
        &c,
        task_id,
        "info",
        &serde_json::json!({"type": "info", "text": "Reanudada por el usuario."}),
    )?;
    if t.session_id.is_some() {
        db::queue_followup(&c, task_id, db::RESUME_AFTER_HANG)?;
    } else {
        c.execute(
            "UPDATE tasks SET status='queued', error=NULL, finished_at=NULL WHERE id=?1",
            rusqlite::params![task_id],
        )?;
    }
    drop(c);
    st.wake.notify_one();
    Ok(())
}

/// Aprueba todo lo pendiente de un proyecto (al activar permisos automáticos).
pub fn approve_all_pending<R: Runtime>(app: &AppHandle<R>, st: &Shared, project_id: &str) -> Result<()> {
    let pending: Vec<String> = db::pending_approvals(&st.db.lock().unwrap())?
        .into_iter()
        .filter(|a| a.project_id == project_id)
        .map(|a| a.id)
        .collect();
    for id in pending {
        resolve_approval(app, st, &id, true)?;
    }
    Ok(())
}

pub fn retry_task(st: &Shared, task_id: &str) -> Result<()> {
    let c = st.db.lock().unwrap();
    let t = db::get_task(&c, task_id)?;
    if !["failed", "cancelled"].contains(&t.status.as_str()) {
        bail!("Solo se reintentan tareas fallidas o canceladas");
    }
    if t.kind == "plan" {
        // Un plan nuevo reemplaza al borrador anterior.
        if let Some(g) = &t.goal_id {
            for other in db::list_tasks(&c, &t.project_id)? {
                if other.goal_id.as_ref() == Some(g) && other.kind == "work" && other.status == "draft" {
                    db::delete_task(&c, &other.id)?;
                }
            }
        }
    }
    db::clear_events(&c, task_id)?;
    db::requeue(&c, task_id)?;
    drop(c);
    st.wake.notify_one();
    Ok(())
}

pub async fn merge_task<R: Runtime>(app: &AppHandle<R>, st: &Shared, task_id: &str) -> Result<()> {
    let (t, p) = {
        let c = st.db.lock().unwrap();
        let t = db::get_task(&c, task_id)?;
        let p = db::get_project(&c, &t.project_id)?;
        (t, p)
    };
    if t.status != "review" {
        bail!("La tarea no está esperando revisión");
    }
    let (Some(wt), Some(branch)) = (t.worktree.clone(), t.branch.clone()) else {
        bail!("La tarea no tiene worktree");
    };
    match merge_worktree(Path::new(&p.path), Path::new(&wt), &branch, &t.title).await {
        Ok(()) => {
            {
                let c = st.db.lock().unwrap();
                db::set_worktree(&c, task_id, None, None)?;
                db::mark_finished(&c, task_id, "done", None)?;
            }
            st.terms.relaunch_task(app, task_id, Path::new(&p.path), &st.env.vars);
        }
        Err(e) => {
            db::set_error(&st.db.lock().unwrap(), task_id, Some(&format!("{e:#}")))?;
            return Err(e);
        }
    }
    st.wake.notify_one();
    Ok(())
}

pub async fn discard_task(st: &Shared, task_id: &str) -> Result<()> {
    let (t, p) = {
        let c = st.db.lock().unwrap();
        let t = db::get_task(&c, task_id)?;
        let p = db::get_project(&c, &t.project_id)?;
        (t, p)
    };
    if ACTIVE.contains(&t.status.as_str()) {
        bail!("Cancela la tarea antes de descartar sus cambios");
    }
    if let (Some(wt), Some(branch)) = (t.worktree.clone(), t.branch.clone()) {
        let pp = PathBuf::from(&p.path);
        tokio::task::spawn_blocking(move || worktree::remove(&pp, Path::new(&wt), &branch, true)).await??;
    }
    let c = st.db.lock().unwrap();
    db::set_worktree(&c, task_id, None, None)?;
    if t.status == "review" {
        db::mark_finished(&c, task_id, "cancelled", Some("Cambios descartados"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: &str, status: &str, deps: &[&str], writes: bool) -> Task {
        let mut t = db::new_task("p", None, "work", id, status);
        t.id = id.into();
        t.depends_on = deps.iter().map(|s| s.to_string()).collect();
        t.writes_code = writes;
        t.sort = id.bytes().map(|b| b as i64).sum();
        t
    }

    #[test]
    fn respeta_dependencias() {
        let tasks = vec![t("a", "queued", &[], false), t("b", "queued", &["a"], false)];
        let p = plan_tick(&tasks, 3, false);
        assert_eq!(p.start, vec!["a"]);
        assert_eq!(p.set_status, vec![("b".to_string(), "blocked")]);
    }

    #[test]
    fn desbloquea_al_terminar() {
        let tasks = vec![t("a", "done", &[], false), t("b", "blocked", &["a"], false)];
        assert_eq!(plan_tick(&tasks, 3, false).start, vec!["b"]);
    }

    #[test]
    fn revision_pendiente_sigue_bloqueando() {
        let tasks = vec![t("a", "review", &[], true), t("b", "blocked", &["a"], false)];
        let p = plan_tick(&tasks, 3, false);
        assert!(p.start.is_empty());
    }

    #[test]
    fn limite_de_paralelismo() {
        let tasks = vec![
            t("a", "running", &[], false),
            t("b", "queued", &[], false),
            t("c", "queued", &[], false),
        ];
        let p = plan_tick(&tasks, 2, false);
        assert_eq!(p.start, vec!["b"]);
        assert!(p.set_status.is_empty());
    }

    #[test]
    fn escritores_en_serie_sin_git() {
        let tasks = vec![t("a", "awaiting_approval", &[], true), t("b", "queued", &[], true), t("c", "queued", &[], false)];
        let p = plan_tick(&tasks, 5, true);
        assert_eq!(p.start, vec!["c"]);
        let p2 = plan_tick(&tasks, 5, false);
        assert_eq!(p2.start, vec!["b", "c"]);
    }

    #[test]
    fn prompt_incluye_memoria_y_dependencias() {
        let mut task = db::new_task("p", None, "work", "Escribir tests", "running");
        task.instructions = "Cubre el parser".into();
        let deps = vec![("Parser".to_string(), "claude".to_string(), "Hecho parser.rs".to_string())];
        let s = work_prompt("# Demo", "### antes\nusé pytest", None, Some("Meta X"), &deps, &task, "/tmp/x");
        for needle in ["# Demo", "usé pytest", "Meta X", "Hecho parser.rs", "Cubre el parser", "## Resumen", "/tmp/x"] {
            assert!(s.contains(needle), "falta {needle}");
        }
    }
}

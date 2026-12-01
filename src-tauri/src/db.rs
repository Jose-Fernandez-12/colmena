//! Persistencia en SQLite: esquema, modelos y consultas.

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

use crate::util::{new_id, now_ms};

const SCHEMA: &str = r#"
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS projects(
  id TEXT PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL, orchestrator TEXT,
  max_parallel INTEGER NOT NULL DEFAULT 3, auto_merge INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS agents(
  id TEXT PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT NOT NULL, kind TEXT NOT NULL,
  command TEXT NOT NULL, args TEXT NOT NULL DEFAULT '[]', model TEXT,
  enabled INTEGER NOT NULL DEFAULT 1, created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS bots(
  id TEXT PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT NOT NULL, role TEXT NOT NULL DEFAULT '',
  agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
  system_prompt TEXT NOT NULL DEFAULT '', model TEXT, auto_approve INTEGER NOT NULL DEFAULT 0,
  memory_seed TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS goals(
  id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  text TEXT NOT NULL, rationale TEXT, created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS tasks(
  id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  goal_id TEXT REFERENCES goals(id) ON DELETE CASCADE, kind TEXT NOT NULL DEFAULT 'work',
  title TEXT NOT NULL, instructions TEXT NOT NULL DEFAULT '', assignee TEXT,
  depends_on TEXT NOT NULL DEFAULT '[]', writes_code INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL, worktree TEXT, branch TEXT, result_text TEXT, summary TEXT, error TEXT,
  sort INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL,
  started_at INTEGER, finished_at INTEGER);
CREATE INDEX IF NOT EXISTS idx_tasks_project ON tasks(project_id);
CREATE TABLE IF NOT EXISTS task_events(
  id INTEGER PRIMARY KEY AUTOINCREMENT, task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  ts INTEGER NOT NULL, kind TEXT NOT NULL, data TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS idx_events_task ON task_events(task_id, id);
CREATE TABLE IF NOT EXISTS approvals(
  id TEXT PRIMARY KEY, task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  title TEXT NOT NULL, detail TEXT NOT NULL, status TEXT NOT NULL,
  created_at INTEGER NOT NULL, resolved_at INTEGER);
"#;

pub fn open(path: &std::path::Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    // Sin WAL: el modo WAL mapea en memoria el archivo -shm y, si algo lo
    // invalida desde fuera, el proceso muere con SIGBUS (pasó el 2026-12-01).
    // El journal clásico no usa memoria compartida.
    conn.execute_batch("PRAGMA busy_timeout = 5000; PRAGMA journal_mode = TRUNCATE; PRAGMA synchronous = NORMAL;")?;
    conn.execute_batch(SCHEMA)?;
    migrate(&conn)?;
    Ok(conn)
}

/// Columnas añadidas después de la primera versión.
fn migrate(c: &Connection) -> Result<()> {
    let add = |table: &str, col: &str, def: &str| -> Result<()> {
        let exists: bool = c
            .prepare(&format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name=?1"))?
            .exists(params![col])?;
        if !exists {
            c.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {col} {def}"))?;
        }
        Ok(())
    };
    add("agents", "meta", "TEXT NOT NULL DEFAULT '{}'")?;
    add("bots", "settings", "TEXT NOT NULL DEFAULT '{}'")?;
    add("tasks", "session_id", "TEXT")?;
    add("tasks", "pending_prompt", "TEXT")?;
    add("tasks", "settings", "TEXT NOT NULL DEFAULT '{}'")?;
    add("tasks", "usage", "TEXT")?;
    add("projects", "auto_approve", "INTEGER NOT NULL DEFAULT 1")?;
    Ok(())
}

fn json_map(s: String) -> HashMap<String, String> {
    serde_json::from_str(&s).unwrap_or_default()
}

pub const RESUME_AFTER_CRASH: &str = "La app Colmena se cerró mientras trabajabas en esta tarea. Revisa el estado actual del directorio de trabajo y continúa donde lo dejaste, sin repetir lo que ya esté hecho. Termina con tu sección ## Resumen.";
pub const RESUME_AFTER_HANG: &str = "Te detuve porque parecías atascado. Revisa el estado actual del directorio de trabajo y continúa la tarea donde la dejaste, sin repetir lo que ya esté hecho. Termina con tu sección ## Resumen.";
const RECOVERED_NOTE: &str = "La app se cerró mientras esta tarea trabajaba; se reanuda automáticamente.";

/// Al arrancar, lo que estaba en marcha se reanuda: si el agente tiene sesión,
/// continúa con un mensaje; si no, vuelve a la cola desde el principio. Si una
/// tarea ya se recuperó 3 veces, se marca fallida para no entrar en bucle.
pub fn recover_after_restart(conn: &Connection) -> Result<Vec<String>> {
    conn.execute(
        "UPDATE approvals SET status='expired', resolved_at=?1 WHERE status='pending'",
        params![now_ms()],
    )?;
    let ids: Vec<(String, Option<String>, Option<String>)> = conn
        .prepare("SELECT id, session_id, pending_prompt FROM tasks WHERE status IN ('running','awaiting_approval')")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut recovered = vec![];
    for (id, session, pending) in ids {
        let attempts: i64 = conn.query_row(
            "SELECT COUNT(*) FROM task_events WHERE task_id=?1 AND kind='info' AND data LIKE ?2",
            params![id, format!("%{RECOVERED_NOTE}%")],
            |r| r.get(0),
        )?;
        if attempts >= 3 {
            conn.execute(
                "UPDATE tasks SET status='failed', error='Se interrumpió varias veces al cerrarse la app; revísala y reintenta.', finished_at=?2 WHERE id=?1",
                params![id, now_ms()],
            )?;
            continue;
        }
        insert_event(conn, &id, "info", &serde_json::json!({"type": "info", "text": RECOVERED_NOTE}))?;
        if session.is_some() {
            let prompt = pending.unwrap_or_else(|| RESUME_AFTER_CRASH.to_string());
            queue_followup(conn, &id, &prompt)?;
        } else {
            conn.execute(
                "UPDATE tasks SET status='queued', error=NULL, finished_at=NULL WHERE id=?1",
                params![id],
            )?;
        }
        recovered.push(id);
    }
    Ok(recovered)
}

// ---------- Modelos ----------

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub orchestrator: Option<String>,
    pub max_parallel: i64,
    pub auto_merge: bool,
    pub created_at: i64,
    /// Aprobar automáticamente los permisos de los agentes en este proyecto.
    #[serde(default = "yes")]
    pub auto_approve: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    #[serde(default)]
    pub id: String,
    pub slug: String,
    pub name: String,
    pub kind: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub model: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Opciones (modelos, effort, modos) y comandos descubiertos al conectar.
    #[serde(default)]
    pub meta: Value,
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Bot {
    #[serde(default)]
    pub id: String,
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub role: String,
    pub agent_id: String,
    #[serde(default)]
    pub system_prompt: String,
    pub model: Option<String>,
    #[serde(default)]
    pub auto_approve: bool,
    #[serde(default)]
    pub memory_seed: String,
    /// Ajustes por categoría: model, thought_level (effort), mode.
    #[serde(default)]
    pub settings: HashMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    pub id: String,
    pub project_id: String,
    pub text: String,
    pub rationale: Option<String>,
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub project_id: String,
    pub goal_id: Option<String>,
    pub kind: String,
    pub title: String,
    pub instructions: String,
    pub assignee: Option<String>,
    pub depends_on: Vec<String>,
    pub writes_code: bool,
    pub status: String,
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub result_text: Option<String>,
    pub summary: Option<String>,
    pub error: Option<String>,
    pub sort: i64,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub pending_prompt: Option<String>,
    #[serde(default)]
    pub settings: HashMap<String, String>,
    #[serde(default)]
    pub usage: Value,
    /// Último evento registrado (para detectar tareas atascadas).
    #[serde(default)]
    pub last_activity: Option<i64>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub id: String,
    pub task_id: String,
    pub task_title: String,
    pub project_id: String,
    pub title: String,
    pub detail: String,
    pub status: String,
    pub created_at: i64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TaskEvent {
    pub id: i64,
    pub task_id: String,
    pub ts: i64,
    pub kind: String,
    pub data: Value,
}

// ---------- Proyectos ----------

fn project_row(r: &Row) -> rusqlite::Result<Project> {
    Ok(Project {
        id: r.get(0)?,
        name: r.get(1)?,
        path: r.get(2)?,
        orchestrator: r.get(3)?,
        max_parallel: r.get(4)?,
        auto_merge: r.get::<_, i64>(5)? != 0,
        created_at: r.get(6)?,
        auto_approve: r.get::<_, i64>(7)? != 0,
    })
}

const PROJECT_COLS: &str = "id,name,path,orchestrator,max_parallel,auto_merge,created_at,auto_approve";

pub fn list_projects(c: &Connection) -> Result<Vec<Project>> {
    let mut st = c.prepare(&format!("SELECT {PROJECT_COLS} FROM projects ORDER BY created_at"))?;
    let rows = st.query_map([], project_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn get_project(c: &Connection, id: &str) -> Result<Project> {
    Ok(c.query_row(
        &format!("SELECT {PROJECT_COLS} FROM projects WHERE id=?1"),
        params![id],
        project_row,
    )?)
}

pub fn insert_project(c: &Connection, name: &str, path: &str, orchestrator: Option<String>) -> Result<Project> {
    let p = Project {
        id: new_id(),
        name: name.to_string(),
        path: path.to_string(),
        orchestrator,
        max_parallel: 3,
        auto_merge: false,
        created_at: now_ms(),
        auto_approve: true,
    };
    c.execute(
        &format!("INSERT INTO projects({PROJECT_COLS}) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)"),
        params![p.id, p.name, p.path, p.orchestrator, p.max_parallel, p.auto_merge as i64, p.created_at, p.auto_approve as i64],
    )?;
    Ok(p)
}

pub fn update_project(c: &Connection, p: &Project) -> Result<()> {
    c.execute(
        "UPDATE projects SET name=?2, orchestrator=?3, max_parallel=?4, auto_merge=?5, auto_approve=?6 WHERE id=?1",
        params![p.id, p.name, p.orchestrator, p.max_parallel.clamp(1, 32), p.auto_merge as i64, p.auto_approve as i64],
    )?;
    Ok(())
}

pub fn delete_project(c: &Connection, id: &str) -> Result<()> {
    c.execute("DELETE FROM projects WHERE id=?1", params![id])?;
    Ok(())
}

// ---------- Agentes ----------

fn agent_row(r: &Row) -> rusqlite::Result<Agent> {
    let args: String = r.get(5)?;
    Ok(Agent {
        id: r.get(0)?,
        slug: r.get(1)?,
        name: r.get(2)?,
        kind: r.get(3)?,
        command: r.get(4)?,
        args: serde_json::from_str(&args).unwrap_or_default(),
        model: r.get(6)?,
        enabled: r.get::<_, i64>(7)? != 0,
        meta: serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or(Value::Null),
    })
}

const AGENT_COLS: &str = "id,slug,name,kind,command,args,model,enabled,meta";

pub fn list_agents(c: &Connection) -> Result<Vec<Agent>> {
    let mut st = c.prepare(&format!("SELECT {AGENT_COLS} FROM agents ORDER BY created_at"))?;
    let rows = st.query_map([], agent_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn get_agent(c: &Connection, id: &str) -> Result<Option<Agent>> {
    Ok(c
        .query_row(&format!("SELECT {AGENT_COLS} FROM agents WHERE id=?1"), params![id], agent_row)
        .optional()?)
}

pub fn agent_by_slug(c: &Connection, slug: &str) -> Result<Option<Agent>> {
    Ok(c
        .query_row(&format!("SELECT {AGENT_COLS} FROM agents WHERE slug=?1"), params![slug], agent_row)
        .optional()?)
}

pub fn upsert_agent(c: &Connection, a: &Agent) -> Result<Agent> {
    let mut a = a.clone();
    if a.id.is_empty() {
        a.id = new_id();
        c.execute(
            &format!("INSERT INTO agents({AGENT_COLS},created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"),
            params![
                a.id, a.slug, a.name, a.kind, a.command,
                serde_json::to_string(&a.args)?, a.model, a.enabled as i64,
                if a.meta.is_null() { "{}".to_string() } else { a.meta.to_string() }, now_ms()
            ],
        )?;
    } else {
        c.execute(
            "UPDATE agents SET slug=?2,name=?3,kind=?4,command=?5,args=?6,model=?7,enabled=?8 WHERE id=?1",
            params![
                a.id, a.slug, a.name, a.kind, a.command,
                serde_json::to_string(&a.args)?, a.model, a.enabled as i64
            ],
        )?;
    }
    Ok(a)
}

pub fn set_agent_meta(c: &Connection, id: &str, meta: &Value) -> Result<()> {
    c.execute("UPDATE agents SET meta=?2 WHERE id=?1", params![id, meta.to_string()])?;
    Ok(())
}

pub fn delete_agent(c: &Connection, id: &str) -> Result<()> {
    c.execute("DELETE FROM agents WHERE id=?1", params![id])?;
    Ok(())
}

// ---------- Bots ----------

fn bot_row(r: &Row) -> rusqlite::Result<Bot> {
    Ok(Bot {
        id: r.get(0)?,
        slug: r.get(1)?,
        name: r.get(2)?,
        role: r.get(3)?,
        agent_id: r.get(4)?,
        system_prompt: r.get(5)?,
        model: r.get(6)?,
        auto_approve: r.get::<_, i64>(7)? != 0,
        memory_seed: r.get(8)?,
        settings: json_map(r.get(9)?),
    })
}

const BOT_COLS: &str = "id,slug,name,role,agent_id,system_prompt,model,auto_approve,memory_seed,settings";

pub fn list_bots(c: &Connection) -> Result<Vec<Bot>> {
    let mut st = c.prepare(&format!("SELECT {BOT_COLS} FROM bots ORDER BY created_at"))?;
    let rows = st.query_map([], bot_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn bot_by_slug(c: &Connection, slug: &str) -> Result<Option<Bot>> {
    Ok(c
        .query_row(&format!("SELECT {BOT_COLS} FROM bots WHERE slug=?1"), params![slug], bot_row)
        .optional()?)
}

pub fn upsert_bot(c: &Connection, b: &Bot) -> Result<Bot> {
    let mut b = b.clone();
    if b.id.is_empty() {
        b.id = new_id();
        c.execute(
            &format!("INSERT INTO bots({BOT_COLS},created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)"),
            params![
                b.id, b.slug, b.name, b.role, b.agent_id, b.system_prompt, b.model,
                b.auto_approve as i64, b.memory_seed, serde_json::to_string(&b.settings)?, now_ms()
            ],
        )?;
    } else {
        c.execute(
            "UPDATE bots SET slug=?2,name=?3,role=?4,agent_id=?5,system_prompt=?6,model=?7,auto_approve=?8,memory_seed=?9,settings=?10 WHERE id=?1",
            params![
                b.id, b.slug, b.name, b.role, b.agent_id, b.system_prompt, b.model,
                b.auto_approve as i64, b.memory_seed, serde_json::to_string(&b.settings)?
            ],
        )?;
    }
    Ok(b)
}

pub fn delete_bot(c: &Connection, id: &str) -> Result<()> {
    c.execute("DELETE FROM bots WHERE id=?1", params![id])?;
    Ok(())
}

/// ¿Existe ya ese slug entre agentes y bots (ignorando el registro `except_id`)?
pub fn slug_taken(c: &Connection, slug: &str, except_id: &str) -> Result<bool> {
    let n: i64 = c.query_row(
        "SELECT (SELECT COUNT(*) FROM agents WHERE slug=?1 AND id<>?2) + (SELECT COUNT(*) FROM bots WHERE slug=?1 AND id<>?2)",
        params![slug, except_id],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

// ---------- Metas ----------

pub fn insert_goal(c: &Connection, project_id: &str, text: &str) -> Result<Goal> {
    let g = Goal {
        id: new_id(),
        project_id: project_id.into(),
        text: text.into(),
        rationale: None,
        created_at: now_ms(),
    };
    c.execute(
        "INSERT INTO goals(id,project_id,text,rationale,created_at) VALUES(?1,?2,?3,?4,?5)",
        params![g.id, g.project_id, g.text, g.rationale, g.created_at],
    )?;
    Ok(g)
}

pub fn list_goals(c: &Connection, project_id: &str) -> Result<Vec<Goal>> {
    let mut st = c.prepare(
        "SELECT id,project_id,text,rationale,created_at FROM goals WHERE project_id=?1 ORDER BY created_at DESC",
    )?;
    let rows = st
        .query_map(params![project_id], |r| {
            Ok(Goal {
                id: r.get(0)?,
                project_id: r.get(1)?,
                text: r.get(2)?,
                rationale: r.get(3)?,
                created_at: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn get_goal_text(c: &Connection, id: &str) -> Result<Option<String>> {
    Ok(c
        .query_row("SELECT text FROM goals WHERE id=?1", params![id], |r| r.get(0))
        .optional()?)
}

pub fn set_goal_rationale(c: &Connection, id: &str, rationale: &str) -> Result<()> {
    c.execute("UPDATE goals SET rationale=?2 WHERE id=?1", params![id, rationale])?;
    Ok(())
}

pub fn delete_goal(c: &Connection, id: &str) -> Result<()> {
    c.execute("DELETE FROM goals WHERE id=?1", params![id])?;
    Ok(())
}

// ---------- Tareas ----------

const TASK_COLS: &str = "id,project_id,goal_id,kind,title,instructions,assignee,depends_on,writes_code,status,worktree,branch,result_text,summary,error,sort,created_at,started_at,finished_at,session_id,pending_prompt,settings,usage";

fn task_row(r: &Row) -> rusqlite::Result<Task> {
    let deps: String = r.get(7)?;
    Ok(Task {
        id: r.get(0)?,
        project_id: r.get(1)?,
        goal_id: r.get(2)?,
        kind: r.get(3)?,
        title: r.get(4)?,
        instructions: r.get(5)?,
        assignee: r.get(6)?,
        depends_on: serde_json::from_str(&deps).unwrap_or_default(),
        writes_code: r.get::<_, i64>(8)? != 0,
        status: r.get(9)?,
        worktree: r.get(10)?,
        branch: r.get(11)?,
        result_text: r.get(12)?,
        summary: r.get(13)?,
        error: r.get(14)?,
        sort: r.get(15)?,
        created_at: r.get(16)?,
        started_at: r.get(17)?,
        finished_at: r.get(18)?,
        session_id: r.get(19)?,
        pending_prompt: r.get(20)?,
        settings: json_map(r.get(21)?),
        usage: r
            .get::<_, Option<String>>(22)?
            .and_then(|u| serde_json::from_str(&u).ok())
            .unwrap_or(Value::Null),
        last_activity: None,
    })
}

pub fn insert_task(c: &Connection, t: &Task) -> Result<()> {
    c.execute(
        &format!("INSERT INTO tasks({TASK_COLS}) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23)"),
        params![
            t.id, t.project_id, t.goal_id, t.kind, t.title, t.instructions, t.assignee,
            serde_json::to_string(&t.depends_on)?, t.writes_code as i64, t.status, t.worktree,
            t.branch, t.result_text, t.summary, t.error, t.sort, t.created_at, t.started_at,
            t.finished_at, t.session_id, t.pending_prompt, serde_json::to_string(&t.settings)?,
            if t.usage.is_null() { None } else { Some(t.usage.to_string()) }
        ],
    )?;
    Ok(())
}

pub fn new_task(project_id: &str, goal_id: Option<&str>, kind: &str, title: &str, status: &str) -> Task {
    Task {
        id: new_id(),
        project_id: project_id.into(),
        goal_id: goal_id.map(String::from),
        kind: kind.into(),
        title: title.into(),
        instructions: String::new(),
        assignee: None,
        depends_on: vec![],
        writes_code: false,
        status: status.into(),
        worktree: None,
        branch: None,
        result_text: None,
        summary: None,
        error: None,
        sort: now_ms(),
        created_at: now_ms(),
        started_at: None,
        finished_at: None,
        session_id: None,
        pending_prompt: None,
        settings: HashMap::new(),
        usage: Value::Null,
        last_activity: None,
    }
}

pub fn get_task(c: &Connection, id: &str) -> Result<Task> {
    Ok(c.query_row(&format!("SELECT {TASK_COLS} FROM tasks WHERE id=?1"), params![id], task_row)?)
}

pub fn list_tasks(c: &Connection, project_id: &str) -> Result<Vec<Task>> {
    let mut st = c.prepare(&format!(
        "SELECT {TASK_COLS} FROM tasks WHERE project_id=?1 ORDER BY sort, created_at"
    ))?;
    let mut rows = st
        .query_map(params![project_id], task_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let last: HashMap<String, i64> = c
        .prepare(
            "SELECT task_id, MAX(ts) FROM task_events WHERE task_id IN (SELECT id FROM tasks WHERE project_id=?1) GROUP BY task_id",
        )?
        .query_map(params![project_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for t in &mut rows {
        t.last_activity = last.get(&t.id).copied();
    }
    Ok(rows)
}

pub fn update_task_plan_fields(c: &Connection, t: &Task) -> Result<()> {
    c.execute(
        "UPDATE tasks SET title=?2,instructions=?3,assignee=?4,depends_on=?5,writes_code=?6 WHERE id=?1",
        params![
            t.id, t.title, t.instructions, t.assignee,
            serde_json::to_string(&t.depends_on)?, t.writes_code as i64
        ],
    )?;
    Ok(())
}

pub fn set_status(c: &Connection, id: &str, status: &str) -> Result<()> {
    c.execute("UPDATE tasks SET status=?2 WHERE id=?1", params![id, status])?;
    Ok(())
}

pub fn mark_started(c: &Connection, id: &str) -> Result<()> {
    c.execute(
        "UPDATE tasks SET status='running', started_at=?2, finished_at=NULL, error=NULL WHERE id=?1",
        params![id, now_ms()],
    )?;
    Ok(())
}

pub fn mark_finished(c: &Connection, id: &str, status: &str, error: Option<&str>) -> Result<()> {
    c.execute(
        "UPDATE tasks SET status=?2, error=?3, finished_at=?4 WHERE id=?1",
        params![id, status, error, now_ms()],
    )?;
    Ok(())
}

pub fn set_result(c: &Connection, id: &str, result: &str, summary: &str) -> Result<()> {
    c.execute(
        "UPDATE tasks SET result_text=?2, summary=?3 WHERE id=?1",
        params![id, result, summary],
    )?;
    Ok(())
}

pub fn set_worktree(c: &Connection, id: &str, worktree: Option<&str>, branch: Option<&str>) -> Result<()> {
    c.execute(
        "UPDATE tasks SET worktree=?2, branch=?3 WHERE id=?1",
        params![id, worktree, branch],
    )?;
    Ok(())
}

pub fn set_session_id(c: &Connection, id: &str, session_id: &str) -> Result<()> {
    c.execute("UPDATE tasks SET session_id=?2 WHERE id=?1", params![id, session_id])?;
    Ok(())
}

pub fn set_pending_prompt(c: &Connection, id: &str, prompt: Option<&str>) -> Result<()> {
    c.execute("UPDATE tasks SET pending_prompt=?2 WHERE id=?1", params![id, prompt])?;
    Ok(())
}

pub fn set_task_settings(c: &Connection, id: &str, settings: &HashMap<String, String>) -> Result<()> {
    c.execute(
        "UPDATE tasks SET settings=?2 WHERE id=?1",
        params![id, serde_json::to_string(settings)?],
    )?;
    Ok(())
}

pub fn set_usage(c: &Connection, id: &str, usage: &Value) -> Result<()> {
    c.execute("UPDATE tasks SET usage=?2 WHERE id=?1", params![id, usage.to_string()])?;
    Ok(())
}

pub fn set_error(c: &Connection, id: &str, error: Option<&str>) -> Result<()> {
    c.execute("UPDATE tasks SET error=?2 WHERE id=?1", params![id, error])?;
    Ok(())
}

pub fn requeue(c: &Connection, id: &str) -> Result<()> {
    c.execute(
        "UPDATE tasks SET status='queued', error=NULL, result_text=NULL, summary=NULL, started_at=NULL, finished_at=NULL,
         session_id=NULL, pending_prompt=NULL, usage=NULL WHERE id=?1",
        params![id],
    )?;
    Ok(())
}

/// Mensaje de seguimiento: la tarea vuelve a la cola y continúa su sesión.
pub fn queue_followup(c: &Connection, id: &str, prompt: &str) -> Result<()> {
    c.execute(
        "UPDATE tasks SET status='queued', pending_prompt=?2, error=NULL, finished_at=NULL WHERE id=?1",
        params![id, prompt],
    )?;
    Ok(())
}

pub fn delete_task(c: &Connection, id: &str) -> Result<()> {
    // Quitar la tarea de las dependencias de las demás.
    let t = get_task(c, id)?;
    for mut other in list_tasks(c, &t.project_id)? {
        if other.depends_on.iter().any(|d| d == id) {
            other.depends_on.retain(|d| d != id);
            update_task_plan_fields(c, &other)?;
        }
    }
    c.execute("DELETE FROM tasks WHERE id=?1", params![id])?;
    Ok(())
}

// ---------- Eventos ----------

pub fn insert_event(c: &Connection, task_id: &str, kind: &str, data: &Value) -> Result<i64> {
    c.execute(
        "INSERT INTO task_events(task_id,ts,kind,data) VALUES(?1,?2,?3,?4)",
        params![task_id, now_ms(), kind, data.to_string()],
    )?;
    Ok(c.last_insert_rowid())
}

pub fn list_events(c: &Connection, task_id: &str) -> Result<Vec<TaskEvent>> {
    let mut st = c.prepare(
        "SELECT id,task_id,ts,kind,data FROM task_events WHERE task_id=?1 ORDER BY id",
    )?;
    let rows = st
        .query_map(params![task_id], |r| {
            let data: String = r.get(4)?;
            Ok(TaskEvent {
                id: r.get(0)?,
                task_id: r.get(1)?,
                ts: r.get(2)?,
                kind: r.get(3)?,
                data: serde_json::from_str(&data).unwrap_or(Value::Null),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn clear_events(c: &Connection, task_id: &str) -> Result<()> {
    c.execute("DELETE FROM task_events WHERE task_id=?1", params![task_id])?;
    Ok(())
}

// ---------- Aprobaciones ----------

pub fn insert_approval(c: &Connection, id: &str, task_id: &str, title: &str, detail: &str) -> Result<()> {
    c.execute(
        "INSERT INTO approvals(id,task_id,title,detail,status,created_at) VALUES(?1,?2,?3,?4,'pending',?5)",
        params![id, task_id, title, detail, now_ms()],
    )?;
    Ok(())
}

pub fn resolve_approval(c: &Connection, id: &str, status: &str) -> Result<()> {
    c.execute(
        "UPDATE approvals SET status=?2, resolved_at=?3 WHERE id=?1 AND status='pending'",
        params![id, status, now_ms()],
    )?;
    Ok(())
}

pub fn pending_approvals(c: &Connection) -> Result<Vec<Approval>> {
    let mut st = c.prepare(
        "SELECT a.id,a.task_id,t.title,t.project_id,a.title,a.detail,a.status,a.created_at
         FROM approvals a JOIN tasks t ON t.id=a.task_id
         WHERE a.status='pending' ORDER BY a.created_at",
    )?;
    let rows = st
        .query_map([], |r| {
            Ok(Approval {
                id: r.get(0)?,
                task_id: r.get(1)?,
                task_title: r.get(2)?,
                project_id: r.get(3)?,
                title: r.get(4)?,
                detail: r.get(5)?,
                status: r.get(6)?,
                created_at: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn pending_approvals_for_task(c: &Connection, task_id: &str) -> Result<i64> {
    Ok(c.query_row(
        "SELECT COUNT(*) FROM approvals WHERE task_id=?1 AND status='pending'",
        params![task_id],
        |r| r.get(0),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reanuda_lo_interrumpido_al_arrancar() {
        let path = std::env::temp_dir().join(format!("colmena-db-{}.sqlite", new_id()));
        let c = open(&path).unwrap();
        let p = insert_project(&c, "demo", "/tmp", None).unwrap();
        assert!(p.auto_approve, "los proyectos nuevos aprueban permisos solos por defecto");
        let mut con_sesion = new_task(&p.id, None, "work", "A", "running");
        con_sesion.session_id = Some("s1".into());
        let sin_sesion = new_task(&p.id, None, "work", "B", "awaiting_approval");
        let hecha = new_task(&p.id, None, "work", "C", "done");
        for t in [&con_sesion, &sin_sesion, &hecha] {
            insert_task(&c, t).unwrap();
        }
        let recovered = recover_after_restart(&c).unwrap();
        assert_eq!(recovered.len(), 2);
        let a = get_task(&c, &con_sesion.id).unwrap();
        assert_eq!(a.status, "queued");
        assert_eq!(a.pending_prompt.as_deref(), Some(RESUME_AFTER_CRASH));
        let b = get_task(&c, &sin_sesion.id).unwrap();
        assert_eq!(b.status, "queued");
        assert!(b.pending_prompt.is_none());
        assert_eq!(get_task(&c, &hecha.id).unwrap().status, "done");
        assert!(list_tasks(&c, &p.id).unwrap().iter().any(|t| t.last_activity.is_some()));
        // A la tercera recuperación seguida se marca fallida (evita bucles).
        for _ in 0..3 {
            set_status(&c, &sin_sesion.id, "running").unwrap();
            recover_after_restart(&c).unwrap();
        }
        assert_eq!(get_task(&c, &sin_sesion.id).unwrap().status, "failed");
        let mode: String = c.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
        assert_eq!(mode, "truncate");
        drop(c);
        let _ = std::fs::remove_file(&path);
    }
}

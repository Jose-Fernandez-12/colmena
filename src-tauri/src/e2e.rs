//! Prueba de punta a punta con agentes REALES (claude, agy, hermes).
//! No corre con `cargo test` normal porque gasta tokens:
//!     cargo test e2e -- --ignored --nocapture

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use crate::db::{self, Agent};
use crate::env::ShellEnv;
use crate::memory;
use crate::orchestrator;
use crate::state::{AppState, Shared};

fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git").arg("-C").arg(dir).args(args).status().unwrap();
    assert!(ok.success(), "git {args:?}");
}

fn status(st: &Shared, id: &str) -> db::Task {
    db::get_task(&st.db.lock().unwrap(), id).unwrap()
}

async fn wait_until(st: &Shared, id: &str, secs: u64, done: &[&str]) -> db::Task {
    let start = Instant::now();
    let mut last = String::new();
    loop {
        let t = status(st, id);
        if t.status != last {
            println!("  [{:>4}s] {} → {}", start.elapsed().as_secs(), t.title, t.status);
            last = t.status.clone();
        }
        if done.contains(&t.status.as_str()) {
            return t;
        }
        assert!(start.elapsed() < Duration::from_secs(secs), "tiempo agotado esperando {}", t.title);
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn e2e_agentes_reales() {
    let root = std::env::temp_dir().join(format!("colmena-e2e-{}", crate::util::short(&crate::util::new_id())));
    let repo = root.join("demo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.email", "e2e@colmena"]);
    git(&repo, &["config", "user.name", "e2e"]);
    std::fs::write(repo.join("README.md"), "# Demo\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "init"]);
    println!("repo: {}", repo.display());

    let data_dir = root.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let env = ShellEnv::load();
    let st: Shared = Arc::new(AppState {
        db: Mutex::new(db::open(&data_dir.join("e2e.sqlite")).unwrap()),
        env: env.clone(),
        data_dir,
        running: Mutex::new(HashMap::new()),
        approvals: Mutex::new(HashMap::new()),
        wake: Notify::new(),
        terms: Default::default(),
    });

    let reg = |slug: &str, name: &str, kind: &str, args: &[&str], model: Option<&str>| {
        let command = env.which(slug).unwrap_or_else(|| panic!("falta {slug} en el PATH")).to_string_lossy().to_string();
        let a = Agent {
            id: String::new(),
            slug: slug.into(),
            name: name.into(),
            kind: kind.into(),
            command,
            args: args.iter().map(|s| s.to_string()).collect(),
            model: model.map(String::from),
            enabled: true,
            meta: serde_json::Value::Null,
        };
        db::upsert_agent(&st.db.lock().unwrap(), &a).unwrap();
    };
    reg("claude", "Claude Code", "claude", &[], Some("haiku"));
    reg("agy", "Antigravity", "acp", &["acp"], None);
    reg("hermes", "Hermes", "acp", &["acp"], None);

    let project = db::insert_project(&st.db.lock().unwrap(), "demo", &repo.to_string_lossy(), Some("claude".into())).unwrap();
    memory::ensure_project(&repo, "demo").unwrap();
    memory::write(
        &memory::project_md(&repo),
        "# demo\n\nProyecto de prueba de Colmena. Es solo una carpeta con archivos de texto. Respuestas breves.\n",
    )
    .unwrap();

    let app = tauri::test::mock_builder()
        .plugin(tauri_plugin_notification::init())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let handle = app.handle().clone();
    orchestrator::spawn_dispatcher(handle.clone(), st.clone());

    // Aprobador automático: hace de "usuario" en la UI.
    let approved = Arc::new(Mutex::new(Vec::<String>::new()));
    {
        let (st, handle, approved) = (st.clone(), handle.clone(), approved.clone());
        tokio::spawn(async move {
            loop {
                let ids: Vec<(String, String)> = st
                    .approvals
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(id, (task, _))| (id.clone(), task.clone()))
                    .collect();
                for (id, task) in ids {
                    let t = status(&st, &task);
                    assert_eq!(t.status, "awaiting_approval", "la tarea debe mostrarse esperando aprobación");
                    approved.lock().unwrap().push(format!("{} :: {}", t.title, t.assignee.unwrap_or_default()));
                    orchestrator::resolve_approval(&handle, &st, &id, true).unwrap();
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
        });
    }

    // A) Meta → plan con el orquestador real (claude haiku).
    println!("\n== A) Planificación");
    let goal = db::insert_goal(
        &st.db.lock().unwrap(),
        &project.id,
        "Crea un archivo hello.txt con el texto 'hola colmena'. Después, en otra tarea, otro agente debe leer hello.txt y decir su contenido.",
    )
    .unwrap();
    let mut plan = db::new_task(&project.id, Some(&goal.id), "plan", "Planificar demo", "queued");
    plan.instructions = goal.text.clone();
    plan.assignee = Some("claude".into());
    db::insert_task(&st.db.lock().unwrap(), &plan).unwrap();
    st.wake.notify_one();
    let plan = wait_until(&st, &plan.id, 300, &["done", "failed"]).await;
    assert_eq!(plan.status, "done", "plan falló: {:?}", plan.error);
    let drafts: Vec<db::Task> = db::list_tasks(&st.db.lock().unwrap(), &project.id)
        .unwrap()
        .into_iter()
        .filter(|t| t.status == "draft")
        .collect();
    println!("  razón: {}", plan.summary.clone().unwrap_or_default());
    for d in &drafts {
        println!("  - {} → {} (deps {}, escribe {})", d.title, d.assignee.clone().unwrap_or_default(), d.depends_on.len(), d.writes_code);
    }
    assert!(!drafts.is_empty());

    // B) Reparto fijo entre tres CLIs distintas para verificar dependencias,
    //    aprobaciones, worktree + merge y memoria.
    println!("\n== B) Ejecución: agy escribe, hermes lee después del merge");
    for d in &drafts {
        db::delete_task(&st.db.lock().unwrap(), &d.id).unwrap();
    }
    let mut t1 = db::new_task(&project.id, Some(&goal.id), "work", "Crear hello.txt", "draft");
    t1.instructions = "Crea el archivo hello.txt en el directorio de trabajo con exactamente el texto: hola colmena".into();
    t1.assignee = Some("agy".into());
    t1.writes_code = true;
    let mut t2 = db::new_task(&project.id, Some(&goal.id), "work", "Leer hello.txt", "draft");
    t2.instructions = "Lee el archivo hello.txt del proyecto (no lo modifiques) y responde cuál es su contenido exacto.".into();
    t2.assignee = Some("hermes".into());
    t2.depends_on = vec![t1.id.clone()];
    t2.sort = t1.sort + 1;
    {
        let c = st.db.lock().unwrap();
        db::insert_task(&c, &t1).unwrap();
        db::insert_task(&c, &t2).unwrap();
        db::set_status(&c, &t1.id, "queued").unwrap();
        db::set_status(&c, &t2.id, "queued").unwrap();
    }
    st.wake.notify_one();

    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(status(&st, &t2.id).status, "blocked", "t2 debe esperar a t1");

    let r1 = wait_until(&st, &t1.id, 400, &["review", "done", "failed"]).await;
    assert_ne!(r1.status, "failed", "t1 falló: {:?}", r1.error);
    if r1.status == "review" {
        println!("  diff:\n{}", crate::orchestrator::worktree::diff(&repo, r1.branch.as_deref().unwrap()).unwrap());
        assert_eq!(status(&st, &t2.id).status, "blocked", "t2 sigue esperando hasta el merge");
        orchestrator::merge_task(&handle, &st, &t1.id).await.unwrap();
    }
    assert!(repo.join("hello.txt").exists(), "hello.txt debe estar en el proyecto tras el merge");

    let r2 = wait_until(&st, &t2.id, 400, &["done", "failed"]).await;
    assert_eq!(r2.status, "done", "t2 falló: {:?}", r2.error);
    let said = r2.result_text.clone().unwrap_or_default().to_lowercase();
    println!("  hermes respondió: {}", crate::util::clip(&said, 300));
    assert!(said.contains("hola colmena"));

    for slug in ["agy", "hermes"] {
        let m = memory::read(&memory::agent_md(&repo, slug));
        println!("  MEMORY {slug}: {} bytes", m.len());
        assert!(m.contains("###"), "memoria de {slug} sin entradas");
    }
    // C) Conversación continua: seguimiento a Hermes (ACP, reanuda sesión).
    println!("\n== C) Seguimiento a Hermes por chat");
    let sid_before = status(&st, &t2.id).session_id.clone();
    assert!(sid_before.is_some(), "la sesión de hermes debe quedar guardada");
    db::queue_followup(&st.db.lock().unwrap(), &t2.id, "¿Cuántas palabras tiene ese contenido? Responde solo con el número en cifra.").unwrap();
    st.wake.notify_one();
    let r3 = wait_until(&st, &t2.id, 300, &["done", "failed"]).await;
    // Esperar a que salga de done anterior: comprobar que la respuesta cambió.
    let r3 = if r3.result_text == r2.result_text { wait_until(&st, &t2.id, 300, &["done", "failed"]).await } else { r3 };
    assert_eq!(r3.status, "done", "seguimiento falló: {:?}", r3.error);
    println!("  hermes: {}", crate::util::clip(r3.result_text.as_deref().unwrap_or(""), 200));
    let said = r3.result_text.unwrap_or_default();
    assert!(said.contains('2'), "debe contestar la pregunta nueva");
    assert!(!said.contains("hola colmena"), "no debe repetir el historial al reanudar: {said}");

    // D) Claude con effort bajo y --resume.
    println!("\n== D) Claude: effort + seguimiento con --resume");
    let mut t3 = db::new_task(&project.id, None, "work", "Palabra secreta", "queued");
    t3.instructions = "Responde únicamente con la palabra: manzana".into();
    t3.assignee = Some("claude".into());
    t3.settings.insert("thought_level".into(), "low".into());
    db::insert_task(&st.db.lock().unwrap(), &t3).unwrap();
    st.wake.notify_one();
    let r4 = wait_until(&st, &t3.id, 300, &["done", "failed"]).await;
    assert_eq!(r4.status, "done", "{:?}", r4.error);
    assert!(r4.session_id.is_some(), "claude debe reportar session_id");
    println!("  uso: {}", r4.usage);
    assert!(r4.usage.get("inputTokens").is_some(), "debe registrar uso");
    tokio::time::sleep(Duration::from_secs(1)).await;
    db::queue_followup(&st.db.lock().unwrap(), &t3.id, "¿Qué palabra me dijiste en tu respuesta anterior? Responde solo esa palabra.").unwrap();
    st.wake.notify_one();
    tokio::time::sleep(Duration::from_secs(2)).await;
    let r5 = wait_until(&st, &t3.id, 300, &["done", "failed"]).await;
    assert_eq!(r5.status, "done", "{:?}", r5.error);
    println!("  claude recuerda: {}", r5.result_text.clone().unwrap_or_default());
    assert!(r5.result_text.unwrap_or_default().to_lowercase().contains("manzana"));
    let evs = db::list_events(&st.db.lock().unwrap(), &t3.id).unwrap();
    assert!(!evs.iter().any(|e| e.data.to_string().contains("No se pudo reanudar")), "debió reanudar la sesión");
    let agent_meta = db::agent_by_slug(&st.db.lock().unwrap(), "hermes").unwrap().unwrap().meta;
    println!("  hermes: {} opciones, {} comandos", agent_meta["options"].as_array().map(|a| a.len()).unwrap_or(0), agent_meta["commands"].as_array().map(|a| a.len()).unwrap_or(0));
    assert!(agent_meta["options"].as_array().is_some_and(|a| !a.is_empty()));

    println!("\n  aprobaciones resueltas: {:#?}", approved.lock().unwrap());
    println!("OK e2e");
}

/// Un agente real pide dejar un servidor corriendo con un bloque colmena-run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn e2e_servidor_via_colmena_run() {
    let root = std::env::temp_dir().join(format!("colmena-run-{}", crate::util::short(&crate::util::new_id())));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("index.html"), "<h1>hola</h1>").unwrap();
    let env = ShellEnv::load();
    let st: Shared = Arc::new(AppState {
        db: Mutex::new(db::open(&root.join("t.sqlite")).unwrap()),
        env: env.clone(),
        data_dir: root.clone(),
        running: Mutex::new(HashMap::new()),
        approvals: Mutex::new(HashMap::new()),
        wake: Notify::new(),
        terms: Default::default(),
    });
    let claude = Agent {
        id: String::new(),
        slug: "claude".into(),
        name: "Claude Code".into(),
        kind: "claude".into(),
        command: env.which("claude").unwrap().to_string_lossy().into(),
        args: vec![],
        model: Some("haiku".into()),
        enabled: true,
        meta: serde_json::Value::Null,
    };
    db::upsert_agent(&st.db.lock().unwrap(), &claude).unwrap();
    let project = db::insert_project(&st.db.lock().unwrap(), "web", &root.to_string_lossy(), Some("claude".into())).unwrap();
    let app = tauri::test::mock_builder()
        .plugin(tauri_plugin_notification::init())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let handle = app.handle().clone();
    orchestrator::spawn_dispatcher(handle.clone(), st.clone());

    let mut t = db::new_task(&project.id, None, "work", "Servir la web", "queued");
    t.instructions = "Quiero ver index.html en el navegador. Hay que servir esta carpeta con `python3 -m http.server 8765`. No modifiques archivos.".into();
    t.assignee = Some("claude".into());
    db::insert_task(&st.db.lock().unwrap(), &t).unwrap();
    st.wake.notify_one();
    let r = wait_until(&st, &t.id, 300, &["done", "failed"]).await;
    assert_eq!(r.status, "done", "{:?}", r.error);
    println!("respuesta: {}", crate::util::clip(r.result_text.as_deref().unwrap_or(""), 400));

    let start = Instant::now();
    loop {
        let terms = st.terms.list(&project.id);
        if terms.iter().any(|x| x.urls.iter().any(|u| u.contains(":8765"))) {
            println!("terminales: {terms:#?}");
            let body = std::process::Command::new("curl").args(["-s", "http://localhost:8765/"]).output().unwrap();
            assert!(String::from_utf8_lossy(&body.stdout).contains("hola"), "el servidor debe responder");
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "Colmena debió lanzar el servidor: {terms:#?}");
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    st.terms.kill_all();
    println!("OK colmena-run");
}

mod agents;
mod commands;
mod db;
#[cfg(test)]
mod e2e;
mod env;
mod memory;
mod orchestrator;
mod state;
mod terminal;
mod util;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tauri::Manager;
use tokio::sync::Notify;

use state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let conn = db::open(&data_dir.join("colmena.sqlite"))?;
            let recovered = db::recover_after_restart(&conn)?;
            if !recovered.is_empty() {
                eprintln!("[colmena] {} tarea(s) reanudadas tras el cierre", recovered.len());
            }
            let st = Arc::new(AppState {
                db: Mutex::new(conn),
                env: env::ShellEnv::load(),
                data_dir,
                running: Mutex::new(HashMap::new()),
                approvals: Mutex::new(HashMap::new()),
                wake: Notify::new(),
                terms: Default::default(),
            });
            commands::auto_register(&st);
            app.manage(st.clone());
            orchestrator::spawn_dispatcher(app.handle().clone(), st);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::reveal_path,
            commands::list_projects,
            commands::create_project,
            commands::update_project,
            commands::delete_project,
            commands::list_agents,
            commands::detect_agents,
            commands::save_agent,
            commands::delete_agent,
            commands::list_bots,
            commands::save_bot,
            commands::delete_bot,
            commands::create_goal,
            commands::list_goals,
            commands::delete_goal,
            commands::list_tasks,
            commands::create_task,
            commands::add_draft_task,
            commands::update_task,
            commands::delete_task,
            commands::launch_goal,
            commands::cancel_task,
            commands::retry_task,
            commands::merge_task,
            commands::discard_task,
            commands::task_diff,
            commands::task_events,
            commands::pending_approvals,
            commands::resolve_approval,
            commands::read_memory,
            commands::write_project_memory,
            commands::write_agent_memory,
            commands::send_message,
            commands::set_task_settings,
            commands::probe_agent,
            commands::task_files,
            commands::read_task_file,
            commands::restart_task,
            commands::term_list,
            commands::term_spawn,
            commands::term_buffer,
            commands::term_write,
            commands::term_resize,
            commands::term_kill,
            commands::term_close,
            commands::open_url,
        ])
        .build(tauri::generate_context!())
        .expect("error al arrancar Colmena")
        .run(|app, event| {
            // Al salir, no dejar servidores huérfanos.
            if let tauri::RunEvent::Exit = event {
                if let Some(st) = app.try_state::<state::Shared>() {
                    st.terms.kill_all();
                }
            }
        });
}

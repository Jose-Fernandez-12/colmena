use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::sync::{oneshot, watch, Notify};

use crate::agents::Decision;
use crate::env::ShellEnv;

pub struct AppState {
    pub db: Mutex<Connection>,
    pub env: ShellEnv,
    pub data_dir: PathBuf,
    /// Tareas en marcha → emisor de cancelación.
    pub running: Mutex<HashMap<String, watch::Sender<bool>>>,
    /// Aprobaciones esperando respuesta → (tarea, canal de respuesta).
    pub approvals: Mutex<HashMap<String, (String, oneshot::Sender<Decision>)>>,
    /// Despierta al dispatcher.
    pub wake: Notify,
    /// Terminales y procesos largos de los proyectos.
    pub terms: crate::terminal::Terminals,
}

pub type Shared = Arc<AppState>;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub project_id: Option<String>,
}

/// Avisa a la UI de que algo cambió (recarga barata: todo es local).
pub fn changed<R: Runtime>(app: &AppHandle<R>, project_id: Option<&str>) {
    let _ = app.emit(
        "colmena://changed",
        Changed {
            project_id: project_id.map(String::from),
        },
    );
}

/// Insignia del Dock con el número de aprobaciones pendientes.
pub fn refresh_badge<R: Runtime>(app: &AppHandle<R>, st: &AppState) {
    let n = st.approvals.lock().unwrap().len() as i64;
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_badge_count(if n > 0 { Some(n) } else { None });
    }
}

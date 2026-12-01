//! Capa común de agentes: un driver por protocolo, mismo contrato para todos.
//!
//! - `acp`: Agent Client Protocol por stdio (hermes acp, agy acp, gemini…).
//! - `claude`: Claude Code en modo stream-json con permisos enviados al host.

pub mod acp;
pub mod claude;

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::watch;

/// Lo que un agente cuenta mientras trabaja.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    Text { text: String },
    Thought { text: String },
    Tool {
        id: String,
        title: Option<String>,
        status: Option<String>,
        kind: Option<String>,
        /// Archivos que toca la herramienta (para la vista de artefactos).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        paths: Vec<String>,
    },
    /// Mensaje del usuario (seguimiento desde el chat).
    User { text: String },
    /// Uso de contexto y tokens.
    Usage {
        used: Option<i64>,
        size: Option<i64>,
        input_tokens: Option<i64>,
        output_tokens: Option<i64>,
        cost_usd: Option<f64>,
    },
    Info { text: String },
    #[allow(dead_code)]
    Error { text: String },
}

impl AgentEvent {
    pub fn kind(&self) -> &'static str {
        match self {
            AgentEvent::Text { .. } => "text",
            AgentEvent::Thought { .. } => "thought",
            AgentEvent::Tool { .. } => "tool",
            AgentEvent::User { .. } => "user",
            AgentEvent::Usage { .. } => "usage",
            AgentEvent::Info { .. } => "info",
            AgentEvent::Error { .. } => "error",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PermissionRequest {
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Decision {
    Allow,
    Deny,
}

pub type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send>>;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct OptionValue {
    pub value: String,
    pub name: String,
}

/// Un ajuste que el agente permite cambiar (modelo, effort, modo…).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AgentOption {
    pub id: String,
    pub name: String,
    /// "model", "thought_level" (effort), "mode" u otra.
    pub category: String,
    pub current: Option<String>,
    pub options: Vec<OptionValue>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AgentCommand {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// Datos de la sesión que no son eventos de la conversación.
#[derive(Default, Clone, Debug)]
pub struct SessionMeta {
    pub session_id: Option<String>,
    pub options: Option<Vec<AgentOption>>,
    pub commands: Option<Vec<AgentCommand>>,
}

/// Quien hospeda la sesión (la app): recibe eventos y resuelve permisos.
pub trait SessionHost: Send + Sync {
    fn event(&self, ev: AgentEvent);
    fn permission(&self, req: PermissionRequest) -> BoxFut<Decision>;
    fn meta(&self, _meta: SessionMeta) {}
}

#[derive(Clone, Debug)]
pub struct RunSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: HashMap<String, String>,
    pub prompt: String,
    /// Ajustes por categoría (model, thought_level, mode) o por id de opción.
    pub settings: HashMap<String, String>,
    /// Id de sesión del agente para continuar la conversación.
    pub resume: Option<String>,
    /// Prompt completo a usar si no se pudo reanudar la sesión.
    pub fresh_prompt: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RunOutcome {
    pub text: String,
    pub stop_reason: String,
}

pub async fn run(
    kind: &str,
    spec: RunSpec,
    host: Arc<dyn SessionHost>,
    cancel: watch::Receiver<bool>,
) -> Result<RunOutcome> {
    match kind {
        "claude" => claude::run(spec, host, cancel).await,
        "acp" => acp::run(spec, host, cancel).await,
        other => anyhow::bail!("Tipo de agente desconocido: {other}"),
    }
}

/// Resume la entrada de una herramienta en una línea legible.
pub fn summarize_input(input: &Value) -> String {
    for key in [
        "command", "CommandLine", "file_path", "path", "pattern", "url", "query", "description",
    ] {
        if let Some(s) = input.get(key).and_then(|v| v.as_str()) {
            return crate::util::clip(s, 140);
        }
    }
    if input.is_null() {
        return String::new();
    }
    crate::util::clip(&input.to_string(), 140)
}

pub fn pretty(input: &Value) -> String {
    crate::util::clip(
        &serde_json::to_string_pretty(input).unwrap_or_else(|_| input.to_string()),
        4000,
    )
}

/// Espera a que el canal de cancelación se ponga en `true`. Si el emisor
/// desaparece, nunca se resuelve.
pub async fn cancelled(mut rx: watch::Receiver<bool>) {
    loop {
        if *rx.borrow() {
            return;
        }
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

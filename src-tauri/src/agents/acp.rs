//! Cliente mínimo de ACP (Agent Client Protocol): JSON-RPC 2.0 por stdio.
//! Probado contra `hermes acp` y `agy acp`.

use std::collections::{HashMap, VecDeque};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot, watch};

use super::{
    cancelled, pretty, AgentCommand, AgentEvent, AgentOption, Decision, OptionValue, PermissionRequest, RunOutcome,
    RunSpec, SessionHost, SessionMeta,
};

struct Rpc {
    out: mpsc::UnboundedSender<String>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>,
    closed: Arc<AtomicBool>,
    next: AtomicU64,
}

impl Rpc {
    async fn call(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        if self.closed.load(Ordering::SeqCst) {
            self.pending.lock().unwrap().remove(&id);
            bail!("el agente ya terminó");
        }
        let _ = self
            .out
            .send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string());
        let msg = rx
            .await
            .map_err(|_| anyhow!("el agente terminó antes de responder a {method}"))?;
        if let Some(err) = msg.get("error") {
            let text = err
                .get("message")
                .and_then(|m| m.as_str())
                .map(String::from)
                .unwrap_or_else(|| err.to_string());
            bail!("{method}: {text}");
        }
        Ok(msg.get("result").cloned().unwrap_or(Value::Null))
    }

    fn notify(&self, method: &str, params: Value) {
        let _ = self
            .out
            .send(json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string());
    }
}

pub async fn run(
    spec: RunSpec,
    host: Arc<dyn SessionHost>,
    cancel: watch::Receiver<bool>,
) -> Result<RunOutcome> {
    let mut child = Command::new(&spec.program)
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(&spec.env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("no se pudo lanzar {}", spec.program.display()))?;

    let mut stdin = child.stdin.take().context("sin stdin")?;
    let stdout = child.stdout.take().context("sin stdout")?;
    let stderr = child.stderr.take().context("sin stderr")?;

    // Escritor: una línea JSON por mensaje.
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Some(line) = out_rx.recv().await {
            if stdin.write_all(line.as_bytes()).await.is_err()
                || stdin.write_all(b"\n").await.is_err()
                || stdin.flush().await.is_err()
            {
                break;
            }
        }
    });

    // Últimas líneas de stderr, para explicar fallos.
    let stderr_tail = Arc::new(Mutex::new(VecDeque::<String>::new()));
    {
        let tail = stderr_tail.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut t = tail.lock().unwrap();
                t.push_back(line);
                if t.len() > 30 {
                    t.pop_front();
                }
            }
        });
    }

    let rpc = Arc::new(Rpc {
        out: out_tx.clone(),
        pending: Arc::new(Mutex::new(HashMap::new())),
        closed: Arc::new(AtomicBool::new(false)),
        next: AtomicU64::new(1),
    });
    let text_acc = Arc::new(Mutex::new(String::new()));
    // Mientras se recarga una sesión el agente repite el historial: se ignora.
    let replaying = Arc::new(AtomicBool::new(false));

    // Lector: respuestas, notificaciones y peticiones del agente.
    let reader = {
        let rpc = rpc.clone();
        let host = host.clone();
        let text_acc = text_acc.clone();
        let replaying = replaying.clone();
        let out = out_tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if let Some(method) = msg.get("method").and_then(|m| m.as_str()) {
                    let id = msg.get("id").cloned();
                    match (method, id) {
                        ("session/update", None) => {
                            if let Some(update) = msg.pointer("/params/update") {
                                handle_update(update, host.as_ref(), &text_acc, replaying.load(Ordering::SeqCst));
                            }
                        }
                        ("session/request_permission", Some(id)) => {
                            let host = host.clone();
                            let out = out.clone();
                            let params = msg.get("params").cloned().unwrap_or(Value::Null);
                            tokio::spawn(async move {
                                let reply = answer_permission(&params, host.as_ref()).await;
                                let _ = out.send(
                                    json!({"jsonrpc": "2.0", "id": id, "result": reply}).to_string(),
                                );
                            });
                        }
                        (_, Some(id)) => {
                            let _ = out.send(
                                json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("Colmena no implementa {method}")}})
                                    .to_string(),
                            );
                        }
                        _ => {}
                    }
                } else if let Some(id) = msg.get("id").and_then(|v| v.as_u64()) {
                    if let Some(tx) = rpc.pending.lock().unwrap().remove(&id) {
                        let _ = tx.send(msg);
                    }
                }
            }
            rpc.closed.store(true, Ordering::SeqCst);
            rpc.pending.lock().unwrap().clear();
        })
    };

    let result = session(&rpc, &spec, host.as_ref(), cancel, &replaying).await;

    reader.abort();
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;

    match result {
        Ok(stop_reason) => Ok(RunOutcome {
            text: text_acc.lock().unwrap().clone(),
            stop_reason,
        }),
        Err(e) => {
            let tail: Vec<String> = stderr_tail.lock().unwrap().iter().cloned().collect();
            if tail.is_empty() {
                Err(e)
            } else {
                Err(anyhow!("{e}\n\nstderr:\n{}", tail.join("\n")))
            }
        }
    }
}

/// Conecta, abre una sesión y devuelve opciones y comandos, sin enviar prompts.
pub async fn probe(spec: &RunSpec) -> Result<(Vec<AgentOption>, Vec<AgentCommand>)> {
    let mut child = Command::new(&spec.program)
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(&spec.env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("no se pudo lanzar {}", spec.program.display()))?;
    let mut stdin = child.stdin.take().context("sin stdin")?;
    let mut lines = BufReader::new(child.stdout.take().context("sin stdout")?).lines();
    let mut send = async |v: Value| -> Result<()> {
        stdin.write_all(format!("{v}\n").as_bytes()).await?;
        stdin.flush().await?;
        Ok(())
    };
    send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": 1, "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false}}})).await?;
    let mut options = None;
    let mut commands = vec![];
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    let mut after_new: Option<tokio::time::Instant> = None;
    loop {
        let until = after_new.unwrap_or(deadline).min(deadline);
        let line = match tokio::time::timeout_at(until, lines.next_line()).await {
            Ok(Ok(Some(l))) => l,
            _ => break,
        };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        match msg.get("id").and_then(|i| i.as_u64()) {
            Some(1) if msg.get("method").is_none() => {
                if let Some(e) = msg.get("error") {
                    bail!("initialize: {e}");
                }
                send(json!({"jsonrpc": "2.0", "id": 2, "method": "session/new", "params": {"cwd": spec.cwd, "mcpServers": []}})).await?;
            }
            Some(2) if msg.get("method").is_none() => {
                if let Some(e) = msg.get("error") {
                    bail!("session/new: {e}");
                }
                options = Some(parse_options(msg.get("result").unwrap_or(&Value::Null)));
                // Los comandos llegan como notificación justo después.
                after_new = Some(tokio::time::Instant::now() + Duration::from_secs(4));
            }
            _ => {
                if msg.pointer("/params/update/sessionUpdate").and_then(|k| k.as_str()) == Some("available_commands_update") {
                    for c in msg.pointer("/params/update/availableCommands").and_then(|c| c.as_array()).into_iter().flatten() {
                        if let Some(name) = c.get("name").and_then(|n| n.as_str()) {
                            commands.push(AgentCommand {
                                name: name.to_string(),
                                description: c.get("description").and_then(|d| d.as_str()).unwrap_or("").to_string(),
                            });
                        }
                    }
                    if options.is_some() {
                        break;
                    }
                }
            }
        }
    }
    let _ = child.start_kill();
    let options = options.ok_or_else(|| anyhow!("el agente no respondió a tiempo"))?;
    Ok((options, commands))
}

async fn session(
    rpc: &Rpc,
    spec: &RunSpec,
    host: &dyn SessionHost,
    cancel: watch::Receiver<bool>,
    replaying: &AtomicBool,
) -> Result<String> {
    let init = tokio::time::timeout(
        Duration::from_secs(90),
        rpc.call(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
                "clientInfo": {"name": "colmena", "version": env!("CARGO_PKG_VERSION")}
            }),
        ),
    )
    .await
    .map_err(|_| anyhow!("el agente no respondió a initialize"))??;
    let caps = init.get("agentCapabilities").cloned().unwrap_or(Value::Null);

    // Reanudar la conversación anterior si se pidió y el agente lo soporta.
    let mut sid: Option<String> = None;
    let mut sess = Value::Null;
    if let Some(prev) = spec.resume.as_ref().filter(|s| !s.is_empty()) {
        let params = json!({"sessionId": prev, "cwd": spec.cwd, "mcpServers": []});
        if caps.pointer("/sessionCapabilities/resume").is_some() {
            // Algunos agentes (Hermes) repiten el historial también al reanudar.
            replaying.store(true, Ordering::SeqCst);
            let r = tokio::time::timeout(Duration::from_secs(120), rpc.call("session/resume", params.clone())).await;
            // Dar margen a que lleguen las últimas notificaciones repetidas.
            tokio::time::sleep(Duration::from_millis(300)).await;
            replaying.store(false, Ordering::SeqCst);
            if let Ok(Ok(r)) = r {
                sid = Some(prev.clone());
                sess = r;
            }
        }
        if sid.is_none() && caps.get("loadSession").and_then(|v| v.as_bool()).unwrap_or(false) {
            replaying.store(true, Ordering::SeqCst);
            let r = tokio::time::timeout(Duration::from_secs(180), rpc.call("session/load", params)).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            replaying.store(false, Ordering::SeqCst);
            if let Ok(Ok(r)) = r {
                sid = Some(prev.clone());
                sess = r;
            }
        }
        if sid.is_none() {
            host.event(AgentEvent::Info {
                text: "No se pudo reanudar la sesión anterior del agente; se abre una nueva con el contexto.".into(),
            });
        }
    }
    let resumed = sid.is_some();
    let sid = match sid {
        Some(s) => s,
        None => {
            sess = tokio::time::timeout(
                Duration::from_secs(120),
                rpc.call("session/new", json!({"cwd": spec.cwd, "mcpServers": []})),
            )
            .await
            .map_err(|_| anyhow!("el agente no abrió la sesión"))??;
            sess.get("sessionId")
                .and_then(|s| s.as_str())
                .context("session/new no devolvió sessionId")?
                .to_string()
        }
    };

    let mut options = parse_options(&sess);
    apply_settings(rpc, &sid, &mut options, &spec.settings, host).await;
    host.meta(SessionMeta {
        session_id: Some(sid.clone()),
        options: Some(options),
        commands: None,
    });

    let text = if resumed {
        spec.prompt.clone()
    } else {
        spec.fresh_prompt.clone().unwrap_or_else(|| spec.prompt.clone())
    };
    let prompt = rpc.call(
        "session/prompt",
        json!({"sessionId": sid, "prompt": [{"type": "text", "text": text}]}),
    );
    tokio::pin!(prompt);

    tokio::select! {
        r = &mut prompt => {
            let res = r?;
            if let Some(u) = res.get("usage") {
                let n = |k: &str| u.get(k).and_then(|v| v.as_i64());
                host.event(AgentEvent::Usage {
                    used: None,
                    size: None,
                    input_tokens: n("inputTokens"),
                    output_tokens: n("outputTokens"),
                    cost_usd: None,
                });
            }
            Ok(res.get("stopReason").and_then(|s| s.as_str()).unwrap_or("end_turn").to_string())
        }
        _ = cancelled(cancel) => {
            rpc.notify("session/cancel", json!({"sessionId": sid}));
            let _ = tokio::time::timeout(Duration::from_secs(5), &mut prompt).await;
            bail!("Cancelada")
        }
    }
}

/// Lee las opciones configurables de la respuesta de session/new|load|resume.
pub fn parse_options(sess: &Value) -> Vec<AgentOption> {
    fn flat(list: &[Value], out: &mut Vec<OptionValue>) {
        for o in list {
            if let Some(inner) = o.get("options").and_then(|v| v.as_array()) {
                flat(inner, out);
            } else if let Some(v) = o.get("value").and_then(|v| v.as_str()) {
                out.push(OptionValue {
                    value: v.to_string(),
                    name: o.get("name").and_then(|n| n.as_str()).unwrap_or(v).to_string(),
                });
            }
        }
    }
    let mut out = vec![];
    for c in sess.get("configOptions").and_then(|v| v.as_array()).into_iter().flatten() {
        let Some(id) = c.get("id").and_then(|v| v.as_str()) else { continue };
        let mut values = vec![];
        flat(c.get("options").and_then(|v| v.as_array()).map(|v| v.as_slice()).unwrap_or(&[]), &mut values);
        out.push(AgentOption {
            id: id.to_string(),
            name: c.get("name").and_then(|v| v.as_str()).unwrap_or(id).to_string(),
            category: c.get("category").and_then(|v| v.as_str()).unwrap_or(id).to_string(),
            current: c.get("currentValue").and_then(|v| v.as_str()).map(String::from),
            options: values,
        });
    }
    let has = |out: &Vec<AgentOption>, cat: &str| out.iter().any(|o| o.category == cat);
    if !has(&out, "model") {
        if let Some(m) = sess.get("models") {
            let values: Vec<OptionValue> = m
                .get("availableModels")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|x| {
                    let id = x.get("modelId")?.as_str()?;
                    Some(OptionValue { value: id.into(), name: x.get("name").and_then(|n| n.as_str()).unwrap_or(id).into() })
                })
                .collect();
            if !values.is_empty() {
                out.push(AgentOption {
                    id: "__model".into(),
                    name: "Modelo".into(),
                    category: "model".into(),
                    current: m.get("currentModelId").and_then(|v| v.as_str()).map(String::from),
                    options: values,
                });
            }
        }
    }
    if !has(&out, "mode") {
        if let Some(m) = sess.get("modes") {
            let values: Vec<OptionValue> = m
                .get("availableModes")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|x| {
                    let id = x.get("id")?.as_str()?;
                    Some(OptionValue { value: id.into(), name: x.get("name").and_then(|n| n.as_str()).unwrap_or(id).into() })
                })
                .collect();
            if !values.is_empty() {
                out.push(AgentOption {
                    id: "__mode".into(),
                    name: "Modo".into(),
                    category: "mode".into(),
                    current: m.get("currentModeId").and_then(|v| v.as_str()).map(String::from),
                    options: values,
                });
            }
        }
    }
    out
}

/// Aplica los ajustes pedidos (por categoría o id) a la sesión.
async fn apply_settings(
    rpc: &Rpc,
    sid: &str,
    options: &mut [AgentOption],
    settings: &HashMap<String, String>,
    host: &dyn SessionHost,
) {
    for (key, value) in settings {
        if value.trim().is_empty() {
            continue;
        }
        let Some(opt) = options.iter_mut().find(|o| &o.id == key || &o.category == key) else {
            continue;
        };
        if opt.current.as_deref() == Some(value.as_str()) {
            continue;
        }
        let r = match opt.id.as_str() {
            "__model" => rpc.call("session/set_model", json!({"sessionId": sid, "modelId": value})).await,
            "__mode" => rpc.call("session/set_mode", json!({"sessionId": sid, "modeId": value})).await,
            id => {
                rpc.call("session/set_config_option", json!({"sessionId": sid, "configId": id, "value": value}))
                    .await
            }
        };
        match r {
            Ok(_) => opt.current = Some(value.clone()),
            Err(e) => host.event(AgentEvent::Info { text: format!("No se pudo cambiar {} a {value}: {e}", opt.name) }),
        }
    }
}

fn handle_update(update: &Value, host: &dyn SessionHost, text_acc: &Mutex<String>, replaying: bool) {
    let kind = update.get("sessionUpdate").and_then(|k| k.as_str()).unwrap_or("");
    if kind == "available_commands_update" {
        let commands = update
            .get("availableCommands")
            .and_then(|c| c.as_array())
            .into_iter()
            .flatten()
            .filter_map(|c| {
                Some(AgentCommand {
                    name: c.get("name")?.as_str()?.to_string(),
                    description: c.get("description").and_then(|d| d.as_str()).unwrap_or("").to_string(),
                })
            })
            .collect();
        host.meta(SessionMeta { commands: Some(commands), ..Default::default() });
        return;
    }
    if replaying {
        return;
    }
    let text_of = |u: &Value| {
        u.pointer("/content/text")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string()
    };
    match kind {
        "agent_message_chunk" => {
            let t = text_of(update);
            if !t.is_empty() {
                text_acc.lock().unwrap().push_str(&t);
                host.event(AgentEvent::Text { text: t });
            }
        }
        "agent_thought_chunk" => {
            let t = text_of(update);
            if !t.is_empty() {
                host.event(AgentEvent::Thought { text: t });
            }
        }
        "tool_call" | "tool_call_update" => {
            let s = |k: &str| update.get(k).and_then(|v| v.as_str()).map(String::from);
            let paths = update
                .get("locations")
                .and_then(|l| l.as_array())
                .into_iter()
                .flatten()
                .filter_map(|l| l.get("path").and_then(|p| p.as_str()).map(String::from))
                .collect();
            host.event(AgentEvent::Tool {
                id: s("toolCallId").unwrap_or_default(),
                title: s("title"),
                status: s("status"),
                kind: s("kind"),
                paths,
            });
        }
        "usage_update" => {
            let n = |k: &str| update.get(k).and_then(|v| v.as_i64());
            host.event(AgentEvent::Usage { used: n("used"), size: n("size"), input_tokens: None, output_tokens: None, cost_usd: None });
        }
        "plan" => {
            if let Some(entries) = update.get("entries").and_then(|e| e.as_array()) {
                let lines: Vec<String> = entries
                    .iter()
                    .map(|e| {
                        format!(
                            "[{}] {}",
                            e.get("status").and_then(|s| s.as_str()).unwrap_or("?"),
                            e.get("content").and_then(|s| s.as_str()).unwrap_or("")
                        )
                    })
                    .collect();
                host.event(AgentEvent::Info {
                    text: format!("Plan del agente:\n{}", lines.join("\n")),
                });
            }
        }
        _ => {}
    }
}

async fn answer_permission(params: &Value, host: &dyn SessionHost) -> Value {
    let tool = params.get("toolCall").cloned().unwrap_or(Value::Null);
    let title = tool
        .get("title")
        .and_then(|t| t.as_str())
        .or_else(|| tool.get("name").and_then(|t| t.as_str()))
        .unwrap_or("Acción del agente")
        .to_string();
    let raw = tool
        .get("rawInput")
        .or_else(|| tool.get("args"))
        .cloned()
        .unwrap_or(Value::Null);
    let kind = tool.get("kind").and_then(|k| k.as_str()).unwrap_or("");
    let detail = if kind.is_empty() {
        pretty(&raw)
    } else {
        format!("[{kind}]\n{}", pretty(&raw))
    };

    let decision = host.permission(PermissionRequest { title, detail }).await;
    let options = params
        .get("options")
        .and_then(|o| o.as_array())
        .cloned()
        .unwrap_or_default();
    match pick_option(&options, decision) {
        Some(id) => json!({"outcome": {"outcome": "selected", "optionId": id}}),
        None => json!({"outcome": {"outcome": "cancelled"}}),
    }
}

/// Elige la opción ACP que corresponde a la decisión (una sola vez, no "siempre").
pub fn pick_option(options: &[Value], decision: Decision) -> Option<String> {
    let prefs: &[&str] = match decision {
        Decision::Allow => &["allow_once", "allow_always"],
        Decision::Deny => &["reject_once", "reject_always"],
    };
    for pref in prefs {
        if let Some(o) = options
            .iter()
            .find(|o| o.get("kind").and_then(|k| k.as_str()) == Some(pref))
        {
            return o.get("optionId").and_then(|i| i.as_str()).map(String::from);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::BoxFut;
    use std::path::PathBuf;

    #[test]
    fn elige_opciones() {
        let opts = vec![
            json!({"optionId": "allow", "name": "Allow", "kind": "allow_once"}),
            json!({"optionId": "deny", "name": "Deny", "kind": "reject_once"}),
        ];
        assert_eq!(pick_option(&opts, Decision::Allow).as_deref(), Some("allow"));
        assert_eq!(pick_option(&opts, Decision::Deny).as_deref(), Some("deny"));
        assert_eq!(pick_option(&[], Decision::Allow), None);
    }

    struct TestHost {
        events: Mutex<Vec<AgentEvent>>,
        asked: Mutex<Vec<String>>,
    }

    impl SessionHost for TestHost {
        fn event(&self, ev: AgentEvent) {
            self.events.lock().unwrap().push(ev);
        }
        fn permission(&self, req: PermissionRequest) -> BoxFut<Decision> {
            self.asked.lock().unwrap().push(req.title);
            Box::pin(async { Decision::Allow })
        }
    }

    /// Agente ACP falso (Python) que pide permiso y escribe un mensaje.
    const FAKE_AGENT: &str = r#"
import json, sys
def send(o):
    sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    if m.get("method") == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif m.get("method") == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"sessionId": "s1"}})
    elif m.get("method") == "session/prompt":
        pid = m["id"]
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update": {"sessionUpdate": "tool_call", "toolCallId": "c1", "title": "touch x", "status": "pending", "kind": "execute"}}})
        send({"jsonrpc": "2.0", "id": "p1", "method": "session/request_permission", "params": {"sessionId": "s1", "toolCall": {"toolCallId": "c1", "title": "touch x"}, "options": [{"optionId": "ok", "kind": "allow_once", "name": "Allow"}, {"optionId": "no", "kind": "reject_once", "name": "Deny"}]}})
        reply = json.loads(sys.stdin.readline())
        chosen = reply["result"]["outcome"]["optionId"]
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "elegido=" + chosen}}}})
        send({"jsonrpc": "2.0", "id": pid, "result": {"stopReason": "end_turn"}})
"#;

    #[tokio::test]
    async fn turno_completo_con_permiso() {
        let host = Arc::new(TestHost {
            events: Mutex::new(vec![]),
            asked: Mutex::new(vec![]),
        });
        let spec = RunSpec {
            program: PathBuf::from("/usr/bin/python3"),
            args: vec!["-I".into(), "-c".into(), FAKE_AGENT.into()],
            cwd: std::env::temp_dir(),
            env: std::env::vars().collect(),
            prompt: "hola".into(),
            settings: Default::default(),
            resume: None,
            fresh_prompt: None,
        };
        let (_tx, rx) = watch::channel(false);
        let out = run(spec, host.clone(), rx).await.expect("turno ACP");
        assert_eq!(out.stop_reason, "end_turn");
        assert_eq!(out.text, "elegido=ok");
        assert_eq!(host.asked.lock().unwrap().as_slice(), ["touch x"]);
        assert!(host
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, AgentEvent::Tool { id, .. } if id == "c1")));
    }
}

//! Driver de Claude Code: `claude -p` con entrada y salida stream-json.
//! Con `--permission-prompt-tool stdio` cada permiso llega como
//! `control_request{subtype:"can_use_tool"}` y la app responde allow/deny.

use std::collections::{HashMap, VecDeque};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, watch};

use super::{
    cancelled, pretty, summarize_input, AgentCommand, AgentEvent, AgentOption, Decision, OptionValue,
    PermissionRequest, RunOutcome, RunSpec, SessionHost, SessionMeta,
};

fn opt(id: &str, name: &str, current: Option<&String>, values: &[(&str, &str)]) -> AgentOption {
    AgentOption {
        id: id.into(),
        name: name.into(),
        category: id.into(),
        current: current.cloned(),
        options: values
            .iter()
            .map(|(v, n)| OptionValue { value: v.to_string(), name: n.to_string() })
            .collect(),
    }
}

/// Claude Code no anuncia sus opciones por protocolo: son las de sus flags.
pub fn static_options(settings: &HashMap<String, String>) -> Vec<AgentOption> {
    vec![
        opt("model", "Modelo", settings.get("model"), &[("fable", "Fable"), ("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")]),
        opt(
            "thought_level",
            "Effort",
            settings.get("thought_level"),
            &[("low", "Low"), ("medium", "Medium"), ("high", "High"), ("xhigh", "XHigh"), ("max", "Max")],
        ),
        opt(
            "mode",
            "Modo",
            settings.get("mode"),
            &[("manual", "Preguntar"), ("acceptEdits", "Aceptar ediciones"), ("auto", "Auto"), ("plan", "Plan")],
        ),
    ]
}

pub fn build_args(spec: &RunSpec) -> Vec<String> {
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--permission-prompt-tool",
        "stdio",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for (key, flag) in [("model", "--model"), ("thought_level", "--effort"), ("mode", "--permission-mode")] {
        if let Some(v) = spec.settings.get(key).filter(|v| !v.trim().is_empty()) {
            args.push(flag.into());
            args.push(v.clone());
        }
    }
    if let Some(sid) = spec.resume.as_ref().filter(|s| !s.is_empty()) {
        args.push("--resume".into());
        args.push(sid.clone());
    }
    args.extend(spec.args.iter().cloned());
    args
}

pub async fn run(
    spec: RunSpec,
    host: Arc<dyn SessionHost>,
    cancel: watch::Receiver<bool>,
) -> Result<RunOutcome> {
    host.meta(SessionMeta { options: Some(static_options(&spec.settings)), ..Default::default() });
    let produced = Arc::new(AtomicBool::new(false));
    match run_once(spec.clone(), host.clone(), cancel.clone(), produced.clone()).await {
        Err(e) if spec.resume.is_some() && !produced.load(Ordering::SeqCst) && e.to_string() != "Cancelada" => {
            host.event(AgentEvent::Info {
                text: format!("No se pudo reanudar la sesión de Claude ({e}); se abre una nueva con el contexto."),
            });
            let mut fresh = spec;
            fresh.resume = None;
            if let Some(p) = fresh.fresh_prompt.take() {
                fresh.prompt = p;
            }
            run_once(fresh, host, cancel, produced).await
        }
        r => r,
    }
}

async fn run_once(
    spec: RunSpec,
    host: Arc<dyn SessionHost>,
    cancel: watch::Receiver<bool>,
    produced: Arc<AtomicBool>,
) -> Result<RunOutcome> {
    let mut child = Command::new(&spec.program)
        .args(build_args(&spec))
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

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        while let Some(line) = out_rx.recv().await {
            if stdin.write_all(line.as_bytes()).await.is_err()
                || stdin.write_all(b"\n").await.is_err()
                || stdin.flush().await.is_err()
            {
                break;
            }
        }
    });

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

    let send = |v: Value| {
        let _ = out_tx.send(v.to_string());
    };
    send(json!({"type": "control_request", "request_id": "colmena_init", "request": {"subtype": "initialize", "hooks": null}}));
    send(json!({
        "type": "user",
        "message": {"role": "user", "content": spec.prompt},
        "parent_tool_use_id": null,
        "session_id": ""
    }));

    let mut lines = BufReader::new(stdout).lines();
    let mut text_acc = String::new();
    let cancel_fut = cancelled(cancel);
    tokio::pin!(cancel_fut);
    let mut cancel_deadline: Option<tokio::time::Instant> = None;

    let result: Result<RunOutcome> = loop {
        let deadline = cancel_deadline;
        let line = tokio::select! {
            l = lines.next_line() => l,
            _ = &mut cancel_fut, if cancel_deadline.is_none() => {
                send(json!({"type": "control_request", "request_id": "colmena_interrupt", "request": {"subtype": "interrupt"}}));
                cancel_deadline = Some(tokio::time::Instant::now() + Duration::from_secs(6));
                continue;
            }
            _ = async { tokio::time::sleep_until(deadline.unwrap()).await }, if deadline.is_some() => {
                break Err(anyhow!("Cancelada"));
            }
        };
        let line = match line {
            Ok(Some(l)) => l,
            Ok(None) | Err(_) => {
                if cancel_deadline.is_some() {
                    break Err(anyhow!("Cancelada"));
                }
                break Err(anyhow!("Claude terminó sin devolver un resultado"));
            }
        };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        match msg.get("type").and_then(|t| t.as_str()).unwrap_or("") {
            "system" if msg.get("subtype").and_then(|s| s.as_str()) == Some("init") => {
                let commands = msg.get("slash_commands").and_then(|c| c.as_array()).map(|list| {
                    list.iter()
                        .filter_map(|c| c.as_str())
                        .map(|c| AgentCommand { name: c.trim_start_matches('/').to_string(), description: String::new() })
                        .collect::<Vec<_>>()
                });
                host.meta(SessionMeta {
                    session_id: msg.get("session_id").and_then(|s| s.as_str()).map(String::from),
                    options: None,
                    commands: commands.filter(|c| !c.is_empty()),
                });
            }
            "control_response" => {
                let resp = msg.get("response").cloned().unwrap_or(Value::Null);
                if resp.get("request_id").and_then(|r| r.as_str()) == Some("colmena_init") {
                    if let Some(list) = resp.pointer("/response/commands").and_then(|c| c.as_array()) {
                        let commands: Vec<AgentCommand> = list
                            .iter()
                            .filter_map(|c| {
                                Some(AgentCommand {
                                    name: c.get("name")?.as_str()?.trim_start_matches('/').to_string(),
                                    description: c.get("description").and_then(|d| d.as_str()).unwrap_or("").to_string(),
                                })
                            })
                            .collect();
                        if !commands.is_empty() {
                            host.meta(SessionMeta { commands: Some(commands), ..Default::default() });
                        }
                    }
                }
            }
            "control_request" => {
                let request_id = msg.get("request_id").cloned().unwrap_or(Value::Null);
                let req = msg.get("request").cloned().unwrap_or(Value::Null);
                if req.get("subtype").and_then(|s| s.as_str()) == Some("can_use_tool") {
                    let host = host.clone();
                    let out = out_tx.clone();
                    tokio::spawn(async move {
                        let tool = req.get("tool_name").and_then(|t| t.as_str()).unwrap_or("herramienta");
                        let input = req.get("input").cloned().unwrap_or(json!({}));
                        let summary = summarize_input(&input);
                        let title = if summary.is_empty() {
                            tool.to_string()
                        } else {
                            format!("{tool}: {summary}")
                        };
                        let decision = host
                            .permission(PermissionRequest { title, detail: pretty(&input) })
                            .await;
                        let response = match decision {
                            Decision::Allow => json!({"behavior": "allow", "updatedInput": input}),
                            Decision::Deny => json!({"behavior": "deny", "message": "El usuario rechazó esta acción desde Colmena."}),
                        };
                        let _ = out.send(
                            json!({"type": "control_response", "response": {"subtype": "success", "request_id": request_id, "response": response}})
                                .to_string(),
                        );
                    });
                } else {
                    send(json!({"type": "control_response", "response": {"subtype": "error", "request_id": request_id, "error": "Colmena no soporta esta petición"}}));
                }
            }
            "assistant" => {
                produced.store(true, Ordering::SeqCst);
                if msg.get("parent_tool_use_id").map(|p| p.is_null()).unwrap_or(true) {
                    if let Some(u) = msg.pointer("/message/usage") {
                        let n = |k: &str| u.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
                        let used = n("input_tokens") + n("cache_creation_input_tokens") + n("cache_read_input_tokens");
                        if used > 0 {
                            host.event(AgentEvent::Usage { used: Some(used), size: None, input_tokens: None, output_tokens: None, cost_usd: None });
                        }
                    }
                }
                let blocks = msg
                    .pointer("/message/content")
                    .and_then(|c| c.as_array())
                    .cloned()
                    .unwrap_or_default();
                for b in blocks {
                    match b.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                        "text" => {
                            let t = b.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string();
                            if !t.is_empty() {
                                if !text_acc.is_empty() {
                                    text_acc.push_str("\n\n");
                                }
                                text_acc.push_str(&t);
                                host.event(AgentEvent::Text { text: t });
                            }
                        }
                        "thinking" => {
                            let t = b.get("thinking").and_then(|t| t.as_str()).unwrap_or("");
                            if !t.is_empty() {
                                host.event(AgentEvent::Thought { text: t.to_string() });
                            }
                        }
                        "tool_use" => {
                            let name = b.get("name").and_then(|n| n.as_str()).unwrap_or("tool");
                            let input = b.get("input").cloned().unwrap_or(Value::Null);
                            let summary = summarize_input(&input);
                            let paths = ["file_path", "notebook_path", "path"]
                                .iter()
                                .filter_map(|k| input.get(*k).and_then(|v| v.as_str()).map(String::from))
                                .take(1)
                                .collect();
                            host.event(AgentEvent::Tool {
                                id: b.get("id").and_then(|i| i.as_str()).unwrap_or("").to_string(),
                                title: Some(if summary.is_empty() { name.to_string() } else { format!("{name}: {summary}") }),
                                status: Some("in_progress".into()),
                                kind: Some(name.to_string()),
                                paths,
                            });
                        }
                        _ => {}
                    }
                }
            }
            "user" => {
                let blocks = msg
                    .pointer("/message/content")
                    .and_then(|c| c.as_array())
                    .cloned()
                    .unwrap_or_default();
                for b in blocks {
                    if b.get("type").and_then(|t| t.as_str()) == Some("tool_result") {
                        let failed = b.get("is_error").and_then(|e| e.as_bool()).unwrap_or(false);
                        host.event(AgentEvent::Tool {
                            id: b.get("tool_use_id").and_then(|i| i.as_str()).unwrap_or("").to_string(),
                            title: None,
                            status: Some(if failed { "failed" } else { "completed" }.into()),
                            kind: None,
                            paths: vec![],
                        });
                    }
                }
            }
            "result" => {
                let subtype = msg.get("subtype").and_then(|s| s.as_str()).unwrap_or("success");
                let is_error = msg.get("is_error").and_then(|e| e.as_bool()).unwrap_or(false);
                let final_text = msg
                    .get("result")
                    .and_then(|r| r.as_str())
                    .map(String::from)
                    .unwrap_or_else(|| text_acc.clone());
                {
                    let u = msg.get("usage").cloned().unwrap_or(Value::Null);
                    let n = |k: &str| u.get(k).and_then(|v| v.as_i64());
                    let window = msg
                        .get("modelUsage")
                        .and_then(|m| m.as_object())
                        .and_then(|m| m.values().filter_map(|v| v.get("contextWindow").and_then(|c| c.as_i64())).max());
                    let input = n("input_tokens").map(|i| {
                        i + n("cache_creation_input_tokens").unwrap_or(0) + n("cache_read_input_tokens").unwrap_or(0)
                    });
                    host.event(AgentEvent::Usage {
                        used: None,
                        size: window,
                        input_tokens: input,
                        output_tokens: n("output_tokens"),
                        cost_usd: msg.get("total_cost_usd").and_then(|c| c.as_f64()),
                    });
                }
                if cancel_deadline.is_some() {
                    break Err(anyhow!("Cancelada"));
                }
                if is_error || subtype != "success" {
                    let errs = msg
                        .get("errors")
                        .map(|e| e.to_string())
                        .unwrap_or_default();
                    break Err(anyhow!("Claude terminó con error ({subtype}): {final_text} {errs}"));
                }
                break Ok(RunOutcome {
                    text: if final_text.is_empty() { text_acc.clone() } else { final_text },
                    stop_reason: msg
                        .get("stop_reason")
                        .and_then(|s| s.as_str())
                        .unwrap_or("end_turn")
                        .to_string(),
                });
            }
            _ => {}
        }
    };

    // Cerrar stdin para que Claude termine; si no, matarlo.
    drop(out_tx);
    writer.abort();
    if tokio::time::timeout(Duration::from_secs(5), child.wait()).await.is_err() {
        let _ = child.start_kill();
        let _ = child.wait().await;
    }

    match result {
        Ok(o) => Ok(o),
        Err(e) => {
            let tail: Vec<String> = stderr_tail.lock().unwrap().iter().cloned().collect();
            if tail.is_empty() || e.to_string() == "Cancelada" {
                Err(e)
            } else {
                bail!("{e}\n\nstderr:\n{}", tail.join("\n"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn args_incluyen_permisos_por_stdio() {
        let spec = RunSpec {
            program: PathBuf::from("claude"),
            args: vec!["--add-dir".into(), "/tmp".into()],
            cwd: PathBuf::from("/tmp"),
            env: Default::default(),
            prompt: String::new(),
            settings: [("model".to_string(), "sonnet".to_string()), ("thought_level".to_string(), "high".to_string())]
                .into_iter()
                .collect(),
            resume: Some("abc".into()),
            fresh_prompt: None,
        };
        let a = build_args(&spec);
        assert!(a.windows(2).any(|w| w == ["--permission-prompt-tool", "stdio"]));
        assert!(a.windows(2).any(|w| w == ["--model", "sonnet"]));
        assert!(a.windows(2).any(|w| w == ["--effort", "high"]));
        assert!(a.windows(2).any(|w| w == ["--resume", "abc"]));
        assert_eq!(a.last().unwrap(), "/tmp");
    }
}

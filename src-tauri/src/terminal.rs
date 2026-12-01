//! Terminales del proyecto: shells interactivas y procesos largos (servidores,
//! watchers) en un PTY real, con salida en vivo y detección de URLs locales.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use base64::Engine;
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};

use crate::util::{new_id, now_ms};

const BUFFER_BYTES: usize = 512 * 1024;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TermInfo {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub command: Option<String>,
    pub cwd: String,
    pub running: bool,
    pub exit_code: Option<u32>,
    pub urls: Vec<String>,
    pub task_id: Option<String>,
    pub started_at: i64,
}

struct Term {
    info: Mutex<TermInfo>,
    buffer: Mutex<VecDeque<u8>>,
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    pid: Option<u32>,
}

#[derive(Default)]
pub struct Terminals {
    map: Mutex<HashMap<String, Arc<Term>>>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Output {
    id: String,
    /// Bytes en base64 (un fragmento puede cortar un carácter UTF-8).
    data: String,
}

pub struct SpawnSpec {
    pub project_id: String,
    pub cwd: PathBuf,
    pub title: String,
    /// None = shell interactiva; Some = comando a ejecutar en la shell de login.
    pub command: Option<String>,
    pub task_id: Option<String>,
    pub env: HashMap<String, String>,
}

impl Terminals {
    pub fn spawn<R: Runtime>(&self, app: &AppHandle<R>, spec: SpawnSpec) -> Result<TermInfo> {
        let pair = native_pty_system()
            .openpty(PtySize { rows: 32, cols: 120, pixel_width: 0, pixel_height: 0 })
            .context("no se pudo abrir un PTY")?;
        let shell = spec.env.get("SHELL").cloned().unwrap_or_else(|| "/bin/zsh".into());
        let mut cmd = CommandBuilder::new(&shell);
        match &spec.command {
            Some(c) => {
                cmd.arg("-l");
                cmd.arg("-c");
                cmd.arg(c);
            }
            None => cmd.arg("-l"),
        }
        cmd.env_clear();
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.cwd(&spec.cwd);
        let mut child = pair.slave.spawn_command(cmd).context("no se pudo lanzar la shell")?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let killer = child.clone_killer();
        let pid = child.process_id();

        let info = TermInfo {
            id: new_id(),
            project_id: spec.project_id.clone(),
            title: spec.title,
            command: spec.command,
            cwd: spec.cwd.to_string_lossy().into(),
            running: true,
            exit_code: None,
            urls: vec![],
            task_id: spec.task_id,
            started_at: now_ms(),
        };
        let term = Arc::new(Term {
            info: Mutex::new(info.clone()),
            buffer: Mutex::new(VecDeque::new()),
            writer: Mutex::new(writer),
            master: Mutex::new(Some(pair.master)),
            killer: Mutex::new(killer),
            pid,
        });
        self.map.lock().unwrap().insert(info.id.clone(), term.clone());

        // Lector: guarda la salida, detecta URLs y la emite en vivo.
        {
            let (app, term, id, project_id) = (app.clone(), term.clone(), info.id.clone(), info.project_id.clone());
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let mut tail = String::new();
                loop {
                    let n = match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    let chunk = &buf[..n];
                    {
                        let mut b = term.buffer.lock().unwrap();
                        b.extend(chunk.iter().copied());
                        let excess = b.len().saturating_sub(BUFFER_BYTES);
                        b.drain(..excess);
                    }
                    tail.push_str(&String::from_utf8_lossy(chunk));
                    let found = find_urls(&strip_ansi(&tail));
                    if tail.len() > 400 {
                        let mut cut = tail.len() - 200;
                        while !tail.is_char_boundary(cut) {
                            cut += 1;
                        }
                        tail = tail[cut..].to_string();
                    }
                    let mut new_url = false;
                    {
                        let mut i = term.info.lock().unwrap();
                        for u in found {
                            if !i.urls.contains(&u) {
                                i.urls.push(u);
                                new_url = true;
                            }
                        }
                    }
                    if new_url {
                        let _ = app.emit("colmena://terms-changed", project_id.clone());
                    }
                    let _ = app.emit(
                        "colmena://term-output",
                        Output { id: id.clone(), data: base64::engine::general_purpose::STANDARD.encode(chunk) },
                    );
                }
            });
        }
        // Al terminar el proceso, marcarlo como cerrado.
        {
            let (app, term, project_id) = (app.clone(), term.clone(), info.project_id.clone());
            std::thread::spawn(move || {
                let status = child.wait().ok();
                {
                    let mut i = term.info.lock().unwrap();
                    i.running = false;
                    i.exit_code = status.map(|s| s.exit_code());
                }
                let _ = app.emit("colmena://terms-changed", project_id);
            });
        }
        let _ = app.emit("colmena://terms-changed", info.project_id.clone());
        Ok(info)
    }

    pub fn list(&self, project_id: &str) -> Vec<TermInfo> {
        let mut out: Vec<TermInfo> = self
            .map
            .lock()
            .unwrap()
            .values()
            .map(|t| t.info.lock().unwrap().clone())
            .filter(|i| i.project_id == project_id)
            .collect();
        out.sort_by_key(|i| i.started_at);
        out
    }

    fn get(&self, id: &str) -> Result<Arc<Term>> {
        self.map.lock().unwrap().get(id).cloned().context("Esa terminal ya no existe")
    }

    pub fn buffer(&self, id: &str) -> Result<String> {
        let t = self.get(id)?;
        let b = t.buffer.lock().unwrap();
        let (a, c) = b.as_slices();
        let mut all = Vec::with_capacity(b.len());
        all.extend_from_slice(a);
        all.extend_from_slice(c);
        Ok(base64::engine::general_purpose::STANDARD.encode(all))
    }

    pub fn write(&self, id: &str, data: &str) -> Result<()> {
        let t = self.get(id)?;
        let mut w = t.writer.lock().unwrap();
        w.write_all(data.as_bytes())?;
        w.flush()?;
        Ok(())
    }

    pub fn resize(&self, id: &str, rows: u16, cols: u16) -> Result<()> {
        let t = self.get(id)?;
        if let Some(m) = t.master.lock().unwrap().as_ref() {
            m.resize(PtySize { rows: rows.max(2), cols: cols.max(10), pixel_width: 0, pixel_height: 0 })?;
        }
        Ok(())
    }

    /// Detiene el proceso y todo lo que lanzó (su grupo de procesos).
    pub fn kill(&self, id: &str) -> Result<()> {
        let t = self.get(id)?;
        stop(&t);
        Ok(())
    }

    pub fn close(&self, id: &str) -> Result<Option<String>> {
        let t = self.map.lock().unwrap().remove(id);
        Ok(t.map(|t| {
            stop(&t);
            let pid = t.info.lock().unwrap().project_id.clone();
            pid
        }))
    }

    /// Tras fusionar una tarea, sus procesos pasan a correr en la carpeta del
    /// proyecto (su worktree desaparece).
    pub fn relaunch_task<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        task_id: &str,
        cwd: &std::path::Path,
        env: &HashMap<String, String>,
    ) {
        let ts: Vec<Arc<Term>> = self
            .map
            .lock()
            .unwrap()
            .values()
            .filter(|t| t.info.lock().unwrap().task_id.as_deref() == Some(task_id))
            .cloned()
            .collect();
        for t in ts {
            stop(&t);
            let i = t.info.lock().unwrap().clone();
            self.map.lock().unwrap().remove(&i.id);
            if let Some(cmd) = i.command.clone() {
                let _ = self.spawn(
                    app,
                    SpawnSpec {
                        project_id: i.project_id,
                        cwd: cwd.to_path_buf(),
                        title: i.title,
                        command: Some(cmd),
                        task_id: i.task_id,
                        env: env.clone(),
                    },
                );
            }
        }
    }

    pub fn kill_all(&self) {
        for t in self.map.lock().unwrap().values() {
            stop(t);
        }
    }
}

fn stop(t: &Term) {
    if !t.info.lock().unwrap().running {
        return;
    }
    // La shell del PTY lidera su propio grupo: SIGTERM al grupo cierra también
    // npm, vite, etc. Si sigue vivo, se fuerza.
    if let Some(pid) = t.pid {
        let _ = std::process::Command::new("kill").args(["-TERM", &format!("-{pid}")]).status();
    }
    std::thread::sleep(Duration::from_millis(300));
    if t.info.lock().unwrap().running {
        let _ = t.killer.lock().unwrap().kill();
    }
}

/// Quita secuencias de escape ANSI para buscar texto.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else if chars.peek() == Some(&']') {
                // OSC: hasta BEL o ESC \
                while let Some(n) = chars.next() {
                    if n == '\u{7}' || n == '\\' {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// URLs locales que anuncian los servidores (vite, next, etc.).
pub fn find_urls(text: &str) -> Vec<String> {
    let mut out = vec![];
    for prefix in ["http://", "https://"] {
        let mut rest = text;
        while let Some(pos) = rest.find(prefix) {
            let tail = &rest[pos..];
            let end = tail
                .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ')' || c == '>' || c == '│')
                .unwrap_or(tail.len());
            let url = tail[..end].trim_end_matches(['/', '.', ',']).to_string();
            let host = url[prefix.len()..].split(['/', '?']).next().unwrap_or("");
            let local = ["localhost:", "127.0.0.1:", "0.0.0.0:", "[::1]:", "[::]:"].iter().any(|h| host.starts_with(h));
            let port_ok = host.rsplit(':').next().is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
            if local && port_ok && !out.contains(&url) {
                out.push(url.replace("0.0.0.0", "localhost").replace("[::]", "localhost"));
            }
            rest = &rest[pos + prefix.len()..];
        }
    }
    out
}

/// Bloques ```colmena-run con comandos que el agente pide dejar corriendo.
pub fn parse_run_blocks(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(start) = rest.find("```colmena-run") {
        let after = &rest[start + "```colmena-run".len()..];
        let Some(end) = after.find("```") else { break };
        for line in after[..end].lines() {
            let l = line.trim();
            if !l.is_empty() && !l.starts_with('#') {
                out.push(l.to_string());
            }
        }
        rest = &after[end + 3..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detecta_urls_de_servidores() {
        let vite = "\u{1b}[32m  ➜  \u{1b}[1mLocal\u{1b}[22m:   \u{1b}[36mhttp://localhost:\u{1b}[1m5173\u{1b}[22m/\u{1b}[39m\n";
        assert_eq!(find_urls(&strip_ansi(vite)), vec!["http://localhost:5173"]);
        assert_eq!(find_urls("Listening on http://0.0.0.0:3000"), vec!["http://localhost:3000"]);
        assert_eq!(find_urls("Serving HTTP on :: port 8765 (http://[::]:8765/) ..."), vec!["http://localhost:8765"]);
        assert!(find_urls("docs at https://vitejs.dev/guide").is_empty());
    }

    fn wait_for(mut cond: impl FnMut() -> bool) -> bool {
        for _ in 0..100 {
            if cond() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    #[test]
    fn pty_real_servidor_y_shell() {
        let app = tauri::test::mock_builder().build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
        let handle = app.handle().clone();
        let terms = Terminals::default();
        let env: HashMap<String, String> = std::env::vars().collect();
        let dir = std::env::temp_dir();

        // "Servidor" que anuncia su URL y lanza un hijo que debe morir con él.
        let srv = terms
            .spawn(&handle, SpawnSpec {
                project_id: "p".into(),
                cwd: dir.clone(),
                title: "dev".into(),
                command: Some("printf '  Local:   http://localhost:5555/\\n'; sleep 300 & wait".into()),
                task_id: Some("t".into()),
                env: env.clone(),
            })
            .unwrap();
        assert!(wait_for(|| terms.list("p").iter().any(|t| t.urls == vec!["http://localhost:5555"])), "debe detectar la URL");
        terms.kill(&srv.id).unwrap();
        assert!(wait_for(|| !terms.list("p")[0].running), "debe detenerse");
        assert!(
            wait_for(|| std::process::Command::new("pgrep").args(["-f", "sleep 300"]).output().unwrap().stdout.is_empty()),
            "no deben quedar procesos huérfanos"
        );

        // Shell interactiva.
        let sh = terms
            .spawn(&handle, SpawnSpec { project_id: "p".into(), cwd: dir, title: "sh".into(), command: None, task_id: None, env })
            .unwrap();
        terms.write(&sh.id, "echo hola-$((40+2))\r").unwrap();
        assert!(wait_for(|| {
            let b = base64::engine::general_purpose::STANDARD.decode(terms.buffer(&sh.id).unwrap()).unwrap();
            String::from_utf8_lossy(&b).contains("hola-42")
        }));
        terms.resize(&sh.id, 40, 100).unwrap();
        terms.close(&sh.id).unwrap();
        assert_eq!(terms.list("p").len(), 1);
    }

    #[test]
    fn lee_bloques_colmena_run() {
        let t = "Listo.\n```colmena-run\nnpm run dev\n# comentario\n\n```\n## Resumen\nok";
        assert_eq!(parse_run_blocks(t), vec!["npm run dev"]);
        assert!(parse_run_blocks("```bash\nnpm run dev\n```").is_empty());
    }
}

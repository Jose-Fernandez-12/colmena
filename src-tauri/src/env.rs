//! Entorno del shell de login.
//!
//! Una .app abierta desde Finder no hereda el PATH de la terminal, así que no
//! vería `~/.local/bin` (hermes, agy) ni `/opt/homebrew/bin` (claude). Aquí se
//! carga el entorno real del usuario una vez al arrancar y se usa para detectar
//! binarios (guardando rutas absolutas) y para lanzar cada agente.

use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MARKER: &str = "__COLMENA_ENV__";

#[derive(Clone, Debug)]
pub struct ShellEnv {
    pub vars: HashMap<String, String>,
}

impl ShellEnv {
    pub fn load() -> Self {
        let mut vars: HashMap<String, String> = std::env::vars().collect();
        if let Some(shell_vars) = login_shell_vars(&vars) {
            for (k, v) in shell_vars {
                vars.insert(k, v);
            }
        }
        // Red de seguridad: carpetas habituales de CLIs aunque el shell no las tenga.
        let home = vars.get("HOME").cloned().unwrap_or_default();
        let mut path: Vec<String> = vars
            .get("PATH")
            .map(|p| p.split(':').map(String::from).collect())
            .unwrap_or_default();
        for extra in [
            format!("{home}/.local/bin"),
            format!("{home}/.cargo/bin"),
            format!("{home}/.bun/bin"),
            format!("{home}/.npm-global/bin"),
            "/opt/homebrew/bin".to_string(),
            "/usr/local/bin".to_string(),
            "/usr/bin".to_string(),
            "/bin".to_string(),
        ] {
            if !path.contains(&extra) {
                path.push(extra);
            }
        }
        vars.insert("PATH".into(), path.join(":"));
        ShellEnv { vars }
    }

    /// Busca un ejecutable en el PATH cargado y devuelve su ruta absoluta.
    pub fn which(&self, name: &str) -> Option<PathBuf> {
        let path = self.vars.get("PATH")?;
        for dir in path.split(':') {
            if dir.is_empty() {
                continue;
            }
            let candidate = PathBuf::from(dir).join(name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
        None
    }
}

fn is_executable(p: &PathBuf) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p)
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

fn login_shell_vars(current: &HashMap<String, String>) -> Option<HashMap<String, String>> {
    if cfg!(windows) {
        return None;
    }
    let shell = current
        .get("SHELL")
        .cloned()
        .unwrap_or_else(|| "/bin/zsh".to_string());
    let mut child = Command::new(&shell)
        .args(["-ilc", &format!("printf '\\n{MARKER}\\n'; env -0")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let buf = reader.join().ok()?;
    let text = String::from_utf8_lossy(&buf);
    let after = text.split(&format!("{MARKER}\n")).nth(1)?;
    let mut vars = HashMap::new();
    for entry in after.split('\0') {
        if let Some((k, v)) = entry.split_once('=') {
            if !k.is_empty() && !k.contains('\n') {
                vars.insert(k.to_string(), v.to_string());
            }
        }
    }
    // Variables propias del shell que no conviene propagar.
    for k in ["SHLVL", "_", "OLDPWD", "PWD"] {
        vars.remove(k);
    }
    Some(vars)
}

/// CLIs conocidas: (binario, nombre visible, tipo de driver, args para el driver).
pub const KNOWN_AGENTS: &[(&str, &str, &str, &[&str])] = &[
    ("claude", "Claude Code", "claude", &[]),
    ("hermes", "Hermes", "acp", &["acp"]),
    ("agy", "Antigravity", "acp", &["acp"]),
    ("gemini", "Gemini CLI", "acp", &["--experimental-acp"]),
    ("opencode", "OpenCode", "acp", &["acp"]),
];

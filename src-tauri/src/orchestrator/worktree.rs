//! Aislamiento: cada tarea que escribe código trabaja en su propio git worktree
//! (rama `colmena/<id>`), y su resultado se fusiona solo cuando lo apruebas.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Result};

use crate::util::short;

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    if !out.status.success() {
        bail!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// ¿Es un repo git con al menos un commit? (worktree necesita HEAD).
pub fn is_git_repo(dir: &Path) -> bool {
    git(dir, &["rev-parse", "--verify", "HEAD"]).is_ok()
}

pub fn branch_for(task_id: &str) -> String {
    format!("colmena/{}", short(task_id))
}

pub fn create(project: &Path, base_dir: &Path, task_id: &str) -> Result<(PathBuf, String)> {
    let branch = branch_for(task_id);
    let path = base_dir.join(short(task_id));
    if path.exists() {
        return Ok((path, branch));
    }
    std::fs::create_dir_all(base_dir)?;
    let p = path.to_string_lossy().to_string();
    // Si la rama quedó de un intento anterior, reutilizarla.
    if git(project, &["rev-parse", "--verify", &branch]).is_ok() {
        git(project, &["worktree", "add", &p, &branch])?;
    } else {
        git(project, &["worktree", "add", "-b", &branch, &p, "HEAD"])?;
    }
    Ok((path, branch))
}

/// Confirma lo que haya dejado el agente. Devuelve false si no hubo cambios
/// respecto al punto de partida.
pub fn commit_all(project: &Path, worktree: &Path, branch: &str, message: &str) -> Result<bool> {
    git(worktree, &["add", "-A"])?;
    let pending = !git(worktree, &["status", "--porcelain"])?.trim().is_empty();
    if pending {
        let has_identity = git(worktree, &["config", "user.email"]).is_ok_and(|s| !s.trim().is_empty());
        if has_identity {
            git(worktree, &["commit", "-m", message])?;
        } else {
            git(
                worktree,
                &["-c", "user.name=Colmena", "-c", "user.email=colmena@localhost", "commit", "-m", message],
            )?;
        }
    }
    // ¿La rama tiene commits que HEAD del proyecto no tiene?
    let ahead = git(project, &["rev-list", "--count", &format!("HEAD..{branch}")])?;
    Ok(ahead.trim() != "0")
}

/// Archivos cambiados en la tarea: lo ya confirmado en su rama y lo pendiente en el worktree.
pub fn changed_files(project: &Path, worktree: &Path, branch: &str) -> Result<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = vec![];
    if let Ok(committed) = git(project, &["diff", "--name-status", &format!("HEAD...{branch}")]) {
        for line in committed.lines() {
            let mut parts = line.split('\t');
            if let (Some(st), Some(path)) = (parts.next(), parts.last()) {
                out.push((st.chars().next().unwrap_or('M').to_string(), path.to_string()));
            }
        }
    }
    if worktree.exists() {
        for line in git(worktree, &["status", "--porcelain", "-uall"])?.lines() {
            if line.len() > 3 {
                let st = line[..2].trim().chars().next().unwrap_or('M');
                let st = if st == '?' { 'A' } else { st };
                let path = line[3..].rsplit(" -> ").next().unwrap_or("").to_string();
                if !out.iter().any(|(_, p)| p == &path) {
                    out.push((st.to_string(), path));
                }
            }
        }
    }
    Ok(out)
}

pub fn diff(project: &Path, branch: &str) -> Result<String> {
    let stat = git(project, &["diff", "--stat", &format!("HEAD...{branch}")])?;
    let body = git(project, &["diff", &format!("HEAD...{branch}")])?;
    Ok(format!("{stat}\n{body}"))
}

/// Fusiona la rama en el proyecto. Si hay conflicto, aborta y devuelve error.
pub fn merge(project: &Path, branch: &str, title: &str) -> Result<()> {
    let msg = format!("Colmena: {title}");
    if let Err(e) = git(project, &["merge", "--no-ff", "-m", &msg, branch]) {
        let _ = git(project, &["merge", "--abort"]);
        bail!("No se pudo fusionar {branch}: {e}");
    }
    Ok(())
}

pub fn remove(project: &Path, worktree: &Path, branch: &str, delete_branch: bool) -> Result<()> {
    if worktree.exists() {
        git(project, &["worktree", "remove", "--force", &worktree.to_string_lossy()])?;
    }
    let _ = git(project, &["worktree", "prune"]);
    if delete_branch {
        let _ = git(project, &["branch", "-D", branch]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ciclo_worktree_commit_merge() {
        let root = std::env::temp_dir().join(format!("colmena-wt-{}", crate::util::new_id()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let g = |args: &[&str]| git(&repo, args).unwrap();
        g(&["init", "-q"]);
        std::fs::write(repo.join("a.txt"), "uno\n").unwrap();
        g(&["add", "-A"]);
        g(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "init"]);
        assert!(is_git_repo(&repo));

        let id = "abcdef12-0000";
        let (wt, branch) = create(&repo, &root.join("wts"), id).unwrap();
        assert!(!commit_all(&repo, &wt, &branch, "nada").unwrap());
        std::fs::write(wt.join("b.txt"), "dos\n").unwrap();
        assert!(commit_all(&repo, &wt, &branch, "agrega b").unwrap());
        assert!(diff(&repo, &branch).unwrap().contains("b.txt"));
        // merge necesita identidad en el repo de prueba
        g(&["config", "user.email", "t@t"]);
        g(&["config", "user.name", "t"]);
        merge(&repo, &branch, "agrega b").unwrap();
        assert!(repo.join("b.txt").exists());
        remove(&repo, &wt, &branch, true).unwrap();
        assert!(!wt.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}

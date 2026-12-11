//! Exécution des renommages + historique pour pouvoir annuler.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// Simulation : affiche ce qui serait fait, sans toucher aux fichiers
    Test,
    Move,
    Copy,
    Hardlink,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    batch: u64,
    action: Action,
    from: PathBuf,
    to: PathBuf,
}

fn history_file() -> Result<PathBuf> {
    let dir = dirs::data_dir().context("dossier AppData introuvable")?.join("medianame");
    fs::create_dir_all(&dir)?;
    Ok(dir.join("history.jsonl"))
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        // disque différent : copie puis suppression
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices || e.raw_os_error() == Some(17) => {
            fs::copy(from, to)?;
            fs::remove_file(from)
        }
        Err(e) => Err(e),
    }
}

pub fn apply(action: Action, from: &Path, to: &Path) -> Result<()> {
    if action == Action::Test {
        return Ok(());
    }
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    match action {
        Action::Test => {}
        Action::Move => move_file(from, to)?,
        Action::Copy => {
            fs::copy(from, to)?;
        }
        Action::Hardlink => fs::hard_link(from, to)?,
    }
    Ok(())
}

pub fn record(batch: u64, action: Action, done: &[(PathBuf, PathBuf)]) -> Result<()> {
    if done.is_empty() || action == Action::Test {
        return Ok(());
    }
    let mut f = fs::OpenOptions::new().create(true).append(true).open(history_file()?)?;
    for (from, to) in done {
        let e = Entry { batch, action, from: from.clone(), to: to.clone() };
        writeln!(f, "{}", serde_json::to_string(&e)?)?;
    }
    Ok(())
}

/// Annule le dernier lot. Seuls les déplacements sont annulés ; les copies et liens sont signalés.
/// Renvoie le compte rendu, ligne par ligne.
pub fn revert_last() -> Result<Vec<String>> {
    let path = history_file()?;
    if !path.exists() {
        bail!("aucun historique");
    }
    let entries: Vec<Entry> = fs::read_to_string(&path)?
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    let Some(last) = entries.last().map(|e| e.batch) else { bail!("historique vide") };

    let mut log = Vec::new();
    let (todo, keep): (Vec<_>, Vec<_>) = entries.into_iter().partition(|e| e.batch == last);
    for e in todo.iter().rev() {
        match e.action {
            Action::Move => {
                if !e.to.exists() {
                    log.push(format!("introuvable, ignoré : {}", e.to.display()));
                } else if e.from.exists() {
                    log.push(format!("l'original existe déjà, ignoré : {}", e.from.display()));
                } else {
                    if let Some(dir) = e.from.parent() {
                        fs::create_dir_all(dir)?;
                    }
                    move_file(&e.to, &e.from)?;
                    log.push(format!("[annulé] {} -> {}", e.to.display(), e.from.display()));
                    // supprime les dossiers créés au renommage s'ils sont maintenant vides
                    let mut dir = e.to.parent();
                    for _ in 0..3 {
                        match dir {
                            Some(d) if fs::remove_dir(d).is_ok() => dir = d.parent(),
                            _ => break,
                        }
                    }
                }
            }
            _ => log.push(format!(
                "[{:?}] à supprimer à la main si besoin (l'original n'a pas bougé) : {}",
                e.action,
                e.to.display()
            )),
        }
    }

    let mut f = fs::File::create(&path)?;
    for e in keep {
        writeln!(f, "{}", serde_json::to_string(&e)?)?;
    }
    Ok(log)
}

pub fn show_history() -> Result<()> {
    let path = history_file()?;
    if !path.exists() {
        println!("aucun historique");
        return Ok(());
    }
    for line in std::io::BufReader::new(fs::File::open(path)?).lines() {
        let e: Entry = serde_json::from_str(&line?)?;
        println!("{} {:?} {} -> {}", e.batch, e.action, e.from.display(), e.to.display());
    }
    Ok(())
}

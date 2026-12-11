//! Exécution des renommages + historique pour pouvoir annuler.
//!
//! Aucune action n'écrase un fichier : les plans sont vérifiés avant de commencer
//! ([`check_plan`]) et les opérations elles-mêmes échouent si la destination existe
//! (atomique sous Windows : `MoveFileExW` sans `MOVEFILE_REPLACE_EXISTING`, `CopyFileW`
//! avec `bFailIfExists`).

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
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

/// Clé de comparaison d'un chemin : Windows ne distingue pas « Film.mkv » de « film.MKV ».
pub fn path_key(p: &Path) -> String {
    let s = p.to_string_lossy();
    if cfg!(windows) {
        s.replace('/', "\\").to_lowercase()
    } else {
        s.into_owned()
    }
}

/// Vrai si `from` et `to` désignent le même fichier (renommage qui ne change que la casse).
fn same_path(from: &Path, to: &Path) -> bool {
    path_key(from) == path_key(to)
}

/// Vérifie, avant de toucher au moindre fichier, qu'un plan (vidéo + sous-titres) peut
/// s'exécuter sans rien écraser. `taken` contient les destinations déjà réservées dans le lot ;
/// celles du plan y sont ajoutées seulement s'il est valide.
pub fn check_plan(plan: &[(PathBuf, PathBuf)], taken: &mut HashSet<String>) -> std::result::Result<(), String> {
    let mut mine: Vec<String> = Vec::new();
    for (from, to) in plan {
        if from == to {
            continue;
        }
        let k = path_key(to);
        if taken.contains(&k) || mine.contains(&k) {
            return Err(format!("un autre fichier du lot aurait le même nom : {}", to.display()));
        }
        if to.exists() && !same_path(from, to) {
            return Err(format!("la destination existe déjà : {}", to.display()));
        }
        mine.push(k);
    }
    taken.extend(mine);
    Ok(())
}

fn exists_error(to: &Path) -> anyhow::Error {
    anyhow::anyhow!("la destination existe déjà, rien n'a été écrasé : {}", to.display())
}

/// Opérations qui échouent si la destination existe, sans fenêtre entre la vérification
/// et l'écriture.
#[cfg(windows)]
mod noreplace {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Storage::FileSystem::{CopyFileW, MoveFileExW, MOVEFILE_COPY_ALLOWED, MOVEFILE_WRITE_THROUGH};

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    /// Déplace (y compris vers un autre disque) sans `MOVEFILE_REPLACE_EXISTING`.
    pub fn move_file(from: &Path, to: &Path) -> io::Result<()> {
        let (f, t) = (wide(from), wide(to));
        let ok = unsafe { MoveFileExW(f.as_ptr(), t.as_ptr(), MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH) };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    pub fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
        let (f, t) = (wide(from), wide(to));
        let ok = unsafe { CopyFileW(f.as_ptr(), t.as_ptr(), 1) };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }
}

#[cfg(not(windows))]
mod noreplace {
    use std::fs;
    use std::io;
    use std::path::Path;

    pub fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
        let mut src = fs::File::open(from)?;
        // create_new : échoue si le fichier existe (atomique)
        let mut dst = fs::OpenOptions::new().write(true).create_new(true).open(to)?;
        io::copy(&mut src, &mut dst)?;
        dst.set_permissions(src.metadata()?.permissions())?;
        Ok(())
    }

    pub fn move_file(from: &Path, to: &Path) -> io::Result<()> {
        if to.exists() && super::path_key(from) != super::path_key(to) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        match fs::rename(from, to) {
            Ok(()) => Ok(()),
            // disque différent : copie puis suppression
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices || e.raw_os_error() == Some(18) => {
                copy_file(from, to)?;
                fs::remove_file(from)
            }
            Err(e) => Err(e),
        }
    }
}

/// Exécute une action sans jamais écraser un fichier existant.
pub fn apply(action: Action, from: &Path, to: &Path) -> Result<()> {
    if action == Action::Test {
        return Ok(());
    }
    if to.exists() && !(action == Action::Move && same_path(from, to)) {
        return Err(exists_error(to));
    }
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    let res = match action {
        Action::Test => Ok(()),
        Action::Move => noreplace::move_file(from, to),
        Action::Copy => noreplace::copy_file(from, to),
        Action::Hardlink => fs::hard_link(from, to),
    };
    match res {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(exists_error(to)),
        r => Ok(r?),
    }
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
                } else if e.from.exists() && !same_path(&e.from, &e.to) {
                    log.push(format!("l'original existe déjà, ignoré : {}", e.from.display()));
                } else {
                    if let Some(dir) = e.from.parent() {
                        fs::create_dir_all(dir)?;
                    }
                    if let Err(err) = noreplace::move_file(&e.to, &e.from) {
                        log.push(format!("[erreur] {} : {err}", e.to.display()));
                        continue;
                    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("medianame-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn never_overwrites() {
        let d = tmp("overwrite");
        let (a, b) = (d.join("a.mkv"), d.join("b.mkv"));
        fs::write(&a, "A").unwrap();
        fs::write(&b, "B").unwrap();
        for action in [Action::Move, Action::Copy, Action::Hardlink] {
            assert!(apply(action, &a, &b).is_err(), "{action:?}");
        }
        // même en contournant la vérification préalable, l'opération système refuse
        assert!(noreplace::move_file(&a, &b).is_err());
        assert!(noreplace::copy_file(&a, &b).is_err());
        assert_eq!(fs::read_to_string(&b).unwrap(), "B");
        assert_eq!(fs::read_to_string(&a).unwrap(), "A");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn moves_and_copies() {
        let d = tmp("move");
        let a = d.join("a.mkv");
        fs::write(&a, "A").unwrap();
        let c = d.join("sub").join("c.mkv");
        apply(Action::Copy, &a, &c).unwrap();
        let m = d.join("m.mkv");
        apply(Action::Move, &a, &m).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read_to_string(&m).unwrap(), "A");
        assert_eq!(fs::read_to_string(&c).unwrap(), "A");
        fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn case_only_rename() {
        let d = tmp("case");
        let a = d.join("film.mkv");
        fs::write(&a, "A").unwrap();
        let b = d.join("Film.mkv");
        let mut taken = HashSet::new();
        check_plan(&[(a.clone(), b.clone())], &mut taken).unwrap();
        apply(Action::Move, &a, &b).unwrap();
        let names: Vec<_> = fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("Film.mkv")]);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn plan_conflicts() {
        let d = tmp("plan");
        let (a, b) = (d.join("a.mkv"), d.join("b.mkv"));
        fs::write(&a, "A").unwrap();
        fs::write(&b, "B").unwrap();
        let mut taken = HashSet::new();
        // destination existante
        assert!(check_plan(&[(a.clone(), b.clone())], &mut taken).is_err());
        // deux fichiers du lot vers le même nom (casse différente sous Windows)
        let t1 = d.join("Same.mkv");
        let t2 = if cfg!(windows) { d.join("same.MKV") } else { d.join("Same.mkv") };
        check_plan(&[(a.clone(), t1)], &mut taken).unwrap();
        assert!(check_plan(&[(b.clone(), t2)], &mut taken).is_err());
        // un plan refusé ne réserve rien
        let mut taken = HashSet::new();
        assert!(check_plan(&[(a.clone(), d.join("x.mkv")), (b.clone(), d.join("a.mkv"))], &mut taken).is_err());
        assert!(taken.is_empty());
        fs::remove_dir_all(&d).unwrap();
    }
}

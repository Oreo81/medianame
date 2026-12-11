//! Entrée « Renommer avec medianame » dans le menu clic droit de l'Explorateur Windows.
//!
//! Écrite dans HKCU\Software\Classes (pas besoin de droits administrateur) pour les vidéos,
//! les dossiers et le fond d'un dossier ouvert. Sous Windows 11, elle apparaît dans
//! « Afficher d'autres options » (Maj+F10), comme pour la plupart des logiciels classiques.

use crate::engine::VIDEO_EXT;
use anyhow::Result;
use std::path::Path;

pub const MENU_TEXT: &str = "Renommer avec medianame";
const VERB: &str = "medianame";

/// Clés (sous HKCU\Software\Classes) et argument passé au programme.
fn targets() -> Vec<(String, &'static str)> {
    let mut v: Vec<(String, &'static str)> = VIDEO_EXT
        .iter()
        .map(|e| (format!(r"Software\Classes\SystemFileAssociations\.{e}\shell\{VERB}"), "%1"))
        .collect();
    v.push((format!(r"Software\Classes\Directory\shell\{VERB}"), "%1"));
    v.push((format!(r"Software\Classes\Directory\Background\shell\{VERB}"), "%V"));
    v
}

#[cfg(windows)]
pub fn register(exe: &Path) -> Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let exe = exe.display().to_string();
    for (key, arg) in targets() {
        let (k, _) = hkcu.create_subkey(&key)?;
        k.set_value("", &MENU_TEXT)?;
        k.set_value("Icon", &format!("\"{exe}\",0"))?;
        // une seule commande pour toute la sélection au-delà de 15 fichiers
        k.set_value("MultiSelectModel", &"Player")?;
        let (c, _) = k.create_subkey("command")?;
        c.set_value("", &format!("\"{exe}\" \"{arg}\""))?;
    }
    Ok(())
}

#[cfg(windows)]
pub fn unregister() -> Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    for (key, _) in targets() {
        match hkcu.delete_subkey_all(&key) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(())
}

/// Vrai si l'entrée est installée et pointe vers `exe`.
#[cfg(windows)]
pub fn is_registered(exe: &Path) -> bool {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    hkcu.open_subkey_with_flags(format!(r"Software\Classes\Directory\shell\{VERB}\command"), KEY_READ)
        .and_then(|k| k.get_value::<String, _>(""))
        .is_ok_and(|cmd| cmd.to_lowercase().contains(&exe.display().to_string().to_lowercase()))
}

#[cfg(not(windows))]
pub fn register(_exe: &Path) -> Result<()> {
    anyhow::bail!("menu clic droit : Windows uniquement")
}
#[cfg(not(windows))]
pub fn unregister() -> Result<()> {
    Ok(())
}
#[cfg(not(windows))]
pub fn is_registered(_exe: &Path) -> bool {
    false
}

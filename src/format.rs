//! Modèles de nommage du type `{n} - {s00e00} - {t}`.
//!
//! Version simplifiée des « format expressions » de FileBot : uniquement des variables, pas de Groovy.
//! `/` (ou `\`) dans le modèle crée des sous-dossiers.

use anyhow::{bail, Result};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub type Bindings = BTreeMap<&'static str, String>;

pub const MOVIE_VARS: &str = "n (titre), y (année), ny, id (TMDb), voix, qualite, langues, db";
pub const EPISODE_VARS: &str =
    "n (série), y, ny, s, e, s00, e00, s00e00, sxe, t (titre de l'épisode), d (date), id, voix, qualite, langues, db";

/// Aide : (variable, description, films ?, épisodes ?)
pub const VARIABLES: &[(&str, &str, bool, bool)] = &[
    ("n", "Titre du film ou nom de la série (dans la langue choisie)", true, true),
    ("y", "Année de sortie (film) ou de début (série)", true, true),
    ("ny", "Titre et année : « Titre (Année) »", true, true),
    ("id", "Identifiant dans la base (TMDb ou TVmaze), ex. pour [tmdbid-{id}]", true, true),
    ("voix", "Version audio : MULTi, VF, VOSTFR ou VO (vide si inconnue)", true, true),
    ("qualite", "Résolution : 2160p, 1080p, 720p, 576p, 480p (alias {vf})", true, true),
    ("langues", "Langues des pistes audio, ex. FR+EN", true, true),
    ("db", "Base utilisée : TMDb ou TVmaze", true, true),
    ("s", "Numéro de saison : 1", false, true),
    ("e", "Numéro d'épisode : 3 (3-4 pour un double épisode)", false, true),
    ("s00", "Saison sur 2 chiffres : 01", false, true),
    ("e00", "Épisode sur 2 chiffres : 03", false, true),
    ("s00e00", "Format standard : S01E03 (S01E03-E04)", false, true),
    ("sxe", "Format court : 1x03", false, true),
    ("t", "Titre de l'épisode", false, true),
    ("d", "Date de diffusion : 2008-02-10", false, true),
];

fn render_segment(seg: &str, b: &Bindings) -> Result<String> {
    let mut out = String::new();
    let mut rest = seg;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(j) = after.find('}') else { bail!("accolade non fermée dans « {seg} »") };
        let key = after[..j].trim();
        match b.get(key) {
            Some(v) => out.push_str(v),
            None => bail!("variable inconnue {{{key}}}"),
        }
        rest = &after[j + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Rend un nom de fichier/dossier valide sous Windows.
pub fn sanitize(seg: &str) -> String {
    let s = seg.replace(": ", " - ").replace(':', "-");
    let s: String = s
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | '"' | '|' | '?' | '*' | '/' | '\\') && !c.is_control())
        .collect();
    let s = s.replace("()", "").replace("[]", "");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.trim_matches(|c: char| c == ' ' || c == '-' || c == '.').to_string()
}

pub fn render(template: &str, b: &Bindings) -> Result<PathBuf> {
    let mut p = PathBuf::new();
    for seg in template.split(['/', '\\']) {
        let s = sanitize(&render_segment(seg, b)?);
        if !s.is_empty() {
            p.push(s);
        }
    }
    if p.as_os_str().is_empty() {
        bail!("le modèle « {template} » donne un nom vide");
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_folders() {
        let mut b = Bindings::new();
        b.insert("n", "Star Wars: Episode IV".into());
        b.insert("y", "".into());
        b.insert("s", "1".into());
        let p = render("{n}/Saison {s}/{n} ({y})", &b).unwrap();
        assert_eq!(p, PathBuf::from("Star Wars - Episode IV/Saison 1/Star Wars - Episode IV"));
        assert!(render("{zzz}", &b).is_err());
    }
}

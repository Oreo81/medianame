//! Réglages enregistrés dans %APPDATA%\medianame\config.json (clé TMDb, modèles…).

use crate::providers::SeriesDb;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const DEFAULT_MOVIE_FORMAT: &str = "{n} ({y}) [tmdbid-{id}] {voix} {qualite}";
/// ancien modèle par défaut, remplacé automatiquement
const OLD_DEFAULT_MOVIE_FORMAT: &str = "{ny}";
pub const DEFAULT_SERIES_FORMAT: &str = "{n} - {s00e00} - {t}";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub tmdb_key: String,
    pub lang: String,
    pub movie_format: String,
    pub series_format: String,
    pub output: Option<PathBuf>,
    /// None = TMDb si une clé est disponible, sinon TVmaze
    pub db: Option<SeriesDb>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            tmdb_key: String::new(),
            lang: "fr-FR".into(),
            movie_format: DEFAULT_MOVIE_FORMAT.into(),
            series_format: DEFAULT_SERIES_FORMAT.into(),
            output: None,
            db: None,
        }
    }
}

pub fn path() -> Result<PathBuf> {
    Ok(dirs::data_dir().context("dossier AppData introuvable")?.join("medianame").join("config.json"))
}

impl Config {
    pub fn load() -> Self {
        path()
            .ok()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<Config>(&s).ok())
            .map(|mut c| {
                if c.movie_format == OLD_DEFAULT_MOVIE_FORMAT {
                    c.movie_format = DEFAULT_MOVIE_FORMAT.into();
                }
                c
            })
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let p = path()?;
        std::fs::create_dir_all(p.parent().unwrap())?;
        std::fs::write(p, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    /// Clé enregistrée, sinon variable d'environnement TMDB_API_KEY.
    pub fn effective_key(&self) -> Option<String> {
        let k = self.tmdb_key.trim();
        if !k.is_empty() {
            return Some(k.to_string());
        }
        std::env::var("TMDB_API_KEY").ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty())
    }

    pub fn effective_db(&self) -> SeriesDb {
        self.db.unwrap_or(if self.effective_key().is_some() { SeriesDb::Tmdb } else { SeriesDb::Tvmaze })
    }
}

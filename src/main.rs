//! medianame (ligne de commande). L'interface graphique est `medianame-gui.exe`.

use anyhow::Result;
use clap::{Parser, Subcommand};
use medianame::config::Config;
use medianame::engine::{self, Mode, Options};
use medianame::format;
use medianame::providers::{Catalog, SeriesDb};
use medianame::rename::{self, Action};
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "medianame", version, about = "Renomme films et séries d'après TMDb / TVmaze")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Renomme des fichiers ou des dossiers entiers (simulation par défaut)
    Rename {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// test = simulation ; move / copy / hardlink = exécution réelle
        #[arg(long, short, value_enum, default_value_t = Action::Test)]
        action: Action,
        #[arg(long, value_enum, default_value_t = Mode::Auto)]
        mode: Mode,
        /// Base pour les séries (par défaut : TMDb si une clé est disponible, sinon TVmaze)
        #[arg(long, value_enum)]
        db: Option<SeriesDb>,
        /// Langue des titres (TMDb uniquement ; TVmaze est en anglais)
        #[arg(long)]
        lang: Option<String>,
        #[arg(long, help = format!("Modèle pour les films. Variables : {}", format::MOVIE_VARS))]
        movie_format: Option<String>,
        #[arg(long, help = format!("Modèle pour les épisodes. Variables : {}", format::EPISODE_VARS))]
        series_format: Option<String>,
        /// Dossier de destination (par défaut : le dossier du fichier)
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// Similarité minimale (0 à 1) entre le nom détecté et le résultat de la base
        #[arg(long, default_value_t = 0.6)]
        min_score: f32,
    },
    /// Montre ce que medianame comprend des noms de fichiers, sans connexion
    Parse {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        #[arg(long, value_enum, default_value_t = Mode::Auto)]
        mode: Mode,
    },
    /// Annule le dernier lot de renommages
    Revert,
    /// Affiche l'historique des renommages
    History,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Revert => {
            for line in rename::revert_last()? {
                println!("{line}");
            }
            Ok(())
        }
        Cmd::History => rename::show_history(),
        Cmd::Parse { paths, mode } => {
            for f in engine::collect(&paths) {
                match engine::detect(&f, mode) {
                    Some(d) => println!("{}\n    {:?}", f.display(), d),
                    None => println!("{}\n    (non reconnu)", f.display()),
                }
            }
            Ok(())
        }
        Cmd::Rename { paths, action, mode, db, lang, movie_format, series_format, output, min_score } => {
            // les réglages de l'interface servent de valeurs par défaut
            let cfg = Config::load();
            let db = db.unwrap_or(cfg.effective_db());
            let mut cat = Catalog::new(cfg.effective_key(), lang.unwrap_or(cfg.lang.clone()), db)?;
            let opts = Options {
                mode,
                movie_format: movie_format.unwrap_or(cfg.movie_format.clone()),
                series_format: series_format.unwrap_or(cfg.series_format.clone()),
                output: output.or(cfg.output.clone()),
                min_score,
            };
            let batch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();

            let files = engine::collect(&paths);
            if files.is_empty() {
                println!("aucune vidéo trouvée");
                return Ok(());
            }
            let mut targets = HashSet::new();
            let mut done = Vec::new();
            let (mut ok, mut skipped) = (0, 0);

            for f in files {
                let label = f.file_name().unwrap_or_default().to_string_lossy().to_string();
                let plan = match engine::plan_file(&mut cat, &f, &opts) {
                    Ok(p) => p,
                    Err(why) => {
                        println!("[ignoré] {label} : {why}");
                        skipped += 1;
                        continue;
                    }
                };
                for (from, to) in plan {
                    let from_name = from.file_name().unwrap_or_default().to_string_lossy().to_string();
                    if from == to {
                        println!("[inchangé] {from_name}");
                        continue;
                    }
                    if to.exists() || !targets.insert(to.clone()) {
                        println!("[ignoré] {from_name} : la destination existe déjà ({})", to.display());
                        skipped += 1;
                        continue;
                    }
                    match rename::apply(action, &from, &to) {
                        Ok(()) => {
                            println!("[{action:?}] {from_name}\n      -> {}", to.display());
                            done.push((from, to));
                            ok += 1;
                        }
                        Err(e) => {
                            println!("[erreur] {from_name} : {e:#}");
                            skipped += 1;
                        }
                    }
                }
            }
            rename::record(batch, action, &done)?;
            println!("\n{ok} fichier(s) traité(s), {skipped} ignoré(s).");
            if action == Action::Test && ok > 0 {
                println!("C'était une simulation. Relance avec --action move pour appliquer.");
            }
            Ok(())
        }
    }
}

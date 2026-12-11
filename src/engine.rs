//! Le moteur commun à la ligne de commande et à l'interface :
//! fichier -> détection -> recherche dans la base -> nouveau chemin (+ sous-titres).

use crate::format::{self, Bindings};
use crate::providers::Catalog;
use crate::{mediainfo, release, similarity, sxe};
use anyhow::Result;
use std::path::{Path, PathBuf};

pub const VIDEO_EXT: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "mpg", "mpeg", "ts", "m2ts", "webm", "flv", "ogm", "divx", "vob",
];
const SIDECAR_EXT: &[&str] = &["srt", "sub", "idx", "ass", "ssa", "vtt", "sup"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Épisode si un motif S01E02 / 1x02 est trouvé, film sinon
    Auto,
    Movie,
    /// Force les séries et accepte aussi les numéros seuls (« - 1071 », « ep 5 »)
    Tv,
}

pub struct Options {
    pub mode: Mode,
    pub movie_format: String,
    pub series_format: String,
    pub output: Option<PathBuf>,
    pub min_score: f32,
}

/// Liste de (ancien chemin, nouveau chemin) : la vidéo d'abord, puis ses sous-titres.
pub type Plan = Vec<(PathBuf, PathBuf)>;

#[derive(Debug)]
pub enum Detected {
    Episode { query: String, year: Option<i32>, eps: Vec<sxe::SxE> },
    Movie { query: String, year: Option<i32> },
}

pub fn is_video(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO_EXT.contains(&e.to_ascii_lowercase().as_str()))
}

/// Vidéos des chemins donnés (dossiers parcourus récursivement, « sample » exclus).
pub fn collect(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in paths {
        if p.is_dir() {
            for e in walkdir::WalkDir::new(p).into_iter().filter_map(|e| e.ok()) {
                let f = e.path();
                let sample = f.to_string_lossy().to_lowercase().contains("sample");
                if e.file_type().is_file() && is_video(f) && !sample {
                    out.push(f.to_path_buf());
                }
            }
        } else if is_video(p) {
            out.push(p.clone());
        }
    }
    out.sort();
    out.dedup();
    out
}

fn name_of(p: Option<&Path>) -> Option<String> {
    Some(p?.file_name()?.to_string_lossy().to_string())
}

/// Nom de la série d'après les dossiers, en sautant un éventuel dossier « Saison N ».
fn series_from_folders(file: &Path) -> Option<release::Cleaned> {
    let mut dir = file.parent()?;
    let mut name = name_of(Some(dir))?;
    if sxe::season_folder(&name).is_some() || sxe::match_str(&name, false).is_some_and(|(_, pos)| pos == 0) {
        dir = dir.parent()?;
        name = name_of(Some(dir))?;
    }
    let c = release::clean(&name);
    (!c.name.is_empty()).then_some(c)
}

pub fn detect(path: &Path, mode: Mode) -> Option<Detected> {
    if mode != Mode::Movie {
        // un fichier rangé dans « Season 2 » / « Saison 2 » est forcément un épisode
        let in_season_folder = name_of(path.parent()).is_some_and(|n| sxe::season_folder(&n).is_some());
        if let Some(m) = sxe::match_path(path, mode == Mode::Tv || in_season_folder) {
            let from_head = m.head.map(|h| release::clean(&h)).filter(|c| !c.name.is_empty());
            let c = from_head.or_else(|| series_from_folders(path))?;
            return Some(Detected::Episode { query: c.name, year: c.year, eps: m.episodes });
        }
        if mode == Mode::Tv {
            return None;
        }
    }
    let stem = path.file_stem()?.to_string_lossy().to_string();
    let mut c = release::clean(&stem);
    if c.name.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
        c = release::clean(&name_of(path.parent())?);
    }
    (!c.name.is_empty()).then_some(Detected::Movie { query: c.name, year: c.year })
}

fn score(query: &str, qyear: Option<i32>, names: &[&str], year: Option<i32>) -> f32 {
    let base = names
        .iter()
        .map(|n| similarity::name_similarity(query, n))
        .fold(0.0, f32::max);
    let bonus = match (qyear, year) {
        (Some(a), Some(b)) if a == b => 0.1,
        (Some(a), Some(b)) if (a - b).abs() > 1 => -0.1,
        _ => 0.0,
    };
    base + bonus
}

/// Le meilleur candidat ; à score égal, l'ordre de la base (popularité) l'emporte.
fn best<T>(items: Vec<T>, f: impl Fn(&T) -> f32) -> Option<(T, f32)> {
    let mut best: Option<(T, f32)> = None;
    for it in items {
        let s = f(&it);
        if best.as_ref().is_none_or(|(_, b)| s > *b) {
            best = Some((it, s));
        }
    }
    best
}

fn ny(name: &str, year: Option<i32>) -> String {
    match year {
        Some(y) => format!("{name} ({y})"),
        None => name.to_string(),
    }
}

/// Chemin relatif proposé (sans extension), ou la raison du refus.
fn resolve(cat: &mut Catalog, det: &Detected, o: &Options, extra: &Bindings) -> Result<std::result::Result<PathBuf, String>> {
    let mut b = extra.clone();
    match det {
        Detected::Movie { query, year } => {
            let list = cat.search_movie(query, *year)?;
            let Some((m, sc)) = best(list, |m| {
                let mut names = vec![m.title.as_str()];
                names.extend(m.original_title.as_deref());
                score(query, *year, &names, m.year)
            }) else {
                return Ok(Err(format!("aucun film trouvé pour « {query} »")));
            };
            if sc < o.min_score {
                return Ok(Err(format!("meilleur résultat trop éloigné : « {} » (score {sc:.2})", m.title)));
            }
            b.insert("n", m.title.clone());
            b.insert("y", m.year.map(|y| y.to_string()).unwrap_or_default());
            b.insert("ny", ny(&m.title, m.year));
            b.insert("id", m.id.to_string());
            b.insert("db", "TMDb".into());
            Ok(Ok(format::render(&o.movie_format, &b)?))
        }
        Detected::Episode { query, year, eps } => {
            let list = cat.search_series(query)?;
            let Some((show, sc)) = best(list, |s| {
                let mut names = vec![s.name.as_str()];
                names.extend(s.original_name.as_deref());
                score(query, *year, &names, s.year)
            }) else {
                return Ok(Err(format!("aucune série trouvée pour « {query} »")));
            };
            if sc < o.min_score {
                return Ok(Err(format!("meilleur résultat trop éloigné : « {} » (score {sc:.2})", show.name)));
            }
            let mut found = Vec::new();
            for x in eps {
                match cat.find_episode(&show, x.season, x.episode)? {
                    Some(e) => found.push(e),
                    None => {
                        let what = match x.season {
                            Some(s) => format!("S{s:02}E{:02}", x.episode),
                            None => format!("épisode {}", x.episode),
                        };
                        return Ok(Err(format!("{what} introuvable dans « {} »", show.name)));
                    }
                }
            }
            let first = &found[0];
            let es: Vec<String> = found.iter().map(|e| format!("{:02}", e.number)).collect();
            let mut titles: Vec<&str> = Vec::new();
            for e in &found {
                if !titles.contains(&e.title.as_str()) {
                    titles.push(&e.title);
                }
            }
            b.insert("n", show.name.clone());
            b.insert("y", show.year.map(|y| y.to_string()).unwrap_or_default());
            b.insert("ny", ny(&show.name, show.year));
            b.insert("s", first.season.to_string());
            b.insert("s00", format!("{:02}", first.season));
            b.insert("e", found.iter().map(|e| e.number.to_string()).collect::<Vec<_>>().join("-"));
            b.insert("e00", es.join("-"));
            b.insert(
                "s00e00",
                format!("S{:02}", first.season) + &es.iter().map(|e| format!("E{e}")).collect::<Vec<_>>().join("-"),
            );
            b.insert("sxe", found.iter().map(|e| format!("{}x{:02}", e.season, e.number)).collect::<Vec<_>>().join("-"));
            b.insert("t", titles.join(" & "));
            b.insert("d", first.airdate.clone().unwrap_or_default());
            b.insert("id", show.id.to_string());
            b.insert("db", cat.series_db.label().into());
            Ok(Ok(format::render(&o.series_format, &b)?))
        }
    }
}

/// Sous-titres à côté de la vidéo : « Film.srt », « Film.fr.srt », « Film.forced.fr.srt »…
fn sidecars(video: &Path) -> Vec<(PathBuf, String)> {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem()) else { return vec![] };
    let stem = stem.to_string_lossy().to_string();
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file() && p != video)
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().to_string();
            let ext = p.extension()?.to_string_lossy().to_ascii_lowercase();
            let suffix = name.strip_prefix(&stem)?.to_string();
            (SIDECAR_EXT.contains(&ext.as_str()) && suffix.starts_with('.')).then_some((p, suffix))
        })
        .collect()
}

/// Langue d'un sous-titre externe d'après son suffixe : « .fr.srt », « .forced.fre.srt »…
fn sidecar_lang(suffix: &str) -> Option<String> {
    suffix
        .split('.')
        .filter(|t| (2..=3).contains(&t.len()))
        .filter_map(mediainfo::norm_lang)
        .find(|l| l.len() == 2)
}

/// Variables tirées du fichier lui-même : {voix}, {qualite} (alias {vf}), {langues}.
fn media_bindings(f: &Path, subs: &[(PathBuf, String)]) -> Bindings {
    let info = mediainfo::probe(f);
    let name = f.file_name().unwrap_or_default().to_string_lossy().to_string();
    let sub_langs: Vec<String> = subs.iter().filter_map(|(_, s)| sidecar_lang(s)).collect();
    let q = mediainfo::qualite(&name, &info);
    let mut b = Bindings::new();
    b.insert("voix", mediainfo::voix(&name, &info, &sub_langs));
    b.insert("qualite", q.clone());
    b.insert("vf", q);
    b.insert("langues", info.audio.iter().map(|l| l.to_uppercase()).collect::<Vec<_>>().join("+"));
    b
}

/// Valeurs d'exemple pour l'aide et l'aperçu des modèles.
pub fn sample_bindings(episode: bool) -> Bindings {
    let mut b = Bindings::new();
    let common = [("voix", "MULTi"), ("qualite", "1080p"), ("vf", "1080p"), ("langues", "FR+EN")];
    for (k, v) in common {
        b.insert(k, v.into());
    }
    if episode {
        for (k, v) in [
            ("n", "Breaking Bad"), ("y", "2008"), ("ny", "Breaking Bad (2008)"), ("s", "1"), ("e", "3"),
            ("s00", "01"), ("e00", "03"), ("s00e00", "S01E03"), ("sxe", "1x03"),
            ("t", "Le Dilemme"), ("d", "2008-02-10"), ("id", "1396"), ("db", "TMDb"),
        ] {
            b.insert(k, v.into());
        }
    } else {
        for (k, v) in [("n", "Inception"), ("y", "2010"), ("ny", "Inception (2010)"), ("id", "27205"), ("db", "TMDb")] {
            b.insert(k, v.into());
        }
    }
    b
}

/// Calcule le renommage d'une vidéo. `Err` contient un message lisible.
pub fn plan_file(cat: &mut Catalog, f: &Path, o: &Options) -> std::result::Result<Plan, String> {
    let det = detect(f, o.mode).ok_or("non reconnu")?;
    let subs = sidecars(f);
    let extra = media_bindings(f, &subs);
    let rel = match resolve(cat, &det, o, &extra) {
        Ok(Ok(p)) => p,
        Ok(Err(why)) => return Err(why),
        Err(e) => return Err(format!("{e:#}")),
    };
    let root = o.output.clone().unwrap_or_else(|| f.parent().unwrap_or(Path::new(".")).to_path_buf());
    let base = rel.file_name().unwrap_or_default().to_string_lossy().to_string();
    let new_stem = root.join(&rel);
    let ext = f.extension().unwrap_or_default().to_string_lossy().to_string();

    let mut plan = vec![(f.to_path_buf(), new_stem.with_file_name(format!("{base}.{ext}")))];
    for (sub, suffix) in subs {
        plan.push((sub, new_stem.with_file_name(format!("{base}{suffix}"))));
    }
    Ok(plan)
}

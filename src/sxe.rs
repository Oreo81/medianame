//! Détection saison/épisode dans un nom de fichier.
//!
//! Porté depuis `net.filebot.similarity.SeasonEpisodeMatcher` (FileBot, GPL v2, 2016).
//! Les motifs sont essayés dans l'ordre ; le premier qui trouve quelque chose gagne.

use fancy_regex::{Captures, Regex};
use std::path::Path;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SxE {
    /// `None` = numéro d'épisode seul (numérotation absolue, fréquente pour les animes).
    pub season: Option<u32>,
    pub episode: u32,
}

#[derive(Clone, Copy)]
enum Kind {
    SeasonEpisodeWords,
    S00E00Seq,
    S00E00,
    SxEList,
    SxE,
    Ep0,
    Num101,
}

struct Pat {
    kind: Kind,
    re: Regex,
    sanity: bool,
}

fn build(src: &str) -> Regex {
    let src = src
        .replace("%A%", r"[\p{L}\p{N}]")
        .replace("%N%", r"[^\p{L}\p{N}]");
    Regex::new(&src).unwrap_or_else(|e| panic!("motif invalide {src}: {e}"))
}

static STRICT: LazyLock<Vec<Pat>> = LazyLock::new(|| {
    vec![
        // Season 01 Episode 02
        Pat { kind: Kind::SeasonEpisodeWords, sanity: false, re: build(r"(?<!%A%)(?i:season|series|saison)%N%{0,3}(\d{1,4})%N%{0,3}(?i:episode|[ée]pisode)%N%{0,3}(\d{1,4})(?!\d)") },
        // S01E01-E05
        Pat { kind: Kind::S00E00Seq, sanity: false, re: build(r"(?<![\p{L}\p{N}-])[Ss](\d{1,2}|\d{4})[Ee](\d{2,3})-[Ee](\d{2,3})(?![\p{L}\p{N}-])") },
        // S01E01, s01.e02, S01E01E02, S01E01-02 ...
        Pat { kind: Kind::S00E00, sanity: false, re: build(r"(?<!\d)[Ss](\d{1,2}|\d{4})%N%{0,3}(?i:ep|e|p)(((?<=[^._ ])[Ee]?[Pp]?\d{1,3}(\D|$))+)") },
        // 1x01-1x02
        Pat { kind: Kind::SxEList, sanity: true, re: build(r"(?<!%A%)(\d{1,2}x\d{2}([-._ ]\d{1,2}x\d{2})+)(?!\d)") },
        // 1x01, 10x01, 1x01-02
        Pat { kind: Kind::SxE, sanity: true, re: build(r"(?<!%A%)(\d{1,2})[xe](((?<=[^._ ])\d{2,3}(\D|$))+)") },
    ]
});

static LENIENT_EXTRA: LazyLock<Vec<Pat>> = LazyLock::new(|| {
    vec![
        // ep1, ep.01, episode 5, part 2
        Pat { kind: Kind::Ep0, sanity: true, re: build(r"(?<!%A%)(?i:e|ep|episode|p|part)%N%{0,3}(\d{1,3})(?!\d)") },
        // 01, 102, 1003 isolés
        Pat { kind: Kind::Num101, sanity: true, re: build(r"(?<!%A%)([0-2]?\d?)(\d{2})(\d{2})?(?!%A%)") },
    ]
});

static SEASON_FOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:season|saison)[-._ ]?(\d{1,2})").unwrap());
static DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").unwrap());

fn ints(s: &str) -> Vec<u32> {
    DIGITS
        .find_iter(s)
        .filter_map(|m| m.ok()?.as_str().parse().ok())
        .collect()
}

fn num(c: &Captures, i: usize) -> Option<u32> {
    c.get(i).and_then(|m| m.as_str().parse().ok())
}

/// Filtre de cohérence (DEFAULT_SANITY de FileBot).
fn sane(x: &SxE) -> bool {
    match x.season {
        Some(s) => (s <= 50 && x.episode <= 50) || (1970..=2100).contains(&s),
        // FileBot s'arrête à 1000 ; certains animes (One Piece) dépassent
        None => x.episode > 0 && x.episode <= 9999,
    }
}

fn process(kind: Kind, c: &Captures) -> Vec<SxE> {
    match kind {
        Kind::SeasonEpisodeWords => vec![SxE { season: num(c, 1), episode: num(c, 2).unwrap_or(0) }],
        Kind::S00E00Seq => {
            let s = num(c, 1);
            let (a, b) = (num(c, 2).unwrap_or(0), num(c, 3).unwrap_or(0));
            (a..=b).map(|e| SxE { season: s, episode: e }).collect()
        }
        Kind::S00E00 | Kind::SxE => {
            let s = num(c, 1);
            ints(c.get(2).map_or("", |m| m.as_str()))
                .into_iter()
                .map(|e| SxE { season: s, episode: e })
                .collect()
        }
        Kind::SxEList => ints(c.get(0).map_or("", |m| m.as_str()))
            .chunks(2)
            .filter(|p| p.len() == 2)
            .map(|p| SxE { season: Some(p[0]), episode: p[1] })
            .collect(),
        Kind::Ep0 => vec![SxE { season: None, episode: num(c, 1).unwrap_or(0) }],
        Kind::Num101 => {
            let g1 = c.get(1).map_or("", |m| m.as_str());
            let g2 = c.get(2).map_or("", |m| m.as_str());
            let four_digits = g1.len() + g2.len() == 4 && c.get(3).is_none();
            match g1.parse::<u32>() {
                // "102" -> 1x02 ; "1071" (4 chiffres) est traité comme numéro absolu
                Ok(s) if s > 0 && !four_digits => {
                    let mut v = vec![SxE { season: Some(s), episode: g2.parse().unwrap_or(0) }];
                    if let Some(e3) = num(c, 3) {
                        v.push(SxE { season: Some(s), episode: e3 });
                    }
                    v
                }
                _ => vec![SxE { season: None, episode: format!("{g1}{g2}").parse().unwrap_or(0) }],
            }
        }
    }
}

/// Résultat : épisodes trouvés + position du motif dans le texte (pour isoler le nom de la série).
pub fn match_str(name: &str, lenient: bool) -> Option<(Vec<SxE>, usize)> {
    let extra: &[Pat] = if lenient { &LENIENT_EXTRA } else { &[] };
    for p in STRICT.iter().chain(extra) {
        if let Ok(Some(c)) = p.re.captures(name) {
            let mut v = process(p.kind, &c);
            if p.sanity {
                v.retain(sane);
            }
            if !v.is_empty() {
                return Some((v, c.get(0).unwrap().start()));
            }
        }
    }
    None
}

/// Numéro de saison si le nom est un dossier « Season 2 » / « Saison 02 ».
pub fn season_folder(name: &str) -> Option<u32> {
    SEASON_FOLDER.captures(name).ok().flatten().and_then(|c| num(&c, 1))
}

pub struct PathMatch {
    pub episodes: Vec<SxE>,
    /// Texte avant le motif, dans le nom du fichier (None si trouvé dans le dossier parent).
    pub head: Option<String>,
}

/// Cherche d'abord dans le nom du fichier, puis dans le dossier parent.
/// Complète la saison manquante avec un dossier « Season N » / « Saison N ».
pub fn match_path(path: &Path, lenient: bool) -> Option<PathMatch> {
    let stem = path.file_stem()?.to_string_lossy().to_string();
    let parent = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string());

    let (mut eps, head) = if let Some((v, pos)) = match_str(&stem, lenient) {
        (v, Some(stem[..pos].to_string()))
    } else if let Some((v, _)) = parent.as_deref().and_then(|p| match_str(p, false)) {
        (v, None)
    } else {
        return None;
    };

    if let Some(p) = &parent {
        if let Ok(Some(c)) = SEASON_FOLDER.captures(p) {
            let s = num(&c, 1);
            for x in eps.iter_mut().filter(|x| x.season.is_none()) {
                x.season = s;
            }
        }
    }
    Some(PathMatch { episodes: eps, head })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(s: &str) -> Vec<(Option<u32>, u32)> {
        match_str(s, false)
            .map(|(v, _)| v.iter().map(|x| (x.season, x.episode)).collect())
            .unwrap_or_default()
    }

    #[test]
    fn patterns() {
        assert_eq!(m("Breaking.Bad.S01E02.720p.mkv"), vec![(Some(1), 2)]);
        assert_eq!(m("Show.S02E01E02.HDTV"), vec![(Some(2), 1), (Some(2), 2)]);
        assert_eq!(m("Show S01E01-E03"), vec![(Some(1), 1), (Some(1), 2), (Some(1), 3)]);
        assert_eq!(m("Show - 3x07 - Title"), vec![(Some(3), 7)]);
        assert_eq!(m("Show Season 2 Episode 5"), vec![(Some(2), 5)]);
        assert_eq!(m("Le Bureau des Légendes Saison 1 Épisode 4"), vec![(Some(1), 4)]);
        assert!(m("Inception.2010.1080p.BluRay.x264").is_empty());
        assert!(m("Movie.DD5.1.H.264").is_empty());
    }

    #[test]
    fn head() {
        let (_, pos) = match_str("The.Office.US.S03E10.WEB", false).unwrap();
        assert_eq!(&"The.Office.US.S03E10.WEB"[..pos], "The.Office.US.");
    }

    #[test]
    fn lenient() {
        let (v, _) = match_str("[Grp] One Piece - 1071 [1080p]", true).unwrap();
        assert_eq!(v[0], SxE { season: None, episode: 1071 });
    }
}

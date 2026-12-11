//! Infos techniques d'une vidéo : langues audio / sous-titres et résolution.
//!
//! Lecture directe des en-têtes MKV et MP4 (sans MediaInfo ni ffprobe), avec repli sur les
//! tags du nom de fichier (MULTi, VOSTFR, FRENCH, 1080p…).

use fancy_regex::Regex;
use std::path::Path;
use std::sync::LazyLock;

#[derive(Debug, Default, Clone)]
pub struct MediaInfo {
    /// codes ISO 639-1 (« fr », « en »…), « und » retiré
    pub audio: Vec<String>,
    pub subs: Vec<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// « fre », « fra », « fr-FR », « French » -> « fr »
pub fn norm_lang(l: &str) -> Option<String> {
    let l = l.trim().to_ascii_lowercase();
    let base = l.split(['-', '_']).next().unwrap_or("");
    let code = match base {
        "" | "und" | "mul" | "zxx" | "mis" => return None,
        "fre" | "fra" | "fr" | "french" | "francais" | "français" => "fr",
        "eng" | "en" | "english" => "en",
        "ger" | "deu" | "de" => "de",
        "spa" | "es" => "es",
        "ita" | "it" => "it",
        "jpn" | "ja" => "ja",
        "kor" | "ko" => "ko",
        "chi" | "zho" | "zh" => "zh",
        "por" | "pt" => "pt",
        "rus" | "ru" => "ru",
        other => other,
    };
    Some(code.to_string())
}

fn push_unique(v: &mut Vec<String>, l: Option<String>) {
    if let Some(l) = l {
        if !v.contains(&l) {
            v.push(l);
        }
    }
}

fn probe_mkv(path: &Path) -> Option<MediaInfo> {
    use matroska::{Settings, Tracktype};
    let m = matroska::open(path).ok()?;
    let mut info = MediaInfo::default();
    for t in &m.tracks {
        let lang = t.language.as_ref().and_then(|l| norm_lang(&l.to_string()));
        match t.tracktype {
            Tracktype::Audio => push_unique(&mut info.audio, lang),
            Tracktype::Subtitle => push_unique(&mut info.subs, lang),
            Tracktype::Video => {
                if let Settings::Video(v) = &t.settings {
                    info.width = info.width.or(Some(v.pixel_width as u32));
                    info.height = info.height.or(Some(v.pixel_height as u32));
                }
            }
            _ => {}
        }
    }
    Some(info)
}

fn probe_mp4(path: &Path) -> Option<MediaInfo> {
    let f = std::fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    let r = mp4::Mp4Reader::read_header(std::io::BufReader::new(f), size).ok()?;
    let mut info = MediaInfo::default();
    for t in r.tracks().values() {
        let lang = norm_lang(t.language());
        match t.track_type() {
            Ok(mp4::TrackType::Audio) => push_unique(&mut info.audio, lang),
            Ok(mp4::TrackType::Subtitle) => push_unique(&mut info.subs, lang),
            Ok(mp4::TrackType::Video) => {
                if info.height.is_none() && t.height() > 0 {
                    info.width = Some(t.width() as u32);
                    info.height = Some(t.height() as u32);
                }
            }
            _ => {}
        }
    }
    Some(info)
}

/// Ne lit que les en-têtes ; un fichier illisible donne simplement une info vide.
pub fn probe(path: &Path) -> MediaInfo {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let r = match ext.as_str() {
        "mkv" | "webm" => probe_mkv(path),
        "mp4" | "m4v" | "mov" => probe_mp4(path),
        _ => None,
    };
    r.unwrap_or_default()
}

static TAG_MULTI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?<![\p{L}\p{N}])(?i:MULTI)(?![\p{L}\p{N}])").unwrap());
static TAG_VOSTFR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?<![\p{L}\p{N}])(?i:VOSTFR|SUBFRENCH|VOST)(?![\p{L}\p{N}])").unwrap());
static TAG_VF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?<![\p{L}\p{N}])(?:FRENCH|TRUEFRENCH|VFF|VFQ|VFI|VF2|VF|(?i:truefrench|vff|vfq|vfi))(?![\p{L}\p{N}])").unwrap()
});
static TAG_VO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?<![\p{L}\p{N}])(?:VO|VOF)(?![\p{L}\p{N}])").unwrap());
static TAG_RES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?<![\p{L}\p{N}])(2160p|4K|UHD|1080[pi]|720p|576p|480p)(?![\p{L}\p{N}])").unwrap());

/// Version de la piste audio : « MULTi », « VF », « VOSTFR », « VO » (vide si inconnu).
/// `sidecar_langs` : langues des sous-titres externes (Film.fr.srt…).
pub fn voix(file_name: &str, info: &MediaInfo, sidecar_langs: &[String]) -> String {
    let fr_subs = info.subs.iter().chain(sidecar_langs).any(|l| l == "fr");
    if !info.audio.is_empty() {
        let has_fr = info.audio.iter().any(|l| l == "fr");
        return match (has_fr, info.audio.len()) {
            (true, n) if n > 1 => "MULTi",
            (true, _) => "VF",
            (false, _) if fr_subs => "VOSTFR",
            _ => "VO",
        }
        .into();
    }
    // langues des pistes inconnues : on se fie au nom du fichier
    let tag = |re: &Regex| re.is_match(file_name).unwrap_or(false);
    if tag(&TAG_MULTI) {
        "MULTi"
    } else if tag(&TAG_VOSTFR) {
        "VOSTFR"
    } else if tag(&TAG_VF) {
        "VF"
    } else if tag(&TAG_VO) {
        "VO"
    } else if fr_subs {
        "VOSTFR"
    } else {
        ""
    }
    .into()
}

/// « 2160p », « 1080p », « 720p », « 576p », « 480p » (vide si inconnu).
pub fn qualite(file_name: &str, info: &MediaInfo) -> String {
    if let (Some(w), Some(h)) = (info.width, info.height) {
        // une image 1920x800 (format cinéma) reste du 1080p : on regarde aussi la largeur
        let h = h.max(w * 9 / 16);
        let q = if h >= 1500 {
            "2160p"
        } else if h >= 900 {
            "1080p"
        } else if h >= 650 {
            "720p"
        } else if h >= 540 {
            "576p"
        } else {
            "480p"
        };
        return q.into();
    }
    match TAG_RES.captures(file_name).ok().flatten() {
        Some(c) => {
            let t = c[1].to_ascii_lowercase();
            match t.as_str() {
                "4k" | "uhd" => "2160p".into(),
                "1080i" => "1080p".into(),
                _ => t,
            }
        }
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mi(audio: &[&str], subs: &[&str]) -> MediaInfo {
        MediaInfo {
            audio: audio.iter().map(|s| s.to_string()).collect(),
            subs: subs.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn voix_from_tracks() {
        assert_eq!(voix("x", &mi(&["fr", "en"], &[]), &[]), "MULTi");
        assert_eq!(voix("x", &mi(&["fr"], &[]), &[]), "VF");
        assert_eq!(voix("x", &mi(&["en"], &["fr"]), &[]), "VOSTFR");
        assert_eq!(voix("x", &mi(&["en"], &[]), &["fr".into()]), "VOSTFR");
        assert_eq!(voix("x", &mi(&["ja"], &["en"]), &[]), "VO");
    }

    #[test]
    fn voix_from_name() {
        let e = MediaInfo::default();
        assert_eq!(voix("Film.2010.MULTi.1080p", &e, &[]), "MULTi");
        assert_eq!(voix("Film.2010.VOSTFR.720p", &e, &[]), "VOSTFR");
        assert_eq!(voix("Film.2010.TRUEFRENCH.DVDRip", &e, &[]), "VF");
        assert_eq!(voix("The French Dispatch 2021", &e, &[]), "");
    }

    #[test]
    fn quality() {
        let mut i = MediaInfo::default();
        assert_eq!(qualite("Film.4K.HDR", &i), "2160p");
        assert_eq!(qualite("Film.1080i", &i), "1080p");
        assert_eq!(qualite("Film", &i), "");
        i.width = Some(1920);
        i.height = Some(800);
        assert_eq!(qualite("Film.720p", &i), "1080p");
    }
}

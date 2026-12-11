//! Nettoyage des noms de « release » (tags de source, codec, groupe…) et extraction de l'année.
//!
//! Les listes de motifs viennent de `net/filebot/media/ReleaseInfo.properties` (FileBot, GPL v2),
//! complétées par des tags récents et des tags de langue français.

use fancy_regex::Regex;
use std::sync::LazyLock;

const SOURCE: &str = r"CAMRip|CAM|PDVD|TS|TELESYNC|PTVD|PPV|PPVRip|Screener|SCR|DVDSCR|DVDSCREENER|BDSCR|R4|R5|R5LINE|R5.LINE|DVD|DVD5|DVD9|DVDRip|DVDR|TVRip|DSR|PDTV|SDTV|HDTV|HDTVRip|DVB|DVBRip|DTHRip|VODRip|VODR|BDRip|BRRip|BluRay|Blu.Ray|BD|BDR|BD25|BD50|3D.BluRay|3DBluRay|3DBD|Remux|BDRemux|BR.Scr|BR.Screener|HDDVD|HDRip|WorkPrint|VHS|VCD|TELECINE|WEBRip|WEB.Rip|WEBDL|WEB.DL|WEBCap|WEB.Cap|ithd|iTunesHD|Laserdisc|NetflixHD|VHSRip|LaserRip|URip|UnknownRip|MicroHD|WEB|UHD|AMZN|NF|DSNP|HMAX";
const TAGS: &str = r"Extended|Uncensored|Remastered|Unrated|Uncut|IMAX|(Director.?s|Theatrical|Ultimate|Final|Rogue|Collectors|Special).(Cut|Edition|Version)";
const S3D: &str = r"((H|HALF|F|FULL)[^\p{L}\p{N}]{0,2})?(SBS|TAB|OU)";
const FORMAT: &str = r"DivX|Xvid|AVC|(x|h)[.]?(264|265)|HEVC|3ivx|PGS|MP[E]?G[45]?|MP[34]|(FLAC|AAC|AC3|EAC3|DDP?)(.?[2457][.]?[01])?|[26]ch|(Multi.)?DTS(.HD)?(.MA)?|TrueHD|Atmos|[M0]?(480|576|720|1080|2160)[pi]|4K|HDR(10)?|10.?bit|(24|30|60)FPS|Hi10[P]?|CD\d+";
/// Tags de langue : sensibles à la casse (en majuscules dans les releases, pas dans les titres).
const LANG: &str = r"FRENCH|TRUEFRENCH|SUBFRENCH|VOSTFR|VFF|VFQ|VFI|VF2|VF|VOF|MULTI|MULTi";

static RELEASE: LazyLock<Regex> = LazyLock::new(|| {
    let src = format!(
        r"(?<![\p{{L}}\p{{N}}])(?:(?i:{SOURCE}|{TAGS}|{S3D}|{FORMAT})|{LANG})(?![\p{{L}}\p{{N}}])"
    );
    Regex::new(&src).unwrap()
});
static YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?<![\p{L}\p{N}])(19\d{2}|20\d{2})(?![\p{L}\p{N}])").unwrap());
static CHECKSUM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\(\[][0-9A-Fa-f]{8}[\]\)]").unwrap());
static BRACKETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\{[^}]*\}").unwrap());
static PARENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\([^)]*\)").unwrap());
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

#[derive(Debug, Clone, PartialEq)]
pub struct Cleaned {
    pub name: String,
    pub year: Option<i32>,
}

/// "Inception.2010.1080p.BluRay.x264-GRP" -> ("Inception", 2010)
pub fn clean(raw: &str) -> Cleaned {
    let s = CHECKSUM.replace_all(raw, "").to_string();
    let s = BRACKETS.replace_all(&s, " ").to_string();

    let mut cut = s.len();
    let mut year = None;

    // première année qui n'est pas au tout début (sinon « 1917 » ou « 2012 » seraient effacés)
    if let Ok(Some(m)) = YEAR.find(&s) {
        let m = if m.start() == 0 { YEAR.find_from_pos(&s, m.end()).ok().flatten() } else { Some(m) };
        if let Some(m) = m {
            year = m.as_str().parse().ok();
            // couper avant une éventuelle parenthèse ouvrante
            let before = s[..m.start()].trim_end_matches([' ', '.', '_']);
            cut = cut.min(before.strip_suffix(['(', '[']).map_or(m.start(), |b| b.len()));
        }
    }
    if let Ok(Some(m)) = RELEASE.find(&s) {
        if m.start() > 0 {
            cut = cut.min(m.start());
        }
    }

    let s = &s[..cut];
    let s = PARENS.replace_all(s, " ");
    let s = s.replace(['.', '_'], " ");
    let s = SPACES.replace_all(&s, " ").to_string();
    let name = s.trim().trim_end_matches(['-', '(', '[', ' ', ',']).trim().to_string();
    Cleaned { name, year }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> (String, Option<i32>) {
        let r = clean(s);
        (r.name, r.year)
    }

    #[test]
    fn movies() {
        assert_eq!(c("Inception.2010.1080p.BluRay.x264-GRP"), ("Inception".into(), Some(2010)));
        assert_eq!(c("The Matrix (1999) [1080p]"), ("The Matrix".into(), Some(1999)));
        assert_eq!(c("1917.2019.MULTi.2160p.UHD"), ("1917".into(), Some(2019)));
        assert_eq!(c("Le.Fabuleux.Destin.d.Amelie.Poulain.FRENCH.DVDRip"), ("Le Fabuleux Destin d Amelie Poulain".into(), None));
        assert_eq!(c("The French Dispatch 2021"), ("The French Dispatch".into(), Some(2021)));
    }

    #[test]
    fn series_head() {
        assert_eq!(c("Doctor.Who.2005."), ("Doctor Who".into(), Some(2005)));
        assert_eq!(c("[SubsPlease] Frieren - "), ("Frieren".into(), None));
    }
}

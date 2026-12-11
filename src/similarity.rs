//! Similarité de noms.
//!
//! Même approche que `net.filebot.similarity.NameSimilarityMetric` (FileBot, GPL v2) :
//! translittération en ASCII, normalisation de la ponctuation, puis distance en tri-grammes (q-grams).

use std::collections::HashMap;

pub fn normalize(s: &str) -> String {
    let s = deunicode::deunicode(s).to_lowercase();
    let s: String = s
        .chars()
        .filter(|c| !matches!(c, '\'' | '`'))
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn qgrams(s: &str) -> HashMap<Vec<char>, i32> {
    let chars: Vec<char> = s.chars().collect();
    let mut m = HashMap::new();
    if chars.len() < 3 {
        *m.entry(chars).or_insert(0) += 1;
        return m;
    }
    for w in chars.windows(3) {
        *m.entry(w.to_vec()).or_insert(0) += 1;
    }
    m
}

/// 0.0 (rien en commun) … 1.0 (identiques après normalisation).
pub fn name_similarity(a: &str, b: &str) -> f32 {
    let (a, b) = (normalize(a), normalize(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let (qa, qb) = (qgrams(&a), qgrams(&b));
    let total: i32 = qa.values().sum::<i32>() + qb.values().sum::<i32>();
    let mut dist = 0;
    for (k, v) in &qa {
        dist += (v - qb.get(k).copied().unwrap_or(0)).abs();
    }
    for (k, v) in &qb {
        if !qa.contains_key(k) {
            dist += v;
        }
    }
    1.0 - dist as f32 / total as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sim() {
        assert_eq!(name_similarity("Amélie", "amelie"), 1.0);
        assert!(name_similarity("The Office US", "The Office (US)") > 0.9);
        assert!(name_similarity("Breaking Bad", "Better Call Saul") < 0.3);
    }
}

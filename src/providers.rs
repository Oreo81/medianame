//! Bases de données en ligne : TVmaze (séries, sans clé) et TMDb (films + séries, clé gratuite).

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Series {
    pub id: u64,
    pub name: String,
    pub original_name: Option<String>,
    pub year: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct Episode {
    pub season: u32,
    pub number: u32,
    pub title: String,
    pub airdate: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Movie {
    pub id: u64,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SeriesDb {
    Tvmaze,
    Tmdb,
}

impl SeriesDb {
    pub fn label(self) -> &'static str {
        match self {
            SeriesDb::Tvmaze => "TVmaze",
            SeriesDb::Tmdb => "TMDb",
        }
    }
}

pub struct Catalog {
    http: reqwest::blocking::Client,
    tmdb_key: Option<String>,
    lang: String,
    pub series_db: SeriesDb,
    series_cache: HashMap<String, Vec<Series>>,
    episodes_cache: HashMap<(u64, Option<u32>), Vec<Episode>>,
    movie_cache: HashMap<(String, Option<i32>), Vec<Movie>>,
}

fn year_of(v: &Value) -> Option<i32> {
    v.as_str()?.get(..4)?.parse().ok()
}

fn s(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

impl Catalog {
    pub fn new(tmdb_key: Option<String>, lang: String, series_db: SeriesDb) -> Result<Self> {
        let http = reqwest::blocking::Client::builder()
            .user_agent(concat!("medianame/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        Ok(Self {
            http,
            tmdb_key,
            lang,
            series_db,
            series_cache: HashMap::new(),
            episodes_cache: HashMap::new(),
            movie_cache: HashMap::new(),
        })
    }

    fn get(&self, url: &str, query: &[(&str, String)]) -> Result<Value> {
        let resp = self.http.get(url).query(query).send().with_context(|| format!("requête {url}"))?;
        let status = resp.status();
        if !status.is_success() {
            bail!("{url} a répondu {status}");
        }
        Ok(resp.json()?)
    }

    fn tmdb(&self, path: &str, mut query: Vec<(&str, String)>) -> Result<Value> {
        let key = self.tmdb_key.as_deref().ok_or_else(|| {
            anyhow!("clé TMDb manquante : saisis-la dans « Réglages et clé TMDb » (ou variable TMDB_API_KEY)")
        })?;
        let url = format!("https://api.themoviedb.org/3{path}");
        query.push(("language", self.lang.clone()));
        if key.starts_with("eyJ") {
            // jeton « API Read Access Token » (v4)
            let resp = self.http.get(&url).query(&query).bearer_auth(key).send()?;
            let status = resp.status();
            if !status.is_success() {
                bail!("TMDb a répondu {status}");
            }
            Ok(resp.json()?)
        } else {
            query.push(("api_key", key.to_string()));
            self.get(&url, &query)
        }
    }

    /// Vérifie que la clé TMDb est acceptée.
    pub fn check_tmdb(&self) -> Result<()> {
        self.tmdb("/configuration", vec![]).map(|_| ())
    }

    pub fn search_series(&mut self, q: &str) -> Result<Vec<Series>> {
        if let Some(v) = self.series_cache.get(q) {
            return Ok(v.clone());
        }
        let list = match self.series_db {
            SeriesDb::Tvmaze => {
                let v = self.get("https://api.tvmaze.com/search/shows", &[("q", q.to_string())])?;
                v.as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|r| {
                        let show = &r["show"];
                        Some(Series {
                            id: show["id"].as_u64()?,
                            name: s(&show["name"])?,
                            original_name: None,
                            year: year_of(&show["premiered"]),
                        })
                    })
                    .collect()
            }
            SeriesDb::Tmdb => {
                let v = self.tmdb("/search/tv", vec![("query", q.to_string())])?;
                v["results"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|r| {
                        Some(Series {
                            id: r["id"].as_u64()?,
                            name: s(&r["name"])?,
                            original_name: s(&r["original_name"]),
                            year: year_of(&r["first_air_date"]),
                        })
                    })
                    .collect()
            }
        };
        self.series_cache.insert(q.to_string(), list);
        Ok(self.series_cache[q].clone())
    }

    /// Épisodes d'une saison (TMDb) ou de toute la série (TVmaze, `season` ignoré).
    fn episodes(&mut self, series: &Series, season: Option<u32>) -> Result<Vec<Episode>> {
        let key = match self.series_db {
            SeriesDb::Tvmaze => (series.id, None),
            SeriesDb::Tmdb => (series.id, season),
        };
        if let Some(v) = self.episodes_cache.get(&key) {
            return Ok(v.clone());
        }
        let list: Vec<Episode> = match self.series_db {
            SeriesDb::Tvmaze => {
                let url = format!("https://api.tvmaze.com/shows/{}/episodes", series.id);
                let v = self.get(&url, &[])?;
                v.as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|e| {
                        Some(Episode {
                            season: e["season"].as_u64()? as u32,
                            number: e["number"].as_u64()? as u32,
                            title: s(&e["name"]).unwrap_or_default(),
                            airdate: s(&e["airdate"]),
                        })
                    })
                    .collect()
            }
            SeriesDb::Tmdb => {
                let n = season.unwrap_or(1);
                match self.tmdb(&format!("/tv/{}/season/{n}", series.id), vec![]) {
                    Ok(v) => v["episodes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|e| {
                            Some(Episode {
                                season: e["season_number"].as_u64()? as u32,
                                number: e["episode_number"].as_u64()? as u32,
                                title: s(&e["name"]).unwrap_or_default(),
                                airdate: s(&e["air_date"]),
                            })
                        })
                        .collect(),
                    Err(_) => Vec::new(), // saison inexistante
                }
            }
        };
        self.episodes_cache.insert(key, list.clone());
        Ok(list)
    }

    /// `season == None` : numéro absolu (épisodes de saison ≥ 1 mis bout à bout).
    pub fn find_episode(&mut self, series: &Series, season: Option<u32>, number: u32) -> Result<Option<Episode>> {
        match season {
            Some(sn) => Ok(self.episodes(series, Some(sn))?.into_iter().find(|e| e.season == sn && e.number == number)),
            None => {
                let mut all = match self.series_db {
                    SeriesDb::Tvmaze => self.episodes(series, None)?,
                    SeriesDb::Tmdb => {
                        let mut acc = Vec::new();
                        for sn in 1..=60 {
                            let eps = self.episodes(series, Some(sn))?;
                            if eps.is_empty() {
                                break;
                            }
                            acc.extend(eps);
                            if acc.len() as u32 >= number {
                                break;
                            }
                        }
                        acc
                    }
                };
                all.retain(|e| e.season >= 1);
                all.sort_by_key(|e| (e.season, e.number));
                Ok(all.into_iter().nth(number.saturating_sub(1) as usize))
            }
        }
    }

    pub fn search_movie(&mut self, q: &str, year: Option<i32>) -> Result<Vec<Movie>> {
        let key = (q.to_string(), year);
        if let Some(v) = self.movie_cache.get(&key) {
            return Ok(v.clone());
        }
        let parse = |v: Value| -> Vec<Movie> {
            v["results"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| {
                    Some(Movie {
                        id: r["id"].as_u64()?,
                        title: s(&r["title"])?,
                        original_title: s(&r["original_title"]),
                        year: year_of(&r["release_date"]),
                    })
                })
                .collect()
        };
        let mut query = vec![("query", q.to_string())];
        if let Some(y) = year {
            query.push(("year", y.to_string()));
        }
        let mut list = parse(self.tmdb("/search/movie", query)?);
        if list.is_empty() && year.is_some() {
            list = parse(self.tmdb("/search/movie", vec![("query", q.to_string())])?);
        }
        self.movie_cache.insert(key, list.clone());
        Ok(list)
    }
}

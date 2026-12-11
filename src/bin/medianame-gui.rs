//! medianame — interface graphique.
#![windows_subsystem = "windows"]

use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use medianame::config::{self, Config};
use medianame::engine::{self, Candidate, FileResult, Kind, Mode, Options, Plan};
use medianame::format;
use medianame::providers::{Catalog, SeriesDb};
use medianame::rename::{self, Action};
use medianame::shell;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::cmp::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::SystemTime;

const GREEN: Color32 = Color32::from_rgb(90, 190, 110);
const RED: Color32 = Color32::from_rgb(230, 90, 80);
const ORANGE: Color32 = Color32::from_rgb(235, 165, 60);
const RENAME_FILL: Color32 = Color32::from_rgb(38, 145, 72);
const SEARCH_FILL: Color32 = Color32::from_rgb(45, 105, 170);
const TMDB_KEY_URL: &str = "https://www.themoviedb.org/settings/api";
const LOGO_PNG: &[u8] = include_bytes!("../../assets/medianame.png");
/// Port local de l'instance unique : un 2e lancement (clic droit sur plusieurs fichiers…)
/// envoie ses fichiers à la fenêtre déjà ouverte au lieu d'en ouvrir une autre.
const INSTANCE_PORT: u16 = 47_913;
const INSTANCE_MAGIC: &str = "medianame-open v1";

enum Status {
    Waiting,
    Planned(Plan),
    Skipped(String),
    Done(Plan),
    Failed(String),
}

struct Row {
    /// identifiant stable : les lignes peuvent être triées pendant une recherche
    id: u64,
    file: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
    status: Status,
    selected: bool,
    /// résultats de la recherche, pour le choix manuel
    candidates: Vec<Candidate>,
    /// résultat utilisé pour le nom proposé
    chosen: Option<Candidate>,
    /// plusieurs résultats proches : à vérifier
    ambiguous: bool,
    /// choisi à la main
    manual: bool,
}

impl Row {
    fn new_name(&self) -> String {
        match &self.status {
            Status::Planned(p) | Status::Done(p) => p[0].1.file_name().unwrap_or_default().to_string_lossy().to_string(),
            _ => String::new(),
        }
    }
    /// Nom proposé identique au nom actuel.
    fn unchanged(&self) -> bool {
        matches!(&self.status, Status::Planned(p) if p.iter().all(|(from, to)| from == to))
    }
    /// Prêt à renommer : nom différent et sans conflit.
    fn renamable(&self, conflicts: &HashMap<u64, String>) -> bool {
        matches!(self.status, Status::Planned(_)) && !self.unchanged() && !conflicts.contains_key(&self.id)
    }
    fn status_rank(&self) -> u8 {
        match self.status {
            Status::Skipped(_) | Status::Failed(_) => 0,
            Status::Waiting => 1,
            Status::Planned(_) => 2,
            Status::Done(_) => 3,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Rename,
    Help,
}

const MOVIE_EXAMPLES: &[(&str, &str)] = &[
    ("{n} ({y}) [tmdbid-{id}] {voix} {qualite}", "par défaut"),
    ("{ny}", "le plus simple"),
    ("Films/{n} ({y}) [tmdbid-{id}]/{n} ({y}) {voix} {qualite}", "un dossier par film (Jellyfin / Plex)"),
    ("Films/{y}/{ny} [{qualite}]", "rangé par année"),
];
const SERIES_EXAMPLES: &[(&str, &str)] = &[
    ("{n} - {s00e00} - {t}", "par défaut"),
    ("Séries/{n}/Saison {s}/{n} - {s00e00} - {t}", "un dossier par série et par saison"),
    ("Séries/{n} [tmdbid-{id}]/Saison {s00}/{n} {s00e00} {voix} {qualite}", "Jellyfin / Plex avec identifiant"),
    ("{n} {sxe} {t}", "format court 1x03"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortKey {
    Name,
    Path,
    NewName,
    Status,
    Size,
    Date,
}

impl SortKey {
    const ALL: [SortKey; 6] = [SortKey::Name, SortKey::Path, SortKey::NewName, SortKey::Status, SortKey::Size, SortKey::Date];
    fn label(self) -> &'static str {
        match self {
            SortKey::Name => "Nom du fichier",
            SortKey::Path => "Chemin complet",
            SortKey::NewName => "Nouveau nom",
            SortKey::Status => "Statut",
            SortKey::Size => "Taille",
            SortKey::Date => "Date de modification",
        }
    }
}

/// Tri « naturel » comme FileBot : « Episode 2 » avant « Episode 10 », sans tenir compte de la casse.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = a.peek().copied().filter(char::is_ascii_digit) {
                    na.push(c);
                    a.next();
                }
                let mut nb = String::new();
                while let Some(c) = b.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(c);
                    b.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                a.next();
                b.next();
            }
        }
    }
}

fn human_size(n: u64) -> String {
    const U: [&str; 5] = ["o", "Ko", "Mo", "Go", "To"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{n} o") } else { format!("{v:.1} {}", U[i]) }
}

/// En-tête de colonne cliquable ; renvoie true si cliqué.
fn sort_header(ui: &mut egui::Ui, text: &str, key: SortKey, current: SortKey, desc: bool) -> bool {
    let label = if key == current { format!("{text} {}", if desc { "⬇" } else { "⬆" }) } else { text.to_string() };
    ui.add(egui::Button::new(RichText::new(label).strong()).frame(false))
        .on_hover_text("Cliquer pour trier")
        .clicked()
}

enum Msg {
    Planned(u64, FileResult),
    /// choix manuel appliqué à une ligne
    Chosen(u64, Result<Plan, String>, Candidate),
    /// résultats d'une recherche lancée depuis la fenêtre de choix (n° de génération)
    Candidates(u64, Result<Vec<Candidate>, String>),
    /// fichiers envoyés par un autre lancement (menu clic droit)
    AddPaths(Vec<PathBuf>),
    Applied(u64, Result<Plan, String>),
    KeyCheck(Result<(), String>),
    Finished(String),
}

/// Fenêtre « Choisir la correspondance ».
struct Chooser {
    row: u64,
    file: PathBuf,
    kind: Kind,
    /// nom détecté dans le fichier
    detected: String,
    query: String,
    list: Vec<Candidate>,
    searching: bool,
    error: Option<String>,
    /// autres lignes où le même nom a été détecté
    same: Vec<u64>,
    apply_same: bool,
    /// ignore les réponses d'une recherche dépassée
    generation: u64,
}

struct App {
    cfg: Config,
    key_input: String,
    show_key: bool,
    key_status: Option<Result<String, String>>,
    settings_open: bool,
    mode: Mode,
    action: Action,
    rows: Vec<Row>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    busy: usize,
    status: String,
    next_id: u64,
    sort_key: SortKey,
    sort_desc: bool,
    /// dernière ligne cliquée, pour Maj+clic
    anchor: Option<usize>,
    tab: Tab,
    try_template: String,
    try_episode: bool,
    chooser: Option<Chooser>,
    generation: u64,
    /// raison du conflit de nom, par ligne (calculé après chaque recherche)
    conflicts: HashMap<u64, String>,
    /// fichiers reçus pendant un traitement, ajoutés ensuite
    pending: Vec<PathBuf>,
    shell_registered: bool,
    logo: Option<egui::TextureHandle>,
}

impl App {
    fn new() -> Self {
        let cfg = Config::load();
        let (tx, rx) = channel();
        let has_key = cfg.effective_key().is_some();
        Self {
            key_input: cfg.tmdb_key.clone(),
            cfg,
            show_key: false,
            key_status: None,
            settings_open: !has_key,
            mode: Mode::Auto,
            action: Action::Move,
            rows: Vec::new(),
            tx,
            rx,
            busy: 0,
            status: "Glisse des fichiers ou des dossiers ici, ou utilise « Ajouter ».".into(),
            next_id: 0,
            sort_key: SortKey::Name,
            sort_desc: false,
            anchor: None,
            tab: Tab::Rename,
            try_template: config::DEFAULT_MOVIE_FORMAT.into(),
            try_episode: false,
            chooser: None,
            generation: 0,
            conflicts: HashMap::new(),
            pending: Vec::new(),
            shell_registered: std::env::current_exe().is_ok_and(|e| shell::is_registered(&e)),
            logo: None,
        }
    }

    fn add_paths(&mut self, paths: Vec<PathBuf>) {
        let known: HashSet<PathBuf> = self.rows.iter().map(|r| r.file.clone()).collect();
        let new: Vec<_> = engine::collect(&paths).into_iter().filter(|p| !known.contains(p)).collect();
        self.status = format!("{} vidéo(s) ajoutée(s).", new.len());
        for file in new {
            let md = std::fs::metadata(&file).ok();
            self.rows.push(Row {
                id: self.next_id,
                size: md.as_ref().map_or(0, |m| m.len()),
                modified: md.and_then(|m| m.modified().ok()),
                file,
                status: Status::Waiting,
                selected: false,
                candidates: Vec::new(),
                chosen: None,
                ambiguous: false,
                manual: false,
            });
            self.next_id += 1;
        }
        self.sort_rows();
    }

    fn sort_rows(&mut self) {
        let key = self.sort_key;
        let name = |r: &Row| r.file.file_name().unwrap_or_default().to_string_lossy().to_string();
        self.rows.sort_by(|a, b| {
            let o = match key {
                SortKey::Name => natural_cmp(&name(a), &name(b)),
                SortKey::Path => natural_cmp(&a.file.to_string_lossy(), &b.file.to_string_lossy()),
                SortKey::NewName => natural_cmp(&a.new_name(), &b.new_name()),
                SortKey::Status => a.status_rank().cmp(&b.status_rank()),
                SortKey::Size => a.size.cmp(&b.size),
                SortKey::Date => a.modified.cmp(&b.modified),
            };
            // départage par nom pour un ordre stable
            o.then_with(|| natural_cmp(&name(a), &name(b)))
        });
        if self.sort_desc {
            self.rows.reverse();
        }
        self.anchor = None;
    }

    fn click_row(&mut self, i: usize, m: egui::Modifiers) {
        if m.shift {
            let a = self.anchor.unwrap_or(i);
            let (lo, hi) = (a.min(i), a.max(i));
            if !m.command {
                self.rows.iter_mut().for_each(|r| r.selected = false);
            }
            for r in &mut self.rows[lo..=hi] {
                r.selected = true;
            }
        } else if m.command {
            self.rows[i].selected = !self.rows[i].selected;
            self.anchor = Some(i);
        } else {
            let only_this = self.rows[i].selected && self.rows.iter().filter(|r| r.selected).count() == 1;
            self.rows.iter_mut().for_each(|r| r.selected = false);
            self.rows[i].selected = !only_this;
            self.anchor = Some(i);
        }
    }

    /// Retire de la liste (les fichiers ne sont pas touchés).
    fn remove_selected(&mut self) {
        let before = self.rows.len();
        self.rows.retain(|r| !r.selected);
        let n = before - self.rows.len();
        if n > 0 {
            self.status = format!("{n} élément(s) retiré(s) de la liste (les fichiers ne sont pas supprimés).");
        }
        self.anchor = None;
    }

    fn options(&self) -> Options {
        Options {
            mode: self.mode,
            movie_format: self.cfg.movie_format.clone(),
            series_format: self.cfg.series_format.clone(),
            output: self.cfg.output.clone(),
            min_score: 0.6,
        }
    }

    fn save_cfg(&mut self) {
        if let Err(e) = self.cfg.save() {
            self.status = format!("Impossible d'enregistrer les réglages : {e:#}");
        }
    }

    fn search(&mut self, ctx: &egui::Context) {
        let key = self.cfg.effective_key();
        let (lang, db, opts) = (self.cfg.lang.clone(), self.cfg.effective_db(), self.options());
        let jobs: Vec<(u64, PathBuf)> = self
            .rows
            .iter_mut()
            .filter(|r| !matches!(r.status, Status::Done(_)))
            .map(|r| {
                r.status = Status::Waiting;
                r.candidates.clear();
                r.chosen = None;
                r.ambiguous = false;
                r.manual = false;
                (r.id, r.file.clone())
            })
            .collect();
        if jobs.is_empty() {
            return;
        }
        self.busy += 1;
        self.status = format!("Recherche de {} fichier(s) sur {}…", jobs.len(), db.label());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut cat = match Catalog::new(key, lang, db) {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(Msg::Finished(format!("Erreur : {e:#}")));
                    return;
                }
            };
            for (i, f) in jobs {
                let _ = tx.send(Msg::Planned(i, engine::plan_file(&mut cat, &f, &opts)));
                ctx.request_repaint();
            }
            let _ = tx.send(Msg::Finished("Recherche terminée. Vérifie les noms puis clique « Renommer ».".into()));
            ctx.request_repaint();
        });
    }

    fn apply(&mut self, ctx: &egui::Context) {
        let jobs: Vec<(u64, Plan)> = self
            .rows
            .iter()
            .filter(|r| !r.unchanged())
            .filter_map(|r| match &r.status {
                Status::Planned(p) => Some((r.id, p.clone())),
                _ => None,
            })
            .collect();
        if jobs.is_empty() {
            self.status = "Rien à renommer : lance d'abord « Chercher les noms ».".into();
            return;
        }
        self.busy += 1;
        let action = self.action;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let batch = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let mut taken = HashSet::new();
            let mut done_all = Vec::new();
            let (mut ok, mut ko) = (0, 0);
            for (i, plan) in jobs {
                let mut done = Vec::new();
                // tout le plan (vidéo + sous-titres) est vérifié avant de toucher au moindre fichier
                let mut err = rename::check_plan(&plan, &mut taken).err();
                for (from, to) in plan {
                    if err.is_some() {
                        break;
                    }
                    if from == to {
                        continue;
                    }
                    match rename::apply(action, &from, &to) {
                        Ok(()) => done.push((from, to)),
                        Err(e) => {
                            err = Some(format!("{e:#}"));
                            break;
                        }
                    }
                }
                done_all.extend(done.iter().cloned());
                let res = match err {
                    Some(e) => {
                        ko += 1;
                        Err(e)
                    }
                    None => {
                        ok += 1;
                        Ok(done)
                    }
                };
                let _ = tx.send(Msg::Applied(i, res));
                ctx.request_repaint();
            }
            let msg = match rename::record(batch, action, &done_all) {
                Ok(()) => format!("{ok} fichier(s) renommé(s), {ko} en erreur."),
                Err(e) => format!("{ok} renommé(s), mais l'historique n'a pas pu être écrit : {e:#}"),
            };
            let _ = tx.send(Msg::Finished(msg));
            ctx.request_repaint();
        });
    }

    fn revert(&mut self) {
        match rename::revert_last() {
            Ok(lines) => {
                let n = lines.iter().filter(|l| l.starts_with("[annulé]")).count();
                self.status = format!("{n} fichier(s) remis en place.");
                // les lignes renommées redeviennent « à chercher »
                for r in self.rows.iter_mut() {
                    if matches!(r.status, Status::Done(_)) && r.file.exists() {
                        r.status = Status::Waiting;
                    }
                }
            }
            Err(e) => self.status = format!("Annulation impossible : {e:#}"),
        }
    }

    fn check_key(&mut self, ctx: &egui::Context) {
        let key = self.key_input.trim().to_string();
        let lang = self.cfg.lang.clone();
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        self.key_status = Some(Ok("Vérification…".into()));
        std::thread::spawn(move || {
            let res = Catalog::new(Some(key), lang, SeriesDb::Tmdb)
                .and_then(|c| c.check_tmdb())
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::KeyCheck(res));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Planned(i, r) => {
                    if let Some(row) = self.rows.iter_mut().find(|r| r.id == i) {
                        row.status = match r.plan {
                            Ok(p) => Status::Planned(p),
                            Err(e) => Status::Skipped(e),
                        };
                        row.candidates = r.candidates;
                        row.chosen = r.chosen;
                        row.ambiguous = r.ambiguous;
                        row.manual = false;
                    }
                    self.refresh_conflicts();
                }
                Msg::Chosen(i, r, c) => {
                    if let Some(row) = self.rows.iter_mut().find(|r| r.id == i) {
                        row.status = match r {
                            Ok(p) => Status::Planned(p),
                            Err(e) => Status::Skipped(e),
                        };
                        row.chosen = Some(c);
                        row.ambiguous = false;
                        row.manual = true;
                    }
                    self.refresh_conflicts();
                }
                Msg::Candidates(g, r) => {
                    if let Some(ch) = self.chooser.as_mut().filter(|c| c.generation == g) {
                        ch.searching = false;
                        match r {
                            Ok(l) => {
                                ch.error = l.is_empty().then(|| "Aucun résultat.".to_string());
                                ch.list = l;
                            }
                            Err(e) => ch.error = Some(e),
                        }
                    }
                }
                Msg::AddPaths(paths) => self.pending.extend(paths),
                Msg::Applied(i, r) => {
                    if let Some(row) = self.rows.iter_mut().find(|r| r.id == i) {
                        row.status = match r {
                            Ok(p) => Status::Done(p),
                            Err(e) => Status::Failed(e),
                        };
                    }
                    self.conflicts.remove(&i);
                }
                Msg::KeyCheck(r) => {
                    self.key_status = Some(match r {
                        Ok(()) => Ok("Clé valide ✔".into()),
                        Err(e) if e.contains("401") => {
                            Err("Clé refusée par TMDb : vérifie qu'elle est complète (clé API v3 ou jeton de lecture v4).".into())
                        }
                        Err(e) => Err(format!("Test impossible : {e}")),
                    });
                }
                Msg::Finished(s) => {
                    self.busy = self.busy.saturating_sub(1);
                    self.status = s;
                }
            }
        }
    }

    /// Repère, avant de renommer, les lignes dont le nom proposé existe déjà ou est pris
    /// par une autre ligne : elles seront ignorées (jamais d'écrasement).
    fn refresh_conflicts(&mut self) {
        self.conflicts.clear();
        let mut taken = HashSet::new();
        for r in &self.rows {
            if let Status::Planned(p) = &r.status {
                if let Err(why) = rename::check_plan(p, &mut taken) {
                    self.conflicts.insert(r.id, why);
                }
            }
        }
    }

    fn open_chooser(&mut self, i: usize, ctx: &egui::Context) {
        let row = &self.rows[i];
        if matches!(row.status, Status::Done(_) | Status::Waiting) || self.busy > 0 {
            return;
        }
        let det = engine::detect(&row.file, self.mode);
        let (kind, detected) = match &det {
            Some(d) => (d.kind(), d.query().to_string()),
            None => (Kind::Movie, String::new()),
        };
        let same = if detected.is_empty() {
            Vec::new()
        } else {
            self.rows
                .iter()
                .filter(|r| r.id != row.id && !matches!(r.status, Status::Done(_)))
                .filter(|r| {
                    engine::detect(&r.file, self.mode)
                        .is_some_and(|d| d.kind() == kind && d.query().eq_ignore_ascii_case(&detected))
                })
                .map(|r| r.id)
                .collect()
        };
        let query = if detected.is_empty() {
            row.file.file_stem().unwrap_or_default().to_string_lossy().to_string()
        } else {
            detected.clone()
        };
        let need_search = row.candidates.is_empty();
        self.chooser = Some(Chooser {
            row: row.id,
            file: row.file.clone(),
            kind,
            detected,
            query,
            list: row.candidates.clone(),
            searching: false,
            error: None,
            same,
            apply_same: true,
            generation: 0,
        });
        if need_search {
            self.chooser_search(ctx);
        }
    }

    fn chooser_search(&mut self, ctx: &egui::Context) {
        let Some(ch) = self.chooser.as_mut() else { return };
        let query = ch.query.trim().to_string();
        if query.is_empty() {
            return;
        }
        self.generation += 1;
        ch.generation = self.generation;
        ch.searching = true;
        ch.error = None;
        let (g, kind) = (ch.generation, ch.kind);
        let (key, lang, db) = (self.cfg.effective_key(), self.cfg.lang.clone(), self.cfg.effective_db());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let res = Catalog::new(key, lang, db)
                .and_then(|mut cat| engine::candidates(&mut cat, kind, &query, None))
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(Msg::Candidates(g, res));
            ctx.request_repaint();
        });
    }

    /// Applique le résultat choisi à la ligne (et aux lignes du même nom si demandé).
    fn choose(&mut self, c: Candidate, ctx: &egui::Context) {
        let Some(ch) = self.chooser.take() else { return };
        let mut ids = vec![ch.row];
        if ch.apply_same {
            ids.extend(&ch.same);
        }
        let jobs: Vec<(u64, PathBuf)> = self
            .rows
            .iter_mut()
            .filter(|r| ids.contains(&r.id))
            .map(|r| {
                r.status = Status::Waiting;
                (r.id, r.file.clone())
            })
            .collect();
        self.busy += 1;
        self.status = format!("« {} » appliqué à {} fichier(s)…", c.label(), jobs.len());
        let (key, lang, db, opts) = (self.cfg.effective_key(), self.cfg.lang.clone(), self.cfg.effective_db(), self.options());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut cat = match Catalog::new(key, lang, db) {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(Msg::Finished(format!("Erreur : {e:#}")));
                    return;
                }
            };
            for (i, f) in jobs {
                let _ = tx.send(Msg::Chosen(i, engine::plan_with(&mut cat, &f, &opts, &c), c.clone()));
                ctx.request_repaint();
            }
            let _ = tx.send(Msg::Finished("Choix appliqué. Vérifie les noms puis clique « Renommer ».".into()));
            ctx.request_repaint();
        });
    }

    fn chooser_ui(&mut self, ctx: &egui::Context) {
        let Some(ch) = self.chooser.as_mut() else { return };
        let current = self.rows.iter().find(|r| r.id == ch.row).and_then(|r| r.chosen.as_ref()).map(|c| c.url());
        let mut open = true;
        let (mut search, mut picked, mut ignore, mut close) = (false, None, false, false);
        egui::Window::new("Choisir la correspondance")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(720.0)
            .default_height(420.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(RichText::new(ch.file.file_name().unwrap_or_default().to_string_lossy()).strong());
                if !ch.detected.is_empty() {
                    ui.weak(format!("Nom détecté : « {} »", ch.detected));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let before = ch.kind;
                    ui.radio_value(&mut ch.kind, Kind::Movie, "Film");
                    ui.radio_value(&mut ch.kind, Kind::Series, "Série");
                    search |= before != ch.kind;
                    let r = ui.add(egui::TextEdit::singleline(&mut ch.query).desired_width(360.0).hint_text("titre à chercher"));
                    search |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    search |= ui.button("🔍 Chercher").clicked();
                    if ch.searching {
                        ui.spinner();
                    }
                });
                if let Some(e) = &ch.error {
                    ui.colored_label(RED, e);
                }
                ui.separator();
                egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
                    egui::Grid::new("candidates").striped(true).num_columns(4).spacing([12.0, 6.0]).show(ui, |ui| {
                        for c in &ch.list {
                            let is_current = current.as_deref() == Some(c.url().as_str());
                            if ui.button(if is_current { "✔ Choisi" } else { "Choisir" }).clicked() {
                                picked = Some(c.clone());
                            }
                            ui.vertical(|ui| {
                                ui.set_min_width(400.0);
                                ui.add(egui::Label::new(RichText::new(title_year(c)).strong()).extend());
                                if let Some(o) = c.original() {
                                    ui.add(egui::Label::new(RichText::new(o).weak()).extend());
                                }
                            });
                            let color = if c.score >= 0.9 { GREEN } else if c.score >= 0.6 { ORANGE } else { RED };
                            ui.colored_label(color, format!("{:.0} %", c.score.min(1.0) * 100.0))
                                .on_hover_text("Ressemblance avec le nom détecté");
                            ui.hyperlink_to("fiche ↗", c.url());
                            ui.end_row();
                        }
                    });
                });
                ui.separator();
                if !ch.same.is_empty() {
                    ui.checkbox(
                        &mut ch.apply_same,
                        format!("Appliquer aussi aux {} autre(s) fichier(s) détecté(s) comme « {} »", ch.same.len(), ch.detected),
                    );
                }
                ui.horizontal(|ui| {
                    if ui.button("Ignorer ce fichier").on_hover_text("Il ne sera pas renommé").clicked() {
                        ignore = true;
                    }
                    if ui.button("Fermer").clicked() {
                        close = true;
                    }
                });
            });
        if search {
            self.chooser_search(ctx);
        } else if let Some(c) = picked {
            self.choose(c, ctx);
        } else if ignore {
            let id = self.chooser.take().map(|c| c.row);
            if let Some(row) = self.rows.iter_mut().find(|r| Some(r.id) == id) {
                row.status = Status::Skipped("ignoré à la main".into());
                row.ambiguous = false;
            }
            self.refresh_conflicts();
        } else if close || !open {
            self.chooser = None;
        }
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // --- clé TMDb ---
        ui.horizontal(|ui| {
            ui.label(RichText::new("Clé API TMDb :").strong());
            ui.add(
                egui::TextEdit::singleline(&mut self.key_input)
                    .password(!self.show_key)
                    .desired_width(360.0)
                    .hint_text("colle ici ta clé (v3) ou ton jeton de lecture (v4)"),
            );
            if ui.button(if self.show_key { "Masquer" } else { "Afficher" }).clicked() {
                self.show_key = !self.show_key;
            }
            if ui.button("💾 Enregistrer").clicked() {
                self.cfg.tmdb_key = self.key_input.trim().to_string();
                self.save_cfg();
                self.check_key(ctx);
            }
            if ui.button("Tester").clicked() {
                self.check_key(ctx);
            }
        });
        ui.horizontal(|ui| {
            match &self.key_status {
                Some(Ok(s)) => {
                    ui.colored_label(GREEN, s);
                }
                Some(Err(s)) => {
                    ui.colored_label(RED, s);
                }
                None if self.cfg.effective_key().is_some() => {
                    ui.colored_label(GREEN, "Clé enregistrée.");
                }
                None => {
                    ui.colored_label(ORANGE, "Pas de clé : les films ne seront pas reconnus (les séries passent par TVmaze).");
                }
            }
            ui.hyperlink_to("Obtenir une clé gratuite sur themoviedb.org", TMDB_KEY_URL);
        });
        ui.separator();

        // --- base, langue, destination ---
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Base pour les séries :");
            let auto_label = format!("Auto ({})", self.cfg.effective_db().label());
            egui::ComboBox::from_id_salt("db")
                .selected_text(match self.cfg.db {
                    None => auto_label.clone(),
                    Some(d) => d.label().to_string(),
                })
                .show_ui(ui, |ui| {
                    changed |= ui.selectable_value(&mut self.cfg.db, None, auto_label).changed();
                    changed |= ui.selectable_value(&mut self.cfg.db, Some(SeriesDb::Tmdb), "TMDb").changed();
                    changed |= ui.selectable_value(&mut self.cfg.db, Some(SeriesDb::Tvmaze), "TVmaze").changed();
                });
            ui.add_space(12.0);
            ui.label("Langue :");
            egui::ComboBox::from_id_salt("lang").selected_text(self.cfg.lang.clone()).show_ui(ui, |ui| {
                for l in ["fr-FR", "fr-CA", "en-US", "es-ES", "de-DE", "it-IT"] {
                    changed |= ui.selectable_value(&mut self.cfg.lang, l.to_string(), l).changed();
                }
            });
            ui.add_space(12.0);
            ui.label("Destination :");
            let dest = self
                .cfg
                .output
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "même dossier que le fichier".into());
            ui.label(RichText::new(dest).monospace());
            if ui.button("Choisir…").clicked() {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    self.cfg.output = Some(d);
                    changed = true;
                }
            }
            if self.cfg.output.is_some() && ui.button("✖").on_hover_text("Revenir au dossier d'origine").clicked() {
                self.cfg.output = None;
                changed = true;
            }
        });

        // --- modèles ---
        let width = (ui.available_width() - 260.0).clamp(250.0, 700.0);
        ui.horizontal(|ui| {
            ui.add_sized([110.0, 20.0], egui::Label::new("Modèle films :"));
            changed |= ui
                .add(egui::TextEdit::singleline(&mut self.cfg.movie_format).desired_width(width).font(egui::TextStyle::Monospace))
                .on_hover_text(format!("Variables : {}\n« / » crée des dossiers, ex. Films/{{ny}}/{{ny}}", format::MOVIE_VARS))
                .lost_focus();
            if ui.small_button("Par défaut").clicked() {
                self.cfg.movie_format = config::DEFAULT_MOVIE_FORMAT.into();
                changed = true;
            }
        });
        ui.horizontal(|ui| {
            ui.add_sized([110.0, 20.0], egui::Label::new("Modèle séries :"));
            changed |= ui
                .add(egui::TextEdit::singleline(&mut self.cfg.series_format).desired_width(width).font(egui::TextStyle::Monospace))
                .on_hover_text(format!(
                    "Variables : {}\n« / » crée des dossiers, ex. Séries/{{n}}/Saison {{s}}/{{n}} - {{s00e00}} - {{t}}",
                    format::EPISODE_VARS
                ))
                .lost_focus();
            if ui.small_button("Par défaut").clicked() {
                self.cfg.series_format = config::DEFAULT_SERIES_FORMAT.into();
                changed = true;
            }
        });
        ui.horizontal(|ui| {
            ui.weak("Survole un modèle pour voir les variables. Liste complète, exemples et aperçu :");
            if ui.link("onglet « Aide nommage »").clicked() {
                self.tab = Tab::Help;
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            let mut on = self.shell_registered;
            if ui
                .checkbox(&mut on, format!("Menu clic droit de l'Explorateur (« {} »)", shell::MENU_TEXT))
                .on_hover_text(
                    "Sur les vidéos, les dossiers et le fond d'un dossier ouvert.\n\
                     Windows 11 : dans « Afficher d'autres options » (ou Maj+clic droit).",
                )
                .changed()
            {
                let res = if on {
                    std::env::current_exe().map_err(anyhow::Error::from).and_then(|e| shell::register(&e))
                } else {
                    shell::unregister()
                };
                match res {
                    Ok(()) => {
                        self.shell_registered = on;
                        self.status = if on { "Entrée ajoutée au menu clic droit." } else { "Entrée retirée du menu clic droit." }.into();
                    }
                    Err(e) => self.status = format!("Menu clic droit : {e:#}"),
                }
            }
        });
        if changed {
            self.save_cfg();
        }
    }

    fn help_ui(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.heading("Comment écrire un modèle de nommage");
            ui.add_space(4.0);
            ui.label("Un modèle est le nom final, avec des variables entre accolades qui sont remplacées par les infos trouvées :");
            ui.indent("rules", |ui| {
                ui.label("• {n} devient le titre, {y} l'année, etc. Tout le reste (espaces, tirets, parenthèses, crochets…) est recopié tel quel.");
                ui.label("• / crée des dossiers : « Films/{ny}/{ny} » range chaque film dans son propre dossier.");
                ui.label("• Si une variable est vide (ex. {voix} inconnue), les () ou [] restés vides et les espaces en trop sont retirés.");
                ui.label("• Les caractères interdits par Windows ( \\ / : * ? \" < > | ) sont retirés ; « : » devient « - ».");
                ui.label("• L'extension (.mkv, .mp4…) est ajoutée automatiquement, et les sous-titres suivent avec le même nom.");
                ui.label("• Contrairement à FileBot, pas d'expressions Groovy ni d'expressions régulières : uniquement ces variables.");
            });

            ui.add_space(10.0);
            ui.heading("Variables");
            ui.add_space(4.0);
            egui::Grid::new("vars").striped(true).num_columns(5).spacing([16.0, 6.0]).show(ui, |ui| {
                ui.strong("Variable");
                ui.strong("Signification");
                ui.strong("Films");
                ui.strong("Séries");
                ui.strong("Exemple");
                ui.end_row();
                let (movie, ep) = (engine::sample_bindings(false), engine::sample_bindings(true));
                for (var, desc, m, e) in format::VARIABLES {
                    let token = format!("{{{var}}}");
                    if ui
                        .add(egui::Button::new(RichText::new(&token).monospace().strong()).frame(false))
                        .on_hover_text("Cliquer pour l'ajouter au modèle d'essai ci-dessous")
                        .clicked()
                    {
                        self.try_template.push_str(&token);
                    }
                    ui.label(*desc);
                    ui.label(if *m { "✔" } else { "" });
                    ui.label(if *e { "✔" } else { "" });
                    let ex = if *m { movie.get(var) } else { ep.get(var) }.cloned().unwrap_or_default();
                    ui.label(RichText::new(ex).monospace().weak());
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            ui.label(RichText::new("{voix} :").strong());
            ui.indent("voix", |ui| {
                ui.label("• MULTi : plusieurs pistes audio dont le français · VF : audio français seulement");
                ui.label("• VOSTFR : audio étranger + sous-titres français (intégrés ou fichier .fr.srt à côté) · VO : audio étranger sans sous-titres français");
                ui.label("• Lu dans les pistes des fichiers MKV/MP4 ; sinon d'après le nom (MULTi, VOSTFR, FRENCH, TRUEFRENCH, VFF…).");
            });
            ui.label(RichText::new("{qualite} :").strong());
            ui.indent("qualite", |ui| {
                ui.label("• Lue dans la résolution réelle de la vidéo (MKV/MP4), sinon d'après le nom (2160p, 4K, 1080p, 720p…).");
            });

            ui.add_space(10.0);
            ui.heading("Essayer un modèle");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.radio_value(&mut self.try_episode, false, "Film");
                ui.radio_value(&mut self.try_episode, true, "Épisode");
            });
            ui.add(
                egui::TextEdit::singleline(&mut self.try_template)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY),
            );
            let b = engine::sample_bindings(self.try_episode);
            match format::render(&self.try_template, &b) {
                Ok(p) => {
                    ui.horizontal(|ui| {
                        ui.label("Résultat :");
                        ui.label(RichText::new(format!("{}.mkv", p.display())).monospace().color(GREEN).strong());
                    });
                }
                Err(e) => {
                    ui.colored_label(RED, format!("Erreur : {e}"));
                }
            }
            ui.horizontal(|ui| {
                if ui.button("Utiliser pour les films").clicked() {
                    self.cfg.movie_format = self.try_template.clone();
                    self.save_cfg();
                    self.status = "Modèle films enregistré.".into();
                }
                if ui.button("Utiliser pour les séries").clicked() {
                    self.cfg.series_format = self.try_template.clone();
                    self.save_cfg();
                    self.status = "Modèle séries enregistré.".into();
                }
                ui.weak(format!(
                    "Actuels — films : {}   ·   séries : {}",
                    self.cfg.movie_format, self.cfg.series_format
                ));
            });

            ui.add_space(10.0);
            ui.heading("Exemples");
            ui.add_space(4.0);
            for (title, list, episode) in [("Films", MOVIE_EXAMPLES, false), ("Séries", SERIES_EXAMPLES, true)] {
                ui.label(RichText::new(title).strong());
                let b = engine::sample_bindings(episode);
                egui::Grid::new(title).striped(true).num_columns(3).spacing([16.0, 6.0]).show(ui, |ui| {
                    for (tpl, what) in list {
                        if ui.button("Essayer").clicked() {
                            self.try_template = tpl.to_string();
                            self.try_episode = episode;
                        }
                        ui.label(RichText::new(*tpl).monospace()).on_hover_text(*what);
                        let out = format::render(tpl, &b).map(|p| format!("{}.mkv", p.display())).unwrap_or_default();
                        ui.label(RichText::new(out).monospace().weak());
                        ui.end_row();
                    }
                });
                ui.add_space(6.0);
            }
        });
    }

    fn table_ui(&mut self, ui: &mut egui::Ui) {
        // barre de tri / sélection
        ui.horizontal(|ui| {
            ui.label("Trier par :");
            let before = (self.sort_key, self.sort_desc);
            egui::ComboBox::from_id_salt("sort").selected_text(self.sort_key.label()).show_ui(ui, |ui| {
                for k in SortKey::ALL {
                    ui.selectable_value(&mut self.sort_key, k, k.label());
                }
            });
            if ui.button(if self.sort_desc { "⬇ Décroissant" } else { "⬆ Croissant" }).clicked() {
                self.sort_desc = !self.sort_desc;
            }
            if before != (self.sort_key, self.sort_desc) {
                self.sort_rows();
            }
            ui.separator();
            let n = self.rows.iter().filter(|r| r.selected).count();
            ui.label(format!("{} fichier(s)", self.rows.len()));
            if n > 0 {
                ui.label(RichText::new(format!("· {n} sélectionné(s)")).strong());
                if ui.add_enabled(self.busy == 0, egui::Button::new("Retirer de la liste")).clicked() {
                    self.remove_selected();
                }
            }
            ui.weak("   Clic / Ctrl+clic / Maj+clic : sélectionner · Ctrl+A : tout · Suppr : retirer de la liste");
        });

        let out = self.cfg.output.clone();
        let base_of = |from: &Path, to: &Path| -> String {
            let base = out.clone().unwrap_or_else(|| from.parent().unwrap_or(Path::new("")).to_path_buf());
            to.strip_prefix(&base).unwrap_or(to).display().to_string()
        };
        let (key, desc) = (self.sort_key, self.sort_desc);
        let mut clicked = None;
        let mut remove = None;
        let mut choose = None;
        let conflicts = &self.conflicts;
        let mut header_click = None;
        let rows = &self.rows;
        let text_color = ui.visuals().text_color();
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .sense(egui::Sense::click())
            .auto_shrink([false, false])
            .column(Column::exact(22.0))
            .column(Column::initial(420.0).at_least(150.0).clip(true))
            .column(Column::remainder().at_least(200.0).clip(true))
            .column(Column::exact(70.0))
            .column(Column::exact(28.0))
            .column(Column::exact(24.0))
            .header(24.0, |mut h| {
                h.col(|_| {});
                h.col(|ui| {
                    if sort_header(ui, "Fichier d'origine", SortKey::Name, key, desc) {
                        header_click = Some(SortKey::Name);
                    }
                });
                h.col(|ui| {
                    if sort_header(ui, "Nouveau nom", SortKey::NewName, key, desc) {
                        header_click = Some(SortKey::NewName);
                    }
                });
                h.col(|ui| {
                    if sort_header(ui, "Taille", SortKey::Size, key, desc) {
                        header_click = Some(SortKey::Size);
                    }
                });
                h.col(|_| {});
                h.col(|_| {});
            })
            .body(|body| {
                body.rows(24.0, rows.len(), |mut row| {
                    let i = row.index();
                    let r = &rows[i];
                    row.set_selected(r.selected);
                    let name = r.file.file_name().unwrap_or_default().to_string_lossy().to_string();
                    let conflict = conflicts.get(&r.id);
                    row.col(|ui| {
                        let (icon, color, tip) = match r.status {
                            Status::Waiting => ("•", Color32::GRAY, "En attente"),
                            Status::Planned(_) if r.unchanged() => ("=", Color32::GRAY, "Déjà bien nommé"),
                            Status::Planned(_) if conflict.is_some() => ("⚠", RED, "Conflit de nom : ne sera pas renommé"),
                            Status::Planned(_) if r.ambiguous => {
                                ("⚠", ORANGE, "Plusieurs résultats proches : vérifie (double-clic pour choisir)")
                            }
                            Status::Planned(_) if r.manual => ("✋", SEARCH_FILL, "Choisi à la main"),
                            Status::Planned(_) => ("➡", ORANGE, "Prêt à renommer"),
                            Status::Skipped(_) | Status::Failed(_) => ("✖", RED, "Ignoré"),
                            Status::Done(_) => ("✔", GREEN, "Renommé"),
                        };
                        ui.add(egui::Label::new(RichText::new(icon).color(color)).selectable(false)).on_hover_text(tip);
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(&name).selectable(false))
                            .on_hover_text(r.file.display().to_string());
                    });
                    row.col(|ui| match &r.status {
                        Status::Waiting => {
                            ui.add(egui::Label::new(RichText::new("—").weak()).selectable(false));
                        }
                        Status::Planned(p) | Status::Done(p) => {
                            let (from, to) = &p[0];
                            let mut text = base_of(from, to);
                            if p.len() > 1 {
                                text += &format!("   (+{} sous-titre(s))", p.len() - 1);
                            }
                            if let Some(why) = conflict {
                                text = format!("{text}   — {why}");
                            }
                            let color = match (&r.status, conflict) {
                                (Status::Done(_), _) => GREEN,
                                (_, Some(_)) => RED,
                                _ => text_color,
                            };
                            let mut tip = to.display().to_string();
                            if let Some(c) = &r.chosen {
                                tip += &format!("\nCorrespondance : {} ({:.0} %)", c.label(), c.score.min(1.0) * 100.0);
                            }
                            if r.ambiguous {
                                let alt: Vec<String> = r.candidates.iter().skip(1).take(3).map(|c| c.label()).collect();
                                tip += &format!("\nAutres résultats proches : {}", alt.join(" ; "));
                            }
                            ui.add(egui::Label::new(RichText::new(text).color(color)).selectable(false)).on_hover_text(tip);
                        }
                        Status::Skipped(e) | Status::Failed(e) => {
                            ui.add(egui::Label::new(RichText::new(e).color(RED)).selectable(false)).on_hover_text(e);
                        }
                    });
                    row.col(|ui| {
                        ui.add(egui::Label::new(RichText::new(human_size(r.size)).weak()).selectable(false));
                    });
                    row.col(|ui| {
                        let can = matches!(r.status, Status::Planned(_) | Status::Skipped(_) | Status::Failed(_));
                        if can
                            && ui
                                .small_button("🔍")
                                .on_hover_text("Choisir la correspondance (ou double-clic sur la ligne)")
                                .clicked()
                        {
                            choose = Some(i);
                        }
                    });
                    row.col(|ui| {
                        if ui.small_button("✖").on_hover_text("Retirer de la liste (le fichier n'est pas supprimé)").clicked() {
                            remove = Some(i);
                        }
                    });
                    let resp = row.response();
                    if resp.double_clicked() {
                        choose = Some(i);
                    } else if remove != Some(i) && choose != Some(i) && resp.clicked() {
                        clicked = Some(i);
                    }
                });
            });

        if let Some(k) = header_click {
            if self.sort_key == k {
                self.sort_desc = !self.sort_desc;
            } else {
                self.sort_key = k;
                self.sort_desc = false;
            }
            self.sort_rows();
        }
        if let Some(i) = clicked {
            let m = ui.input(|inp| inp.modifiers);
            self.click_row(i, m);
        }
        if let Some(i) = remove {
            if self.busy == 0 {
                self.rows.remove(i);
                self.anchor = None;
                self.refresh_conflicts();
            }
        }
        if let Some(i) = choose {
            let ctx = ui.ctx().clone();
            self.open_chooser(i, &ctx);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        if self.busy == 0 && !self.pending.is_empty() {
            let paths = std::mem::take(&mut self.pending);
            self.add_paths(paths);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if self.logo.is_none() {
            if let Ok(icon) = eframe::icon_data::from_png_bytes(LOGO_PNG) {
                let img = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
                self.logo = Some(ctx.load_texture("logo", img, egui::TextureOptions::LINEAR));
            }
        }

        // glisser-déposer
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() && self.busy == 0 {
            self.add_paths(dropped);
        }
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());

        egui::TopBottomPanel::top("settings").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if let Some(logo) = &self.logo {
                    ui.add(egui::Image::new((logo.id(), egui::vec2(28.0, 28.0))));
                }
                ui.heading("medianame");
                ui.weak("renommer films et séries");
                ui.add_space(24.0);
                ui.selectable_value(&mut self.tab, Tab::Rename, RichText::new("📂 Renommer").size(15.0));
                ui.selectable_value(&mut self.tab, Tab::Help, RichText::new("ℹ Aide nommage").size(15.0));
            });
            egui::CollapsingHeader::new(RichText::new("⚙ Réglages et clé TMDb").strong())
                .open(if self.settings_open { Some(true) } else { None })
                .show(ui, |ui| {
                    self.settings_ui(ui, ctx);
                });
            self.settings_open = false;
            ui.add_space(4.0);
        });

        // raccourcis clavier (sauf pendant la saisie dans un champ texte)
        if !ctx.wants_keyboard_input() && !self.rows.is_empty() && self.chooser.is_none() {
            let (select_all, delete, escape) = ctx.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::COMMAND, egui::Key::A),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Delete),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
                )
            });
            if select_all {
                self.rows.iter_mut().for_each(|r| r.selected = true);
            }
            if delete && self.busy == 0 {
                self.remove_selected();
            }
            if escape {
                self.rows.iter_mut().for_each(|r| r.selected = false);
            }
        }

        egui::TopBottomPanel::bottom("actions").show_animated(ctx, self.tab == Tab::Rename, |ui| {
            ui.add_space(6.0);
            let idle = self.busy == 0;
            // ligne 1 : gestion de la liste + options
            ui.horizontal(|ui| {
                if ui.add_enabled(idle, egui::Button::new("➕ Ajouter des fichiers")).clicked() {
                    if let Some(files) = rfd::FileDialog::new().add_filter("Vidéos", engine::VIDEO_EXT).pick_files() {
                        self.add_paths(files);
                    }
                }
                if ui.add_enabled(idle, egui::Button::new("➕ Ajouter un dossier")).clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        self.add_paths(vec![d]);
                    }
                }
                if ui.add_enabled(idle && !self.rows.is_empty(), egui::Button::new("Vider la liste")).clicked() {
                    self.rows.clear();
                    self.anchor = None;
                }
                ui.separator();
                ui.label("Type :");
                egui::ComboBox::from_id_salt("mode")
                    .selected_text(match self.mode {
                        Mode::Auto => "Auto",
                        Mode::Movie => "Films",
                        Mode::Tv => "Séries",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.mode, Mode::Auto, "Auto");
                        ui.selectable_value(&mut self.mode, Mode::Movie, "Films");
                        ui.selectable_value(&mut self.mode, Mode::Tv, "Séries (y compris numéros seuls)");
                    });
                ui.label("Action :");
                egui::ComboBox::from_id_salt("action")
                    .selected_text(match self.action {
                        Action::Move => "Déplacer / renommer",
                        Action::Copy => "Copier",
                        Action::Hardlink => "Lien physique",
                        Action::Test => "Simulation",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.action, Action::Move, "Déplacer / renommer");
                        ui.selectable_value(&mut self.action, Action::Copy, "Copier");
                        ui.selectable_value(&mut self.action, Action::Hardlink, "Lien physique (même disque)");
                    });
                ui.separator();
                if ui.add_enabled(idle, egui::Button::new("⟲ Annuler le dernier renommage")).clicked() {
                    self.revert();
                }
            });
            ui.add_space(6.0);
            // ligne 2 : état à gauche, les deux grosses actions à droite
            ui.horizontal(|ui| {
                if self.busy > 0 {
                    ui.spinner();
                }
                ui.label(&self.status);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let planned = self.rows.iter().filter(|r| r.renamable(&self.conflicts)).count();
                    let rename_btn = egui::Button::new(
                        RichText::new(format!("✔  RENOMMER  ({planned})")).size(20.0).strong().color(Color32::WHITE),
                    )
                    .fill(RENAME_FILL)
                    .min_size(egui::vec2(240.0, 46.0));
                    if ui
                        .add_enabled(idle && planned > 0, rename_btn)
                        .on_disabled_hover_text("Lance d'abord « Chercher les noms »")
                        .clicked()
                    {
                        self.apply(ctx);
                    }
                    ui.add_space(8.0);
                    let search_btn = egui::Button::new(
                        RichText::new("🔍  Chercher les noms").size(17.0).strong().color(Color32::WHITE),
                    )
                    .fill(SEARCH_FILL)
                    .min_size(egui::vec2(200.0, 46.0));
                    if ui.add_enabled(idle && !self.rows.is_empty(), search_btn).clicked() {
                        self.search(ctx);
                    }
                });
            });
            ui.add_space(6.0);
        });

        self.chooser_ui(ctx);

        egui::CentralPanel::default().show(ctx, |ui| {
            if self.tab == Tab::Help {
                self.help_ui(ui);
            } else if self.rows.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new("Glisse ici des vidéos ou des dossiers\n(ou utilise « Ajouter » en bas)")
                            .size(20.0)
                            .color(if hovering { GREEN } else { Color32::GRAY }),
                    );
                });
            } else {
                self.table_ui(ui);
            }
        });
    }
}

/// Titre + année d'un résultat.
fn title_year(c: &Candidate) -> String {
    match c.year() {
        Some(y) => format!("{} ({y})", c.title()),
        None => c.title().to_string(),
    }
}

fn absolute(p: PathBuf) -> PathBuf {
    std::path::absolute(&p).unwrap_or(p)
}

/// Envoie les fichiers à une fenêtre medianame déjà ouverte. Faux s'il n'y en a pas.
fn forward_to_running(paths: &[PathBuf]) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], INSTANCE_PORT));
    let Ok(mut s) = TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(500)) else { return false };
    let mut msg = format!("{INSTANCE_MAGIC}\n");
    for p in paths {
        msg += &format!("{}\n", p.display());
    }
    s.write_all(msg.as_bytes()).is_ok()
}

/// Reçoit les fichiers des lancements suivants (ex. clic droit sur 20 vidéos = 20 lancements).
fn listen(listener: TcpListener, tx: Sender<Msg>, ctx: egui::Context) {
    for stream in listener.incoming().flatten() {
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
        let mut buf = String::new();
        if stream.take(1 << 20).read_to_string(&mut buf).is_err() {
            continue;
        }
        let mut lines = buf.lines();
        if lines.next() != Some(INSTANCE_MAGIC) {
            continue;
        }
        let paths: Vec<PathBuf> = lines.map(PathBuf::from).filter(|p| p.exists()).collect();
        if !paths.is_empty() {
            let _ = tx.send(Msg::AddPaths(paths));
            ctx.request_repaint();
        }
    }
}

fn main() -> eframe::Result {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();

    // appelé par l'installateur
    if let Some(flag) = args.first().and_then(|a| a.to_str()) {
        let res = match flag {
            "--register-shell" => {
                Some(std::env::current_exe().map_err(anyhow::Error::from).and_then(|e| shell::register(&e)))
            }
            "--unregister-shell" => Some(shell::unregister()),
            _ => None,
        };
        if let Some(r) = res {
            std::process::exit(if r.is_ok() { 0 } else { 1 });
        }
    }

    let args: Vec<PathBuf> = args.into_iter().map(absolute).collect();
    // instance unique : si une fenêtre est déjà ouverte, on lui confie les fichiers
    let listener = match TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], INSTANCE_PORT))) {
        Ok(l) => Some(l),
        Err(_) if !args.is_empty() && forward_to_running(&args) => return Ok(()),
        Err(_) => None,
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("medianame")
        .with_inner_size([1150.0, 720.0])
        .with_min_inner_size([800.0, 450.0])
        .with_drag_and_drop(true);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(LOGO_PNG) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        "medianame",
        options,
        Box::new(move |cc| {
            let mut app = App::new();
            if let Some(l) = listener {
                let (tx, ctx) = (app.tx.clone(), cc.egui_ctx.clone());
                std::thread::spawn(move || listen(l, tx, ctx));
            }
            // fichiers/dossiers passés en argument (clic droit, ou glissés sur l'exe)
            if !args.is_empty() {
                app.add_paths(args);
            }
            Ok(Box::new(app))
        }),
    )
}

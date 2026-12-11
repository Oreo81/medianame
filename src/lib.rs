//! medianame — renomme films et épisodes de séries à partir des bases TMDb / TVmaze.
//!
//! Copyright (C) 2026. Distribué sous GPL v2 (voir LICENSE). Une partie de la logique de
//! détection est portée depuis le code source GPL de FileBot (révision d'avril 2016).

pub mod config;
pub mod engine;
pub mod format;
pub mod mediainfo;
pub mod providers;
pub mod release;
pub mod rename;
pub mod shell;
pub mod similarity;
pub mod sxe;

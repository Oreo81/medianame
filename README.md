# medianame

Renomme films et épisodes de séries d'après **TMDb** (films + séries, titres en français)
et **TVmaze** (séries, sans clé). Écrit en Rust.

La logique de détection (motifs `S01E02`, `1x02`, `Season 1 Episode 2`, nettoyage des noms
de release, similarité de noms) est portée depuis le **code source GPL de FileBot**
(dernière révision publique, avril 2016). Ce projet est donc distribué sous **GPL v2**
(voir `LICENSE`). Le FileBot commercial actuel n'a pas été décompilé.

## Télécharger

Dernière version : <https://github.com/Oreo81/medianame/releases/latest>

- `medianame-setup-X.Y.Z.exe` : installateur (menu Démarrer, icône sur le Bureau en option,
  désinstallation via les Paramètres Windows) ;
- `medianame-X.Y.Z-windows-x64.zip` : version portable, rien à installer.

Les exécutables ne sont pas signés : Windows SmartScreen peut afficher un avertissement
(« Informations complémentaires » → « Exécuter quand même »).

Publier une nouvelle version : changer `version` dans `Cargo.toml`, puis
`git tag v0.2.0 && git push origin v0.2.0` ; GitHub Actions compile et publie la release.

## Compiler soi-même

```powershell
cargo build --release
# binaire : target\release\medianame.exe
```

Pour les films (et les séries en français), crée une clé gratuite sur
<https://www.themoviedb.org/settings/api> puis :

```powershell
setx TMDB_API_KEY "ta_cle"   # clé v3 ou jeton v4 (« eyJ… »), puis rouvre le terminal
```

## Interface graphique

`target\release\medianame-gui.exe` : glisse des vidéos ou des dossiers dans la fenêtre,
clique **Chercher les noms**, vérifie la colonne « Nouveau nom », puis **Renommer**.
**Annuler le dernier renommage** remet tout en place.

La clé TMDb se colle dans **Réglages et clé TMDb** en haut de la fenêtre (bouton *Tester*
pour la vérifier). Elle est enregistrée avec les autres réglages dans
`%APPDATA%\medianame\config.json`, que la ligne de commande utilise aussi.

## Ligne de commande

```powershell
# simulation (par défaut) : rien n'est modifié
medianame rename D:\Telechargements

# appliquer : déplace/renomme (aussi : copy, hardlink)
medianame rename D:\Telechargements --action move -o D:\Medias `
  --movie-format "Films/{n} ({y}) [tmdbid-{id}]/{n} ({y}) {voix} {qualite}" `
  --series-format "Series/{n}/Saison {s}/{n} - {s00e00} - {t}"

medianame revert     # annule le dernier lot
medianame history    # historique (%APPDATA%\medianame\history.jsonl)
medianame parse D:\Telechargements   # ce qui est détecté, sans connexion
```

Options utiles : `--mode movie|tv` (forcer le type ; `tv` accepte aussi les numéros
seuls comme « One Piece - 1071 »), `--db tvmaze|tmdb`, `--lang en-US`, `--min-score 0.5`.

Les sous-titres à côté de la vidéo (`Film.srt`, `Film.fr.srt`…) suivent automatiquement.

### Variables des modèles

- Films : `{n}` titre, `{y}` année, `{ny}` « Titre (Année) », `{id}`, `{db}`, `{voix}` (MULTi / VF / VOSTFR / VO), `{qualite}` (2160p / 1080p / 720p…), `{langues}`
- Épisodes : `{n}` série, `{y}`, `{ny}`, `{s}`, `{e}`, `{s00}`, `{e00}`, `{s00e00}`,
  `{sxe}`, `{t}` titre de l'épisode, `{d}` date de diffusion, `{id}`, `{db}`, `{voix}`, `{qualite}`

`/` crée des dossiers. Les caractères interdits sous Windows sont retirés (`:` devient ` - `).

## Différences avec FileBot

Pas d'expressions Groovy (seulement des variables), pas d'AniDB, d'OpenSubtitles ni
d'AcoustID. Les infos techniques (`{voix}`, `{qualite}`) sont lues directement dans les
en-têtes MKV/MP4, sans MediaInfo ; pour les autres formats (AVI…), d'après le nom du fichier.

## Structure

| Fichier | Rôle | Origine |
|---|---|---|
| `src/sxe.rs` | détection saison/épisode | porté de `SeasonEpisodeMatcher.java` |
| `src/release.rs` | nettoyage des noms, année | motifs de `ReleaseInfo.properties` |
| `src/similarity.rs` | similarité (tri-grammes) | approche de `NameSimilarityMetric.java` |
| `src/providers.rs` | TMDb, TVmaze | original |
| `src/format.rs` | modèles de nommage | original |
| `src/rename.rs` | actions + historique/annulation | original |

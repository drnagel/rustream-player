//! Ajustes propios de Rustream (los que no maneja stremio-core), en un JSON en la carpeta de datos.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

const FILE: &str = "rustream-settings.json";

/// Tamaños de caché de torrents que se ofrecen en Ajustes, en GB.
pub const CACHE_SIZES_GB: [u64; 4] = [5, 10, 20, 50];
/// Valor de `subtitle_language` cuando se eligió no ver subtítulos.
pub const SUBTITLES_OFF: &str = "off";
/// Tiempos de cierre de torrents inactivos que se ofrecen en Ajustes, en minutos.
pub const IDLE_MINUTES: [u64; 4] = [1, 3, 10, 30];

impl Settings {
    /// Color de mpv ("#RRGGBB") y nombre del color de subtítulos elegido.
    pub fn sub_color(&self) -> (&'static str, &'static str) {
        let (_, name, hex) = SUB_COLORS
            .iter()
            .find(|(key, ..)| *key == self.subtitle_color)
            .unwrap_or(&SUB_COLORS[0]);
        (hex, crate::i18n::tr(name))
    }

    /// Fondo de los subtítulos elegido y su nombre.
    pub fn sub_background(&self) -> (rustream_player::SubtitleBackground, &'static str) {
        use rustream_player::SubtitleBackground as B;
        let index = SUB_BACKGROUNDS
            .iter()
            .position(|(key, _)| *key == self.subtitle_background)
            .unwrap_or(0);
        let background = [B::Outline, B::Shadow, B::Box, B::Solid][index];
        (background, crate::i18n::tr(SUB_BACKGROUNDS[index].1))
    }
}

/// Colores de los subtítulos que se ofrecen: (clave guardada, nombre en inglés, color de mpv).
pub const SUB_COLORS: [(&str, &str, &str); 5] = [
    ("white", "White", "#FFFFFF"),
    ("yellow", "Yellow", "#FFE14D"),
    ("cyan", "Light blue", "#7FD8FF"),
    ("green", "Green", "#8CF08C"),
    ("gray", "Gray", "#C8C8C8"),
];
/// Fondos de los subtítulos que se ofrecen: (clave guardada, nombre en inglés).
pub const SUB_BACKGROUNDS: [(&str, &str); 4] = [
    ("outline", "Outline"),
    ("shadow", "Shadow"),
    ("box", "Translucent box"),
    ("solid", "Black box"),
];

/// Órdenes de la biblioteca: (clave guardada, nombre en inglés).
pub const LIBRARY_SORTS: [(&str, &str); 3] = [
    ("added", "Date added"),
    ("watched", "Last watched"),
    ("name", "Name"),
];

/// Límites de velocidad de los torrents que se ofrecen, en KB/s (0: sin límite).
pub const DOWNLOAD_LIMITS: [u32; 7] = [0, 1_000, 2_000, 5_000, 10_000, 25_000, 50_000];
pub const UPLOAD_LIMITS: [u32; 7] = [0, 100, 250, 500, 1_000, 2_000, 5_000];

/// Porcentajes que se ofrecen para dar un video por visto.
pub const WATCHED_PERCENTS: [u32; 4] = [80, 85, 90, 95];
pub const DEFAULT_WATCHED_PERCENT: u32 = 90;

/// Qué hacer con los torrents que quedaron en la carpeta anterior de la caché.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OldCache {
    /// Quedan donde están. Lo que se pidió descargar igual pasa a la carpeta nueva.
    Leave,
    Move,
    Delete,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Rustream abre los enlaces `stremio://` (botones "Install" de los sitios de addons).
    pub stremio_links: bool,
    /// El programa que abría `stremio://` antes, para restaurarlo al desactivar la opción.
    pub previous_stremio_handler: Option<String>,
    /// Tamaño máximo de la caché de torrents, en GB.
    pub cache_limit_gb: u64,
    /// Minutos sin reproducir antes de cerrar un torrent.
    pub idle_minutes: u64,
    /// Carpeta elegida para la caché de torrents (`None`: la de siempre).
    pub torrent_dir: Option<PathBuf>,
    /// Carpeta anterior de la caché y qué hacer con ella la próxima vez que se abra la app (el
    /// servidor de torrents la usa hasta entonces).
    pub old_cache: Option<(PathBuf, OldCache)>,
    /// Borrar la caché de torrents al cerrar la app (y al abrirla).
    pub clear_cache_on_exit: bool,
    /// Último idioma de subtítulos elegido ("Español", "Inglés"…), o [`SUBTITLES_OFF`] si se
    /// desactivaron. `None`: nunca se eligió.
    pub subtitle_language: Option<String>,
    /// Tamaño de los subtítulos (1 = normal).
    pub subtitle_scale: f64,
    /// Altura de los subtítulos (100 = abajo de todo, como `sub-pos` de mpv).
    pub subtitle_position: i64,
    /// Color de los subtítulos (clave de [`SUB_COLORS`]).
    pub subtitle_color: String,
    /// Fondo de los subtítulos (clave de [`SUB_BACKGROUNDS`]).
    pub subtitle_background: String,
    /// Buscar una versión nueva en GitHub un rato después de abrir la app.
    pub check_updates: bool,
    /// Idioma de la interfaz: `auto` (el del sistema), `en` o `es` (ver `i18n.rs`).
    pub language: String,
    /// Zoom de la interfaz (1 = normal; uno de `zoom::LEVELS`).
    pub zoom: f64,
    /// Idioma de audio preferido (en inglés, clave de `LANGUAGES` en `playback.rs`). `None`: la
    /// pista que el archivo marca por defecto (normalmente el idioma original).
    pub audio_language: Option<String>,
    /// Posición (en % de la duración) desde la que una película o episodio se da por visto, por
    /// los créditos. Se suma a la regla de stremio-core (70 % del tiempo realmente mirado).
    pub watched_percent: u32,
    /// Último tamaño de la ventana (lógico) y si estaba maximizada (ver `window_size.rs`).
    pub window_size: Option<(f64, f64)>,
    pub window_maximized: bool,
    /// Pasar solo al siguiente episodio al terminar uno (con una cuenta para cancelar).
    pub auto_next: bool,
    /// Agrandar la imagen hasta llenar la pantalla en lugar de dejar barras negras.
    pub fill_screen: bool,
    /// Avisar cuando sale un episodio nuevo de una serie de la biblioteca.
    pub episode_notices: bool,
    /// Orden de la biblioteca (clave de [`LIBRARY_SORTS`]) y si se muestra solo lo no visto.
    pub library_sort: String,
    pub library_unwatched: bool,
    /// Último volumen del reproductor (100 = normal, hasta 130).
    pub volume: f64,
    /// Modo noche: voces más claras y sin golpes de volumen.
    pub night_mode: bool,
    /// Límites de velocidad de los torrents, en KB/s (0: sin límite).
    pub download_limit: u32,
    pub upload_limit: u32,
    path: PathBuf,
}

/// Un límite en KB/s como lo pide el servidor: bytes por segundo, o `None` si no hay.
pub fn limit_bytes(kb: u32) -> Option<u32> {
    (kb > 0).then_some(kb * 1000)
}

impl Settings {
    /// Lee los ajustes; si el archivo no existe o está dañado, usa los valores por defecto.
    pub fn load(data_dir: &Path) -> Settings {
        let path = data_dir.join(FILE);
        let value: Value = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null);
        let limit = |key: &str, choices: &[u32]| {
            let saved = value[key].as_u64().unwrap_or(0) as u32;
            choices.iter().copied().find(|c| *c == saved).unwrap_or(0)
        };
        Settings {
            stremio_links: value["stremioLinks"].as_bool().unwrap_or(false),
            previous_stremio_handler: value["previousStremioHandler"].as_str().map(str::to_string),
            cache_limit_gb: value["cacheLimitGb"]
                .as_u64()
                .filter(|v| *v > 0)
                .unwrap_or(10),
            idle_minutes: value["idleMinutes"]
                .as_u64()
                .filter(|v| *v > 0)
                .unwrap_or(3),
            torrent_dir: value["torrentDir"]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
            old_cache: value["oldTorrentDir"]
                .as_str()
                .filter(|v| !v.is_empty())
                .and_then(|dir| {
                    let action = match value["oldTorrentDirAction"].as_str()? {
                        "leave" => OldCache::Leave,
                        "move" => OldCache::Move,
                        "delete" => OldCache::Delete,
                        _ => return None,
                    };
                    Some((PathBuf::from(dir), action))
                }),
            clear_cache_on_exit: value["clearCacheOnExit"].as_bool().unwrap_or(false),
            subtitle_language: value["subtitleLanguage"].as_str().map(str::to_string),
            subtitle_scale: value["subtitleScale"]
                .as_f64()
                .filter(|v| (0.3..=3.0).contains(v))
                .unwrap_or(1.0),
            subtitle_position: value["subtitlePosition"]
                .as_i64()
                .filter(|v| (0..=150).contains(v))
                .unwrap_or(100),
            subtitle_color: value["subtitleColor"]
                .as_str()
                .filter(|v| SUB_COLORS.iter().any(|(key, ..)| key == v))
                .unwrap_or(SUB_COLORS[0].0)
                .to_string(),
            subtitle_background: value["subtitleBackground"]
                .as_str()
                .filter(|v| SUB_BACKGROUNDS.iter().any(|(key, _)| key == v))
                .unwrap_or(SUB_BACKGROUNDS[0].0)
                .to_string(),
            check_updates: value["checkUpdates"].as_bool().unwrap_or(true),
            language: value["language"]
                .as_str()
                .filter(|v| crate::i18n::CHOICES.contains(v))
                .unwrap_or(crate::i18n::AUTO)
                .to_string(),
            zoom: value["zoom"]
                .as_f64()
                .filter(|v| (0.5..=2.0).contains(v))
                .unwrap_or(1.0),
            audio_language: value["audioLanguage"]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(str::to_string),
            watched_percent: value["watchedPercent"]
                .as_u64()
                .filter(|v| WATCHED_PERCENTS.contains(&(*v as u32)))
                .map_or(DEFAULT_WATCHED_PERCENT, |v| v as u32),
            window_size: value["lastWindowSize"]
                .as_array()
                .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))),
            window_maximized: value["lastWindowMaximized"].as_bool().unwrap_or(false),
            auto_next: value["autoNext"].as_bool().unwrap_or(true),
            fill_screen: value["fillScreen"].as_bool().unwrap_or(false),
            episode_notices: value["episodeNotices"].as_bool().unwrap_or(true),
            library_sort: value["librarySort"]
                .as_str()
                .filter(|v| LIBRARY_SORTS.iter().any(|(key, _)| key == v))
                .unwrap_or(LIBRARY_SORTS[0].0)
                .to_string(),
            library_unwatched: value["libraryUnwatched"].as_bool().unwrap_or(false),
            volume: value["volume"]
                .as_f64()
                .filter(|v| (0.0..=130.0).contains(v))
                .unwrap_or(100.0),
            night_mode: value["nightMode"].as_bool().unwrap_or(false),
            download_limit: limit("downloadLimitKb", &DOWNLOAD_LIMITS),
            upload_limit: limit("uploadLimitKb", &UPLOAD_LIMITS),
            path,
        }
    }

    /// Guarda los ajustes (escritura atómica: archivo temporal y renombrado).
    pub fn save(&self) -> std::io::Result<()> {
        let value = json!({
            "stremioLinks": self.stremio_links,
            "previousStremioHandler": self.previous_stremio_handler,
            "cacheLimitGb": self.cache_limit_gb,
            "idleMinutes": self.idle_minutes,
            "torrentDir": self.torrent_dir.as_ref().map(|d| d.to_string_lossy()),
            "oldTorrentDir": self.old_cache.as_ref().map(|(d, _)| d.to_string_lossy()),
            "oldTorrentDirAction": self.old_cache.as_ref().map(|(_, action)| match action {
                OldCache::Leave => "leave",
                OldCache::Move => "move",
                OldCache::Delete => "delete",
            }),
            "clearCacheOnExit": self.clear_cache_on_exit,
            "subtitleLanguage": self.subtitle_language,
            "subtitleScale": self.subtitle_scale,
            "subtitlePosition": self.subtitle_position,
            "subtitleColor": self.subtitle_color,
            "subtitleBackground": self.subtitle_background,
            "checkUpdates": self.check_updates,
            "language": self.language,
            "zoom": self.zoom,
            "audioLanguage": self.audio_language,
            "watchedPercent": self.watched_percent,
            "lastWindowSize": self.window_size.map(|(w, h)| [w, h]),
            "lastWindowMaximized": self.window_maximized,
            "autoNext": self.auto_next,
            "fillScreen": self.fill_screen,
            "episodeNotices": self.episode_notices,
            "librarySort": self.library_sort,
            "libraryUnwatched": self.library_unwatched,
            "volume": self.volume,
            "nightMode": self.night_mode,
            "downloadLimitKb": self.download_limit,
            "uploadLimitKb": self.upload_limit,
        });
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&value)?)?;
        std::fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let dir = std::env::temp_dir().join(format!("rustream-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut settings = Settings::load(&dir);
        assert!(!settings.stremio_links);
        assert_eq!((settings.cache_limit_gb, settings.idle_minutes), (10, 3));
        settings.stremio_links = true;
        settings.cache_limit_gb = 20;
        settings.idle_minutes = 10;
        settings.subtitle_language = Some("Español".into());
        settings.subtitle_scale = 1.2;
        settings.subtitle_position = 90;
        assert_eq!(settings.subtitle_color, "white");
        assert!(settings.check_updates);
        settings.subtitle_color = "yellow".into();
        settings.subtitle_background = "box".into();
        settings.check_updates = false;
        assert_eq!(settings.language, "auto");
        settings.language = "es".into();
        assert_eq!(
            (settings.zoom, settings.audio_language.as_deref()),
            (1.0, None)
        );
        settings.zoom = 1.25;
        settings.audio_language = Some("Japanese".into());
        assert!(settings.torrent_dir.is_none() && !settings.clear_cache_on_exit);
        settings.torrent_dir = Some(PathBuf::from("/tmp/Rustream torrents"));
        settings.clear_cache_on_exit = true;
        settings.old_cache = Some((PathBuf::from("/tmp/old"), OldCache::Move));
        settings.previous_stremio_handler = Some("stremio.desktop".into());
        assert!(settings.auto_next && settings.episode_notices);
        settings.auto_next = false;
        settings.episode_notices = false;
        settings.fill_screen = true;
        settings.library_sort = "name".into();
        settings.library_unwatched = true;
        assert_eq!((settings.volume, settings.night_mode), (100.0, false));
        assert_eq!((settings.download_limit, settings.upload_limit), (0, 0));
        settings.volume = 85.0;
        settings.night_mode = true;
        settings.download_limit = 5_000;
        settings.upload_limit = 250;
        settings.save().unwrap();
        assert_eq!(Settings::load(&dir), settings);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

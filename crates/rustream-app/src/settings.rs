//! Ajustes propios de Rustream (los que no maneja stremio-core), en un JSON en la carpeta de datos.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

const FILE: &str = "rustream-settings.json";

/// Tamaños de caché de torrents que se ofrecen en Ajustes, en GB.
pub const CACHE_SIZES_GB: [u64; 4] = [5, 10, 20, 50];
/// Tiempos de cierre de torrents inactivos que se ofrecen en Ajustes, en minutos.
pub const IDLE_MINUTES: [u64; 4] = [1, 3, 10, 30];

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
    path: PathBuf,
}

impl Settings {
    /// Lee los ajustes; si el archivo no existe o está dañado, usa los valores por defecto.
    pub fn load(data_dir: &Path) -> Settings {
        let path = data_dir.join(FILE);
        let value: Value = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null);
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
        settings.previous_stremio_handler = Some("stremio.desktop".into());
        settings.save().unwrap();
        assert_eq!(Settings::load(&dir), settings);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

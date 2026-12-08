//! Ajustes propios de Rustream (los que no maneja stremio-core), en un JSON en la carpeta de datos.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

const FILE: &str = "rustream-settings.json";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// Rustream abre los enlaces `stremio://` (botones "Install" de los sitios de addons).
    pub stremio_links: bool,
    /// El programa que abría `stremio://` antes, para restaurarlo al desactivar la opción.
    pub previous_stremio_handler: Option<String>,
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
            path,
        }
    }

    /// Guarda los ajustes (escritura atómica: archivo temporal y renombrado).
    pub fn save(&self) -> std::io::Result<()> {
        let value = json!({
            "stremioLinks": self.stremio_links,
            "previousStremioHandler": self.previous_stremio_handler,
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
        settings.stremio_links = true;
        settings.previous_stremio_handler = Some("stremio.desktop".into());
        settings.save().unwrap();
        assert_eq!(Settings::load(&dir), settings);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

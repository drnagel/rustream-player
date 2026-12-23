//! Lo que se eligió en el reproductor para cada título (audio, subtítulos y velocidad), para que
//! los demás episodios de una serie sigan igual. Es la misma idea que `title_prefs.rs` del
//! escritorio (que no se toca); acá los idiomas se guardan con el código que da Media3 ("es").

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const FILE: &str = "rustream-titles.json";
/// Títulos que se recuerdan como mucho (se olvidan los que hace más que no se cambian).
const LIMIT: usize = 500;

/// Una pista de audio, por lo que se repite entre episodios: el número puede cambiar.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct AudioChoice {
    pub language: Option<String>,
    /// El nombre de la pista ("Latino"), que distingue dos del mismo idioma.
    pub label: Option<String>,
}

/// Lo guardado de un título; lo que es `None` sigue a Ajustes (o es normal).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(default)]
pub struct TitlePrefs {
    pub audio: Option<AudioChoice>,
    /// Idioma de los subtítulos, u "off".
    pub subtitles: Option<String>,
    pub speed: Option<f32>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(flatten)]
    prefs: TitlePrefs,
    /// Cuándo se cambió por última vez (segundos desde 1970).
    #[serde(default)]
    changed: u64,
}

#[derive(Default)]
struct Store {
    file: PathBuf,
    titles: HashMap<String, Saved>,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

impl Store {
    fn open(data_dir: &Path) -> Store {
        let file = data_dir.join(FILE);
        let titles = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Store { file, titles }
    }

    fn get(&self, id: &str) -> TitlePrefs {
        self.titles
            .get(id)
            .map(|s| s.prefs.clone())
            .unwrap_or_default()
    }

    /// Cambia lo guardado de un título; devuelve si cambió algo.
    fn edit(&mut self, id: &str, change: impl FnOnce(&mut TitlePrefs)) -> bool {
        let mut prefs = self.get(id);
        change(&mut prefs);
        if id.is_empty() || self.get(id) == prefs {
            return false;
        }
        let changed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        self.titles.insert(id.to_string(), Saved { prefs, changed });
        if self.titles.len() > LIMIT {
            let oldest = self
                .titles
                .iter()
                .filter(|(key, _)| *key != id)
                .min_by_key(|(_, s)| s.changed)
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                self.titles.remove(&oldest);
            }
        }
        true
    }

    fn save(&self) -> std::io::Result<()> {
        crate::write_json(&self.file, &self.titles)
    }
}

pub(crate) fn init(data_dir: &Path) {
    *crate::lock(&STORE) = Some(Store::open(data_dir));
}

pub(crate) fn get(id: &str) -> TitlePrefs {
    crate::lock(&STORE)
        .as_ref()
        .map(|s| s.get(id))
        .unwrap_or_default()
}

pub(crate) fn edit(id: &str, change: impl FnOnce(&mut TitlePrefs)) {
    let mut guard = crate::lock(&STORE);
    let Some(store) = guard.as_mut() else {
        return;
    };
    if store.edit(id, change) {
        if let Err(e) = store.save() {
            log::warn!("couldn't save the choices for {id}: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_each_title() {
        let dir = std::env::temp_dir().join(format!("rustream-ffi-titles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::open(&dir);
        assert_eq!(store.get("tt1"), TitlePrefs::default());
        assert!(store.edit("tt1", |p| p.speed = Some(1.5)));
        assert!(store.edit("tt1", |p| p.subtitles = Some("off".into())));
        // Lo mismo otra vez no es un cambio, y sin id no se guarda nada.
        assert!(!store.edit("tt1", |p| p.speed = Some(1.5)));
        assert!(!store.edit("", |p| p.speed = Some(2.0)));
        store.save().unwrap();
        let mut store = Store::open(&dir);
        let saved = store.get("tt1");
        assert_eq!(
            (saved.speed, saved.subtitles.as_deref(), saved.audio),
            (Some(1.5), Some("off"), None)
        );
        for i in 0..LIMIT + 5 {
            store.edit(&format!("x{i}"), |p| p.speed = Some(2.0));
        }
        assert_eq!(store.titles.len(), LIMIT);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

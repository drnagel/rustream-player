//! Lo que se eligió en el reproductor para cada título (audio, subtítulos y velocidad), para que
//! los demás episodios de una serie sigan igual.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Nombre del archivo, sin `.json` (también lo usa la copia de seguridad).
pub const KEY: &str = "rustream-titles";
/// Títulos que se recuerdan como mucho (se olvidan los que hace más que no se cambian).
const LIMIT: usize = 500;

/// Una pista de audio, por lo que se repite entre episodios: el número puede cambiar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioChoice {
    /// Idioma, en inglés (clave de `LANGUAGES` en `playback.rs`), si la pista lo dice.
    pub language: Option<String>,
    pub title: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TitlePrefs {
    pub audio: Option<AudioChoice>,
    /// Idioma de los subtítulos, en inglés, o `off`.
    pub subtitles: Option<String>,
    pub speed: Option<f64>,
    /// Cuándo se cambió por última vez (segundos desde 1970).
    changed: u64,
}

#[derive(Default)]
struct Store {
    file: PathBuf,
    titles: HashMap<String, TitlePrefs>,
}

thread_local! {
    static STORE: RefCell<Store> = RefCell::new(Store::default());
}

pub fn init(data_dir: &Path) {
    let file = data_dir.join(format!("{KEY}.json"));
    let titles = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    STORE.with(|s| *s.borrow_mut() = Store { file, titles });
}

pub fn get(id: &str) -> TitlePrefs {
    STORE.with(|s| s.borrow().titles.get(id).cloned().unwrap_or_default())
}

/// Cambia lo guardado de un título. Sin id (un enlace pegado, un archivo) no guarda nada.
pub fn edit(id: &str, change: impl FnOnce(&mut TitlePrefs)) {
    if id.is_empty() {
        return;
    }
    STORE.with(|s| {
        let mut store = s.borrow_mut();
        let mut prefs = store.titles.get(id).cloned().unwrap_or_default();
        change(&mut prefs);
        if store.titles.get(id) == Some(&prefs) {
            return;
        }
        prefs.changed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        store.titles.insert(id.to_string(), prefs);
        if store.titles.len() > LIMIT {
            let oldest = store
                .titles
                .iter()
                .filter(|(key, _)| *key != id)
                .min_by_key(|(_, p)| p.changed)
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                store.titles.remove(&oldest);
            }
        }
        let tmp = store.file.with_extension("tmp");
        let saved = serde_json::to_vec(&store.titles)
            .map_err(std::io::Error::from)
            .and_then(|json| std::fs::write(&tmp, json))
            .and_then(|()| std::fs::rename(&tmp, &store.file));
        if let Err(e) = saved {
            eprintln!("[títulos] no se pudo guardar: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_each_title() {
        let dir = std::env::temp_dir().join(format!("rustream-titles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        init(&dir);
        assert_eq!(get("tt1"), TitlePrefs::default());
        edit("tt1", |p| p.speed = Some(1.5));
        edit("tt1", |p| p.subtitles = Some("off".into()));
        edit("", |p| p.speed = Some(2.0));
        init(&dir);
        let saved = get("tt1");
        assert_eq!(
            (saved.speed, saved.subtitles.as_deref()),
            (Some(1.5), Some("off"))
        );
        assert_eq!(get(""), TitlePrefs::default());
        for i in 0..LIMIT + 5 {
            edit(&format!("x{i}"), |p| p.speed = Some(2.0));
        }
        STORE.with(|s| assert_eq!(s.borrow().titles.len(), LIMIT));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

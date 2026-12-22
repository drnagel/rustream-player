//! Cuánto se bajó de cada torrent, para mostrarlo en las fuentes del detalle ("Bajado 100 %").
//!
//! El servidor solo conoce los torrents abiertos: al cerrarlos (o al cerrar la app) se pierde
//! el dato. Por eso, mientras se reproduce, se anota el avance del archivo en
//! `rustream-downloads.json` (un número por infoHash y archivo). Si la carpeta del torrent ya
//! no está en la caché (se liberó espacio), el dato no se muestra.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const FILE: &str = "rustream-downloads.json";
/// Cada cuánto se guarda en disco mientras cambia.
const SAVE_EVERY: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Downloads {
    file: PathBuf,
    torrent_dir: PathBuf,
    /// Carpeta anterior de la caché, mientras se mueven sus torrents a la nueva.
    moving_from: Option<PathBuf>,
    progress: HashMap<String, f32>,
    dirty: bool,
    saved_at: Option<Instant>,
}

thread_local! {
    static DOWNLOADS: RefCell<Downloads> = RefCell::new(Downloads::default());
}

/// La clave de un archivo de un torrent: `infoHash/índice` (`-` si el addon no dijo el archivo).
fn key(hash: &str, file: Option<usize>) -> String {
    match file {
        Some(file) => format!("{}/{file}", hash.to_ascii_lowercase()),
        None => format!("{}/-", hash.to_ascii_lowercase()),
    }
}

/// Lee lo guardado. `torrent_dir` es la caché de torrents (una carpeta por infoHash).
pub fn init(data_dir: PathBuf, torrent_dir: PathBuf, moving_from: Option<PathBuf>) {
    let file = data_dir.join(FILE);
    let progress = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    DOWNLOADS.with(|d| {
        *d.borrow_mut() = Downloads {
            file,
            torrent_dir,
            moving_from,
            progress,
            ..Default::default()
        }
    });
}

/// Anota el avance (0 a 1) del archivo que se está bajando.
pub fn record(hash: &str, file: Option<usize>, progress: f64) {
    DOWNLOADS.with(|d| {
        let mut d = d.borrow_mut();
        let progress = progress.clamp(0.0, 1.0) as f32;
        let entry = d.progress.entry(key(hash, file)).or_insert(0.0);
        // Una vez completo, un torrent reabierto empieza en 0 % mientras revisa las piezas:
        // no se pisa lo anotado con un valor menor.
        if progress > *entry + 0.001 {
            *entry = progress;
            d.dirty = true;
        }
        if d.dirty && d.saved_at.is_none_or(|t| t.elapsed() >= SAVE_EVERY) {
            save(&mut d);
        }
    });
}

/// Guarda lo pendiente (al dejar de reproducir).
pub fn flush() {
    DOWNLOADS.with(|d| {
        let mut d = d.borrow_mut();
        if d.dirty {
            save(&mut d);
        }
    });
}

fn save(d: &mut Downloads) {
    // Se olvidan los torrents que ya no están en la caché.
    let (dir, old) = (d.torrent_dir.clone(), d.moving_from.clone());
    d.progress.retain(|key, _| {
        key.split('/').next().is_some_and(|hash| {
            dir.join(hash).is_dir() || old.as_ref().is_some_and(|o| o.join(hash).is_dir())
        })
    });
    if let Ok(json) = serde_json::to_vec(&d.progress) {
        let _ = std::fs::write(&d.file, json);
    }
    d.dirty = false;
    d.saved_at = Some(Instant::now());
}

/// Lo bajado de un archivo, si se anotó y su carpeta sigue en la caché.
pub fn get(hash: &str, file: Option<usize>) -> Option<f32> {
    DOWNLOADS.with(|d| {
        let d = d.borrow();
        let progress = *d.progress.get(&key(hash, file))?;
        d.torrent_dir
            .join(hash.to_ascii_lowercase())
            .is_dir()
            .then_some(progress)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_forgets_cleared_torrents() {
        let dir = std::env::temp_dir().join(format!("rustream-downloads-{}", std::process::id()));
        let torrents = dir.join("torrents");
        std::fs::create_dir_all(torrents.join("aa")).unwrap();
        init(dir.clone(), torrents.clone(), None);
        record("AA", Some(3), 0.5);
        record("aa", Some(3), 0.2);
        record("bb", None, 1.0);
        assert_eq!(get("aa", Some(3)), Some(0.5));
        // "bb" no tiene carpeta en la caché.
        assert_eq!(get("bb", None), None);
        flush();
        init(dir.clone(), torrents, None);
        assert_eq!(get("aa", Some(3)), Some(0.5));
        let _ = std::fs::remove_dir_all(dir);
    }
}

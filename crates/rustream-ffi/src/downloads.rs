//! Cuánto se bajó de cada torrent, para mostrarlo en las fuentes de la ficha ("Descargada").
//!
//! El servidor solo conoce los torrents abiertos: al cerrarlos (o al cerrar la app) se pierde el
//! dato. Por eso, mientras se reproduce, se anota el avance del archivo en
//! `rustream-downloads.json` (un número por infoHash y archivo). Si la carpeta del torrent ya no
//! está en la caché (se vació), el dato no se muestra. Es el mismo criterio del escritorio.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const FILE: &str = "rustream-downloads.json";
/// Cada cuánto se guarda en disco mientras cambia.
const SAVE_EVERY: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Downloads {
    file: PathBuf,
    torrent_dir: PathBuf,
    progress: HashMap<String, f32>,
    dirty: bool,
    saved_at: Option<Instant>,
}

static DOWNLOADS: Mutex<Option<Downloads>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Downloads) -> T) -> Option<T> {
    let mut guard = DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_mut().map(f)
}

/// La clave de un archivo de un torrent: `infoHash/índice` (`-` si el addon no dijo el archivo).
pub(crate) fn key(hash: &str, file: Option<usize>) -> String {
    match file {
        Some(file) => format!("{}/{file}", hash.to_ascii_lowercase()),
        None => format!("{}/-", hash.to_ascii_lowercase()),
    }
}

/// El infoHash y el archivo de una clave.
pub(crate) fn parse_key(key: &str) -> Option<(String, Option<usize>)> {
    let (hash, file) = key.split_once('/')?;
    Some((hash.to_string(), file.parse().ok()))
}

/// Si hay otros archivos bajados del mismo torrent.
pub(crate) fn has_others(hash: &str, file: Option<usize>) -> bool {
    let own = key(hash, file);
    with(|d| {
        let mut all = d.progress.iter();
        all.any(|(key, part)| *key != own && key.starts_with(hash) && *part > 0.0)
    })
    .unwrap_or(false)
}

/// Olvida los archivos de un torrent que se borraron para hacer lugar: todos menos el que se
/// reproduce.
pub(crate) fn forget_others(trimmed: &str, playing: &str, file: Option<usize>) {
    let own = key(playing, file);
    with(|d| {
        d.progress
            .retain(|key, _| *key == own || !key.starts_with(trimmed));
        save(d);
    });
}

/// Olvida lo bajado de un archivo, que se borró.
pub(crate) fn forget(key: &str) {
    with(|d| {
        d.progress.remove(key);
        save(d);
    });
}

/// Lee lo guardado. `torrent_dir` es la caché de torrents (una carpeta por infoHash).
pub(crate) fn init(data_dir: PathBuf, torrent_dir: PathBuf) {
    let file = data_dir.join(FILE);
    let progress = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut guard = DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(Downloads {
        file,
        torrent_dir,
        progress,
        ..Default::default()
    });
    drop(guard);
    forget_missing();
}

/// Olvida los torrents que ya no están en la caché. Hay que llamarla cada vez que se vacía: si
/// el torrent se abre de nuevo su carpeta vuelve a existir, y se mostraría lo bajado antes.
pub(crate) fn forget_missing() {
    with(save);
}

/// Anota el avance (0 a 1) del archivo que se está bajando.
pub(crate) fn record(hash: &str, file: Option<usize>, progress: f64) {
    with(|d| {
        let progress = progress.clamp(0.0, 1.0) as f32;
        let entry = d.progress.entry(key(hash, file)).or_insert(0.0);
        // Una vez completo, un torrent reabierto empieza en 0 % mientras revisa las piezas: no
        // se pisa lo anotado con un valor menor.
        if progress > *entry + 0.001 {
            *entry = progress;
            d.dirty = true;
        }
        if d.dirty && d.saved_at.is_none_or(|t| t.elapsed() >= SAVE_EVERY) {
            save(d);
        }
    });
}

/// Guarda lo pendiente (al dejar de reproducir).
pub(crate) fn flush() {
    with(|d| {
        if d.dirty {
            save(d);
        }
    });
}

fn save(d: &mut Downloads) {
    // Se olvidan los torrents que ya no están en la caché.
    let dir = d.torrent_dir.clone();
    d.progress.retain(|key, _| {
        key.split('/')
            .next()
            .is_some_and(|hash| dir.join(hash).is_dir())
    });
    if let Ok(json) = serde_json::to_vec(&d.progress) {
        let _ = std::fs::write(&d.file, json);
    }
    d.dirty = false;
    d.saved_at = Some(Instant::now());
}

/// Lo bajado de un archivo (0 a 1), si se anotó y su carpeta sigue en la caché.
pub(crate) fn get(hash: &str, file: Option<usize>) -> Option<f32> {
    with(|d| {
        let progress = *d.progress.get(&key(hash, file))?;
        d.torrent_dir
            .join(hash.to_ascii_lowercase())
            .is_dir()
            .then_some(progress)
    })
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_forgets_cleared_torrents() {
        let dir = std::env::temp_dir().join(format!("rustreamtv-downloads-{}", std::process::id()));
        let torrents = dir.join("torrents");
        std::fs::create_dir_all(torrents.join("aa")).unwrap();
        init(dir.clone(), torrents.clone());
        record("AA", Some(3), 0.5);
        record("aa", Some(3), 0.2);
        record("bb", None, 1.0);
        assert_eq!(get("aa", Some(3)), Some(0.5));
        // "bb" no tiene carpeta en la caché.
        assert_eq!(get("bb", None), None);
        flush();
        init(dir.clone(), torrents.clone());
        assert_eq!(get("aa", Some(3)), Some(0.5));
        // Se vació la caché y el torrent se abrió de nuevo: lo bajado antes ya no vale.
        std::fs::remove_dir_all(torrents.join("aa")).unwrap();
        forget_missing();
        std::fs::create_dir_all(torrents.join("aa")).unwrap();
        assert_eq!(get("aa", Some(3)), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}

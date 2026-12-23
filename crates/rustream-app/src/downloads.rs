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
    /// Lo anotado de la carpeta elegida, si hoy no está (un disco desconectado): no se muestra y
    /// se vuelve a guardar tal cual.
    away: HashMap<String, f32>,
    dirty: bool,
    saved_at: Option<Instant>,
}

thread_local! {
    static DOWNLOADS: RefCell<Downloads> = RefCell::new(Downloads::default());
}

/// La clave de un archivo de un torrent: `infoHash/índice` (`-` si el addon no dijo el archivo).
pub fn key(hash: &str, file: Option<usize>) -> String {
    match file {
        Some(file) => format!("{}/{file}", hash.to_ascii_lowercase()),
        None => format!("{}/-", hash.to_ascii_lowercase()),
    }
}

/// El infoHash y el archivo de una clave.
pub fn parse_key(key: &str) -> Option<(String, Option<usize>)> {
    let (hash, file) = key.split_once('/')?;
    Some((hash.to_string(), file.parse().ok()))
}

/// Si hay otros archivos bajados del mismo torrent.
pub fn has_others(hash: &str, file: Option<usize>) -> bool {
    let own = key(hash, file);
    DOWNLOADS.with(|d| {
        let d = d.borrow();
        let mut all = d.progress.iter();
        all.any(|(key, part)| *key != own && key.starts_with(hash) && *part > 0.0)
    })
}

/// Olvida lo bajado de un archivo, que se borró.
pub fn forget(key: &str) {
    DOWNLOADS.with(|d| {
        let mut d = d.borrow_mut();
        d.progress.remove(key);
        save(&mut d);
    });
}

/// Olvida los torrents que ya no están en la caché. Hay que llamarla cada vez que se vacía: si
/// el torrent se abre de nuevo su carpeta vuelve a existir, y se mostraría lo bajado antes.
pub fn forget_missing() {
    DOWNLOADS.with(|d| save(&mut d.borrow_mut()));
}

/// Terminó de pasarse lo de la carpeta anterior de la caché: lo que no pasó se olvida.
pub fn moved() {
    DOWNLOADS.with(|d| d.borrow_mut().moving_from = None);
    forget_missing();
}

/// Lee lo guardado. `torrent_dir` es la caché de torrents (una carpeta por infoHash); `away`, si
/// es la de siempre porque la elegida hoy no está.
pub fn init(data_dir: PathBuf, torrent_dir: PathBuf, moving_from: Option<PathBuf>, away: bool) {
    let file = data_dir.join(FILE);
    let saved: HashMap<String, f32> = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let (away, progress) = saved.into_iter().partition(|(key, _)| {
        away && !parse_key(key).is_some_and(|(hash, _)| torrent_dir.join(hash).is_dir())
    });
    DOWNLOADS.with(|d| {
        *d.borrow_mut() = Downloads {
            file,
            torrent_dir,
            moving_from,
            progress,
            away,
            ..Default::default()
        }
    });
    forget_missing();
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
    let mut all = d.progress.clone();
    all.extend(d.away.clone());
    if let Ok(json) = serde_json::to_vec(&all) {
        let _ = std::fs::write(&d.file, json);
    }
    d.dirty = false;
    d.saved_at = Some(Instant::now());
}

/// Lo bajado de un archivo, si se anotó y su carpeta sigue en la caché (o en la anterior,
/// mientras se pasa).
pub fn get(hash: &str, file: Option<usize>) -> Option<f32> {
    DOWNLOADS.with(|d| {
        let d = d.borrow();
        let progress = *d.progress.get(&key(hash, file))?;
        let hash = hash.to_ascii_lowercase();
        let mut dirs = [Some(&d.torrent_dir), d.moving_from.as_ref()]
            .into_iter()
            .flatten();
        dirs.any(|dir| dir.join(&hash).is_dir()).then_some(progress)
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
        init(dir.clone(), torrents.clone(), None, false);
        record("AA", Some(3), 0.5);
        record("aa", Some(3), 0.2);
        record("bb", None, 1.0);
        assert_eq!(get("aa", Some(3)), Some(0.5));
        // "bb" no tiene carpeta en la caché.
        assert_eq!(get("bb", None), None);
        flush();
        init(dir.clone(), torrents.clone(), None, false);
        assert_eq!(get("aa", Some(3)), Some(0.5));
        // La carpeta elegida no está: no se muestra, pero tampoco se pierde.
        init(dir.clone(), dir.join("otra"), None, true);
        assert_eq!(get("aa", Some(3)), None);
        flush();
        init(dir.clone(), torrents.clone(), None, false);
        assert_eq!(get("aa", Some(3)), Some(0.5));
        // Se vació la caché y el torrent se abrió de nuevo: lo bajado antes ya no vale.
        std::fs::remove_dir_all(torrents.join("aa")).unwrap();
        forget_missing();
        std::fs::create_dir_all(torrents.join("aa")).unwrap();
        assert_eq!(get("aa", Some(3)), None);
        // Otros archivos del mismo torrent, y olvidar uno solo.
        record("aa", Some(1), 0.3);
        assert!(!has_others("aa", Some(1)) && has_others("aa", Some(2)));
        forget(&key("aa", Some(1)));
        assert_eq!(get("aa", Some(1)), None);
        assert_eq!(parse_key("aa/-"), Some(("aa".into(), None)));
        let _ = std::fs::remove_dir_all(dir);
    }
}

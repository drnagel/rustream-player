//! Descargas pedidas a mano: un torrent se baja entero antes de verlo y se conserva hasta que se
//! borra (la caché común se vacía sola). Lo pedido se guarda en `rustream-preloads.json`.
//!
//! Un hilo revisa cada segundo mientras haya algo para bajar: pide las descargas al servidor, las
//! frena mientras se mira otra cosa (en un equipo chico el video se trabaría) y anota el avance.
//! Un archivo ya bajado se reproduce directo del disco, sin pasar por el servidor.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rustream_env::stremio_core::models::common::Loadable;
use rustream_env::stremio_core::types::resource::{Stream, StreamSource as CoreSource};
use rustream_env::DesktopEnv;
use rustream_server::Saved;
use serde::{Deserialize, Serialize};

use crate::state::{title_card, TitleCard};
use crate::{core, downloads, invalid, lock, torrents, CoreError};

const FILE: &str = "rustream-preloads.json";
/// Cuántas se bajan a la vez; las demás esperan su turno.
const AT_ONCE: usize = 2;
/// Tope de velocidad mientras no se reproduce nada ni se toca el control.
const SPEED_LIMIT: u32 = 6 * 1024 * 1024;
/// Tope mientras se usa la app: en una caja chica, con el otro los menús se mueven al doble de lento.
const BUSY_SPEED_LIMIT: u32 = 1024 * 1024;
/// Cuánto después de la última tecla se vuelve a bajar rápido.
const BUSY_TIME: Duration = Duration::from_secs(4);
const TICK: Duration = Duration::from_secs(1);
/// Al abrir la app se deja cargar Inicio antes de seguir con lo pendiente.
const START_DELAY: Duration = Duration::from_secs(10);

/// Cómo va una descarga.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum DownloadStatus {
    /// Buscando los datos del torrent, o revisando lo que ya estaba bajado.
    #[default]
    Preparing,
    Downloading,
    /// Espera a que termine otra, o lo que se está reproduciendo.
    Waiting,
    Stopped,
    /// No entra en la caché.
    NoSpace,
    Done,
}

impl DownloadStatus {
    /// Si hay que seguir bajándola.
    fn pending(self) -> bool {
        matches!(self, Self::Preparing | Self::Downloading | Self::Waiting)
    }
}

/// Una descarga, para mostrarla en su fuente (la misma `key` que `StreamItem::download_key`).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DownloadItem {
    pub key: String,
    pub status: DownloadStatus,
    pub percent: u8,
    /// Bytes por segundo.
    pub speed: u64,
    /// Bytes ya bajados.
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Preload {
    hash: String,
    file: Option<usize>,
    trackers: Vec<String>,
    must_include: Vec<String>,
    /// Tamaño del archivo en bytes (0 si todavía no se sabe).
    size: u64,
    status: DownloadStatus,
    /// Dónde quedó el archivo, si ya está completo.
    path: Option<PathBuf>,
    /// Si está guardado en partes (ver `parts.rs` en el servidor): qué archivo del torrent es. En ese
    /// caso `path` es la carpeta de las partes.
    parts: Option<usize>,
    /// Nombre del archivo.
    file_name: Option<String>,
    kind: String,
    meta_id: String,
    video_id: String,
    name: String,
    poster: Option<String>,
    /// Se muestra en "Seguir viendo" hasta que se reproduce (ahí ya lo muestra el core) o se quita.
    in_continue: bool,
    #[serde(skip)]
    speed: u64,
}

impl Preload {
    fn key(&self) -> String {
        downloads::key(&self.hash, self.file)
    }

    fn progress(&self) -> f32 {
        match self.status {
            DownloadStatus::Done => 1.0,
            _ => downloads::get(&self.hash, self.file).unwrap_or(0.0),
        }
    }

    fn set_saved(&mut self, saved: Option<Saved>, name: Option<String>) {
        (self.path, self.parts) = match saved {
            Some(Saved::File(path)) => (Some(path), None),
            Some(Saved::Parts { dir, file }) => (Some(dir), Some(file)),
            None => (None, None),
        };
        self.file_name = name;
    }

    /// El lugar que hay que reservarle: entero si se va a terminar de bajar.
    fn room(&self) -> u64 {
        match self.status {
            DownloadStatus::NoSpace => 0,
            DownloadStatus::Stopped => (self.size as f64 * f64::from(self.progress())) as u64,
            _ => self.size,
        }
    }
}

#[derive(Default)]
struct Store {
    file: PathBuf,
    /// De la más vieja a la más nueva.
    items: Vec<Preload>,
    running: bool,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);
/// La última vez que se tocó el control.
static LAST_KEY: Mutex<Option<Instant>> = Mutex::new(None);

fn with<T: Default>(f: impl FnOnce(&mut Store) -> T) -> T {
    lock(&STORE).as_mut().map(f).unwrap_or_default()
}

impl Store {
    /// Lee lo guardado y olvida lo que ya no está en la caché.
    fn open(data_dir: &Path, torrent_dir: &Path) -> Store {
        let file = data_dir.join(FILE);
        let mut items: Vec<Preload> = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        items.retain(|item| match item.status {
            DownloadStatus::Done => item.path.as_ref().is_some_and(|p| p.exists()),
            DownloadStatus::Stopped => torrent_dir.join(&item.hash).is_dir(),
            DownloadStatus::NoSpace => false,
            _ => true,
        });
        Store {
            file,
            items,
            running: false,
        }
    }

    fn save(&self) {
        crate::write_later(&self.file, &self.items);
    }

    fn find(&mut self, key: &str) -> Option<&mut Preload> {
        self.items.iter_mut().find(|item| item.key() == key)
    }

    fn hashes(&self) -> HashSet<String> {
        self.items.iter().map(|item| item.hash.clone()).collect()
    }

    /// Lo reservado para las demás descargas.
    fn reserved(&self, except: &str) -> u64 {
        let others = self.items.iter().filter(|item| item.key() != except);
        others.map(Preload::room).sum()
    }
}

/// Lee lo guardado. Devuelve los torrents que no hay que borrar al vaciar la caché.
pub(crate) fn init(data_dir: &Path, torrent_dir: &Path) -> HashSet<String> {
    let mut store = Store::open(data_dir, torrent_dir);
    let hashes = store.hashes();
    let mut current = lock(&STORE);
    // Al cambiar de disco, el hilo de las descargas puede seguir andando.
    store.running = current.as_ref().is_some_and(|old| old.running);
    *current = Some(store);
    hashes
}

/// Los torrents pedidos a mano en otra carpeta de datos.
pub(crate) fn kept(data_dir: &Path, torrent_dir: &Path) -> HashSet<String> {
    Store::open(data_dir, torrent_dir).hashes()
}

/// Sigue con lo que quedó pendiente al cerrar la app.
pub(crate) fn resume() {
    run(START_DELAY);
}

/// Baja la fuente `index` de la ficha abierta, y suma el título a "Seguir viendo".
#[uniffi::export]
pub fn download_stream(index: u32) -> Result<(), CoreError> {
    let core = core()?;
    let (stream, kind, meta_id, video_id) = {
        let view = lock(&core.view);
        let stream = view.streams.get(index as usize).map(|s| s.stream.clone());
        let (kind, meta_id) = view
            .open
            .clone()
            .ok_or_else(|| invalid("no title is open"))?;
        let video_id = view.details.as_ref().and_then(|d| d.video_id.clone());
        let video_id = video_id.unwrap_or_else(|| meta_id.clone());
        (
            stream.ok_or_else(|| invalid("unknown stream"))?,
            kind,
            meta_id,
            video_id,
        )
    };
    let card = {
        let model = core
            .runtime
            .model()
            .map_err(|_| invalid("the core is busy"))?;
        let mut metas = model.meta_details.meta_items.iter();
        metas.find_map(|m| match &m.content {
            Some(Loadable::Ready(meta)) => Some(title_card(&meta.preview)),
            _ => None,
        })
    };
    let mut item =
        preload(&stream).ok_or_else(|| invalid("only torrents can be downloaded in advance"))?;
    item.kind = kind;
    item.meta_id = meta_id;
    item.video_id = video_id;
    item.in_continue = true;
    if let Some(card) = card {
        item.name = card.name;
        item.poster = card.poster_url;
    }
    let key = item.key();
    let limit = torrents::cache_limit();
    let status = with(|store| {
        if let Some(old) = store.find(&key) {
            // El tamaño real, si ya se sabe, vale más que el que dice el addon.
            item.size = if old.size > 0 { old.size } else { item.size };
        }
        if item.size + store.reserved(&key) > limit {
            item.status = DownloadStatus::NoSpace;
            item.in_continue = false;
        }
        let status = item.status;
        store.items.retain(|i| i.key() != key);
        store.items.push(item);
        store.save();
        status
    });
    log::info!("download {key}: {status:?}");
    changed();
    run(Duration::ZERO);
    Ok(())
}

/// Se tocó el control: las descargas van más despacio por un momento, para no trabar los menús.
#[uniffi::export]
pub fn user_active() {
    let last = lock(&LAST_KEY).replace(Instant::now());
    let running = || with(|store| store.running);
    if last.is_none_or(|t| t.elapsed() > BUSY_TIME) && running() && torrents::playing().is_none() {
        torrents::set_download_limit(BUSY_SPEED_LIMIT);
    }
}

fn speed_limit() -> u32 {
    match *lock(&LAST_KEY) {
        Some(last) if last.elapsed() < BUSY_TIME => BUSY_SPEED_LIMIT,
        _ => SPEED_LIMIT,
    }
}

/// Deja de bajar, sin borrar lo bajado.
#[uniffi::export]
pub fn stop_download(key: String) {
    let stopped = with(|store| {
        let item = store.find(&key).filter(|item| item.status.pending())?;
        item.status = DownloadStatus::Stopped;
        item.speed = 0;
        let stopped = (item.hash.clone(), item.file);
        store.save();
        Some(stopped)
    });
    if let Some((hash, file)) = stopped {
        log::info!("stop the download of {key}");
        torrents::with_server(|server| server.stop_download(&hash, file));
    }
}

/// Borra lo bajado de una fuente, se haya pedido a mano o haya quedado de reproducirla.
#[uniffi::export]
pub fn delete_download(key: String) {
    let Some((hash, file)) = downloads::parse_key(&key) else {
        return;
    };
    let shared = with(|store| {
        store.items.retain(|item| item.key() != key);
        store.save();
        store.items.iter().any(|item| item.hash == hash)
    }) || downloads::has_others(&hash, file);
    changed();
    // Una temporada entera viene en un torrent: si hay otros episodios bajados, se borra solo este.
    let only = file.filter(|_| shared);
    torrents::with_server(|server| {
        server.remove(&hash, only, move |freed| {
            log::info!("deleted {key} ({} MB)", freed / 1_000_000);
            downloads::forget(&key);
            torrents::storage_changed();
        });
    });
}

/// Borra todas las descargas pedidas a mano.
#[uniffi::export]
pub fn delete_all_downloads() {
    let keys: Vec<String> = with(|store| store.items.iter().map(Preload::key).collect());
    keys.into_iter().for_each(delete_download);
}

/// Las descargas pedidas a mano y cómo van.
#[uniffi::export]
pub fn list_downloads() -> Vec<DownloadItem> {
    with(|store| store.items.iter().map(describe).collect())
}

fn describe(item: &Preload) -> DownloadItem {
    let progress = item.progress();
    DownloadItem {
        key: item.key(),
        status: item.status,
        percent: (progress * 100.0) as u8,
        speed: item.speed,
        bytes: (item.size as f64 * f64::from(progress)) as u64,
    }
}

/// Si hay algo en el disco (o bajándose) de esa fuente, aunque no se haya pedido a mano.
#[uniffi::export]
pub fn has_downloaded(key: String) -> bool {
    let Some((hash, file)) = downloads::parse_key(&key) else {
        return false;
    };
    downloads::get(&hash, file).is_some_and(|p| p > 0.0)
        || torrents::with_server(|server| server.status(&hash, file))
            .flatten()
            .is_some_and(|status| status.file_progress > 0.0)
}

/// Lo ya bajado de una fuente, para reproducirlo sin abrir el torrent.
pub(crate) enum Local {
    File(PathBuf),
    /// Está en partes: el archivo del torrent y su nombre.
    Parts(usize, String),
}

/// No mira el disco: se llama por cada fuente al rearmar la ficha. Que el archivo esté se comprueba
/// al arrancar, y nada lo borra sin sacarlo de la lista.
pub(crate) fn local(hash: &str, file: Option<usize>) -> Option<Local> {
    let key = downloads::key(hash, file);
    with(|store| {
        let item = store.find(&key)?;
        let path = item.path.clone()?;
        Some(match item.parts {
            Some(file) => Local::Parts(file, item.file_name.clone().unwrap_or_default()),
            None => Local::File(path),
        })
    })
}

/// Una descarga detenida que se terminó de bajar al mirarla.
pub(crate) fn finished(hash: &str, file: Option<usize>, saved: Saved, name: Option<String>) {
    let key = downloads::key(hash, file);
    with(|store| {
        let item = store.find(&key);
        if let Some(item) = item.filter(|i| i.status == DownloadStatus::Stopped) {
            item.status = DownloadStatus::Done;
            item.set_saved(Some(saved), name);
            store.save();
        }
    });
}

/// Cuánto lugar queda en la caché para una fuente, sin lo reservado para las demás descargas.
pub(crate) fn room_for(hash: &str, file: Option<usize>, limit: u64) -> u64 {
    let key = downloads::key(hash, file);
    limit.saturating_sub(with(|store| store.reserved(&key)))
}

/// "Seguir viendo" con lo que se bajó y todavía no se empezó, lo último primero.
pub(crate) fn continue_watching(started: Vec<TitleCard>) -> Vec<TitleCard> {
    let mut cards: Vec<TitleCard> = vec![];
    let waiting = with(|store| store.items.clone());
    for item in waiting.into_iter().rev().filter(|item| item.in_continue) {
        if started.iter().chain(&cards).any(|c| c.id == item.meta_id) {
            continue;
        }
        cards.push(TitleCard {
            kind: item.kind,
            id: item.meta_id,
            name: item.name,
            year: None,
            poster_url: item.poster,
        });
    }
    cards.extend(started);
    cards
}

/// El episodio bajado de una serie que todavía no se empezó.
pub(crate) fn waiting_video(meta_id: &str) -> Option<String> {
    with(|store| {
        let mut items = store.items.iter();
        items
            .find(|item| item.in_continue && item.meta_id == meta_id)
            .map(|item| item.video_id.clone())
    })
}

/// Deja de mostrar un título en "Seguir viendo" por estar bajado: todo, o solo un video.
pub(crate) fn leave_continue_watching(meta_id: &str, video_id: Option<&str>) {
    with(|store| {
        let mut left = false;
        for item in &mut store.items {
            let same = item.meta_id == meta_id && video_id.is_none_or(|v| v == item.video_id);
            left |= same && std::mem::take(&mut item.in_continue);
        }
        if left {
            store.save();
        }
    });
}

fn preload(stream: &Stream) -> Option<Preload> {
    let CoreSource::Torrent {
        info_hash,
        file_idx,
        announce,
        file_must_include,
    } = &stream.source
    else {
        return None;
    };
    Some(Preload {
        hash: torrents::hex(info_hash),
        file: file_idx.map(usize::from),
        trackers: announce.iter().map(ToString::to_string).collect(),
        must_include: file_must_include.iter().map(ToString::to_string).collect(),
        size: torrents::stream_size(stream).unwrap_or(0),
        ..Default::default()
    })
}

/// Cambió la lista: el servidor tiene que saber qué conservar, y las pantallas se rearman.
fn changed() {
    let hashes = with(|store| store.hashes());
    torrents::with_server(|server| server.keep(hashes));
    DesktopEnv::spawn(async { crate::refresh() });
}

/// Pone en marcha el hilo de las descargas, si hay algo para bajar y no está andando.
fn run(delay: Duration) {
    let start = with(|store| {
        let pending = store.items.iter().any(|item| item.status.pending());
        pending && !std::mem::replace(&mut store.running, true)
    });
    if !start {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("downloads".into())
        .spawn(move || {
            std::thread::sleep(delay);
            while tick() {
                std::thread::sleep(TICK);
            }
            downloads::flush();
        });
    if let Err(e) = spawned {
        log::warn!("couldn't start the downloads: {e}");
        with(|store| store.running = false);
    }
}

/// Una pasada por las descargas pendientes. Devuelve si hay que seguir.
fn tick() -> bool {
    let pending: Vec<Preload> = with(|store| {
        let pending = store.items.iter().filter(|item| item.status.pending());
        let pending: Vec<Preload> = pending.cloned().collect();
        store.running = !pending.is_empty();
        pending
    });
    if pending.is_empty() {
        return false;
    }
    let playing = torrents::playing();
    if playing.is_none() {
        torrents::set_download_limit(speed_limit());
    }
    let watched = playing.as_ref().and_then(|p| p.as_deref());
    for (item, go) in turns(&pending, playing.is_some(), watched) {
        let update = step(item, go, watched == Some(item.key().as_str()));
        apply(item, update);
    }
    true
}

/// A cuáles les toca bajar ahora: de a pocas, y mientras se mira algo solo esa misma.
fn turns<'a>(
    pending: &'a [Preload],
    playing: bool,
    watched: Option<&str>,
) -> Vec<(&'a Preload, bool)> {
    let mut free = if playing { 0 } else { AT_ONCE };
    let turn = |item: &'a Preload| {
        let go = watched == Some(item.key().as_str()) || free > 0;
        if go {
            free = free.saturating_sub(1);
        }
        (item, go)
    };
    pending.iter().map(turn).collect()
}

/// Lo que cambió de una descarga en una pasada.
#[derive(Default)]
struct Update {
    status: DownloadStatus,
    speed: u64,
    size: u64,
    saved: Option<Saved>,
    name: Option<String>,
}

fn step(item: &Preload, go: bool, watched: bool) -> Update {
    let update = |status| Update {
        status,
        ..Default::default()
    };
    let result = torrents::with_server(|server| {
        if !go {
            if item.status != DownloadStatus::Waiting {
                server.stop_download(&item.hash, item.file);
            }
            return update(DownloadStatus::Waiting);
        }
        // Si se está mirando ya se baja por eso, y el servidor le da prioridad a lo que se ve.
        if !watched {
            server.download(
                &item.hash,
                item.file,
                item.trackers.clone(),
                item.must_include.clone(),
            );
        }
        let Some(status) = server.status(&item.hash, item.file) else {
            return update(DownloadStatus::Preparing);
        };
        if let Some(error) = status.error {
            log::warn!("the download of {} failed: {error}", item.key());
            server.stop_download(&item.hash, item.file);
            let full = error.contains("os error 28") || error.contains("No space");
            return update(if full {
                DownloadStatus::NoSpace
            } else {
                DownloadStatus::Preparing
            });
        }
        if status.no_space.is_some() {
            server.stop_download(&item.hash, item.file);
            return update(DownloadStatus::NoSpace);
        }
        if status.file_length == 0 {
            return update(DownloadStatus::Preparing);
        }
        downloads::record(&item.hash, item.file, status.file_progress);
        let saved = server.saved(&item.hash, item.file);
        if saved.is_some() {
            // Ya está: no hace falta seguir compartiéndolo.
            server.stop_download(&item.hash, item.file);
        }
        Update {
            status: match saved {
                Some(_) => DownloadStatus::Done,
                None => DownloadStatus::Downloading,
            },
            speed: status.download_speed.max(0.0) as u64,
            size: status.file_length,
            saved,
            name: status.file_name,
        }
    });
    result.unwrap_or_else(|| update(DownloadStatus::Waiting))
}

fn apply(item: &Preload, update: Update) {
    let key = item.key();
    let limit = torrents::cache_limit();
    let mut gone = false;
    let status = with(|store| {
        let reserved = store.reserved(&key);
        let current = store.find(&key).filter(|item| item.status.pending());
        gone = current.is_none();
        let current = current?;
        let before = (current.status, current.size);
        current.status = update.status;
        current.speed = update.speed;
        if update.size > 0 {
            current.size = update.size;
        }
        current.set_saved(update.saved, update.name);
        // El tamaño real se sabe recién ahora.
        let done = current.status == DownloadStatus::Done;
        if !done && current.size + reserved > limit {
            current.status = DownloadStatus::NoSpace;
        }
        if current.status == DownloadStatus::NoSpace {
            current.in_continue = false;
        }
        let after = (current.status, current.size);
        if after != before {
            store.save();
        }
        (after.0 != before.0).then_some(after.0)
    });
    if gone {
        // Se detuvo o se borró en el medio de la pasada, que pudo volver a pedirla.
        torrents::with_server(|server| server.stop_download(&item.hash, item.file));
    }
    match status {
        Some(DownloadStatus::NoSpace) => {
            log::warn!("{key} doesn't fit in the cache");
            torrents::with_server(|server| server.stop_download(&item.hash, item.file));
            crate::refresh();
        }
        Some(DownloadStatus::Done) => {
            log::info!("{key} is downloaded");
            downloads::flush();
            crate::refresh();
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(hash: char, status: DownloadStatus, size: u64) -> Preload {
        Preload {
            hash: hash.to_string().repeat(40),
            file: Some(0),
            size,
            status,
            meta_id: format!("tt{hash}"),
            video_id: format!("tt{hash}"),
            in_continue: true,
            ..Default::default()
        }
    }

    #[test]
    fn waits_while_something_else_plays() {
        use DownloadStatus::Downloading;
        let items = ['a', 'b', 'c'].map(|h| item(h, Downloading, 1));
        let go = |playing: bool, watched: Option<&str>| -> Vec<bool> {
            let turns = turns(&items, playing, watched);
            turns.iter().map(|(_, go)| *go).collect()
        };
        assert_eq!(go(false, None), [true, true, false]);
        assert_eq!(go(true, None), [false, false, false]);
        let last = items[2].key();
        assert_eq!(go(true, Some(&last)), [false, false, true]);
    }

    #[test]
    fn reserves_room_for_the_others() {
        let mut store = Store {
            items: vec![
                item('a', DownloadStatus::Done, 100),
                item('b', DownloadStatus::Downloading, 50),
                item('c', DownloadStatus::NoSpace, 900),
                // Detenida sin nada bajado: no ocupa.
                item('d', DownloadStatus::Stopped, 70),
            ],
            ..Default::default()
        };
        let first = store.items[0].key();
        assert_eq!(store.reserved(&first), 50);
        assert_eq!(store.reserved(""), 150);
        assert_eq!(describe(&store.items[0]).percent, 100);
        assert!(store.find(&first).is_some());
        assert_eq!(store.hashes().len(), 4);
    }

    #[test]
    fn forgets_what_is_gone() {
        let dir = std::env::temp_dir().join(format!("rustreamtv-preload-{}", std::process::id()));
        let torrents = dir.join("torrents");
        std::fs::create_dir_all(torrents.join("a".repeat(40))).unwrap();
        let video = dir.join("video.mkv");
        std::fs::write(&video, "x").unwrap();
        let done = |hash, path: PathBuf| Preload {
            path: Some(path),
            ..item(hash, DownloadStatus::Done, 1)
        };
        let store = Store {
            file: dir.join(FILE),
            items: vec![
                item('a', DownloadStatus::Stopped, 1),
                item('b', DownloadStatus::Stopped, 1),
                item('c', DownloadStatus::Downloading, 1),
                item('d', DownloadStatus::NoSpace, 1),
                done('e', video),
                done('f', dir.join("gone.mkv")),
            ],
            running: true,
        };
        store.save();
        let opened = Store::open(&dir, &torrents);
        let left: String = opened.items.iter().map(|i| &i.hash[..1]).collect();
        assert_eq!(left, "ace");
        assert_eq!(opened.items[1], store.items[2]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn remembers_the_parts() {
        let mut item = item('a', DownloadStatus::Done, 1);
        let dir = PathBuf::from("/usb/.parts/3");
        let saved = Saved::Parts {
            dir: dir.clone(),
            file: 3,
        };
        item.set_saved(Some(saved), Some("a.mkv".into()));
        assert_eq!((item.path.as_ref(), item.parts), (Some(&dir), Some(3)));
        item.set_saved(Some(Saved::File(dir.clone())), None);
        assert_eq!((item.path.as_ref(), item.parts), (Some(&dir), None));
    }

    #[test]
    fn only_torrents() {
        let direct: Stream =
            serde_json::from_str(r#"{"url":"https://example.com/v.mkv"}"#).unwrap();
        assert!(preload(&direct).is_none());
        let torrent: Stream = serde_json::from_str(
            r#"{"infoHash":"0123456789abcdef0123456789abcdef01234567","fileIdx":2,
                "sources":["tracker:udp://tracker.example:80"],"description":"💾 1.5 GB"}"#,
        )
        .unwrap();
        let item = preload(&torrent).unwrap();
        assert_eq!(item.key(), "0123456789abcdef0123456789abcdef01234567/2");
        assert_eq!(item.size, 3 << 29);
        assert_eq!(item.status, DownloadStatus::Preparing);
        assert_eq!(item.trackers.len(), 1);
    }
}

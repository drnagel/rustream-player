//! Descargas pedidas a mano: un torrent se baja entero antes de verlo y se conserva hasta que se
//! borra, aunque se vacíe la caché. Lo pedido se guarda en `rustream-preloads.json`. Es la misma
//! lógica que en RustreamTV (`rustream-ffi/src/preload.rs`).
//!
//! Todo corre en el hilo de la interfaz: mientras haya algo para bajar, un temporizador pide cada
//! segundo las descargas al servidor (que baja en sus propios hilos), las frena mientras se mira
//! otra cosa y anota el avance. Un archivo ya bajado se reproduce directo del disco.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;
use std::time::Duration;

use rustream_env::stremio_core::types::addon::ResourceRequest;
use rustream_env::stremio_core::types::resource::{Stream, StreamSource as CoreSource};
use serde::{Deserialize, Serialize};

use crate::bridge::{self, PlayContext, PlayItem};
use crate::i18n::{tr, trf};
use crate::settings::Settings;
use crate::{downloads, playback, AppWindow, StreamSource};

const FILE: &str = "rustream-preloads.json";
/// Cuántas se bajan a la vez; las demás esperan su turno.
const AT_ONCE: usize = 2;
const TICK: Duration = Duration::from_secs(1);
/// Al abrir la app se deja cargar Inicio antes de seguir con lo pendiente.
const START_DELAY: Duration = Duration::from_secs(10);

/// Cómo va una descarga.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Dónde quedó el archivo, si ya está completo: desde la carpeta de la caché, que se puede
    /// cambiar en Ajustes.
    path: Option<PathBuf>,
    kind: String,
    meta_id: String,
    video_id: String,
    name: String,
    poster: Option<String>,
    /// Se muestra en "Seguir viendo" hasta que se reproduce (ahí ya lo muestra el core) o se quita.
    in_continue: bool,
    /// La fuente y los pedidos que la trajeron, para reproducirla desde "Seguir viendo".
    stream: Option<Stream>,
    request: Option<ResourceRequest>,
    meta_request: Option<ResourceRequest>,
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

    /// Lo que ya ocupa.
    fn bytes(&self) -> u64 {
        (self.size as f64 * f64::from(self.progress())) as u64
    }

    /// El lugar que hay que reservarle: entero si se va a terminar de bajar.
    fn room(&self) -> u64 {
        match self.status {
            DownloadStatus::NoSpace => 0,
            DownloadStatus::Stopped => self.bytes(),
            _ => self.size,
        }
    }
}

/// Un título descargado que todavía no se empezó, para "Seguir viendo".
pub struct WaitingTitle {
    pub kind: String,
    pub meta_id: String,
    pub name: String,
    pub poster: Option<String>,
}

#[derive(Default)]
struct Store {
    file: PathBuf,
    torrent_dir: PathBuf,
    /// Carpeta anterior de la caché, mientras se pasan sus torrents a la nueva.
    moving_from: Option<PathBuf>,
    /// La carpeta elegida no está (un disco desconectado): la lista queda como está hasta que
    /// vuelva, y acá solo se guardan sus torrents, para no borrarlos si están en otra carpeta.
    away: Option<HashSet<String>>,
    /// De la más vieja a la más nueva.
    items: Vec<Preload>,
    settings: Option<Rc<RefCell<Settings>>>,
}

thread_local! {
    static STORE: RefCell<Store> = RefCell::new(Store::default());
    static TIMER: slint::Timer = slint::Timer::default();
}

/// Una descarga, para los hilos que no son el de la interfaz (la página web).
#[derive(Clone)]
pub struct Shared {
    key: String,
    /// El archivo, si ya está completo.
    pub path: Option<PathBuf>,
    pub kind: String,
    pub meta_id: String,
    pub video_id: String,
    pub name: String,
    pub poster: Option<String>,
    /// Se muestra en "Seguir viendo" aunque no se empezó.
    pub waiting: bool,
    pub stream: Option<Stream>,
    /// El complemento que la dio.
    pub addon: Option<url::Url>,
}

static SHARED: Mutex<Vec<Shared>> = Mutex::new(vec![]);

/// Las descargas, de la más vieja a la más nueva.
pub fn shared() -> Vec<Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Como [`local_file`], desde cualquier hilo.
pub fn shared_file(hash: &str, file: Option<usize>) -> Option<PathBuf> {
    let key = downloads::key(hash, file);
    let item = shared().into_iter().find(|item| item.key == key)?;
    item.path.filter(|path| path.is_file())
}

fn with<T>(f: impl FnOnce(&mut Store) -> T) -> T {
    STORE.with(|store| f(&mut store.borrow_mut()))
}

impl Store {
    /// Lee lo guardado y olvida lo que ya no está en la caché.
    fn open(data_dir: &Path, torrent_dir: &Path, moving_from: Option<PathBuf>, away: bool) -> Self {
        let file = data_dir.join(FILE);
        let mut items: Vec<Preload> = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut store = Store {
            file,
            torrent_dir: torrent_dir.to_path_buf(),
            moving_from,
            ..Default::default()
        };
        if away {
            store.away = Some(items.into_iter().map(|item| item.hash).collect());
            return store;
        }
        items.retain(|item| match item.status {
            DownloadStatus::Done => store.complete(item).is_some(),
            DownloadStatus::Stopped => store.dirs().any(|dir| dir.join(&item.hash).is_dir()),
            DownloadStatus::NoSpace => false,
            _ => true,
        });
        store.items = items;
        store
    }

    /// Dónde pueden estar los torrents: primero en la carpeta anterior, que se borra recién
    /// cuando terminaron de pasarse.
    fn dirs(&self) -> impl Iterator<Item = &PathBuf> {
        self.moving_from.iter().chain([&self.torrent_dir])
    }

    /// Si todavía está en la carpeta anterior de la caché, y hay que esperar a que pase.
    fn moving(&self, item: &Preload) -> bool {
        let old = self.moving_from.as_ref();
        old.is_some_and(|dir| dir.join(&item.hash).is_dir())
    }

    /// El archivo completo de una descarga terminada.
    fn complete(&self, item: &Preload) -> Option<PathBuf> {
        let path = item.path.as_ref()?;
        self.dirs().map(|dir| dir.join(path)).find(|p| p.is_file())
    }

    fn share(&self) {
        let items = self.items.iter().map(|item| Shared {
            key: item.key(),
            path: match item.status {
                DownloadStatus::Done => self.complete(item),
                _ => None,
            },
            kind: item.kind.clone(),
            meta_id: item.meta_id.clone(),
            video_id: item.video_id.clone(),
            name: item.name.clone(),
            poster: item.poster.clone(),
            waiting: item.in_continue,
            stream: item.stream.clone(),
            addon: item.request.as_ref().map(|r| r.base.clone()),
        });
        *SHARED.lock().unwrap_or_else(|e| e.into_inner()) = items.collect();
    }

    fn save(&self) {
        self.share();
        if self.away.is_some() {
            return;
        }
        let write = || -> std::io::Result<()> {
            let temp = self.file.with_extension("tmp");
            std::fs::write(&temp, serde_json::to_vec_pretty(&self.items)?)?;
            std::fs::rename(&temp, &self.file)
        };
        if let Err(e) = write() {
            eprintln!("[descargas] no se pudo guardar la lista: {e}");
        }
    }

    fn find(&mut self, key: &str) -> Option<&mut Preload> {
        self.items.iter_mut().find(|item| item.key() == key)
    }

    fn hashes(&self) -> HashSet<String> {
        let listed = self.items.iter().map(|item| &item.hash);
        listed.chain(self.away.iter().flatten()).cloned().collect()
    }

    /// Lo reservado para las demás descargas.
    fn reserved(&self, except: &str) -> u64 {
        let others = self.items.iter().filter(|item| item.key() != except);
        others.map(Preload::room).sum()
    }

    /// El tamaño máximo de la caché, en bytes.
    fn limit(&self) -> u64 {
        let gb = self.settings.as_ref().map(|s| s.borrow().cache_limit_gb);
        gb.unwrap_or_default() << 30
    }
}

/// Lee lo guardado. `moving_from` es la carpeta anterior de la caché, si hay que pasarla a la
/// nueva; `away`, si la elegida no está y se usa la de siempre.
pub fn init(
    data_dir: &Path,
    torrent_dir: &Path,
    moving_from: Option<PathBuf>,
    away: bool,
    settings: Rc<RefCell<Settings>>,
) {
    let mut store = Store::open(data_dir, torrent_dir, moving_from, away);
    store.settings = Some(settings);
    store.share();
    with(|s| *s = store);
}

/// Los torrents que no hay que borrar al vaciar la caché (infoHash en minúsculas).
pub fn hashes() -> HashSet<String> {
    with(|store| store.hashes())
}

/// Terminó de pasarse la carpeta anterior de la caché.
pub fn moved() {
    with(|store| {
        store.moving_from = None;
        store.share();
    });
}

/// Sigue con lo que quedó pendiente al cerrar la app.
pub fn resume() {
    slint::Timer::single_shot(START_DELAY, run);
}

/// Baja la fuente `index` de la ficha abierta, y suma el título a "Seguir viendo".
pub fn download(index: i32) {
    let Some((item, context)) = bridge::play_item(index) else {
        return;
    };
    let Some(app) = bridge::with(|b| b.app()).flatten() else {
        return;
    };
    let title = app.get_selected();
    let Some(mut new) = preload(&item.stream) else {
        return;
    };
    new.kind = context.kind;
    new.meta_id = context.meta_id;
    new.video_id = context.video_id;
    new.name = title.name.into();
    new.poster = Some(title.poster_url.to_string()).filter(|url| !url.is_empty());
    new.in_continue = true;
    new.stream = Some(item.stream);
    new.request = item.request;
    new.meta_request = context.meta_request;
    let added = with(|store| {
        if store.away.is_some() {
            return false;
        }
        store.add(new);
        true
    });
    if !added {
        app.set_data_notice(tr("The folder chosen for the torrent cache isn't available, so nothing can be downloaded. Connect its disk and open Rustream again, or choose another folder in Settings.").into());
        return;
    }
    changed();
    run();
}

impl Store {
    fn add(&mut self, mut item: Preload) {
        let key = item.key();
        if let Some(old) = self.find(&key) {
            // El tamaño real, si ya se sabe, vale más que el que dice el addon.
            item.size = if old.size > 0 { old.size } else { item.size };
        }
        if item.size + self.reserved(&key) > self.limit() {
            item.status = DownloadStatus::NoSpace;
            item.in_continue = false;
        }
        self.items.retain(|i| i.key() != key);
        self.items.push(item);
        self.save();
    }
}

/// Deja de bajar, sin borrar lo bajado.
pub fn stop(key: &str) {
    let stopped = with(|store| {
        let item = store.find(key).filter(|item| item.status.pending())?;
        item.status = DownloadStatus::Stopped;
        item.speed = 0;
        let stopped = (item.hash.clone(), item.file);
        store.save();
        Some(stopped)
    });
    if let Some((hash, file)) = stopped {
        playback::with_server(|server| server.stop_download(&hash, file));
        bridge::schedule_refresh();
    }
}

/// Borra lo bajado de una fuente, se haya pedido a mano o haya quedado de reproducirla.
pub fn delete(key: &str) {
    let Some((hash, file)) = downloads::parse_key(key) else {
        return;
    };
    // Sin el servidor no se puede borrar: si se olvidara, quedaría ocupando lugar sin verse.
    if playback::with_server(|_| ()).is_none() {
        return;
    }
    let shared = with(|store| {
        store.items.retain(|item| item.key() != key);
        store.save();
        store.items.iter().any(|item| item.hash == hash)
    }) || downloads::has_others(&hash, file);
    downloads::forget(key);
    changed();
    // Una temporada entera viene en un torrent: si hay otros episodios bajados, se borra solo este.
    let only = file.filter(|_| shared);
    let key = key.to_string();
    playback::with_server(|server| {
        // El aviso llega en un hilo del servidor.
        server.remove(&hash, only, move |_| {
            let _ = slint::invoke_from_event_loop(move || {
                downloads::forget(&key);
                bridge::schedule_refresh();
                if let Some(app) = bridge::with(|b| b.app()).flatten() {
                    app.invoke_refresh_cache_usage();
                }
            });
        });
    });
}

/// Borra todas las descargas pedidas a mano.
pub fn delete_all() {
    let keys: Vec<String> = with(|store| store.items.iter().map(Preload::key).collect());
    keys.iter().for_each(|key| delete(key));
}

/// Cuántas descargas hay y cuánto ocupan.
pub fn usage() -> (usize, u64) {
    with(|store| {
        // Las que no entraron no ocupan nada, salvo que ya hubiera algo bajado.
        let counts = |i: &&Preload| i.status != DownloadStatus::NoSpace || i.bytes() > 0;
        let bytes = store.items.iter().map(Preload::bytes).sum();
        (store.items.iter().filter(counts).count(), bytes)
    })
}

/// Muestra en Ajustes cuántas hay y cuánto ocupan.
pub fn show_usage(app: &AppWindow) {
    let (count, bytes) = usage();
    app.set_downloads_count(count as i32);
    app.set_downloads_size(crate::streams::format_size(bytes).into());
}

/// Completa en la fila de una fuente cómo va su descarga.
pub fn describe(row: &mut StreamSource) {
    let Some((hash, file)) = downloads::parse_key(&row.download_key) else {
        row.downloaded = -1.0;
        return;
    };
    let item = with(|store| {
        let limit = store.limit();
        let item = store.find(&row.download_key).cloned();
        item.map(|item| (item, limit))
    });
    let Some((item, limit)) = item else {
        row.downloaded = playback::torrent_progress(&hash, file).unwrap_or(-1.0);
        row.download_state = "".into();
        row.download_label = match (row.downloaded * 100.0) as i32 {
            ..1 => String::new(),
            // Cerca del final se da por completo: a veces faltan unos bytes sin importancia.
            _ if row.downloaded >= 0.995 => tr("Downloaded").into(),
            percent => trf("{}% downloaded", &[&percent]),
        }
        .into();
        row.download_note = "".into();
        return;
    };
    row.downloaded = item.progress();
    let percent = (row.downloaded * 100.0) as i32;
    let speed = crate::i18n::decimal(format!("{:.1} MB/s", item.speed as f64 / 1_000_000.0));
    let (state, label) = match item.status {
        DownloadStatus::Preparing => ("active", tr("Preparing…").to_string()),
        DownloadStatus::Downloading => ("active", trf("Downloading {}% · {}", &[&percent, &speed])),
        DownloadStatus::Waiting => ("active", trf("Waiting · {}%", &[&percent])),
        DownloadStatus::Stopped => ("stopped", trf("Stopped · {}%", &[&percent])),
        DownloadStatus::NoSpace => ("no-space", tr("No room to download it").to_string()),
        DownloadStatus::Done => ("done", tr("Downloaded · kept").to_string()),
    };
    row.download_state = state.into();
    row.download_label = label.into();
    row.download_note = match item.status {
        DownloadStatus::NoSpace => trf(
            "It doesn't fit: the cache is limited to {}, counting your other downloads. Raise the limit in Settings or delete something.",
            &[&crate::streams::format_size(limit)],
        ),
        _ => String::new(),
    }
    .into();
}

/// El archivo ya bajado de una fuente, para reproducirlo sin el servidor.
pub fn local_file(hash: &str, file: Option<usize>) -> Option<PathBuf> {
    let key = downloads::key(hash, file);
    with(|store| {
        let item = store.find(&key)?.clone();
        store.complete(&item)
    })
}

/// Una descarga detenida que se terminó de bajar al mirarla.
pub fn finished(hash: &str, file: Option<usize>, path: &Path) {
    let key = downloads::key(hash, file);
    with(|store| {
        let item = store.find(&key);
        if let Some(item) = item.filter(|i| i.status == DownloadStatus::Stopped) {
            item.status = DownloadStatus::Done;
            item.path = in_cache(path, hash);
            store.save();
        }
    });
}

/// Si está detenida (puede completarse al mirarla).
pub fn is_stopped(hash: &str, file: Option<usize>) -> bool {
    let key = downloads::key(hash, file);
    with(|store| {
        let item = store.find(&key);
        item.is_some_and(|item| item.status == DownloadStatus::Stopped)
    })
}

/// La parte de una ruta desde la carpeta de su torrent (que se llama como el infoHash).
fn in_cache(path: &Path, hash: &str) -> Option<PathBuf> {
    let parts: Vec<_> = path.iter().collect();
    let folder = parts
        .iter()
        .rposition(|part| part.to_string_lossy().eq_ignore_ascii_case(hash))?;
    Some(parts[folder..].iter().collect())
}

/// Lo que se bajó y todavía no se empezó, lo último primero (un título una sola vez).
pub fn waiting_titles() -> Vec<WaitingTitle> {
    let items = with(|store| store.items.clone());
    let mut titles: Vec<WaitingTitle> = vec![];
    for item in items.into_iter().rev().filter(|item| item.in_continue) {
        if !titles.iter().any(|t| t.meta_id == item.meta_id) {
            titles.push(WaitingTitle {
                kind: item.kind,
                meta_id: item.meta_id,
                name: item.name,
                poster: item.poster,
            });
        }
    }
    titles
}

/// El video descargado de un título que todavía no se empezó (en una serie, el episodio).
pub fn waiting_video(meta_id: &str) -> Option<String> {
    with(|store| store.waiting(meta_id).map(|item| item.video_id.clone()))
}

/// Ese mismo video con su fuente, para reproducirlo sin abrir la lista.
pub(crate) fn waiting_play(meta_id: &str) -> Option<(PlayItem, PlayContext)> {
    let item = with(|store| store.waiting(meta_id).cloned())?;
    let play = PlayItem {
        stream: item.stream?,
        request: item.request,
    };
    let context = PlayContext {
        kind: item.kind,
        meta_id: item.meta_id,
        video_id: item.video_id,
        meta_request: item.meta_request,
    };
    Some((play, context))
}

impl Store {
    /// De los episodios que esperan, el que se pidió primero.
    fn waiting(&self, meta_id: &str) -> Option<&Preload> {
        let mut items = self.items.iter();
        items.find(|item| item.in_continue && item.meta_id == meta_id)
    }
}

/// Deja de mostrar un título en "Seguir viendo" por estar bajado: todo, o solo un video.
pub fn leave_continue_watching(meta_id: &str, video_id: Option<&str>) {
    let left = with(|store| {
        let mut left = false;
        for item in &mut store.items {
            let same = item.meta_id == meta_id && video_id.is_none_or(|v| v == item.video_id);
            left |= same && std::mem::take(&mut item.in_continue);
        }
        if left {
            store.save();
        }
        left
    });
    if left {
        bridge::schedule_refresh();
    }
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
        hash: playback::hex(info_hash),
        file: file_idx.map(usize::from),
        trackers: announce.iter().map(ToString::to_string).collect(),
        must_include: file_must_include.iter().map(ToString::to_string).collect(),
        size: stream_size(stream),
        ..Default::default()
    })
}

/// El tamaño que declara el addon o, si no, el que escribe en el texto de la fuente.
fn stream_size(stream: &Stream) -> u64 {
    crate::streams::parse(
        stream.name.as_deref().unwrap_or_default(),
        stream.description.as_deref().unwrap_or_default(),
        stream.behavior_hints.filename.as_deref(),
        stream.behavior_hints.video_size,
    )
    .size_bytes
}

/// Cambió la lista: el servidor tiene que saber qué conservar, y las pantallas se rearman.
fn changed() {
    let hashes = hashes();
    playback::with_server(|server| server.keep(hashes));
    bridge::schedule_refresh();
}

/// Pone en marcha las descargas, si hay algo para bajar y no están andando.
fn run() {
    if TIMER.with(slint::Timer::running) || !tick() {
        return;
    }
    TIMER.with(|timer| {
        timer.start(slint::TimerMode::Repeated, TICK, || {
            if !tick() {
                TIMER.with(slint::Timer::stop);
                downloads::flush();
            }
        });
    });
}

/// Una pasada por las descargas pendientes. Devuelve si hay que seguir.
fn tick() -> bool {
    let pending: Vec<(Preload, bool)> = with(|store| {
        let pending = store.items.iter().filter(|item| item.status.pending());
        pending
            .map(|item| (item.clone(), store.moving(item)))
            .collect()
    });
    if pending.is_empty() {
        return false;
    }
    let (moving, pending): (Vec<_>, Vec<_>) = pending.into_iter().partition(|(_, moving)| *moving);
    let pending: Vec<Preload> = pending.into_iter().map(|(item, _)| item).collect();
    let playing = playback::playing();
    let watched = playing.as_ref().and_then(|p| p.as_deref());
    for (item, go) in turns(&pending, playing.is_some(), watched) {
        let update = step(item, go, watched == Some(item.key().as_str()));
        apply(item, update);
    }
    for (item, _) in &moving {
        apply(item, Update::new(DownloadStatus::Waiting));
    }
    bridge::downloads_changed();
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
    path: Option<PathBuf>,
}

impl Update {
    fn new(status: DownloadStatus) -> Self {
        Update {
            status,
            ..Default::default()
        }
    }
}

/// Si un error del servidor es por el disco lleno (macOS y Linux, o Windows).
fn disk_full(error: &str) -> bool {
    ["(os error 28)", "(os error 112)", "No space"]
        .iter()
        .any(|text| error.contains(text))
}

fn step(item: &Preload, go: bool, watched: bool) -> Update {
    let result = playback::with_server(|server| {
        if !go {
            if item.status != DownloadStatus::Waiting {
                server.stop_download(&item.hash, item.file);
            }
            return Update::new(DownloadStatus::Waiting);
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
            return Update::new(DownloadStatus::Preparing);
        };
        if let Some(error) = status.error {
            eprintln!("[descargas] falló {}: {error}", item.key());
            server.stop_download(&item.hash, item.file);
            return Update::new(if disk_full(&error) {
                DownloadStatus::NoSpace
            } else {
                DownloadStatus::Preparing
            });
        }
        if status.file_length == 0 {
            return Update::new(DownloadStatus::Preparing);
        }
        downloads::record(&item.hash, item.file, status.file_progress);
        let path = server.complete_file(&item.hash, item.file);
        if path.is_some() {
            // Ya está: no hace falta seguir compartiéndolo.
            server.stop_download(&item.hash, item.file);
        }
        Update {
            status: match path {
                Some(_) => DownloadStatus::Done,
                None => DownloadStatus::Downloading,
            },
            speed: status.download_speed.max(0.0) as u64,
            size: status.file_length,
            path: path.and_then(|path| in_cache(&path, &item.hash)),
        }
    });
    result.unwrap_or_else(|| Update::new(DownloadStatus::Waiting))
}

fn apply(item: &Preload, update: Update) {
    let key = item.key();
    let status = with(|store| {
        let (reserved, limit) = (store.reserved(&key), store.limit());
        let current = store.find(&key)?;
        let before = (current.status, current.size);
        current.status = update.status;
        current.speed = update.speed;
        if update.size > 0 {
            current.size = update.size;
        }
        current.path = update.path;
        // El tamaño real se sabe recién ahora.
        let done = current.status == DownloadStatus::Done;
        if !done && current.size + reserved > limit {
            current.status = DownloadStatus::NoSpace;
        }
        if current.status == DownloadStatus::NoSpace {
            current.in_continue = false;
            current.speed = 0;
        }
        let after = (current.status, current.size);
        if after != before {
            store.save();
        }
        (after.0 != before.0).then_some(after.0)
    });
    match status {
        Some(DownloadStatus::NoSpace) => {
            playback::with_server(|server| server.stop_download(&item.hash, item.file));
            bridge::schedule_refresh();
        }
        Some(DownloadStatus::Done) => {
            downloads::flush();
            bridge::schedule_refresh();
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
        let mut settings = Settings::load(Path::new("/nonexistent"));
        settings.cache_limit_gb = 5;
        const GB: u64 = 1 << 30;
        let mut store = Store {
            away: Some(HashSet::new()), // no se guarda
            items: vec![
                item('a', DownloadStatus::Done, 2 * GB),
                item('b', DownloadStatus::Downloading, GB),
                item('c', DownloadStatus::NoSpace, 9 * GB),
                // Detenida sin nada bajado: no ocupa.
                item('d', DownloadStatus::Stopped, 7 * GB),
            ],
            settings: Some(Rc::new(RefCell::new(settings))),
            ..Default::default()
        };
        let first = store.items[0].key();
        assert_eq!(store.reserved(&first), GB);
        assert_eq!(store.reserved(""), 3 * GB);
        assert_eq!(store.hashes().len(), 4);
        // Quedan 2 GB: lo que no entra no empieza ni aparece en "Seguir viendo".
        store.add(item('e', DownloadStatus::Preparing, 3 * GB));
        store.add(item('f', DownloadStatus::Preparing, 2 * GB));
        assert_eq!(store.items[4].status, DownloadStatus::NoSpace);
        assert!(!store.items[4].in_continue);
        assert_eq!(store.items[5].status, DownloadStatus::Preparing);
    }

    #[test]
    fn forgets_what_is_gone_and_follows_the_folder() {
        let dir = std::env::temp_dir().join(format!("rustream-preload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (old, new) = (dir.join("old"), dir.join("new"));
        let video = |hash: char| {
            let folder = old.join(hash.to_string().repeat(40)).join("Season 1");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("video.mkv"), "x").unwrap();
            folder.join("video.mkv")
        };
        let done = |hash: char, path: &Path| Preload {
            path: in_cache(path, &hash.to_string().repeat(40)),
            ..item(hash, DownloadStatus::Done, 1)
        };
        let kept = video('e');
        let gone = video('f');
        std::fs::remove_file(&gone).unwrap();
        video('a');
        let store = Store {
            file: dir.join(FILE),
            items: vec![
                item('a', DownloadStatus::Stopped, 1),
                item('b', DownloadStatus::Stopped, 1),
                item('c', DownloadStatus::Downloading, 1),
                item('d', DownloadStatus::NoSpace, 1),
                done('e', &kept),
                done('f', &gone),
            ],
            ..Default::default()
        };
        store.save();
        let left = |store: &Store| -> String { store.items.iter().map(|i| &i.hash[..1]).collect() };
        let opened = Store::open(&dir, &old, None, false);
        assert_eq!(left(&opened), "ace");
        assert_eq!(opened.items[1], store.items[2]);
        assert_eq!(opened.complete(&opened.items[2]), Some(kept.clone()));
        // Otra carpeta: hasta que terminan de pasarse, se leen de la anterior.
        let moving = Store::open(&dir, &new, Some(old.clone()), false);
        assert_eq!(left(&moving), "ace");
        assert!(moving.moving(&moving.items[0]) && !moving.moving(&moving.items[1]));
        assert_eq!(moving.complete(&moving.items[2]), Some(kept));
        rustream_server::move_cached_torrents(&old, &new, &moving.hashes()).unwrap();
        let there = moving.complete(&moving.items[2]).unwrap();
        assert!(there.starts_with(&new));
        // El disco no está conectado: no se olvida nada.
        let away = Store::open(&dir, &dir.join("default"), None, true);
        assert!(away.items.is_empty());
        assert_eq!(away.hashes().len(), 6);
        let _ = std::fs::remove_dir_all(dir);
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
        let mut item = preload(&torrent).unwrap();
        assert_eq!(item.key(), "0123456789abcdef0123456789abcdef01234567/2");
        assert_eq!(item.size, 3 << 29);
        assert_eq!(item.status, DownloadStatus::Preparing);
        assert_eq!(item.trackers.len(), 1);
        // La fuente se guarda y se lee igual.
        item.stream = Some(torrent);
        let json = serde_json::to_string(&item).unwrap();
        assert_eq!(serde_json::from_str::<Preload>(&json).unwrap(), item);
    }

    #[test]
    fn disk_full_errors() {
        assert!(disk_full("write: No space left on device (os error 28)"));
        assert!(disk_full("not enough space on the disk. (os error 112)"));
        assert!(!disk_full("tracker timed out"));
    }
}

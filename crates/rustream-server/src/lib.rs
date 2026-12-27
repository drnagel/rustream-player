//! Servidor de streaming de torrents local, compatible con las rutas de Stremio.
//!
//! Usa `librqbit` para bajar los torrents y los sirve por HTTP, con soporte de
//! rangos, solo en `127.0.0.1`. Rutas:
//!
//! - `GET /{infoHash}/{fileIdx}`: el archivo (`fileIdx = -1` elige el más grande).
//!   Acepta `?tr=tracker` (varias veces) y `?f=texto` (el nombre debe incluirlo).
//! - `GET /{infoHash}/{fileIdx}/stats.json` y `/{infoHash}/stats.json`: estadísticas.
//! - `GET /stats.json`: estadísticas de todos los torrents.
//! - `GET|POST /settings`: ajustes (por ahora solo de lectura).
//!
//! Un torrent sin reproducciones abiertas se cierra después de `idle_timeout`, y
//! la caché en disco se recorta (borrando lo más viejo) para no pasar `cache_limit`.
//!
//! Para enviar a un Chromecast, [`Server::lan_url`] abre mientras tanto un segundo puerto en la
//! red local, con una clave al azar en las rutas (ver `lan.rs`).

mod files;
pub mod hls;
mod home;
mod http;
mod lan;
mod parts;
mod remote;
mod space;

use std::{
    collections::{HashMap, HashSet},
    net::{Ipv4Addr, SocketAddr, TcpListener},
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use anyhow::Context;
use librqbit::{
    dht::DhtPersistenceConfig, dht::Id20, storage::StorageFactoryExt, AddTorrent,
    AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, ManagedTorrent, PeerConnectionOptions,
    Session, SessionOptions,
};
use tokio_util::sync::CancellationToken;

pub use space::free_space;

/// Versión del crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Trackers públicos que se suman a todos los torrents.
const DEFAULT_TRACKERS: [&str; 8] = [
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://exodus.desync.com:6969/announce",
    "udp://explodie.org:6969/announce",
    "udp://open.demonii.com:1337/announce",
    "udp://tracker.dler.org:6969/announce",
    "https://tracker.gbitt.info:443/announce",
];

/// Conexiones abiertas a la vez por archivo. Al saltar, mpv abre una conexión nueva y la
/// anterior puede quedar esperando datos sin que nadie la lea; cada una retiene un permiso de
/// disco de librqbit, y si se juntan muchas el torrent deja de escribir. Las más viejas se cortan.
const MAX_STREAMS_PER_FILE: usize = 2;

/// Pedidos de 16 KB en espera por peer, para que un salto en el video no quede detrás de todo lo que ya
/// se pidió. Medido con un límite de 6 MB/s: con 128 un salto tarda unos 14 s; con 32, de 1 a 3.
const SHORT_QUEUE: usize = 32;

/// Puerto por defecto. No es el 11470 de Stremio: si Rustream lo tomara, el servidor de Stremio
/// no podría arrancar y Stremio dejaría de reproducir mientras los dos estén abiertos. La app
/// arma las URL de los torrents con la dirección de este servidor, no con la del core.
pub const DEFAULT_PORT: u16 = 11570;

/// Ajustes del servidor.
#[derive(Clone, Debug)]
pub struct Config {
    /// Puerto preferido. Si está ocupado (por ejemplo, por Stremio), se usa uno libre.
    pub port: u16,
    /// Carpeta de la caché: una subcarpeta por torrent, con el infoHash como nombre.
    pub cache_dir: PathBuf,
    /// Tamaño máximo de la caché en bytes.
    pub cache_limit: u64,
    /// Tiempo sin reproducciones abiertas antes de cerrar un torrent.
    pub idle_timeout: Duration,
    /// Tiempo máximo para conseguir los metadatos de un magnet.
    pub metadata_timeout: Duration,
    /// Límite de velocidad de bajada en bytes por segundo (`None`: sin límite).
    pub download_limit: Option<u32>,
    /// Límite de velocidad de subida en bytes por segundo (`None`: sin límite).
    pub upload_limit: Option<u32>,
    /// Los torrents (infoHash en minúsculas) que no se borran al vaciar ni al recortar la caché.
    /// Se cambian después con [`Server::keep`].
    pub keep: HashSet<String>,
    /// Espacio del disco que nunca se usa, en bytes (0: no se controla, como en el escritorio).
    /// Ver `space.rs`.
    pub min_free: u64,
    /// Cómo guardar los archivos de los torrents.
    pub split: Split,
}

/// Si los archivos se guardan enteros o en partes (ver `parts.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Split {
    /// Enteros, siempre (el escritorio).
    #[default]
    Never,
    /// En partes solo si el disco no admite huecos (un USB con exFAT o FAT32).
    IfNeeded,
    Always,
}

impl Config {
    pub fn new(cache_dir: PathBuf) -> Self {
        Self {
            port: DEFAULT_PORT,
            cache_dir,
            cache_limit: 10 * 1024 * 1024 * 1024,
            idle_timeout: Duration::from_secs(180),
            metadata_timeout: Duration::from_secs(90),
            download_limit: None,
            upload_limit: None,
            keep: HashSet::new(),
            min_free: 0,
            split: Split::Never,
        }
    }
}

/// Estado de un torrent, para mostrarlo mientras carga.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TorrentStatus {
    /// Nombre del archivo que se reproduce.
    pub file_name: Option<String>,
    /// Tamaño de ese archivo en bytes.
    pub file_length: u64,
    /// Parte del archivo ya bajada (0 a 1).
    pub file_progress: f64,
    /// Peers conectados.
    pub peers: u32,
    /// Velocidad de bajada en bytes por segundo.
    pub download_speed: f64,
    /// Por qué se cortó, si falló (por ejemplo, el disco lleno).
    pub error: Option<String>,
    /// No se baja (o se frenó) porque no hay lugar: lo que falta bajar, en bytes.
    pub no_space: Option<u64>,
}

/// Un archivo de un torrent ya completo en el disco.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    File(PathBuf),
    Parts { dir: PathBuf, file: usize },
}

/// Servidor en marcha. Al soltarlo se detiene.
pub struct Server {
    url: String,
    state: Arc<State>,
    runtime: tokio::runtime::Handle,
    lan: Mutex<Option<lan::Lan>>,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    /// Con candado para poder compartir el servidor entre hilos.
    finished: Mutex<std::sync::mpsc::Receiver<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// URL base, con barra final: `http://127.0.0.1:11570/`.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Estado de un torrent abierto. `file` en `None` usa el archivo que se está bajando.
    pub fn status(&self, info_hash: &str, file: Option<usize>) -> Option<TorrentStatus> {
        let hash = parse_hash(info_hash)?;
        let handle = self.state.get(&hash)?;
        let mut status = http::status(&handle, file);
        // ENOSPC: se llenó antes de poder frenar.
        let full = status
            .error
            .as_ref()
            .is_some_and(|error| error.contains("os error 28") || error.contains("No space left"));
        status.no_space = self.state.no_space(&hash).or(full.then_some(0));
        Some(status)
    }

    /// La URL para la red local (en la IP `ip`) de una URL de este servidor, por ejemplo
    /// `http://127.0.0.1:11570/{hash}/{file}?tr=…` → `http://192.168.1.5:53211/{clave}/{hash}/{file}?tr=…`.
    /// Abre el puerto de la red local si hace falta.
    pub fn lan_url(&self, ip: Ipv4Addr, local_url: &str) -> anyhow::Result<String> {
        let path = local_url
            .strip_prefix(&self.url)
            .context("the URL doesn't belong to the torrent server")?;
        Ok(format!("{}{path}", self.lan_base(ip)?))
    }

    /// Publica un subtítulo WebVTT en la red local y devuelve su URL.
    pub fn lan_subtitle(&self, ip: Ipv4Addr, name: &str, vtt: Vec<u8>) -> anyhow::Result<String> {
        let base = self.lan_base(ip)?;
        let lan = self.lan.lock().unwrap();
        let lan = lan
            .as_ref()
            .context("the local network connection was closed")?;
        lan.subtitles.lock().unwrap().insert(name.to_string(), vtt);
        Ok(format!("{base}sub/{name}"))
    }

    /// Publica un archivo de esta computadora en la red local (con soporte de rangos) y devuelve
    /// su URL. Solo se puede pedir ese archivo: la URL lleva un número, no la ruta.
    pub fn lan_file(&self, ip: Ipv4Addr, path: &Path) -> anyhow::Result<String> {
        let base = self.lan_base(ip)?;
        let lan = self.lan.lock().unwrap();
        let lan = lan
            .as_ref()
            .context("the local network connection was closed")?;
        let mut files = lan.files.lock().unwrap();
        files.push(path.to_path_buf());
        Ok(format!("{base}file/{}", files.len() - 1))
    }

    /// Dónde está en el disco un archivo de un torrent abierto, si ya se bajó completo.
    pub fn complete_file(&self, info_hash: &str, file: Option<usize>) -> Option<PathBuf> {
        let handle = self.state.get(&parse_hash(info_hash)?)?;
        http::complete_file(&handle, file)
    }

    /// Dónde quedó lo bajado de un archivo, si está completo: el archivo o la carpeta con sus partes
    /// (que se reproduce con [`Server::parts_url`]).
    pub fn saved(&self, info_hash: &str, file: Option<usize>) -> Option<Saved> {
        let handle = self.state.get(&parse_hash(info_hash)?)?;
        // Lo último que se bajó puede estar todavía en memoria.
        let flushed = self.state.open_parts.flushed(handle.output_folder());
        http::saved(&handle, file).filter(|_| flushed)
    }

    /// La URL de un archivo completo guardado en partes. No hace falta que el torrent esté abierto:
    /// se lee del disco, sin revisarlo. `name` solo sirve para que se vea en la URL.
    pub fn parts_url(&self, info_hash: &str, file: usize, name: &str) -> Option<String> {
        let mut url = url::Url::parse(&self.url).ok()?;
        let name = if name.is_empty() { "video" } else { name };
        url.path_segments_mut().ok()?.pop_if_empty().extend([
            "parts",
            info_hash,
            &file.to_string(),
            name,
        ]);
        Some(url.into())
    }

    /// La velocidad de escritura del disco en bytes por segundo. Solo se mide al guardar en partes.
    pub fn write_speed(&self) -> Option<u64> {
        self.state.disk_speed.get()
    }

    /// Cuánto de lo bajado espera en memoria a que el disco lo escriba: de 0 (nada) a 1 (no entra más
    /// y la descarga espera). Solo al guardar en partes.
    pub fn write_backlog(&self) -> f64 {
        self.state.open_parts.backlog()
    }

    /// Cambia los límites de velocidad en el momento, en bytes por segundo (`None`: sin límite).
    pub fn set_limits(&self, download: Option<u32>, upload: Option<u32>) {
        let limits = &self.state.session.ratelimits;
        limits.set_download_bps(download.and_then(NonZeroU32::new));
        limits.set_upload_bps(upload.and_then(NonZeroU32::new));
    }

    /// Guarda un archivo `.torrent` en la caché, así al reproducirlo no hay que pedir sus datos a
    /// otros peers. Devuelve el infoHash y el nombre.
    pub fn add_torrent_file(&self, bytes: &[u8]) -> anyhow::Result<(String, Option<String>)> {
        save_torrent(&self.state.config.cache_dir, bytes)
    }

    /// Cambia el tamaño máximo de la caché, en bytes.
    pub fn set_cache_limit(&self, bytes: u64) {
        self.state.cache_limit.store(bytes, Ordering::Relaxed);
    }

    /// Los torrents (infoHash) a los que se les borraron archivos para hacer lugar, desde la última
    /// vez que se preguntó.
    pub fn take_trimmed(&self) -> Vec<String> {
        std::mem::take(&mut *self.state.trimmed.lock().unwrap())
    }

    /// Carpeta de la caché de torrents.
    pub fn cache_dir(&self) -> &Path {
        &self.state.config.cache_dir
    }

    /// Libera la caché: cierra los torrents que no se están reproduciendo y borra sus carpetas.
    /// Corre en segundo plano y al terminar llama a `done` con los bytes liberados.
    pub fn clear_cache(&self, done: impl FnOnce(u64) + Send + 'static) {
        let state = self.state.clone();
        self.runtime.spawn(async move {
            done(state.clear_cache().await);
        });
    }

    /// Baja un archivo entero sin reproducirlo. Sigue hasta [`Server::stop_download`]: mientras
    /// tanto el torrent no se cierra por inactividad. Si ya se está bajando no hace nada, y si no
    /// se pudo abrir hay que volver a pedirlo. El avance lo da [`Server::status`].
    pub fn download(
        &self,
        info_hash: &str,
        file: Option<usize>,
        trackers: Vec<String>,
        must_include: Vec<String>,
    ) {
        if let Some(hash) = parse_hash(info_hash) {
            let _runtime = self.runtime.enter();
            self.state.download(hash, file, trackers, must_include);
        }
    }

    /// Deja de bajar un archivo pedido con [`Server::download`]. Lo bajado queda en la caché; si
    /// nadie más usa el torrent, queda en pausa.
    pub fn stop_download(&self, info_hash: &str, file: Option<usize>) {
        let Some(hash) = parse_hash(info_hash) else {
            return;
        };
        let state = self.state.clone();
        self.runtime.spawn(async move {
            state.stop_download(hash, file).await;
        });
    }

    /// Cierra un torrent y borra lo bajado: solo ese archivo o, con `None`, todo. Al terminar llama
    /// a `done` con los bytes liberados.
    pub fn remove(
        &self,
        info_hash: &str,
        file: Option<usize>,
        done: impl FnOnce(u64) + Send + 'static,
    ) {
        let Some(hash) = parse_hash(info_hash) else {
            return done(0);
        };
        let state = self.state.clone();
        self.runtime.spawn(async move {
            done(state.remove(hash, file).await);
        });
    }

    /// Cambia los torrents que no se borran al vaciar ni al recortar la caché.
    pub fn keep(&self, hashes: HashSet<String>) {
        *self.state.keep.lock().unwrap() = hashes;
    }

    /// Cierra el puerto de la red local (al dejar de transmitir).
    pub fn stop_lan(&self) {
        self.lan.lock().unwrap().take();
    }

    fn lan_base(&self, ip: Ipv4Addr) -> anyhow::Result<String> {
        let mut lan = self.lan.lock().unwrap();
        if lan.as_ref().is_some_and(|l| l.ip != ip) {
            lan.take();
        }
        if lan.is_none() {
            *lan = Some(lan::open(&self.runtime, self.state.clone(), ip)?);
        }
        Ok(lan.as_ref().map(|l| l.base.clone()).unwrap_or_default())
    }

    /// Los videos listos para un navegador, y el puerto para mostrarlos.
    pub fn hls(&self) -> hls::Hls {
        hls::Hls::new(self.state.clone(), self.runtime.clone())
    }

    /// Detiene el servidor y espera (un rato) a que se cierre.
    pub fn stop(mut self) {
        self.shutdown_now();
    }

    fn shutdown_now(&mut self) {
        self.lan.lock().unwrap().take();
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
            let finished = self.finished.get_mut().unwrap();
            if finished.recv_timeout(Duration::from_secs(3)).is_ok() {
                if let Some(thread) = self.thread.take() {
                    let _ = thread.join();
                }
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shutdown_now();
    }
}

/// Lo que ocupan en disco los torrents guardados en `dir` (puede tardar con muchos archivos).
pub fn cache_usage(dir: &Path) -> u64 {
    cache_usage_except(dir, &HashSet::new())
}

/// Como [`cache_usage`], pero sin contar los torrents de `keep` (infoHash en minúsculas).
pub fn cache_usage_except(dir: &Path, keep: &HashSet<String>) -> u64 {
    files::cache_usage(dir, keep)
}

/// Borra todos los torrents guardados en `dir` (con el servidor detenido, por ejemplo al cerrar
/// o al abrir la app) y devuelve los bytes liberados. No toca otros archivos de esa carpeta.
pub fn clear_cache_dir(dir: &Path) -> u64 {
    clear_cache_dir_except(dir, &HashSet::new())
}

/// Como [`clear_cache_dir`], pero deja los torrents de `keep` (infoHash en minúsculas).
pub fn clear_cache_dir_except(dir: &Path, keep: &HashSet<String>) -> u64 {
    files::clear_cache(dir, keep).unwrap_or(0)
}

/// Pasa los torrents guardados en `from` a `to` (también entre discos distintos). Un torrent que
/// ya está en `to` se deja como está y se borra el de `from`. Ninguna de las otras cosas que haya
/// en esas carpetas se toca. `from` no puede ser la caché de un servidor en marcha.
pub fn move_cache_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    files::move_cache(from, to, None)
}

/// Como [`move_cache_dir`], pero solo pasa los torrents de `only` (infoHash en minúsculas).
pub fn move_cached_torrents(from: &Path, to: &Path, only: &HashSet<String>) -> std::io::Result<()> {
    files::move_cache(from, to, Some(only))
}

/// Arranca el servidor en un hilo propio, con su runtime de tokio.
pub fn start(config: Config) -> anyhow::Result<Server> {
    std::fs::create_dir_all(&config.cache_dir)
        .with_context(|| format!("couldn't create {}", config.cache_dir.display()))?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, config.port))
        .or_else(|_| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))
        .context("couldn't open the torrent server's port")?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let url = format!("http://{addr}/");

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
    type Ready = anyhow::Result<(Arc<State>, tokio::runtime::Handle)>;
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Ready>();
    let (finished_tx, finished_rx) = std::sync::mpsc::channel();

    let thread = std::thread::Builder::new()
        .name("rustream-server".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .thread_name("rustream-server-rt")
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = ready_tx.send(Err(error.into()));
                    return;
                }
            };
            runtime.block_on(async move {
                let state = match State::new(config, addr).await {
                    Ok(state) => state,
                    Err(error) => {
                        let _ = ready_tx.send(Err(error));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok((state.clone(), tokio::runtime::Handle::current())));
                run(state, listener, shutdown_rx).await;
            });
            let _ = finished_tx.send(());
        })?;

    let (state, runtime) = ready_rx
        .recv()
        .context("the torrent server closed while starting")??;
    Ok(Server {
        url,
        state,
        runtime,
        lan: Mutex::new(None),
        shutdown: Some(shutdown_tx),
        finished: Mutex::new(finished_rx),
        thread: Some(thread),
    })
}

async fn run(
    state: Arc<State>,
    listener: TcpListener,
    shutdown: tokio::sync::oneshot::Receiver<()>,
) {
    let reaper = tokio::spawn({
        let state = state.clone();
        async move {
            state.enforce_cache_limit().await;
            let _guard = space::watch(&state);
            loop {
                tokio::time::sleep(Duration::from_secs(15)).await;
                state.close_idle().await;
            }
        }
    });

    match tokio::net::TcpListener::from_std(listener) {
        Ok(listener) => {
            let app = http::router(state.clone());
            let result = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = shutdown.await;
                })
                .await;
            if let Err(error) = result {
                eprintln!("[server] error: {error}");
            }
        }
        Err(error) => eprintln!("[server] error: {error}"),
    }
    reaper.abort();
    // Cada descarga retiene el estado, que a su vez retiene las descargas.
    let downloads = std::mem::take(&mut *state.downloads.lock().unwrap());
    for download in downloads.into_values() {
        download.cancel.cancel();
    }
    state.session.stop().await;
    let _ = tokio::task::spawn_blocking(move || state.open_parts.close_all()).await;
}

/// Un torrent abierto por el servidor.
struct Entry {
    handle: Arc<ManagedTorrent>,
    /// Reproducciones (respuestas HTTP) abiertas en este momento.
    active: usize,
    last_used: Instant,
    /// Lo que falta bajar y no entra en el disco, si se frenó por eso.
    no_space: Option<u64>,
}

pub(crate) struct State {
    session: Arc<Session>,
    config: Config,
    addr: SocketAddr,
    torrents: Mutex<HashMap<Id20, Entry>>,
    /// Un candado por torrent, para que dos pedidos simultáneos no lo agreguen dos veces.
    adding: Mutex<HashMap<Id20, Arc<tokio::sync::Mutex<()>>>>,
    /// Conexiones abiertas por archivo, de la más vieja a la más nueva.
    streams: Mutex<HashMap<(Id20, usize), Vec<OpenStream>>>,
    next_stream: AtomicU64,
    /// Lo que se baja sin reproducirlo, por torrent y archivo (`None`: el que elija el servidor).
    downloads: Mutex<HashMap<(Id20, Option<usize>), Download>>,
    /// Los torrents que no se borran al vaciar ni al recortar la caché.
    keep: Mutex<HashSet<String>>,
    cache_limit: AtomicU64,
    /// Torrents a los que se les borraron los otros archivos para hacer lugar.
    trimmed: Mutex<Vec<String>>,
    /// Si los torrents se guardan en partes.
    split: bool,
    disk_speed: Arc<parts::DiskSpeed>,
    open_parts: Arc<parts::OpenParts>,
    /// Los videos que se abrieron para el navegador.
    movies: hls::Movies,
}

/// Una descarga sin reproducción.
struct Download {
    cancel: CancellationToken,
    /// El archivo que se baja y su permiso, cuando el torrent ya se abrió.
    opened: Option<(usize, Lease)>,
}

/// Cuánto se espera para volver a intentar una descarga que no se pudo abrir.
const DOWNLOAD_RETRY: Duration = Duration::from_secs(15);

/// Una conexión abierta: su número y cómo cortarla.
type OpenStream = (u64, CancellationToken);

/// Mientras exista, el torrent cuenta como "en uso" y no se cierra por inactividad.
pub(crate) struct Lease {
    state: Arc<State>,
    hash: Id20,
}

impl Lease {
    fn new(state: Arc<State>, hash: Id20) -> Self {
        if let Some(entry) = state.torrents.lock().unwrap().get_mut(&hash) {
            entry.active += 1;
            entry.last_used = Instant::now();
        }
        Self { state, hash }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(entry) = self.state.torrents.lock().unwrap().get_mut(&self.hash) {
            entry.active = entry.active.saturating_sub(1);
            entry.last_used = Instant::now();
        }
    }
}

/// Una conexión que sirve un archivo. Al soltarla se borra de la lista.
pub(crate) struct StreamSlot {
    state: Arc<State>,
    key: (Id20, usize),
    id: u64,
    pub(crate) cancel: CancellationToken,
}

impl Drop for StreamSlot {
    fn drop(&mut self) {
        let mut streams = self.state.streams.lock().unwrap();
        if let Some(list) = streams.get_mut(&self.key) {
            list.retain(|(id, _)| *id != self.id);
            if list.is_empty() {
                streams.remove(&self.key);
            }
        }
    }
}

impl State {
    async fn new(config: Config, addr: SocketAddr) -> anyhow::Result<Arc<Self>> {
        let split = match config.split {
            Split::Never => false,
            Split::Always => true,
            Split::IfNeeded => !parts::supports_holes(&config.cache_dir),
        };
        if split {
            eprintln!("[server] los torrents se guardan en partes");
        }
        let options = SessionOptions {
            dht: Some(DhtSessionConfig {
                persistence: Some(DhtPersistenceConfig {
                    config_filename: Some(config.cache_dir.join("dht.json")),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            client_name_and_version: Some(format!("Rustream {VERSION}")),
            // En librqbit esto solo fija los permisos de disco (8 por defecto). Cada lectura
            // abierta retiene uno, así que hace falta margen.
            runtime_worker_threads: Some(64),
            // Con IPv6 (`[::]`), en macOS la DHT se cae con "Can't assign requested address"
            // a los pocos segundos, y sin DHT los torrents sin trackers (Torrentio) no arrancan.
            ipv4_only: true,
            // Torrentio no manda trackers: estos aceleran la búsqueda de peers.
            trackers: DEFAULT_TRACKERS
                .iter()
                .filter_map(|tracker| url::Url::parse(tracker).ok())
                .collect(),
            ratelimits: librqbit::limits::LimitsConfig {
                download_bps: config.download_limit.and_then(NonZeroU32::new),
                upload_bps: config.upload_limit.and_then(NonZeroU32::new),
            },
            ..Default::default()
        };
        let session = Session::new_with_opts(config.cache_dir.clone(), options)
            .await
            .context("couldn't start the torrent engine")?;
        Ok(Arc::new(Self {
            session,
            keep: Mutex::new(config.keep.clone()),
            cache_limit: AtomicU64::new(config.cache_limit),
            trimmed: Mutex::default(),
            split,
            disk_speed: Arc::default(),
            open_parts: Arc::default(),
            movies: hls::Movies::default(),
            downloads: Mutex::new(HashMap::new()),
            config,
            addr,
            torrents: Mutex::new(HashMap::new()),
            adding: Mutex::new(HashMap::new()),
            streams: Mutex::new(HashMap::new()),
            next_stream: AtomicU64::new(0),
        }))
    }

    fn get(&self, hash: &Id20) -> Option<Arc<ManagedTorrent>> {
        self.torrents
            .lock()
            .unwrap()
            .get(hash)
            .map(|entry| entry.handle.clone())
    }

    /// Abre el torrent (si hace falta) y se asegura de que baje el archivo pedido.
    /// Devuelve el torrent y el índice del archivo.
    async fn open(
        self: &Arc<Self>,
        hash: Id20,
        file: Option<usize>,
        trackers: Vec<String>,
        must_include: &[String],
    ) -> anyhow::Result<(Arc<ManagedTorrent>, usize, Lease)> {
        let lock = self.adding.lock().unwrap().entry(hash).or_default().clone();
        let _guard = lock.lock().await;

        let handle = match self.get(&hash) {
            // Con el espacio controlado, uno que falló se abre de nuevo en vez de dar error.
            Some(handle) if self.config.min_free > 0 && handle.stats().error.is_some() => {
                self.reopen(hash, &trackers, None).await?
            }
            Some(handle) => handle,
            None => {
                let handle = self.add(hash, trackers.clone()).await?;
                self.torrents.lock().unwrap().insert(
                    hash,
                    Entry {
                        handle: handle.clone(),
                        active: 0,
                        last_used: Instant::now(),
                        no_space: None,
                    },
                );
                handle
            }
        };
        // Desde acá el torrent está en uso, aunque todavía no haya datos para mandar.
        let lease = Lease::new(self.clone(), hash);

        let file = match file {
            Some(file) => file,
            None => handle
                .with_metadata(|meta| files::pick_largest(&meta.file_infos, must_include))?
                .context("the torrent has no files")?,
        };
        let count = handle.with_metadata(|meta| meta.file_infos.len())?;
        anyhow::ensure!(file < count, "the torrent doesn't have file {file}");

        // librqbit no deja cambiar los archivos mientras revisa lo que ya hay en disco.
        handle.wait_until_initialized().await?;
        let handle = self.reserve(hash, handle, file, &trackers).await?;
        let mut only: HashSet<usize> = handle
            .only_files()
            .unwrap_or_default()
            .into_iter()
            .collect();
        if self.config.min_free > 0 {
            // Un episodio que ya no se mira no sigue ocupando lugar.
            only.retain(|other| *other == file || self.wanted(hash, *other));
        }
        if only.insert(file) {
            self.session.update_only_files(&handle, &only).await?;
        }
        // Si se frenó por falta de espacio se sirve lo que hay; `space::watch` lo reanuda.
        if handle.is_paused() && !self.out_of_space(&hash) {
            self.session.unpause(&handle).await?;
        }
        Ok((handle, file, lease))
    }

    /// Empieza a bajar un archivo, si no se estaba bajando. Hay que llamarla dentro del runtime.
    fn download(
        self: &Arc<Self>,
        hash: Id20,
        file: Option<usize>,
        trackers: Vec<String>,
        must_include: Vec<String>,
    ) {
        let key = (hash, file);
        let cancel = CancellationToken::new();
        {
            let mut downloads = self.downloads.lock().unwrap();
            if downloads.contains_key(&key) {
                return;
            }
            let download = Download {
                cancel: cancel.clone(),
                opened: None,
            };
            downloads.insert(key, download);
        }
        let state = self.clone();
        tokio::spawn(async move {
            let opened = tokio::select! {
                () = cancel.cancelled() => return,
                opened = state.open(hash, file, trackers, &must_include) => opened,
            };
            match opened {
                Ok((handle, index, lease)) => {
                    {
                        let mut downloads = state.downloads.lock().unwrap();
                        // Se canceló justo ahora: el permiso se suelta acá, sin guardarlo.
                        let Some(download) =
                            downloads.get_mut(&key).filter(|_| !cancel.is_cancelled())
                        else {
                            drop(downloads);
                            return drop(lease);
                        };
                        download.opened = Some((index, lease));
                    }
                    let status = http::status(&handle, Some(index));
                    let missing = status.file_length as f64 * (1.0 - status.file_progress);
                    state.make_room(missing as u64).await;
                }
                Err(error) => {
                    eprintln!("[server] no se pudo bajar {}: {error:#}", hash.as_string());
                    tokio::select! {
                        () = cancel.cancelled() => {}
                        () = tokio::time::sleep(DOWNLOAD_RETRY) => {
                            state.downloads.lock().unwrap().remove(&key);
                        }
                    }
                }
            }
        });
    }

    async fn stop_download(&self, hash: Id20, file: Option<usize>) {
        // En una línea aparte: al soltar el permiso se bloquean los torrents.
        let download = self.downloads.lock().unwrap().remove(&(hash, file));
        let Some(download) = download else {
            return;
        };
        download.cancel.cancel();
        let index = download.opened.as_ref().map(|(index, _)| *index);
        drop(download);

        // Con el candado, una reproducción que está abriendo el torrent no queda en pausa.
        let lock = self.adding.lock().unwrap().entry(hash).or_default().clone();
        let _guard = lock.lock().await;
        let Some(handle) = self.get(&hash) else {
            return;
        };
        let watching = |index| self.streams.lock().unwrap().contains_key(&(hash, index));
        if let Some(index) = index.filter(|index| !watching(*index)) {
            let mut only: HashSet<usize> = handle
                .only_files()
                .unwrap_or_default()
                .into_iter()
                .collect();
            if only.remove(&index) {
                if let Err(error) = self.session.update_only_files(&handle, &only).await {
                    eprintln!("[server] no se pudo dejar de bajar el archivo: {error:#}");
                }
            }
        }
        let unused = {
            let torrents = self.torrents.lock().unwrap();
            torrents.get(&hash).is_some_and(|entry| entry.active == 0)
        };
        if unused && !handle.is_paused() && self.session.pause(&handle).await.is_err() {
            // Falló (por ejemplo, el disco lleno): se cierra, para poder abrirlo de nuevo.
            self.close(hash).await;
        }
    }

    /// Cierra un torrent; sus archivos quedan en la caché.
    async fn close(&self, hash: Id20) {
        self.torrents.lock().unwrap().remove(&hash);
        self.adding.lock().unwrap().remove(&hash);
        if let Err(error) = self.session.delete(hash.into(), false).await {
            eprintln!("[server] no se pudo cerrar {}: {error}", hash.as_string());
        }
        self.close_parts(&self.config.cache_dir.join(hash.as_string()))
            .await;
    }

    /// Después de cerrar un torrent, espera a que nadie escriba en su carpeta.
    async fn close_parts(&self, folder: &Path) {
        let folder = folder.to_path_buf();
        let open = self.open_parts.clone();
        let _ = tokio::task::spawn_blocking(move || open.close(&folder)).await;
    }

    /// Cierra un torrent y borra uno de sus archivos o, con `None`, todos. Devuelve lo liberado.
    async fn remove(&self, hash: Id20, file: Option<usize>) -> u64 {
        // Todas las descargas del torrent, porque se cierra; las otras se pueden volver a pedir.
        let downloads: Vec<Download> = {
            let mut all = self.downloads.lock().unwrap();
            let keys: Vec<_> = all.keys().filter(|(h, _)| *h == hash).copied().collect();
            keys.iter().filter_map(|key| all.remove(key)).collect()
        };
        for download in &downloads {
            download.cancel.cancel();
        }
        drop(downloads);
        for ((open, _), list) in self.streams.lock().unwrap().iter() {
            if *open == hash {
                list.iter().for_each(|(_, cancel)| cancel.cancel());
            }
        }
        let lock = self.adding.lock().unwrap().entry(hash).or_default().clone();
        let _guard = lock.lock().await;
        self.torrents.lock().unwrap().remove(&hash);
        // Si no estaba abierto da error, y no importa.
        let _ = self.session.delete(hash.into(), false).await;
        let folder = self.config.cache_dir.join(hash.as_string());
        self.close_parts(&folder).await;
        tokio::task::spawn_blocking(move || match file {
            None => files::remove_dir(&folder),
            Some(index) => {
                let parts = files::remove_dir(&parts::dir_of(&folder, index));
                let path = std::fs::read(folder.join(METADATA_FILE))
                    .ok()
                    .and_then(|bytes| file_path(&bytes, index));
                parts + path.map_or(0, |path| files::remove_file(&folder.join(path)))
            }
        })
        .await
        .unwrap_or(0)
    }

    /// Anota una conexión nueva para un archivo y corta las más viejas.
    fn register_stream(self: &Arc<Self>, hash: Id20, file: usize) -> StreamSlot {
        let id = self.next_stream.fetch_add(1, Ordering::Relaxed);
        let cancel = CancellationToken::new();
        let mut streams = self.streams.lock().unwrap();
        let list = streams.entry((hash, file)).or_default();
        list.push((id, cancel.clone()));
        while list.len() > MAX_STREAMS_PER_FILE {
            let (_, old) = list.remove(0);
            old.cancel();
        }
        StreamSlot {
            state: self.clone(),
            key: (hash, file),
            id,
            cancel,
        }
    }

    async fn add(&self, hash: Id20, trackers: Vec<String>) -> anyhow::Result<Arc<ManagedTorrent>> {
        // Si ya se abrió antes, sus datos están guardados con lo descargado: no hace falta
        // pedírselos a otros peers (tarda, y sin conexión no se puede).
        let folder = self.config.cache_dir.join(hash.as_string());
        let saved = tokio::fs::read(folder.join(METADATA_FILE)).await.ok();
        if let Some(bytes) = saved.filter(|bytes| is_torrent(bytes, hash)) {
            match self
                .add_from(AddTorrent::from_bytes(bytes), &folder, trackers.clone())
                .await
            {
                Ok(handle) => return Ok(handle),
                Err(e) => eprintln!("[server] no se pudieron usar los datos guardados: {e:#}"),
            }
        }
        let magnet = magnet(hash, &trackers);
        let handle = self
            .add_from(AddTorrent::from_url(magnet), &folder, trackers)
            .await?;
        if let Ok(bytes) = handle.with_metadata(|meta| meta.torrent_bytes.clone()) {
            let _ = tokio::fs::create_dir_all(&folder).await;
            let _ = tokio::fs::write(folder.join(METADATA_FILE), bytes).await;
        }
        Ok(handle)
    }

    async fn add_from(
        &self,
        torrent: AddTorrent<'_>,
        folder: &Path,
        trackers: Vec<String>,
    ) -> anyhow::Result<Arc<ManagedTorrent>> {
        let split = self.split || parts::used_by(folder);
        if split {
            // Por si un intento anterior falló a mitad de camino.
            self.close_parts(folder).await;
        }
        let storage = split.then(|| {
            parts::PartsFactory {
                folder: folder.to_path_buf(),
                speed: self.disk_speed.clone(),
                open: self.open_parts.clone(),
            }
            .boxed()
        });
        let options = AddTorrentOptions {
            storage_factory: storage,
            // Arranca en pausa: primero se eligen los archivos que hay que bajar.
            paused: true,
            overwrite: true,
            only_files: Some(Vec::new()),
            // Los equipos chicos bajan con límite: ahí la cola común (128) son muchos segundos.
            peer_opts: (split || self.config.min_free > 0).then(|| PeerConnectionOptions {
                max_request_window: Some(SHORT_QUEUE),
                ..Default::default()
            }),
            output_folder: Some(folder.to_string_lossy().into_owned()),
            trackers: (!trackers.is_empty()).then_some(trackers),
            ..Default::default()
        };
        let added = tokio::time::timeout(
            self.config.metadata_timeout,
            self.session.add_torrent(torrent, Some(options)),
        )
        .await
        .context("the torrent's details weren't found in time")??;
        match added {
            AddTorrentResponse::Added(_, handle)
            | AddTorrentResponse::AlreadyManaged(_, handle) => Ok(handle),
            AddTorrentResponse::ListOnly(_) => {
                anyhow::bail!("unexpected response from the torrent engine")
            }
        }
    }

    /// Cierra los torrents que no se usan hace rato y recorta la caché.
    async fn close_idle(&self) {
        let idle: Vec<Id20> = {
            let torrents = self.torrents.lock().unwrap();
            torrents
                .iter()
                .filter(|(_, entry)| {
                    entry.active == 0 && entry.last_used.elapsed() >= self.config.idle_timeout
                })
                .map(|(hash, _)| *hash)
                .collect()
        };
        if idle.is_empty() {
            return;
        }
        for hash in idle {
            // Los archivos quedan en la caché por si se vuelve a ver.
            self.close(hash).await;
        }
        self.enforce_cache_limit().await;
    }

    /// Cierra los torrents sin reproducciones abiertas y borra de la caché todo lo que no está
    /// en uso. Devuelve los bytes liberados.
    async fn clear_cache(&self) -> u64 {
        let unused: Vec<Id20> = {
            let torrents = self.torrents.lock().unwrap();
            torrents
                .iter()
                .filter(|(_, entry)| entry.active == 0)
                .map(|(hash, _)| *hash)
                .collect()
        };
        for hash in unused {
            self.close(hash).await;
        }
        let open = self.protected();
        let dir = self.config.cache_dir.clone();
        match tokio::task::spawn_blocking(move || files::clear_cache(&dir, &open)).await {
            Ok(Ok(freed)) => freed,
            Ok(Err(error)) => {
                eprintln!("[server] error al vaciar la caché: {error}");
                0
            }
            Err(_) => 0,
        }
    }

    /// Los torrents que no se pueden borrar: los abiertos y los que se pidió conservar.
    fn protected(&self) -> HashSet<String> {
        let mut hashes = self.keep.lock().unwrap().clone();
        let torrents = self.torrents.lock().unwrap();
        hashes.extend(torrents.keys().map(|hash| hash.as_string()));
        hashes
    }

    async fn enforce_cache_limit(&self) {
        self.make_room(0).await;
    }

    /// Recorta la caché para que entren `bytes` más sin pasar el límite.
    async fn make_room(&self, bytes: u64) {
        let open = self.protected();
        let dir = self.config.cache_dir.clone();
        let limit = self
            .cache_limit
            .load(Ordering::Relaxed)
            .saturating_sub(bytes);
        let result =
            tokio::task::spawn_blocking(move || files::trim_cache(&dir, limit, &open)).await;
        if let Ok(Err(error)) = result {
            eprintln!("[server] error al recortar la caché: {error}");
        }
    }
}

/// Los datos del torrent (el `.torrent`), dentro de su carpeta: se borran junto con lo descargado.
const METADATA_FILE: &str = ".rustream.torrent";

/// Si los datos guardados están completos y son de ese torrent.
fn is_torrent(bytes: &[u8], hash: Id20) -> bool {
    librqbit::torrent_from_bytes(bytes).is_ok_and(|t| t.info_hash == hash)
}

/// La ruta de un archivo del torrent dentro de su carpeta.
fn file_path(torrent: &[u8], index: usize) -> Option<PathBuf> {
    let torrent = librqbit::torrent_from_bytes(torrent).ok()?;
    let info = torrent.info.data.validate().ok()?;
    let path = info.iter_file_details().nth(index)?.filename.to_pathbuf();
    // Nunca fuera de la carpeta del torrent.
    path.components()
        .all(|part| matches!(part, std::path::Component::Normal(_)))
        .then_some(path)
}

/// El tamaño de un archivo del torrent.
fn file_length(torrent: &[u8], index: usize) -> Option<u64> {
    let torrent = librqbit::torrent_from_bytes(torrent).ok()?;
    let info = torrent.info.data.validate().ok()?;
    let file = info.iter_file_details().nth(index)?;
    Some(file.len)
}

fn save_torrent(cache_dir: &Path, bytes: &[u8]) -> anyhow::Result<(String, Option<String>)> {
    let torrent = librqbit::torrent_from_bytes(bytes)
        .map_err(|_| anyhow::anyhow!("this isn't a valid .torrent file"))?;
    let hash = torrent.info_hash.as_string();
    let name = torrent
        .info
        .data
        .name
        .as_ref()
        .map(|name| String::from_utf8_lossy(name.as_ref()).trim().to_string())
        .filter(|name| !name.is_empty());
    let folder = cache_dir.join(&hash);
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join(METADATA_FILE), bytes)?;
    Ok((hash, name))
}

/// El magnet, con los trackers adentro: librqbit no mira los de las opciones con un magnet.
fn magnet(hash: Id20, trackers: &[String]) -> String {
    let mut out = format!("magnet:?xt=urn:btih:{}", hash.as_string());
    for tracker in trackers {
        out.push_str("&tr=");
        out.extend(url::form_urlencoded::byte_serialize(tracker.as_bytes()));
    }
    out
}

/// Convierte un infoHash en hexadecimal (40 caracteres).
pub(crate) fn parse_hash(text: &str) -> Option<Id20> {
    (text.len() == 40)
        .then(|| text.to_ascii_lowercase().parse::<Id20>().ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnets_carry_the_trackers() {
        let hash = parse_hash("08ada5a7a6183aae1e09d831df6748d566095a10").unwrap();
        let trackers = ["udp://a.b:80/announce", "http://c/announce?k=1&z=2"].map(String::from);
        let magnet = librqbit::Magnet::parse(&magnet(hash, &trackers)).unwrap();
        assert_eq!(magnet.as_id20(), Some(hash));
        assert_eq!(magnet.trackers, trackers);
    }

    #[test]
    fn hashes() {
        assert!(parse_hash("08ada5a7a6183aae1e09d831df6748d566095a10").is_some());
        assert!(parse_hash("08ADA5A7A6183AAE1E09D831DF6748D566095A10").is_some());
        assert!(parse_hash("08ada5a7").is_none());
        assert!(parse_hash("stats.json").is_none());
    }

    #[test]
    fn saves_torrent_files() {
        let dir = std::env::temp_dir().join(format!("rustream-torrent-{}", std::process::id()));
        let info =
            b"d6:lengthi5e4:name9:video.mp412:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaae";
        let torrent = [b"d4:info".as_slice(), info, b"e"].concat();
        let (hash, name) = save_torrent(&dir, &torrent).unwrap();
        assert_eq!(name.as_deref(), Some("video.mp4"));
        let saved = std::fs::read(dir.join(&hash).join(METADATA_FILE)).unwrap();
        assert!(is_torrent(&saved, parse_hash(&hash).unwrap()));
        // Los datos de otro torrent no sirven.
        assert!(!is_torrent(
            &saved,
            parse_hash("08ada5a7a6183aae1e09d831df6748d566095a10").unwrap()
        ));
        assert!(save_torrent(&dir, b"<html>").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Un torrent con dos archivos de una pieza: 16 KB de "a" y 16 KB de "b".
    fn two_files() -> Vec<u8> {
        let pieces = [
            "12ff347b4f27d69e1f328e6f4b5573e3666e122f",
            "76024243187a14d9cfa7ed6f212c8151b72f7b92",
        ];
        let mut torrent = b"d4:infod5:filesl".to_vec();
        for name in ["a.mkv", "b.mkv"] {
            torrent.extend(format!("d6:lengthi16384e4:pathl5:{name}ee").bytes());
        }
        torrent.extend(b"e4:name4:test12:piece lengthi16384e6:pieces40:");
        for piece in pieces {
            torrent.extend(parse_hash(piece).unwrap().0);
        }
        torrent.extend(b"ee");
        torrent
    }

    fn wait(what: &str, ready: impl Fn() -> bool) {
        let start = Instant::now();
        while !ready() {
            assert!(start.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Con los archivos ya en el disco, la descarga termina sin conectarse a nadie.
    #[test]
    fn downloads_keeps_and_removes() {
        let dir = std::env::temp_dir().join(format!("rustream-download-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (hash, _) = save_torrent(&dir, &two_files()).unwrap();
        let folder = dir.join(&hash);
        let (first, second) = (folder.join("a.mkv"), folder.join("b.mkv"));
        std::fs::write(&first, [b'a'; 16384]).unwrap();
        std::fs::write(&second, [b'b'; 16384]).unwrap();
        let mut config = Config::new(dir.clone());
        config.port = 0;
        config.keep = HashSet::from([hash.clone()]);
        let server = start(config).unwrap();
        let active = || {
            let torrents = server.state.torrents.lock().unwrap();
            torrents.values().map(|entry| entry.active).sum::<usize>()
        };

        server.download(&hash, Some(0), vec![], vec![]);
        server.download(&hash, Some(0), vec![], vec![]);
        wait("downloaded", || {
            server.complete_file(&hash, Some(0)).is_some()
        });
        assert_eq!(server.complete_file(&hash, Some(0)), Some(first.clone()));
        wait("in use", || active() == 1);
        server.stop_download(&hash, Some(0));
        let id = parse_hash(&hash).unwrap();
        wait("paused", || {
            active() == 0 && server.state.get(&id).is_some_and(|t| t.is_paused())
        });

        // Vaciar la caché no toca lo que se conserva.
        let (tx, rx) = std::sync::mpsc::channel();
        let clear = |tx: std::sync::mpsc::Sender<u64>| {
            server.clear_cache(move |freed| tx.send(freed).unwrap());
            rx.recv_timeout(Duration::from_secs(20)).unwrap()
        };
        assert_eq!(clear(tx.clone()), 0);
        assert!(first.is_file() && second.is_file());

        // Borrar un archivo deja los otros.
        let done = tx.clone();
        server.remove(&hash, Some(0), move |freed| done.send(freed).unwrap());
        assert!(rx.recv_timeout(Duration::from_secs(20)).unwrap() > 0);
        assert!(!first.exists() && second.is_file());

        server.keep(HashSet::new());
        assert!(clear(tx) > 0);
        assert!(!folder.exists());
        server.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Con el espacio controlado, lo que no entra no se empieza, y para que entre un episodio se
    /// borran los otros del mismo torrent (menos si se pidió conservarlo).
    #[test]
    fn makes_room_or_refuses() {
        let dir = std::env::temp_dir().join(format!("rustream-space-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (hash, _) = save_torrent(&dir, &two_files()).unwrap();
        let first = dir.join(&hash).join("a.mkv");
        std::fs::write(&first, [b'a'; 16384]).unwrap();
        let mut config = Config::new(dir.clone());
        config.port = 0;
        config.min_free = 1;
        config.cache_limit = 24 * 1024;
        config.keep = HashSet::from([hash.clone()]);
        let server = start(config).unwrap();
        let id = parse_hash(&hash).unwrap();
        let open = || {
            let opened = server.state.open(id, Some(1), vec![], &[]);
            server.runtime.block_on(opened).map(|(_, file, _)| file)
        };

        assert!(open().unwrap_err().is::<space::NoSpace>());
        let status = server.status(&hash, Some(1)).unwrap();
        assert_eq!((status.no_space, status.file_length), (Some(16384), 16384));
        assert!(first.is_file());

        server.keep(HashSet::new());
        assert_eq!(open().unwrap(), 1);
        assert_eq!(server.status(&hash, Some(1)).unwrap().no_space, None);
        // librqbit lo vuelve a crear, pero vacío.
        assert!(!std::fs::read(&first).is_ok_and(|bytes| bytes.contains(&b'a')));
        assert_eq!(server.take_trimmed(), [hash]);
        server.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Guardado en partes: se reabre a medias sin perder lo bajado, se sirve sin abrir el torrent y
    /// se borra de a un archivo.
    #[test]
    fn keeps_files_in_parts() {
        let dir = std::env::temp_dir().join(format!("rustream-split-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (hash, _) = save_torrent(&dir, &two_files()).unwrap();
        let folder = dir.join(&hash);
        // Bajado solo el segundo; del primero no hay nada.
        let second = parts::dir_of(&folder, 1);
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(second.join("0"), [b'b'; 16384]).unwrap();
        let mut config = Config::new(dir.clone());
        config.port = 0;
        config.split = Split::Always;
        config.keep = HashSet::from([hash.clone()]);
        let server = start(config).unwrap();

        server.download(&hash, Some(1), vec![], vec![]);
        wait("reopened", || server.saved(&hash, Some(1)).is_some());
        let saved = Saved::Parts {
            dir: second.clone(),
            file: 1,
        };
        assert_eq!(server.saved(&hash, Some(1)), Some(saved));
        assert_eq!(server.saved(&hash, Some(0)), None);
        assert_eq!(server.complete_file(&hash, Some(1)), None);
        assert!(!folder.join("a.mkv").exists() && !folder.join("b.mkv").exists());

        let url = server.parts_url(&hash, 1, "a b?.mkv").unwrap();
        let get = |range: &str| {
            let request = reqwest::Client::new().get(&url).header("Range", range);
            server.runtime.block_on(async {
                let response = request.send().await.unwrap();
                (response.status().as_u16(), response.bytes().await.unwrap())
            })
        };
        let (status, body) = get("bytes=16380-");
        assert_eq!((status, &body[..]), (206, &b"bbbb"[..]));
        assert_eq!(get("bytes=0-").1.len(), 16384);

        let (tx, rx) = std::sync::mpsc::channel();
        server.remove(&hash, Some(1), move |freed| tx.send(freed).unwrap());
        assert!(rx.recv_timeout(Duration::from_secs(20)).unwrap() > 0);
        assert!(!second.exists() && folder.is_dir());
        assert_eq!(get("bytes=0-").0, 404);
        server.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn file_paths_stay_in_the_folder() {
        let torrent = two_files();
        assert_eq!(file_path(&torrent, 1), Some(PathBuf::from("b.mkv")));
        assert_eq!(file_path(&torrent, 2), None);
    }
}

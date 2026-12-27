//! Torrents (paso 5): el mismo servidor local que usa el escritorio (`rustream-server`), con
//! la caché en la carpeta que elige Android y un límite chico, porque el stick tiene 8 GB.
//! Media3 lee el archivo del torrent por HTTP desde `127.0.0.1`, como mpv en el escritorio.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustream_env::stremio_core::types::resource::{Stream, StreamSource as CoreSource};

use crate::preload::Local;
use crate::{core, invalid, lock, CoreError};

/// Se copia el `Arc` y se suelta el candado enseguida: preguntarle algo al servidor puede esperar al
/// disco, y el hilo de la interfaz también usa este candado.
static SERVER: Mutex<Option<Arc<rustream_server::Server>>> = Mutex::new(None);

/// Tamaño elegido para la caché, en bytes (0: todo lo que permita el espacio libre).
static CHOSEN_SIZE: AtomicU64 = AtomicU64::new(0);

/// La última medida del espacio y cuándo se hizo.
static STORAGE: Mutex<Option<(Instant, StorageInfo)>> = Mutex::new(None);
/// Por cuánto vale cuando se pide medir.
const STORAGE_AGE: Duration = Duration::from_secs(3);
/// Después de cuánto se mide de nuevo en segundo plano, al armar la lista de fuentes.
const STORAGE_OLD: Duration = Duration::from_secs(15);

/// Espacio que la caché no cuenta como propio: lo necesita el sistema (actualizaciones, bases de
/// datos, registros). Un TV con el disco lleno puede no volver a arrancar.
const RESERVED: u64 = 1 << 30;
/// Con menos que esto libre, el servidor frena la descarga aunque el video no haya terminado de
/// bajar. Es menos que `RESERVED` para que lo que entraba justo pueda terminar.
const HARD_STOP: u64 = 800 << 20;

/// El espacio donde se guardan los torrents, en bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, uniffi::Record)]
pub struct StorageInfo {
    /// Libre en el disco.
    pub free: u64,
    /// Lo que ocupan los torrents, con las descargas pedidas a mano.
    pub used: u64,
    /// Hasta cuánto pueden ocupar ahora.
    pub limit: u64,
}

/// Estado del torrent que se reproduce, para mostrarlo mientras carga.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TorrentInfo {
    /// Todavía no se tienen los metadatos (no se sabe ni el tamaño).
    pub searching: bool,
    pub peers: u32,
    /// Bytes por segundo.
    pub download_speed: u64,
    /// Parte del archivo ya bajada, de 0 a 100.
    pub percent: u8,
    /// Tamaño del archivo en bytes (0 si todavía no se sabe).
    pub file_length: u64,
    /// No entra en el disco, o se frenó porque queda poco lugar.
    pub no_space: bool,
}

/// Arranca el servidor de torrents. La caché se vacía al arrancar: Android no avisa cuando la
/// app se cierra, así que es el único momento seguro. Se puede llamar más de una vez: si ya está en
/// marcha no hace nada, salvo que su carpeta ya no esté (se sacó el USB).
/// `cache_size` es el tamaño elegido (0: automático). Recorre la caché y puede tardar mucho con un
/// USB lento: no llamar desde el hilo de la interfaz.
#[uniffi::export]
pub fn start_torrent_server(cache_dir: String, cache_size: u64) -> Result<(), CoreError> {
    static START: Mutex<()> = Mutex::new(());
    let _guard = lock(&START);
    let dir = PathBuf::from(cache_dir);
    if let Some(old) = server() {
        if old.cache_dir() == dir || old.cache_dir().is_dir() {
            return Ok(());
        }
        // Se sacó el USB: se sigue en el disco que haya. Al soltar el último uso se detiene.
        log::warn!("the torrent folder is gone: starting again on another disk");
        *lock(&SERVER) = None;
        crate::refresh();
    }
    // Lo bajado se anota al lado de la caché. Lo que se pidió bajar a mano no se borra.
    let data_dir = dir.parent().unwrap_or(&dir).to_path_buf();
    let keep = crate::preload::init(&data_dir, &dir);
    let freed = rustream_server::clear_cache_dir_except(&dir, &keep);
    crate::downloads::init(data_dir, dir.clone());
    CHOSEN_SIZE.store(cache_size, Ordering::Relaxed);
    let info = measure(&dir);
    let cache_limit = info.limit;
    *lock(&STORAGE) = Some((Instant::now(), info));
    let mut config = rustream_server::Config::new(dir);
    config.keep = keep;
    config.cache_limit = cache_limit;
    config.min_free = HARD_STOP;
    config.split = rustream_server::Split::IfNeeded;
    let started = rustream_server::start(config).map_err(|e| CoreError::Init {
        reason: format!("torrent server: {e:#}"),
    })?;
    log::info!(
        "torrent server on {} (cache limit {} MB, {} MB freed)",
        started.url(),
        cache_limit / 1_000_000,
        freed / 1_000_000
    );
    *lock(&SERVER) = Some(Arc::new(started));
    lower_server_priority();
    crate::preload::resume();
    // Las pantallas que ya se armaron no tenían torrents.
    crate::refresh();
    Ok(())
}

fn server() -> Option<Arc<rustream_server::Server>> {
    lock(&SERVER).clone()
}

/// Usa el servidor, si está en marcha.
pub(crate) fn with_server<T>(f: impl FnOnce(&rustream_server::Server) -> T) -> Option<T> {
    server().as_deref().map(f)
}

/// Hasta cuánto pueden ocupar los torrents: el tamaño elegido, sin pasar el 80 % del espacio
/// disponible ni tocar la reserva. Lo que ya ocupan cuenta como disponible.
fn limit_for(free: u64, used: u64, chosen: u64) -> u64 {
    let room = free.saturating_add(used);
    let safe = (room / 10 * 8).min(room.saturating_sub(RESERVED));
    if chosen == 0 {
        safe
    } else {
        safe.min(chosen)
    }
}

fn measure(dir: &Path) -> StorageInfo {
    let used = rustream_server::cache_usage(dir);
    let chosen = CHOSEN_SIZE.load(Ordering::Relaxed);
    let free = rustream_server::free_space(dir);
    StorageInfo {
        free: free.unwrap_or(0),
        used,
        // Si no se puede medir, manda el tamaño elegido.
        limit: match free {
            Some(free) => limit_for(free, used, chosen),
            None if chosen > 0 => chosen,
            None => 4 << 30,
        },
    }
}

/// El espacio en este momento (`None` si el servidor no arrancó). Recorre la caché: no llamar desde
/// el hilo de la interfaz.
#[uniffi::export]
pub fn storage_info() -> Option<StorageInfo> {
    let last = *lock(&STORAGE);
    if let Some((_, info)) = last.filter(|(at, _)| at.elapsed() < STORAGE_AGE) {
        return Some(info);
    }
    measure_now()
}

/// Mide sin ningún candado tomado: con el disco ocupado puede tardar.
fn measure_now() -> Option<StorageInfo> {
    let server = server()?;
    let info = measure(server.cache_dir());
    server.set_cache_limit(info.limit);
    *lock(&STORAGE) = Some((Instant::now(), info));
    Some(info)
}

/// Olvida la última medida y rearma las pantallas (qué fuentes entran).
pub(crate) fn storage_changed() {
    measure_now();
    crate::refresh();
}

/// Cambia el tamaño elegido para la caché (0: automático). Se aplica en el momento. Recorre la
/// caché: no llamar desde el hilo de la interfaz.
#[uniffi::export]
pub fn set_cache_size(bytes: u64) {
    CHOSEN_SIZE.store(bytes, Ordering::Relaxed);
    storage_changed();
}

/// Vacía una carpeta de torrents que ya no se usa (se eligió otro disco), menos lo que se pidió
/// bajar a mano ahí.
#[uniffi::export]
pub fn clean_unused_cache(cache_dir: String) {
    let dir = PathBuf::from(cache_dir);
    if !dir.is_dir() || with_server(|server| server.cache_dir() == dir).unwrap_or(false) {
        return;
    }
    let keep = crate::preload::kept(dir.parent().unwrap_or(&dir), &dir);
    let freed = rustream_server::clear_cache_dir_except(&dir, &keep);
    log::info!("old torrent folder emptied ({} MB)", freed / 1_000_000);
}

/// El límite según la última medida. Nunca espera al disco (se llama al rearmar la ficha, con el
/// modelo bloqueado): si la medida es vieja se hace otra en segundo plano y, si cambió, se rearman
/// las pantallas.
pub(crate) fn cache_limit() -> u64 {
    static MEASURING: AtomicBool = AtomicBool::new(false);
    let Some((at, info)) = *lock(&STORAGE) else {
        return 0;
    };
    if at.elapsed() >= STORAGE_OLD && !MEASURING.swap(true, Ordering::AcqRel) {
        let spawned = std::thread::Builder::new()
            .name("storage".into())
            .spawn(move || {
                let now = measure_now();
                MEASURING.store(false, Ordering::Release);
                if now.is_some_and(|now| now.limit.abs_diff(info.limit) > LIMIT_CHANGE) {
                    crate::refresh();
                }
            });
        if spawned.is_err() {
            MEASURING.store(false, Ordering::Release);
        }
    }
    info.limit
}

/// Una diferencia menor en el límite no cambia qué fuentes entran.
const LIMIT_CHANGE: u64 = 64 << 20;

/// Lo que se está reproduciendo: `None` si nada, `Some(None)` si no es un torrent del servidor y,
/// si lo es, su clave (ver `downloads::key`).
pub(crate) fn playing() -> Option<Option<String>> {
    lower_server_priority();
    let url = lock(&core().ok()?.view).playing.as_ref()?.url.clone();
    let torrent = with_server(|server| torrent_of_url(server.url(), &url)).flatten();
    Some(torrent.map(|(hash, file)| crate::downloads::key(&hash, file)))
}

/// La clave de una fuente que se puede bajar a mano (solo torrents).
pub(crate) fn download_key(stream: &Stream) -> Option<String> {
    let (hash, file) = torrent_id(stream)?;
    Some(crate::downloads::key(&hash, file))
}

fn torrent_id(stream: &Stream) -> Option<(String, Option<usize>)> {
    match &stream.source {
        CoreSource::Torrent {
            info_hash,
            file_idx,
            ..
        } => Some((hex(info_hash), file_idx.map(usize::from))),
        _ => None,
    }
}

/// Vacía la caché de torrents (por ejemplo, después de un rato en segundo plano). No toca
/// los torrents abiertos ni lo que se pidió bajar a mano.
#[uniffi::export]
pub fn clear_torrent_cache() {
    if let Some(server) = server() {
        server.clear_cache(|freed| {
            crate::downloads::forget_missing();
            storage_changed();
            log::info!("torrent cache cleared ({} MB)", freed / 1_000_000);
        });
    }
}

/// Les baja la prioridad a los hilos del servidor de torrents. Heredan la del proceso en primer
/// plano (la misma que el dibujo de la interfaz y la decodificación), y en un equipo de 4 núcleos
/// flojos la descarga a toda velocidad (red, comprobar piezas, escribir) le quita el tiempo a la
/// interfaz y al audio: el video se traba y los menús del reproductor se mueven con retraso.
/// Los hilos que el servidor crea después heredan de estos, pero se revisa cada tanto.
#[cfg(target_os = "android")]
fn lower_server_priority() {
    use std::sync::atomic::AtomicU64;
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    if now.saturating_sub(LAST.load(Ordering::Relaxed)) < 3 {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return;
    };
    for task in tasks.flatten() {
        let Some(tid) = task
            .file_name()
            .to_str()
            .and_then(|t| t.parse::<u32>().ok())
        else {
            continue;
        };
        let name = std::fs::read_to_string(task.path().join("comm")).unwrap_or_default();
        if !name.starts_with("rustream-server") {
            continue;
        }
        // SAFETY: setpriority solo cambia la prioridad de un hilo de este proceso.
        unsafe {
            if libc::getpriority(libc::PRIO_PROCESS, tid) < SERVER_NICE {
                libc::setpriority(libc::PRIO_PROCESS, tid, SERVER_NICE);
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
fn lower_server_priority() {}

/// Prioridad (nice) de los hilos del servidor: más alta es más baja prioridad.
#[cfg(target_os = "android")]
const SERVER_NICE: i32 = 10;

/// Límite de bajada en bytes por segundo. Bajar a toda velocidad ocupa el procesador, la memoria
/// y el disco de un equipo chico, y el video se traba. Queda puesto al cerrar el reproductor,
/// porque el torrent sigue bajando un rato y trabaría los menús. Solo se aplica si cambió: cada
/// cambio reinicia la cuenta.
#[uniffi::export]
pub fn set_download_limit(bytes_per_second: u32) {
    static CURRENT: AtomicU32 = AtomicU32::new(0);
    static DISK: Mutex<Option<u32>> = Mutex::new(None);
    let Some(server) = server() else {
        return;
    };
    let disk = {
        let mut disk = lock(&DISK);
        *disk = disk_limit(*disk, server.write_backlog(), server.write_speed());
        *disk
    };
    let bytes_per_second = disk.map_or(bytes_per_second, |disk| bytes_per_second.min(disk));
    if CURRENT.swap(bytes_per_second, Ordering::Relaxed) != bytes_per_second {
        log::info!("download limit: {} KB/s", bytes_per_second / 1024);
        server.set_limits(Some(bytes_per_second), None);
    }
}

/// El límite por el disco (`None`: no hace falta). Lo que llega espera en memoria, así que un disco
/// lento solo importa si se atrasa: al cargar o al adelantar conviene bajar rápido, porque con un
/// límite bajo las piezas de todos los peers tardan mucho en completarse. Con la memoria a medio
/// llenar se baja a menos de lo que escribe el disco hasta que se pone al día, y solo se cambia si la
/// diferencia vale la pena: cada cambio reinicia la cuenta.
fn disk_limit(current: Option<u32>, backlog: f64, speed: Option<u64>) -> Option<u32> {
    const MIN: u64 = 512 * 1024;
    let speed = speed?;
    if backlog < if current.is_some() { 0.1 } else { 0.5 } {
        return None;
    }
    let limit = (speed / 10 * 8).clamp(MIN, u64::from(u32::MAX)) as u32;
    let similar = |old: &u32| old.abs_diff(limit) <= old / 3;
    current.filter(similar).or(Some(limit))
}

/// Estado del torrent que se está reproduciendo (`None` si no es un torrent). Puede esperar al
/// disco: no llamar desde el hilo de la interfaz.
#[uniffi::export]
pub fn torrent_status() -> Option<TorrentInfo> {
    lower_server_priority();
    let url = lock(&core().ok()?.view).playing.as_ref()?.url.clone();
    let server = server()?;
    let (hash, file) = torrent_of_url(server.url(), &url)?;
    let status = server.status(&hash, file).unwrap_or_default();
    for trimmed in server.take_trimmed() {
        crate::downloads::forget_others(&trimmed, &hash, file);
    }
    if status.file_length > 0 {
        crate::downloads::record(&hash, file, status.file_progress);
        if let Some(saved) = server.saved(&hash, file) {
            crate::preload::finished(&hash, file, saved, status.file_name.clone());
        }
    }
    Some(info(&status))
}

fn info(status: &rustream_server::TorrentStatus) -> TorrentInfo {
    TorrentInfo {
        searching: status.file_length == 0,
        peers: status.peers,
        download_speed: status.download_speed.max(0.0) as u64,
        percent: (status.file_progress.clamp(0.0, 1.0) * 100.0).floor() as u8,
        file_length: status.file_length,
        no_space: status.no_space.is_some(),
    }
}

/// Lo bajado de un torrent de una fuente (0 a 1), si se sabe: lo anotado mientras se reproducía.
pub(crate) fn downloaded(stream: &Stream) -> Option<f32> {
    let (hash, file) = torrent_id(stream)?;
    crate::downloads::get(&hash, file)
}

/// Si el servidor está en marcha (sin él, los torrents no se pueden reproducir).
pub(crate) fn server_running() -> bool {
    server().is_some()
}

/// Nombre del archivo del torrent, cuando ya se tienen los metadatos.
pub(crate) fn torrent_file_name(url: &str) -> Option<String> {
    let server = server()?;
    let (hash, file) = torrent_of_url(server.url(), url)?;
    server.status(&hash, file)?.file_name
}

/// Si la app sabe reproducir esta fuente: links directos, y torrents con el servidor andando.
pub(crate) fn is_playable(stream: &Stream) -> bool {
    match &stream.source {
        CoreSource::Url { .. } => true,
        CoreSource::Torrent { .. } => server_running(),
        _ => false,
    }
}

/// El tamaño de una fuente que no entra en la caché, en bytes (`None` si entra, si no se
/// sabe o si no es un torrent).
pub(crate) fn oversize(stream: &Stream) -> Option<u64> {
    let (hash, file) = torrent_id(stream).filter(|_| server_running())?;
    // Una ya descargada se lee del disco.
    if crate::preload::local(&hash, file).is_some() {
        return None;
    }
    let limit = cache_limit();
    // Un límite de 0 es "sin límite": con todo reservado queda 1 byte.
    larger_than(stream, crate::preload::room_for(&hash, file, limit).max(1))
}

fn larger_than(stream: &Stream, limit: u64) -> Option<u64> {
    if limit == 0 || !matches!(stream.source, CoreSource::Torrent { .. }) {
        return None;
    }
    stream_size(stream).filter(|size| *size > limit)
}

/// El tamaño del archivo: el que declara el addon o, si no, el que escribe en el texto de la
/// fuente ("💾 2.1 GB").
pub(crate) fn stream_size(stream: &Stream) -> Option<u64> {
    stream
        .behavior_hints
        .video_size
        .filter(|size| *size > 0)
        .or_else(|| {
            [stream.description.as_deref(), stream.name.as_deref()]
                .into_iter()
                .flatten()
                .find_map(size_in_text)
        })
}

/// El primer "número + MB/GB/TB" de un texto, en bytes.
fn size_in_text(text: &str) -> Option<u64> {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.windows(2).find_map(|pair| {
        let unit = pair[1].trim_matches(|c: char| !c.is_alphanumeric());
        let factor: u64 = match unit.to_ascii_uppercase().as_str() {
            "TB" | "TIB" => 1 << 40,
            "GB" | "GIB" => 1 << 30,
            "MB" | "MIB" => 1 << 20,
            _ => return None,
        };
        let number = pair[0].trim_start_matches(|c: char| !c.is_ascii_digit());
        let value: f64 = number.replace(',', ".").parse().ok()?;
        Some((value * factor as f64) as u64)
    })
}

/// La URL que se le pasa a Media3. Los torrents van por el servidor local, con la misma forma
/// que en el escritorio: `/{infoHash}/{fileIdx}?tr=...&f=...`. Uno que ya se bajó a mano se lee
/// del disco, porque abrir el torrent lo revisaría entero antes de empezar; si está en partes, las
/// junta el servidor.
pub(crate) fn stream_url(stream: &Stream) -> Result<String, CoreError> {
    let local =
        torrent_id(stream).and_then(|(hash, file)| match crate::preload::local(&hash, file)? {
            Local::File(path) => url::Url::from_file_path(path).ok().map(String::from),
            Local::Parts(file, name) => {
                with_server(|server| server.parts_url(&hash, file, &name)).flatten()
            }
        });
    if let Some(url) = local {
        return Ok(url);
    }
    match &stream.source {
        CoreSource::Url { url } => Ok(url.to_string()),
        CoreSource::Torrent { .. } => {
            let server = server().ok_or_else(|| invalid("the torrent server isn't running"))?;
            torrent_url(server.url(), stream).ok_or_else(|| invalid("invalid torrent"))
        }
        _ => Err(invalid("this kind of stream isn't supported yet")),
    }
}

fn torrent_url(server: &str, stream: &Stream) -> Option<String> {
    let CoreSource::Torrent {
        info_hash,
        file_idx,
        announce,
        file_must_include,
    } = &stream.source
    else {
        return None;
    };
    let mut url = url::Url::parse(server).ok()?;
    url.path_segments_mut().ok()?.pop_if_empty().extend([
        hex(info_hash),
        file_idx.map_or_else(|| "-1".to_string(), |idx| idx.to_string()),
    ]);
    {
        let mut query = url.query_pairs_mut();
        for tracker in announce {
            query.append_pair("tr", tracker);
        }
        for text in file_must_include {
            query.append_pair("f", text);
        }
    }
    Some(url.to_string().trim_end_matches('?').to_string())
}

/// infoHash y archivo de una URL del servidor (`None` si no es del servidor).
fn torrent_of_url(server: &str, url: &str) -> Option<(String, Option<usize>)> {
    let path = url.strip_prefix(server)?;
    let mut parts = path.split(['/', '?']);
    let hash = parts.next().filter(|h| h.len() == 40)?;
    let file = parts.next().and_then(|f| f.parse().ok());
    Some((hash.to_ascii_lowercase(), file))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER_URL: &str = "http://127.0.0.1:11570/";

    #[test]
    fn torrent_url_round_trip() {
        let stream: Stream = serde_json::from_str(
            r#"{"infoHash":"0123456789abcdef0123456789abcdef01234567","fileIdx":2,
                "sources":["tracker:udp://tracker.example:80"],"name":"x"}"#,
        )
        .unwrap();
        let url = torrent_url(SERVER_URL, &stream).unwrap();
        assert!(
            url.starts_with("http://127.0.0.1:11570/0123456789abcdef0123456789abcdef01234567/2")
        );
        assert_eq!(
            torrent_of_url(SERVER_URL, &url),
            Some(("0123456789abcdef0123456789abcdef01234567".into(), Some(2)))
        );
        assert_eq!(
            torrent_of_url(SERVER_URL, "https://example.com/a.mp4"),
            None
        );
    }

    #[test]
    fn status_while_searching() {
        let status = rustream_server::TorrentStatus::default();
        assert!(info(&status).searching);
        let status = rustream_server::TorrentStatus {
            file_length: 100,
            file_progress: 0.256,
            peers: 7,
            download_speed: 1.5e6,
            ..Default::default()
        };
        assert_eq!(
            info(&status),
            TorrentInfo {
                searching: false,
                peers: 7,
                download_speed: 1_500_000,
                percent: 25,
                file_length: 100,
                no_space: false,
            }
        );
    }

    #[test]
    fn limit_leaves_room_for_the_system() {
        const GB: u64 = 1 << 30;
        // El tamaño elegido, si hay lugar de sobra.
        assert_eq!(limit_for(50 * GB, 0, 4 * GB), 4 * GB);
        // Automático: el 80 %, o lo que quede después de la reserva.
        assert_eq!(limit_for(20 * GB, 0, 0), 20 * GB / 10 * 8);
        assert_eq!(limit_for(3 * GB, 0, 4 * GB), 2 * GB);
        // Lo que ya ocupan los torrents se puede volver a usar.
        assert_eq!(limit_for(2 * GB, GB, 0), 2 * GB);
        assert_eq!(limit_for(GB / 2, 0, 4 * GB), 0);
    }

    #[test]
    fn slow_disks_lower_the_limit_only_when_behind() {
        const MB: u64 = 1_000_000;
        assert_eq!(disk_limit(None, 1.0, None), None);
        assert_eq!(disk_limit(None, 0.4, Some(3 * MB)), None);
        assert_eq!(disk_limit(None, 0.5, Some(3 * MB)), Some(2_400_000));
        // Mientras se pone al día no cambia con cada medida.
        let slow = Some(2_400_000);
        assert_eq!(disk_limit(slow, 0.3, Some(4 * MB)), Some(2_400_000));
        assert_eq!(disk_limit(slow, 0.3, Some(8 * MB)), Some(6_400_000));
        assert_eq!(disk_limit(slow, 0.05, Some(3 * MB)), None);
        assert_eq!(disk_limit(None, 1.0, Some(1)), Some(512 * 1024));
        assert_eq!(disk_limit(None, 1.0, Some(u64::MAX)), Some(u32::MAX));
    }

    #[test]
    fn only_torrents_over_the_limit_are_oversize() {
        let torrent = |extra: &str| -> Stream {
            serde_json::from_str(&format!(
                r#"{{"infoHash":"0123456789abcdef0123456789abcdef01234567"{extra}}}"#
            ))
            .unwrap()
        };
        let limit = 4 << 30;
        let text = torrent(r#","description":"Movie\n👤 5 💾 40,5 GB""#);
        assert_eq!(
            larger_than(&text, limit),
            Some((40.5 * 1_073_741_824.0) as u64)
        );
        // El tamaño declarado vale más que el texto.
        let hints = torrent(r#","description":"40 GB","behaviorHints":{"videoSize":1000}"#);
        assert_eq!(larger_than(&hints, limit), None);
        assert_eq!(
            larger_than(&torrent(r#","name":"1080p 2.1 GB""#), limit),
            None
        );
        assert_eq!(larger_than(&torrent(""), limit), None);
        assert_eq!(larger_than(&text, 0), None);
        let direct: Stream =
            serde_json::from_str(r#"{"url":"https://example.com/v.mkv","description":"40 GB"}"#)
                .unwrap();
        assert_eq!(larger_than(&direct, limit), None);
    }
}

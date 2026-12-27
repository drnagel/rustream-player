//! Control del espacio libre, para equipos chicos (RustreamTV): con el disco lleno no solo falla la
//! descarga, el sistema entero puede no arrancar. Solo actúa con `Config::min_free` mayor que 0.
//!
//! - Antes de bajar un archivo se cierran los torrents que ya no se miran y, si hace falta, se
//!   borran. Si ni así entra, no se empieza ([`NoSpace`]).
//! - Mientras se baja, [`watch`] mide el disco y pausa la descarga antes de tocar la reserva: el
//!   espacio también lo gastan otros programas. Si se libera lugar, sigue.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc},
    time::Duration,
};

use anyhow::Context;
use librqbit::{dht::Id20, ManagedTorrent};

use crate::{files, parts, State, METADATA_FILE};

/// Cada cuánto se mide el espacio libre.
const CHECK_EVERY: Duration = Duration::from_secs(2);
/// Cuánto más que la reserva tiene que haber para seguir con una descarga frenada.
const RESUME_MARGIN: u64 = 256 * 1024 * 1024;

/// El archivo no entra en el disco.
#[derive(Debug)]
pub(crate) struct NoSpace {
    needed: u64,
    available: u64,
}

impl std::fmt::Display for NoSpace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "not enough free space: it needs {} MB and there are {} MB",
            self.needed / 1_000_000,
            self.available / 1_000_000
        )
    }
}

impl std::error::Error for NoSpace {}

/// Bytes libres en el disco de `dir` para esta app (`None` si no se puede saber).
#[cfg(unix)]
pub fn free_space(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` termina en 0 y `stat` solo se lee si la llamada anduvo.
    let stat = unsafe {
        if libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) != 0 {
            return None;
        }
        stat.assume_init()
    };
    // Los tipos cambian según el sistema y si es de 32 o 64 bits.
    #[allow(clippy::unnecessary_cast)]
    Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

#[cfg(not(unix))]
pub fn free_space(_dir: &Path) -> Option<u64> {
    None
}

/// Corta la vigilancia al soltarlo.
pub(crate) struct Watch(Option<tokio::task::JoinHandle<()>>);

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(task) = &self.0 {
            task.abort();
        }
    }
}

pub(crate) fn watch(state: &Arc<State>) -> Watch {
    if state.config.min_free == 0 {
        return Watch(None);
    }
    let state = state.clone();
    Watch(Some(tokio::spawn(async move {
        loop {
            tokio::time::sleep(CHECK_EVERY).await;
            state.check_space().await;
        }
    })))
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> anyhow::Result<T> {
    Ok(tokio::task::spawn_blocking(f).await?)
}

/// Lo que falta bajar de los archivos elegidos.
fn missing(handle: &ManagedTorrent, progress: &[u64]) -> u64 {
    let files = handle.only_files().unwrap_or_default();
    let sum = handle.with_metadata(|meta| {
        let left = files.iter().map(|file| {
            let length = meta.file_infos.get(*file).map_or(0, |info| info.len);
            length.saturating_sub(progress.get(*file).copied().unwrap_or(0))
        });
        left.sum()
    });
    sum.unwrap_or(0)
}

impl State {
    pub(crate) fn cache_limit(&self) -> u64 {
        self.cache_limit.load(Ordering::Relaxed)
    }

    pub(crate) fn out_of_space(&self, hash: &Id20) -> bool {
        self.no_space(hash).is_some()
    }

    pub(crate) fn no_space(&self, hash: &Id20) -> Option<u64> {
        self.torrents.lock().unwrap().get(hash)?.no_space
    }

    fn set_no_space(&self, hash: &Id20, missing: Option<u64>) {
        if let Some(entry) = self.torrents.lock().unwrap().get_mut(hash) {
            entry.no_space = missing;
        }
    }

    /// Si alguien mira o baja ese archivo.
    pub(crate) fn wanted(&self, hash: Id20, file: usize) -> bool {
        let watched = self.streams.lock().unwrap().contains_key(&(hash, file));
        watched
            || self.downloads.lock().unwrap().iter().any(|(key, d)| {
                key.0 == hash
                    && (key.1 == Some(file) || d.opened.as_ref().is_some_and(|o| o.0 == file))
            })
    }

    /// Cierra los torrents que nadie usa, menos `except`.
    async fn close_unused(&self, except: Option<Id20>) {
        let unused: Vec<Id20> = {
            let torrents = self.torrents.lock().unwrap();
            let unused = torrents
                .iter()
                .filter(|(hash, entry)| entry.active == 0 && Some(**hash) != except);
            unused.map(|(hash, _)| *hash).collect()
        };
        for hash in unused {
            self.close(hash).await;
        }
    }

    /// Lo que se puede bajar todavía, sin pasar el límite de la caché ni tocar la reserva. Si es
    /// menos que `needed`, borra lo más viejo que no se usa.
    async fn available(&self, needed: u64) -> anyhow::Result<u64> {
        let (dir, limit) = (self.config.cache_dir.clone(), self.cache_limit());
        let (min_free, open) = (self.config.min_free, self.protected());
        blocking(move || {
            let measure = || {
                let used = files::cache_usage(&dir, &HashSet::new());
                let free = free_space(&dir).unwrap_or(u64::MAX);
                let room = free
                    .saturating_sub(min_free)
                    .min(limit.saturating_sub(used));
                (used, room)
            };
            let (used, room) = measure();
            if room >= needed {
                return room;
            }
            let target = used.saturating_sub(needed - room);
            if let Err(error) = files::trim_cache(&dir, target, &open) {
                eprintln!("[server] error al recortar la caché: {error}");
            }
            measure().1
        })
        .await
    }

    /// Se asegura de que haya lugar para un archivo antes de empezar a bajarlo. Devuelve el
    /// torrent, que puede ser otro si hubo que reabrirlo.
    pub(crate) async fn reserve(
        &self,
        hash: Id20,
        handle: Arc<ManagedTorrent>,
        file: usize,
        trackers: &[String],
    ) -> anyhow::Result<Arc<ManagedTorrent>> {
        if self.config.min_free == 0 {
            return Ok(handle);
        }
        // Ya se aceptó (por ejemplo, un salto en el video): de lo demás se ocupa `watch`.
        if handle.only_files().unwrap_or_default().contains(&file) {
            return Ok(handle);
        }
        self.close_unused(Some(hash)).await;
        let (name, length) = handle.with_metadata(|meta| {
            let info = &meta.file_infos[file];
            (info.relative_filename.clone(), info.len)
        })?;
        let folder = handle.output_folder().to_path_buf();
        let path = folder.join(&name);
        // Lo que ocupa de verdad: a medio bajar ya tiene su tamaño final, pero con huecos (o está en
        // partes).
        let needed = blocking(move || {
            let used = std::fs::metadata(path).map_or(0, |meta| files::disk_size(&meta));
            let (parts, _) = files::dir_usage(&parts::dir_of(&folder, file));
            length.saturating_sub(used + parts)
        })
        .await?;
        let mut handle = handle;
        let mut available = self.available(needed).await?;
        // Una temporada viene en un solo torrent: los episodios ya vistos también se borran.
        let kept = self.keep.lock().unwrap().contains(&hash.as_string());
        if available < needed && !kept {
            handle = self.reopen(hash, trackers, Some((name, file))).await?;
            available = self.available(needed).await?;
        }
        if available < needed {
            self.set_no_space(&hash, Some(needed));
            return Err(NoSpace { needed, available }.into());
        }
        self.set_no_space(&hash, None);
        Ok(handle)
    }

    /// Cierra y vuelve a abrir un torrent. Con `only`, borra los demás archivos bajados.
    pub(crate) async fn reopen(
        &self,
        hash: Id20,
        trackers: &[String],
        only: Option<(PathBuf, usize)>,
    ) -> anyhow::Result<Arc<ManagedTorrent>> {
        // No se usa `close`: el candado de `open` tiene que seguir siendo el mismo.
        let _ = self.session.delete(hash.into(), false).await;
        self.close_parts(&self.config.cache_dir.join(hash.as_string()))
            .await;
        if let Some((only, index)) = only {
            for ((open, _), list) in self.streams.lock().unwrap().iter() {
                if *open == hash {
                    list.iter().for_each(|(_, cancel)| cancel.cancel());
                }
            }
            let folder = self.config.cache_dir.join(hash.as_string());
            blocking(move || {
                let keep = [
                    folder.join(only),
                    parts::dir_of(&folder, index),
                    folder.join(METADATA_FILE),
                ];
                files::remove_others(&folder, &keep)
            })
            .await?;
            self.trimmed.lock().unwrap().push(hash.as_string());
        }
        let opened = async {
            let handle = self.add(hash, trackers.to_vec()).await?;
            handle.wait_until_initialized().await?;
            anyhow::Ok(handle)
        };
        let opened = opened.await;
        let mut torrents = self.torrents.lock().unwrap();
        match opened {
            Ok(handle) => {
                let entry = torrents.get_mut(&hash).context("the torrent was closed")?;
                entry.handle = handle.clone();
                entry.no_space = None;
                Ok(handle)
            }
            Err(error) => {
                torrents.remove(&hash);
                Err(error)
            }
        }
    }

    /// Mide el disco: frena las descargas si queda poco y las sigue si se liberó lugar.
    async fn check_space(&self) {
        let dir = self.config.cache_dir.clone();
        let measure = move || free_space(&dir);
        let Ok(Some(free)) = blocking(measure.clone()).await else {
            return;
        };
        let min_free = self.config.min_free;
        if free >= min_free {
            if free - min_free >= RESUME_MARGIN {
                self.resume_stopped().await;
            }
            return;
        }
        self.close_unused(None).await;
        // Alcanza con pedir lugar: borra lo que no se usa.
        let _ = self.available(RESUME_MARGIN).await;
        let free = blocking(measure).await.ok().flatten();
        if free.is_none_or(|free| free >= min_free) {
            return;
        }
        for (hash, handle) in self.handles() {
            let stats = handle.stats();
            if stats.finished || handle.is_paused() || stats.error.is_some() {
                continue;
            }
            eprintln!("[server] poco espacio libre: se frena {}", hash.as_string());
            let missing = missing(&handle, &stats.file_progress);
            self.set_no_space(&hash, Some(missing));
            if let Err(error) = self.session.pause(&handle).await {
                eprintln!("[server] no se pudo pausar: {error:#}");
            }
        }
    }

    fn handles(&self) -> Vec<(Id20, Arc<ManagedTorrent>)> {
        let torrents = self.torrents.lock().unwrap();
        let all = torrents.iter();
        all.map(|(hash, entry)| (*hash, entry.handle.clone()))
            .collect()
    }

    async fn resume_stopped(&self) {
        for (hash, handle) in self.handles() {
            // Sin archivos elegidos es uno que no se llegó a empezar: no entra.
            let started = handle.only_files().is_some_and(|files| !files.is_empty());
            if !self.out_of_space(&hash) || !started || !handle.is_paused() {
                continue;
            }
            self.set_no_space(&hash, None);
            if let Err(error) = self.session.unpause(&handle).await {
                eprintln!("[server] no se pudo seguir: {error:#}");
            }
        }
    }
}

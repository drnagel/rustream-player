//! Almacenamiento en partes, para discos sin huecos (exFAT y FAT32: los USB comunes).
//!
//! Un torrent se escribe salteado: enseguida se pide el final del archivo. En un disco con huecos
//! eso no cuesta nada, pero en exFAT hay que rellenar con ceros todo lo anterior: con un USB lento
//! son minutos sin poder leer. Acá cada archivo del torrent se guarda en partes de [`PART_SIZE`]
//! (`{infoHash}/.parts/{índice}/{parte}`), así se rellena como mucho una. De paso entra en FAT32,
//! que no admite archivos de más de 4 GB, y no importan los caracteres que esos discos no aceptan.
//!
//! Lo que no se escribió se lee como ceros, igual que un hueco: si diera error, al reabrir un
//! torrent a medio bajar librqbit daría por perdido el resto del archivo.

use std::{
    collections::{BTreeSet, VecDeque},
    fs::{self, File, OpenOptions},
    future::Future,
    io::{self, SeekFrom},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, RwLock,
    },
    task::{ready, Context, Poll},
    time::{Duration, Instant},
};

use anyhow::Context as _;
use librqbit::{
    storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage},
    ManagedTorrentShared, TorrentMetadata,
};
use tokio::io::{AsyncRead, AsyncSeek, ReadBuf};

/// Tamaño de una parte. Es también lo máximo que se rellena de una vez: con un USB de 8 MB/s,
/// cerca de un segundo.
pub(crate) const PART_SIZE: u64 = 8 * 1024 * 1024;
/// Subcarpeta del torrent donde van las partes.
const DIR: &str = ".parts";
/// Archivos abiertos a la vez por torrent.
const MAX_OPEN: usize = 16;
/// Cada cuánto escrito se espera al disco. Sin esto el sistema junta cientos de MB en memoria y
/// después los baja de golpe, con todo el equipo esperando.
const SYNC_EVERY: u64 = 4 * 1024 * 1024;
/// Con esto sin bajar al disco, los que escriben esperan.
const MAX_DIRTY: u64 = 4 * SYNC_EVERY;

/// Una parte: el archivo del torrent y su número.
type Key = (usize, u64);

/// La carpeta con las partes de un archivo del torrent.
pub(crate) fn dir_of(torrent_folder: &Path, file: usize) -> PathBuf {
    torrent_folder.join(DIR).join(file.to_string())
}

pub(crate) fn used_by(torrent_folder: &Path) -> bool {
    torrent_folder.join(DIR).is_dir()
}

/// Si el disco de `dir` admite archivos con huecos. Se prueba: el nombre del formato no alcanza
/// (en Android las apps ven el USB a través de otra capa). Ante la duda, sí.
#[cfg(unix)]
pub(crate) fn supports_holes(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    const HOLE: u64 = 4 * 1024 * 1024;
    let path = dir.join(".rustream-probe");
    let probe = || -> io::Result<bool> {
        let file = File::create(&path)?;
        write_at(&file, b"x", HOLE)?;
        file.sync_all()?;
        Ok(file.metadata()?.blocks() * 512 < HOLE / 2)
    };
    let holes = probe();
    let _ = fs::remove_file(&path);
    holes.unwrap_or(true)
}

#[cfg(not(unix))]
pub(crate) fn supports_holes(_dir: &Path) -> bool {
    true
}

#[cfg(unix)]
fn write_at(file: &File, data: &[u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, data, offset)
}

#[cfg(unix)]
fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buffer, offset)
}

#[cfg(windows)]
fn write_at(file: &File, mut data: &[u8], mut offset: u64) -> io::Result<()> {
    while !data.is_empty() {
        let count = std::os::windows::fs::FileExt::seek_write(file, data, offset)?;
        data = &data[count..];
        offset += count as u64;
    }
    Ok(())
}

#[cfg(windows)]
fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buffer, offset)
}

/// La velocidad de escritura real del disco, medida mientras se baja.
#[derive(Default)]
pub(crate) struct DiskSpeed(AtomicU64);

impl DiskSpeed {
    /// Bytes por segundo, si ya se midió.
    pub(crate) fn get(&self) -> Option<u64> {
        Some(self.0.load(Ordering::Relaxed)).filter(|speed| *speed > 0)
    }

    fn add(&self, bytes: u64, time: Duration) {
        let now = (bytes as f64 / time.as_secs_f64().max(0.001)) as u64;
        // Promedio: una medida suelta varía mucho.
        let speed = self.get().map_or(now, |old| (old * 3 + now) / 4);
        self.0.store(speed.max(1), Ordering::Relaxed);
    }
}

/// Lo escrito que quizás todavía no bajó al disco.
#[derive(Default)]
struct Dirty {
    parts: BTreeSet<Key>,
    bytes: u64,
    /// Lo que tardaron esas escrituras.
    time: Duration,
}

/// Las partes de los archivos de un torrent.
pub(crate) struct Parts {
    /// La carpeta del torrent.
    folder: PathBuf,
    open: Mutex<VecDeque<(Key, Arc<File>)>>,
    dirty: Mutex<Dirty>,
    syncing: Mutex<()>,
    speed: Arc<DiskSpeed>,
}

impl Parts {
    pub(crate) fn new(folder: PathBuf, speed: Arc<DiskSpeed>) -> Self {
        Self {
            folder,
            open: Mutex::default(),
            dirty: Mutex::default(),
            syncing: Mutex::default(),
            speed,
        }
    }

    fn cached(&self, key: Key) -> Option<Arc<File>> {
        let mut open = self.open.lock().unwrap();
        let at = open.iter().position(|(other, _)| *other == key)?;
        let entry = open.remove(at)?;
        let file = entry.1.clone();
        open.push_back(entry);
        Some(file)
    }

    /// Abre una parte. Si no existe la crea o, con `create` en falso, devuelve `None`.
    fn part(&self, key: Key, create: bool) -> io::Result<Option<Arc<File>>> {
        if let Some(file) = self.cached(key) {
            return Ok(Some(file));
        }
        let dir = dir_of(&self.folder, key.0);
        let path = dir.join(key.1.to_string());
        let open = || {
            let mut options = OpenOptions::new();
            options.read(true).write(true).create(create);
            options.open(&path)
        };
        let file = match open() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if !create {
                    // Falta la parte, o el disco entero (se sacó el USB).
                    fs::metadata(&self.folder)?;
                    return Ok(None);
                }
                fs::create_dir_all(&dir)?;
                open()?
            }
            opened => opened?,
        };
        let file = Arc::new(file);
        let mut open = self.open.lock().unwrap();
        open.push_back((key, file.clone()));
        if open.len() > MAX_OPEN {
            open.pop_front();
        }
        Ok(Some(file))
    }

    pub(crate) fn read(&self, file: usize, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
        for (part, at, range) in split(offset, buffer.len()) {
            let mut buffer = &mut buffer[range];
            let mut at = at;
            if let Some(part) = self.part((file, part), false)? {
                while !buffer.is_empty() {
                    match read_at(&part, buffer, at) {
                        Ok(0) => break,
                        Ok(count) => {
                            buffer = &mut buffer[count..];
                            at += count as u64;
                        }
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                        Err(error) => return Err(error),
                    }
                }
            }
            buffer.fill(0);
        }
        Ok(())
    }

    fn write(&self, file: usize, offset: u64, data: &[u8]) -> io::Result<()> {
        for (part, at, range) in split(offset, data.len()) {
            let key = (file, part);
            let opened = self.part(key, true)?;
            let opened = opened.ok_or(io::ErrorKind::NotFound)?;
            let start = Instant::now();
            write_at(&opened, &data[range.clone()], at)?;
            let mut dirty = self.dirty.lock().unwrap();
            dirty.parts.insert(key);
            dirty.bytes += range.len() as u64;
            dirty.time += start.elapsed();
        }
        self.sync_if_needed()
    }

    fn sync_if_needed(&self) -> io::Result<()> {
        let pending = self.dirty.lock().unwrap().bytes;
        if pending < SYNC_EVERY {
            return Ok(());
        }
        let guard = if pending >= MAX_DIRTY {
            self.syncing.lock().unwrap()
        } else {
            // Ya hay otro hilo esperando al disco.
            match self.syncing.try_lock() {
                Ok(guard) => guard,
                Err(_) => return Ok(()),
            }
        };
        let dirty = {
            let mut dirty = self.dirty.lock().unwrap();
            if dirty.bytes < SYNC_EVERY {
                return Ok(());
            }
            std::mem::take(&mut *dirty)
        };
        let start = Instant::now();
        for key in dirty.parts {
            if let Some(part) = self.part(key, false)? {
                part.sync_data()?;
            }
        }
        self.speed.add(dirty.bytes, dirty.time + start.elapsed());
        drop(guard);
        Ok(())
    }
}

/// Reparte `length` bytes desde `offset`: número de parte, posición adentro y rango del pedido.
fn split(
    offset: u64,
    length: usize,
) -> impl Iterator<Item = (u64, u64, std::ops::Range<usize>)> + use<> {
    let mut done = 0;
    std::iter::from_fn(move || {
        if done == length {
            return None;
        }
        let position = offset + done as u64;
        let at = position % PART_SIZE;
        let count = (length - done).min((PART_SIZE - at) as usize);
        done += count;
        Some((position / PART_SIZE, at, done - count..done))
    })
}

/// Crea el almacenamiento de un torrent, en su carpeta.
#[derive(Clone)]
pub(crate) struct PartsFactory {
    pub(crate) folder: PathBuf,
    pub(crate) speed: Arc<DiskSpeed>,
}

impl StorageFactory for PartsFactory {
    type Storage = PartsStorage;

    fn create(
        &self,
        _shared: &ManagedTorrentShared,
        _metadata: &TorrentMetadata,
    ) -> anyhow::Result<PartsStorage> {
        let parts = Parts::new(self.folder.clone(), self.speed.clone());
        Ok(PartsStorage(RwLock::new(Some(Arc::new(parts)))))
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

/// `None` después de `take`: librqbit lo usa para que un torrent en pausa no escriba más.
pub(crate) struct PartsStorage(RwLock<Option<Arc<Parts>>>);

impl PartsStorage {
    fn parts(&self) -> anyhow::Result<Arc<Parts>> {
        let parts = self.0.read().unwrap().clone();
        parts.context("the torrent's files are closed")
    }
}

impl TorrentStorage for PartsStorage {
    fn init(
        &mut self,
        _shared: &ManagedTorrentShared,
        _metadata: &TorrentMetadata,
    ) -> anyhow::Result<()> {
        // La carpeta tiene que estar: si no, no se distingue una parte que falta de un disco que
        // ya no está.
        let parts = self.parts()?;
        Ok(fs::create_dir_all(parts.folder.join(DIR))?)
    }

    fn pread_exact(&self, file_id: usize, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        Ok(self.parts()?.read(file_id, offset, buf)?)
    }

    fn pwrite_all(&self, file_id: usize, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        Ok(self.parts()?.write(file_id, offset, buf)?)
    }

    fn remove_file(&self, file_id: usize, _filename: &Path) -> anyhow::Result<()> {
        let parts = self.parts()?;
        parts
            .open
            .lock()
            .unwrap()
            .retain(|(key, _)| key.0 != file_id);
        match fs::remove_dir_all(dir_of(&parts.folder, file_id)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    fn remove_directory_if_empty(&self, _path: &Path) -> anyhow::Result<()> {
        Ok(())
    }

    /// Lo que falta no ocupa lugar: rellenarlo es justo lo que se quiere evitar.
    fn ensure_file_length(&self, _file_id: usize, _length: u64) -> anyhow::Result<()> {
        Ok(())
    }

    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        let parts = self.0.write().unwrap().take();
        Ok(Box::new(PartsStorage(RwLock::new(parts))))
    }
}

/// Cuánto se lee de una vez para mandar un archivo.
const READ_SIZE: usize = 256 * 1024;

type Reading = tokio::task::JoinHandle<io::Result<Vec<u8>>>;

/// Las partes de un archivo ya completo, leídas como uno solo.
pub(crate) struct PartsReader {
    parts: Arc<Parts>,
    file: usize,
    length: u64,
    position: u64,
    reading: Option<Reading>,
    buffer: Vec<u8>,
    /// Lo que ya se entregó de `buffer`.
    used: usize,
}

impl PartsReader {
    pub(crate) fn new(folder: PathBuf, file: usize, length: u64) -> Self {
        Self {
            parts: Arc::new(Parts::new(folder, Arc::default())),
            file,
            length,
            position: 0,
            reading: None,
            buffer: Vec::new(),
            used: 0,
        }
    }
}

impl AsyncRead for PartsReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        while self.used == self.buffer.len() {
            if let Some(reading) = self.reading.as_mut() {
                let result = ready!(Pin::new(reading).poll(cx));
                self.reading = None;
                self.buffer = result.map_err(io::Error::other)??;
                self.used = 0;
                self.position += self.buffer.len() as u64;
                continue;
            }
            let count = (self.length - self.position).min(READ_SIZE as u64) as usize;
            if count == 0 {
                return Poll::Ready(Ok(()));
            }
            let (parts, file, position) = (self.parts.clone(), self.file, self.position);
            self.reading = Some(tokio::task::spawn_blocking(move || {
                let mut buffer = vec![0; count];
                parts.read(file, position, &mut buffer)?;
                Ok(buffer)
            }));
        }
        let count = out.remaining().min(self.buffer.len() - self.used);
        out.put_slice(&self.buffer[self.used..self.used + count]);
        self.used += count;
        Poll::Ready(Ok(()))
    }
}

impl AsyncSeek for PartsReader {
    fn start_seek(mut self: Pin<&mut Self>, to: SeekFrom) -> io::Result<()> {
        // Solo se salta una vez, antes de empezar a leer (ver `http::ranged`).
        let SeekFrom::Start(position) = to else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        self.reading = None;
        self.buffer.clear();
        self.used = 0;
        self.position = position.min(self.length);
        Ok(())
    }

    fn poll_complete(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<u64>> {
        Poll::Ready(Ok(self.position))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncSeekExt};

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rustream-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn storage(folder: &Path) -> PartsStorage {
        let parts = Parts::new(folder.to_path_buf(), Arc::default());
        PartsStorage(RwLock::new(Some(Arc::new(parts))))
    }

    #[test]
    fn splits_at_the_borders() {
        let all: Vec<_> = split(PART_SIZE - 2, 5).collect();
        assert_eq!(all, [(0, PART_SIZE - 2, 0..2), (1, 0, 2..5)]);
        assert_eq!(split(PART_SIZE, 1).collect::<Vec<_>>(), [(1, 0, 0..1)]);
        assert_eq!(split(7, 0).count(), 0);
    }

    #[test]
    fn writes_the_end_first_and_reads_across_parts() {
        let dir = folder("parts-end");
        let files = storage(&dir);
        // Como librqbit al empezar: el final de una película de 20 GB.
        let end = 20 << 30;
        files.ensure_file_length(3, end).unwrap();
        files.pwrite_all(3, end - 4, b"fin.").unwrap();
        // No se creó nada de lo anterior.
        let names: Vec<_> = fs::read_dir(dir_of(&dir, 3)).unwrap().collect();
        assert_eq!(names.len(), 1);

        files.pwrite_all(3, PART_SIZE - 3, b"abcdef").unwrap();
        let mut out = [9u8; 10];
        files.pread_exact(3, PART_SIZE - 5, &mut out).unwrap();
        assert_eq!(&out, b"\0\0abcdef\0\0");
        // Lo que no se escribió: una parte que falta y el resto de una corta.
        files.pread_exact(3, 5 * PART_SIZE, &mut out).unwrap();
        assert_eq!(out, [0; 10]);
        // Sin la carpeta (se sacó el disco) es un error, no ceros.
        fs::remove_dir_all(&dir).unwrap();
        assert!(files.pread_exact(3, 9 * PART_SIZE, &mut out).is_err());
    }

    #[test]
    fn closes_and_removes() {
        let dir = folder("parts-remove");
        let files = storage(&dir);
        files.pwrite_all(0, 0, b"uno").unwrap();
        files.pwrite_all(1, 0, b"dos").unwrap();
        let taken = files.take().unwrap();
        assert!(files.pwrite_all(0, 0, b"x").is_err());
        taken.remove_file(0, Path::new("a.mkv")).unwrap();
        assert!(!dir_of(&dir, 0).exists());
        let mut out = [9u8; 3];
        taken.pread_exact(0, 0, &mut out).unwrap();
        assert_eq!(out, [0; 3]);
        taken.pread_exact(1, 0, &mut out).unwrap();
        assert_eq!(&out, b"dos");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn measures_the_disk() {
        let dir = folder("parts-speed");
        let speed = Arc::new(DiskSpeed::default());
        let parts = Parts::new(dir.clone(), speed.clone());
        let block = vec![1u8; 1 << 20];
        for n in 0..3 {
            parts.write(0, n << 20, &block).unwrap();
        }
        assert_eq!(speed.get(), None);
        parts.write(0, 3 << 20, &block).unwrap();
        assert!(speed.get().is_some());
        assert_eq!(parts.dirty.lock().unwrap().bytes, 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn reads_as_one_file() {
        let dir = folder("parts-reader");
        let data: Vec<u8> = (0..PART_SIZE as usize + 700_000)
            .map(|n| (n % 251) as u8)
            .collect();
        storage(&dir).pwrite_all(2, 0, &data).unwrap();
        let mut reader = PartsReader::new(dir.clone(), 2, data.len() as u64);
        let start = PART_SIZE as usize - 300_000;
        reader.seek(SeekFrom::Start(start as u64)).await.unwrap();
        let mut out = Vec::new();
        reader.read_to_end(&mut out).await.unwrap();
        assert!(out == data[start..]);
        fs::remove_dir_all(&dir).unwrap();
    }
}

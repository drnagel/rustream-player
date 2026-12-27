//! Almacenamiento en partes, para discos sin huecos (exFAT y FAT32: los USB comunes).
//!
//! Un torrent se escribe salteado: enseguida se pide el final del archivo. En un disco con huecos
//! eso no cuesta nada, pero en exFAT hay que rellenar con ceros todo lo anterior: con un USB lento
//! son minutos sin poder leer. Acá cada archivo del torrent se guarda en partes de [`PART_SIZE`]
//! (`{infoHash}/.parts/{índice}/{parte}`), así se rellena como mucho una. De paso entra en FAT32,
//! que no admite archivos de más de 4 GB, y no importan los caracteres que esos discos no aceptan.
//!
//! Lo que se baja pasa primero por la memoria ([`MAX_PENDING`]) y lo escribe un hilo aparte, en
//! orden y de a tramos largos: así los peers no esperan al disco, una pieza se comprueba sin leerla y
//! un salto en el video no queda detrás de lo que falta escribir.
//!
//! Lo que falta se lee como ceros, igual que un hueco, si más adelante hay algo bajado; si no, es un
//! error. Al abrir un torrent librqbit comprueba todos los archivos y, con el primer error, deja de
//! leer ese archivo: uno nuevo se abre enseguida y uno a medias se lee hasta donde llegó.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    fs::{self, File, OpenOptions},
    future::Future,
    io::{self, SeekFrom},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Condvar, Mutex, RwLock,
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

/// Tamaño de una parte. Es también lo máximo que se rellena de una vez; las piezas suelen medir entre
/// 1 y 4 MB y cada una llega en orden, así que casi nunca hace falta.
pub(crate) const PART_SIZE: u64 = 2 * 1024 * 1024;
/// Subcarpeta del torrent donde van las partes.
const DIR: &str = ".split";
/// Archivos abiertos a la vez por torrent.
const MAX_OPEN: usize = 16;
/// Cada cuánto escrito se espera al disco. Sin esto el sistema junta cientos de MB en memoria y
/// después los baja de golpe, con todo el equipo esperando.
const SYNC_EVERY: u64 = 4 * 1024 * 1024;
/// Lo máximo que espera en memoria. Al llegar, los peers esperan.
const MAX_PENDING: u64 = 24 * 1024 * 1024;
/// Con menos que esto se espera un momento, para escribir tramos más largos.
const MIN_RUN: u64 = 512 * 1024;
/// Cada cuántos tramos se escribe uno que obliga a rellenar. Si no, el final del archivo quedaría en
/// memoria toda la descarga, y se perdería al cerrar la app.
const LOOSE_EVERY: u32 = 8;
const GATHER: Duration = Duration::from_millis(300);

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

fn read_exact_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<()> {
    let mut done = 0;
    while done < buffer.len() {
        match read_at(file, &mut buffer[done..], offset + done as u64) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => done += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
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

/// Lo bajado que todavía no está en el disco.
#[derive(Default)]
struct Pending {
    /// Por archivo y posición. Ningún bloque pasa de una parte a otra.
    blocks: BTreeMap<(usize, u64), Arc<Vec<u8>>>,
    bytes: u64,
    /// El largo de cada parte que hay en el disco.
    lengths: HashMap<Key, u64>,
    /// Hasta dónde llega cada archivo, en partes (contando lo que está en memoria).
    ends: HashMap<usize, u64>,
    /// Falta esperar al disco.
    unsynced: bool,
    /// El hilo que escribe está andando.
    running: bool,
    closed: bool,
    /// Por qué falló una escritura: lo que estaba en memoria se perdió.
    error: Option<(Option<i32>, io::ErrorKind)>,
}

impl Pending {
    fn check(&self) -> io::Result<()> {
        match self.error {
            Some((Some(code), _)) => Err(io::Error::from_raw_os_error(code)),
            Some((None, kind)) => Err(kind.into()),
            None => Ok(()),
        }
    }

    fn grow(&mut self, (file, part): Key) {
        let end = self.ends.entry(file).or_default();
        *end = (*end).max(part + 1);
    }

    /// El tramo seguido más largo, si se puede de los que no obligan a rellenar (o, con `loose`, de los
    /// que sí).
    fn next_run(&self, loose: bool) -> Option<Run> {
        let mut best: Option<Run> = None;
        let mut run: Option<Run> = None;
        let better = |run: &Run, best: &Option<Run>| {
            let score = |run: &Run| (run.clean != loose, run.bytes);
            best.as_ref().is_none_or(|best| score(run) > score(best))
        };
        for ((file, offset), block) in &self.blocks {
            let (key, at) = ((*file, offset / PART_SIZE), offset % PART_SIZE);
            if let Some(run) = run
                .as_mut()
                .filter(|r| r.key == key && r.at + r.bytes == at)
            {
                run.bytes += block.len() as u64;
                run.blocks.push(block.clone());
                continue;
            }
            let written = self.lengths.get(&key).copied().unwrap_or(0);
            let next = Run {
                key,
                at,
                bytes: block.len() as u64,
                blocks: vec![block.clone()],
                clean: at <= written,
            };
            if let Some(done) = run.replace(next).filter(|run| better(run, &best)) {
                best = Some(done);
            }
        }
        match run {
            Some(run) if better(&run, &best) => Some(run),
            _ => best,
        }
    }
}

/// Bloques seguidos de una misma parte.
struct Run {
    key: Key,
    at: u64,
    bytes: u64,
    blocks: Vec<Arc<Vec<u8>>>,
    clean: bool,
}

/// Las partes de los archivos de un torrent.
pub(crate) struct Parts {
    /// La carpeta del torrent.
    folder: PathBuf,
    open: Mutex<VecDeque<(Key, Arc<File>)>>,
    pending: Mutex<Pending>,
    /// Avisa cuando cambia `pending`.
    changed: Condvar,
    speed: Arc<DiskSpeed>,
}

impl Parts {
    pub(crate) fn new(folder: PathBuf, speed: Arc<DiskSpeed>) -> Self {
        Self {
            folder,
            open: Mutex::default(),
            pending: Mutex::default(),
            changed: Condvar::new(),
            speed,
        }
    }

    /// Prepara la carpeta y anota las partes que ya hay.
    fn scan(&self) -> io::Result<()> {
        let root = self.folder.join(DIR);
        fs::create_dir_all(&root)?;
        let number = |entry: &fs::DirEntry| entry.file_name().to_str()?.parse::<u64>().ok();
        let mut found = Vec::new();
        for dir in fs::read_dir(&root)? {
            let dir = dir?;
            let Some(file) = number(&dir) else { continue };
            for part in fs::read_dir(dir.path())? {
                let part = part?;
                if let Some(index) = number(&part) {
                    found.push(((file as usize, index), part.metadata()?.len()));
                }
            }
        }
        let mut pending = self.pending.lock().unwrap();
        for (key, length) in found {
            pending.lengths.insert(key, length);
            pending.grow(key);
        }
        Ok(())
    }

    /// Deja de escribir: lo que está en memoria se pierde (al abrir el torrent de nuevo se comprueba
    /// lo que hay en el disco). Vuelve cuando el hilo terminó lo que estaba haciendo.
    fn close(&self) {
        let mut pending = self.pending.lock().unwrap();
        pending.closed = true;
        pending.blocks.clear();
        pending.bytes = 0;
        self.changed.notify_all();
        while pending.running {
            pending = self.changed.wait(pending).unwrap();
        }
    }

    /// Si todo lo bajado está en el disco.
    fn flushed(&self) -> bool {
        let pending = self.pending.lock().unwrap();
        pending.error.is_none() && pending.blocks.is_empty() && !pending.unsynced
    }

    fn cached(&self, key: Key) -> Option<Arc<File>> {
        let mut open = self.open.lock().unwrap();
        let at = open.iter().position(|(other, _)| *other == key)?;
        let entry = open.remove(at)?;
        let file = entry.1.clone();
        open.push_back(entry);
        Some(file)
    }

    /// Abre una parte. Con `create`, si no existe la crea.
    fn part(&self, key: Key, create: bool) -> io::Result<Arc<File>> {
        if let Some(file) = self.cached(key) {
            return Ok(file);
        }
        let dir = dir_of(&self.folder, key.0);
        let path = dir.join(key.1.to_string());
        let open = || {
            let mut options = OpenOptions::new();
            options.read(true).write(create).create(create);
            options.open(&path)
        };
        let file = match open() {
            Err(error) if create && error.kind() == io::ErrorKind::NotFound => {
                // Solo la última carpeta: si falta la del torrent, se borró o se sacó el disco.
                fs::create_dir(&dir)?;
                open()?
            }
            opened => opened?,
        };
        let file = Arc::new(file);
        // Una abierta solo para leer no sirve después para escribir.
        if create {
            let mut open = self.open.lock().unwrap();
            open.push_back((key, file.clone()));
            if open.len() > MAX_OPEN {
                open.pop_front();
            }
        }
        Ok(file)
    }

    /// Lee de una parte que tiene que estar en el disco. Lo que le falta al final son ceros.
    fn read_part(&self, key: Key, at: u64, buffer: &mut [u8]) -> io::Result<()> {
        let part = self.part(key, false)?;
        let mut done = 0;
        while done < buffer.len() {
            match read_at(&part, &mut buffer[done..], at + done as u64) {
                Ok(0) => break,
                Ok(count) => done += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        buffer[done..].fill(0);
        Ok(())
    }

    pub(crate) fn read(&self, file: usize, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
        for (part, at, range) in split(offset, buffer.len()) {
            let key = (file, part);
            let buffer = &mut buffer[range];
            let (first, last) = (
                part * PART_SIZE + at,
                part * PART_SIZE + at + buffer.len() as u64,
            );
            // Se anota antes de leer el disco: si mientras tanto se escribe, el dato es el mismo.
            let (blocks, on_disk) = {
                let pending = self.pending.lock().unwrap();
                pending.check()?;
                if pending.ends.get(&file).is_none_or(|end| part >= *end) {
                    return Err(io::ErrorKind::NotFound.into());
                }
                let blocks = pending.blocks.range((file, part * PART_SIZE)..(file, last));
                let blocks: Vec<(u64, Arc<Vec<u8>>)> = blocks
                    .filter(|((_, start), block)| start + block.len() as u64 > first)
                    .map(|((_, start), block)| (*start, block.clone()))
                    .collect();
                (blocks, pending.lengths.contains_key(&key))
            };
            let mut covered = first;
            for (start, block) in &blocks {
                if *start <= covered {
                    covered = covered.max(start + block.len() as u64);
                }
            }
            if covered < last {
                if on_disk {
                    self.read_part(key, at, buffer)?;
                } else {
                    buffer.fill(0);
                }
            }
            for (start, block) in &blocks {
                let (from, to) = ((*start).max(first), (start + block.len() as u64).min(last));
                buffer[(from - first) as usize..(to - first) as usize]
                    .copy_from_slice(&block[(from - start) as usize..(to - start) as usize]);
            }
        }
        Ok(())
    }

    fn write(self: &Arc<Self>, file: usize, offset: u64, data: &[u8]) -> io::Result<()> {
        for (part, at, range) in split(offset, data.len()) {
            let block = Arc::new(data[range].to_vec());
            let mut pending = self.pending.lock().unwrap();
            while pending.bytes >= MAX_PENDING && !pending.closed && pending.error.is_none() {
                pending = self.changed.wait(pending).unwrap();
            }
            pending.check()?;
            if pending.closed {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            if !pending.running {
                let parts = self.clone();
                std::thread::Builder::new()
                    .name("rustream-server-disk".into())
                    .spawn(move || parts.run())?;
                pending.running = true;
            }
            pending.bytes += block.len() as u64;
            pending.grow((file, part));
            let old = pending.blocks.insert((file, part * PART_SIZE + at), block);
            pending.bytes -= old.map_or(0, |old| old.len() as u64);
            self.changed.notify_all();
        }
        Ok(())
    }

    /// El hilo que escribe, hasta que se cierra el torrent.
    fn run(&self) {
        let result = self.write_pending();
        let mut pending = self.pending.lock().unwrap();
        if let Err(error) = result {
            eprintln!("[server] no se pudo escribir en el disco: {error}");
            pending.error = Some((error.raw_os_error(), error.kind()));
            pending.blocks.clear();
            pending.bytes = 0;
        }
        pending.running = false;
        self.changed.notify_all();
    }

    fn write_pending(&self) -> io::Result<()> {
        let mut dirty = BTreeSet::new();
        let (mut bytes, mut time) = (0, Duration::ZERO);
        let mut runs = 0;
        // Lo que se espera a que se junte algo más.
        let mut gathered = false;
        let mut pending = self.pending.lock().unwrap();
        loop {
            if pending.closed {
                return Ok(());
            }
            let loose = runs % LOOSE_EVERY == LOOSE_EVERY - 1;
            let Some(run) = pending.next_run(loose) else {
                gathered = false;
                if dirty.is_empty() {
                    pending = self.changed.wait(pending).unwrap();
                    continue;
                }
                drop(pending);
                self.sync(&mut dirty, &mut bytes, &mut time)?;
                pending = self.pending.lock().unwrap();
                pending.unsynced = false;
                continue;
            };
            let good = loose || run.clean && run.bytes >= MIN_RUN;
            if !good && !gathered && pending.bytes < MAX_PENDING / 2 {
                let until = Instant::now() + GATHER;
                while let Some(left) = until.checked_duration_since(Instant::now()) {
                    if pending.closed || pending.bytes >= MAX_PENDING / 2 {
                        break;
                    }
                    pending = self.changed.wait_timeout(pending, left).unwrap().0;
                }
                gathered = true;
                continue;
            }
            gathered = false;
            pending.unsynced = true;
            runs += 1;
            drop(pending);

            let start = Instant::now();
            let part = self.part(run.key, true)?;
            let mut data = Vec::with_capacity(run.bytes as usize);
            run.blocks.iter().for_each(|b| data.extend_from_slice(b));
            write_at(&part, &data, run.at)?;
            time += start.elapsed();
            bytes += run.bytes;
            dirty.insert(run.key);

            pending = self.pending.lock().unwrap();
            let length = pending.lengths.entry(run.key).or_default();
            *length = (*length).max(run.at + run.bytes);
            let mut offset = run.key.1 * PART_SIZE + run.at;
            for block in run.blocks {
                let key = (run.key.0, offset);
                offset += block.len() as u64;
                // Si mientras tanto llegó otro para el mismo lugar, ese falta escribirlo.
                if pending
                    .blocks
                    .get(&key)
                    .is_some_and(|b| Arc::ptr_eq(b, &block))
                {
                    pending.blocks.remove(&key);
                    pending.bytes -= block.len() as u64;
                }
            }
            self.changed.notify_all();
            if bytes >= SYNC_EVERY {
                drop(pending);
                self.sync(&mut dirty, &mut bytes, &mut time)?;
                pending = self.pending.lock().unwrap();
            }
        }
    }

    fn sync(
        &self,
        dirty: &mut BTreeSet<Key>,
        bytes: &mut u64,
        time: &mut Duration,
    ) -> io::Result<()> {
        let start = Instant::now();
        for key in std::mem::take(dirty) {
            self.part(key, true)?.sync_data()?;
        }
        // Con muy poco, lo que se mide es la espera y no la velocidad.
        if *bytes >= SYNC_EVERY {
            self.speed.add(*bytes, *time + start.elapsed());
        }
        (*bytes, *time) = (0, Duration::ZERO);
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

/// Los torrents abiertos que se guardan en partes, por carpeta.
#[derive(Default)]
pub(crate) struct OpenParts(Mutex<HashMap<PathBuf, Arc<Parts>>>);

impl OpenParts {
    fn add(&self, parts: &Arc<Parts>) {
        let mut open = self.0.lock().unwrap();
        open.insert(parts.folder.clone(), parts.clone());
    }

    /// Termina de usar la carpeta de un torrent ya cerrado. Puede esperar al disco.
    pub(crate) fn close(&self, folder: &Path) {
        let parts = self.0.lock().unwrap().remove(folder);
        if let Some(parts) = parts {
            parts.close();
        }
    }

    pub(crate) fn close_all(&self) {
        let all = std::mem::take(&mut *self.0.lock().unwrap());
        all.into_values().for_each(|parts| parts.close());
    }

    /// Si todo lo bajado en esa carpeta está en el disco.
    pub(crate) fn flushed(&self, folder: &Path) -> bool {
        let parts = self.0.lock().unwrap().get(folder).cloned();
        parts.is_none_or(|parts| parts.flushed())
    }

    /// Qué tan llena está la memoria del torrent más atrasado (0 a 1).
    pub(crate) fn backlog(&self) -> f64 {
        let all: Vec<_> = self.0.lock().unwrap().values().cloned().collect();
        let bytes = all.iter().map(|parts| parts.pending.lock().unwrap().bytes);
        bytes.max().unwrap_or(0) as f64 / MAX_PENDING as f64
    }
}

/// Crea el almacenamiento de un torrent, en su carpeta.
#[derive(Clone)]
pub(crate) struct PartsFactory {
    pub(crate) folder: PathBuf,
    pub(crate) speed: Arc<DiskSpeed>,
    pub(crate) open: Arc<OpenParts>,
}

impl StorageFactory for PartsFactory {
    type Storage = PartsStorage;

    fn create(
        &self,
        _shared: &ManagedTorrentShared,
        _metadata: &TorrentMetadata,
    ) -> anyhow::Result<PartsStorage> {
        let parts = Arc::new(Parts::new(self.folder.clone(), self.speed.clone()));
        self.open.add(&parts);
        Ok(PartsStorage(RwLock::new(Some(parts))))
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
        Ok(self.parts()?.scan()?)
    }

    fn pread_exact(&self, file_id: usize, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        Ok(self.parts()?.read(file_id, offset, buf)?)
    }

    fn pwrite_all(&self, file_id: usize, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        Ok(self.parts()?.write(file_id, offset, buf)?)
    }

    fn remove_file(&self, file_id: usize, _filename: &Path) -> anyhow::Result<()> {
        let parts = self.parts()?;
        {
            let mut pending = parts.pending.lock().unwrap();
            pending.blocks.retain(|(file, _), _| *file != file_id);
            pending.bytes = pending.blocks.values().map(|b| b.len() as u64).sum();
            pending.lengths.retain(|(file, _), _| *file != file_id);
            pending.ends.remove(&file_id);
        }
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
    folder: PathBuf,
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
            folder,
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
            let (dir, position) = (dir_of(&self.folder, self.file), self.position);
            self.reading = Some(tokio::task::spawn_blocking(move || {
                let mut buffer = vec![0; count];
                for (part, at, range) in split(position, count) {
                    // Está completo: si falta algo es un error (por ejemplo, se sacó el USB).
                    let part = File::open(dir.join(part.to_string()))?;
                    read_exact_at(&part, &mut buffer[range], at)?;
                }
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
        parts.scan().unwrap();
        PartsStorage(RwLock::new(Some(Arc::new(parts))))
    }

    fn flush(files: &PartsStorage) {
        let parts = files.parts().unwrap();
        let start = Instant::now();
        while !parts.flushed() {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(10));
        }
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
        let mut out = [9u8; 10];
        // Sin nada bajado es un error: así librqbit no lee el archivo entero al abrirlo.
        assert!(files.pread_exact(3, 0, &mut out).is_err());
        // Como librqbit al empezar: el final de una película de 20 GB.
        let end = 20 << 30;
        files.ensure_file_length(3, end).unwrap();
        files.pwrite_all(3, end - 4, b"fin.").unwrap();
        files.pwrite_all(3, PART_SIZE - 3, b"abcdef").unwrap();
        // Primero desde la memoria y después desde el disco, también al abrirlo de nuevo.
        for step in 0..3 {
            let reopened = (step == 2).then(|| storage(&dir));
            let files = reopened.as_ref().unwrap_or(&files);
            files.pread_exact(3, PART_SIZE - 5, &mut out).unwrap();
            assert_eq!(&out, b"\0\0abcdef\0\0");
            // Una parte que falta.
            files.pread_exact(3, 5 * PART_SIZE, &mut out).unwrap();
            assert_eq!(out, [0; 10]);
            // Después de lo último que se bajó no hay nada.
            assert!(files.pread_exact(3, end + PART_SIZE, &mut out).is_err());
            flush(files);
        }
        // No se creó nada de lo que falta.
        let names: Vec<_> = fs::read_dir(dir_of(&dir, 3)).unwrap().collect();
        assert_eq!(names.len(), 3);
        // Sin la carpeta (se sacó el disco) es un error, no ceros, y no se vuelve a crear.
        let reopened = storage(&dir);
        fs::remove_dir_all(&dir).unwrap();
        assert!(reopened.pread_exact(3, end - 4, &mut out[..4]).is_err());
        files.pwrite_all(3, 9 * PART_SIZE, b"x").unwrap();
        let start = Instant::now();
        while files.pwrite_all(3, 9 * PART_SIZE, b"x").is_ok() {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!dir.exists() && !files.parts().unwrap().flushed());
    }

    /// Bloques en cualquier orden, con lecturas en el medio y otro dato para el mismo lugar.
    #[test]
    fn keeps_what_was_written_in_any_order() {
        let dir = folder("parts-order");
        let files = storage(&dir);
        const BLOCK: usize = 16 * 1024;
        let count = 3 * PART_SIZE as usize / BLOCK;
        let data = |n: usize, seed: usize| vec![((n * 7 + seed) % 251) as u8; BLOCK];
        for step in 0..2 * count {
            // 37 no tiene divisores en común con la cantidad: pasa por todos, dos veces.
            let n = step * 37 % count;
            let block = data(n, step / count);
            files.pwrite_all(0, (n * BLOCK) as u64, &block).unwrap();
            let mut out = vec![0; BLOCK];
            files.pread_exact(0, (n * BLOCK) as u64, &mut out).unwrap();
            assert!(out == block);
        }
        flush(&files);
        let files = storage(&dir);
        for n in 0..count {
            let mut out = vec![0; BLOCK];
            files.pread_exact(0, (n * BLOCK) as u64, &mut out).unwrap();
            assert!(out == data(n, 1), "{n}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn prefers_long_runs_that_need_no_filling() {
        let mut pending = Pending::default();
        let mut add = |offset: u64, length: usize| {
            pending
                .blocks
                .insert((0, offset), Arc::new(vec![0; length]));
        };
        add(0, 10);
        add(10, 10);
        // Más largo, pero obliga a rellenar.
        add(PART_SIZE + 100, 50);
        let run = pending.next_run(false).unwrap();
        assert_eq!(
            (run.key, run.at, run.bytes, run.clean),
            ((0, 0), 0, 20, true)
        );
        let run = pending.next_run(true).unwrap();
        assert_eq!((run.key, run.at, run.clean), ((0, 1), 100, false));
        pending.lengths.insert((0, 1), 100);
        let run = pending.next_run(false).unwrap();
        assert_eq!((run.key, run.at, run.bytes), ((0, 1), 100, 50));
    }

    #[test]
    fn closes_and_removes() {
        let dir = folder("parts-remove");
        let files = storage(&dir);
        files.pwrite_all(0, 0, b"uno").unwrap();
        files.pwrite_all(1, 0, b"dos").unwrap();
        flush(&files);
        let taken = files.take().unwrap();
        assert!(files.pwrite_all(0, 0, b"x").is_err());
        taken.remove_file(0, Path::new("a.mkv")).unwrap();
        assert!(!dir_of(&dir, 0).exists());
        let mut out = [9u8; 3];
        assert!(taken.pread_exact(0, 0, &mut out).is_err());
        taken.pread_exact(1, 0, &mut out).unwrap();
        assert_eq!(&out, b"dos");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn measures_the_disk_and_closes() {
        let dir = folder("parts-speed");
        let speed = Arc::new(DiskSpeed::default());
        let parts = Arc::new(Parts::new(dir.clone(), speed.clone()));
        parts.scan().unwrap();
        let open = OpenParts::default();
        open.add(&parts);
        let block = vec![1u8; 1 << 20];
        for n in 0..6 {
            parts.write(0, n << 20, &block).unwrap();
        }
        assert!(open.backlog() <= 1.0);
        let start = Instant::now();
        while !open.flushed(&dir) {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(speed.get().is_some() && open.backlog() == 0.0);
        open.close(&dir);
        assert!(!parts.pending.lock().unwrap().running);
        assert!(parts.write(0, 0, b"x").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn reads_as_one_file() {
        let dir = folder("parts-reader");
        let data: Vec<u8> = (0..PART_SIZE as usize + 700_000)
            .map(|n| (n % 251) as u8)
            .collect();
        let files = storage(&dir);
        files.pwrite_all(2, 0, &data).unwrap();
        flush(&files);
        let mut reader = PartsReader::new(dir.clone(), 2, data.len() as u64);
        let start = PART_SIZE as usize - 300_000;
        reader.seek(SeekFrom::Start(start as u64)).await.unwrap();
        let mut out = Vec::new();
        reader.read_to_end(&mut out).await.unwrap();
        assert!(out == data[start..]);
        fs::remove_dir_all(&dir).unwrap();
    }
}

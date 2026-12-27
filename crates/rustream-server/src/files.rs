//! Elección de archivos dentro de un torrent y manejo de la caché en disco.

use std::{
    collections::HashSet,
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    time::SystemTime,
};

use librqbit::FileInfos;

/// Elige el archivo más grande. Si hay textos en `must_include`, solo entre los
/// archivos cuyo nombre incluye alguno (sin distinguir mayúsculas).
pub(crate) fn pick_largest(files: &FileInfos, must_include: &[String]) -> Option<usize> {
    let candidates = |filter: bool| {
        files
            .iter()
            .enumerate()
            .filter(move |(_, file)| {
                if !filter {
                    return true;
                }
                let name = file.relative_filename.to_string_lossy().to_lowercase();
                must_include
                    .iter()
                    .any(|part| name.contains(&part.to_lowercase()))
            })
            .max_by_key(|(_, file)| file.len)
            .map(|(index, _)| index)
    };
    if must_include.is_empty() {
        candidates(false)
    } else {
        candidates(true).or_else(|| candidates(false))
    }
}

/// Tipo MIME según la extensión, para los reproductores que lo miran.
pub(crate) fn mime_type(name: &str) -> &'static str {
    let extension = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match extension.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "ts" | "m2ts" => "video/mp2t",
        "wmv" => "video/x-ms-wmv",
        "flv" => "video/x-flv",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "srt" => "application/x-subrip",
        "vtt" => "text/vtt",
        _ => "application/octet-stream",
    }
}

/// Borra las carpetas de torrents más viejas hasta que la caché quede por debajo
/// de `limit`. No toca las de `open` (torrents abiertos) ni otros archivos.
pub(crate) fn trim_cache(dir: &Path, limit: u64, open: &HashSet<String>) -> std::io::Result<()> {
    let mut entries = Vec::new();
    let mut total = 0u64;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !entry.file_type()?.is_dir() || !is_hash(&name) {
            continue;
        }
        let (size, modified) = dir_usage(&entry.path());
        total += size;
        if !open.contains(&name) {
            entries.push((modified, size, entry.path()));
        }
    }
    entries.sort_by_key(|(modified, _, _)| *modified);
    for (_, size, path) in entries {
        if total <= limit {
            break;
        }
        if fs::remove_dir_all(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
    Ok(())
}

/// Borra las carpetas de torrents que no están en `open` y devuelve cuánto espacio se liberó.
/// Solo toca carpetas con nombre de infoHash: si la caché está en una carpeta elegida por el
/// usuario (por ejemplo, Descargas), el resto de sus archivos no se tocan.
pub(crate) fn clear_cache(dir: &Path, open: &HashSet<String>) -> std::io::Result<u64> {
    let mut freed = 0;
    for (name, path) in hash_dirs(dir)? {
        if open.contains(&name) {
            continue;
        }
        freed += remove_dir(&path);
    }
    Ok(freed)
}

/// Borra una carpeta entera y devuelve cuánto espacio se liberó.
pub(crate) fn remove_dir(path: &Path) -> u64 {
    let (size, _) = dir_usage(path);
    if fs::remove_dir_all(path).is_ok() {
        size
    } else {
        0
    }
}

/// Borra todos los archivos de una carpeta menos los de `keep` (archivos o carpetas).
pub(crate) fn remove_others(folder: &Path, keep: &[std::path::PathBuf]) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if keep.contains(&path) {
            continue;
        }
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            remove_others(&path, keep);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
}

/// Borra un archivo y devuelve cuánto espacio se liberó.
pub(crate) fn remove_file(path: &Path) -> u64 {
    let size = fs::metadata(path).map_or(0, |meta| disk_size(&meta));
    if fs::remove_file(path).is_ok() {
        size
    } else {
        0
    }
}

/// Lo que ocupan en disco las carpetas de torrents de la caché.
pub(crate) fn cache_usage(dir: &Path, keep: &HashSet<String>) -> u64 {
    let dirs = hash_dirs(dir).unwrap_or_default();
    dirs.iter()
        .filter(|(hash, _)| !keep.contains(hash))
        .map(|(_, path)| dir_usage(path).0)
        .sum()
}

/// Nombre de una carpeta a medio copiar (no es un infoHash, así que nadie la toma por buena).
const PARTIAL_PREFIX: &str = ".rustream-moving-";

/// Pasa las carpetas de torrents de `from` a `to` (solo las de `only`, si se indica). Si algo
/// falla, lo que falta queda en `from`.
pub(crate) fn move_cache(
    from: &Path,
    to: &Path,
    only: Option<&HashSet<String>>,
) -> std::io::Result<()> {
    if !from.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(to)?;
    // La misma carpeta escrita de dos maneras: no hay nada que mover (y borrar sería un desastre).
    if fs::canonicalize(from)? == fs::canonicalize(to)? {
        return Ok(());
    }
    let mut result = Ok(());
    for (name, source) in hash_dirs(from)? {
        if only.is_some_and(|only| !only.contains(&name.to_ascii_lowercase())) {
            continue;
        }
        if let Err(error) = move_dir(&source, &to.join(&name), &to.join(partial_name(&name))) {
            result = Err(error);
        }
    }
    result
}

fn partial_name(name: &str) -> String {
    format!("{PARTIAL_PREFIX}{name}")
}

fn move_dir(source: &Path, target: &Path, partial: &Path) -> std::io::Result<()> {
    if !target.exists() && fs::rename(source, target).is_err() {
        // Otro disco: se copia con un nombre provisorio y se renombra al terminar.
        let _ = fs::remove_dir_all(partial);
        let copied = copy_dir(source, partial).and_then(|()| {
            // Si el torrent se abrió en la carpeta nueva mientras tanto, queda ese.
            match fs::rename(partial, target) {
                Err(_) if target.exists() => fs::remove_dir_all(partial),
                result => result,
            }
        });
        if let Err(error) = copied {
            let _ = fs::remove_dir_all(partial);
            return Err(error);
        }
    }
    if source.exists() {
        fs::remove_dir_all(source)?;
    }
    Ok(())
}

fn copy_dir(source: &Path, target: &Path) -> std::io::Result<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let to = target.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else {
            copy_sparse(&entry.path(), &to)?;
        }
    }
    Ok(())
}

/// Copia un archivo sin escribir los bloques en cero: los torrents a medio bajar son "sparse" y
/// una copia común ocuparía el tamaño completo. Conserva la fecha, que decide qué se borra primero.
fn copy_sparse(source: &Path, target: &Path) -> std::io::Result<()> {
    let mut input = fs::File::open(source)?;
    let mut output = fs::File::create(target)?;
    let meta = input.metadata()?;
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        for block in buffer[..count].chunks(64 * 1024) {
            if block.iter().all(|byte| *byte == 0) {
                output.seek(SeekFrom::Current(block.len() as i64))?;
            } else {
                output.write_all(block)?;
            }
        }
    }
    output.set_len(meta.len())?;
    if let Ok(modified) = meta.modified() {
        let _ = output.set_modified(modified);
    }
    Ok(())
}

/// Las carpetas de torrents (con nombre de infoHash) de la caché.
fn hash_dirs(dir: &Path) -> std::io::Result<Vec<(String, std::path::PathBuf)>> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_dir() && is_hash(&name) {
            dirs.push((name, entry.path()));
        }
    }
    Ok(dirs)
}

fn is_hash(name: &str) -> bool {
    name.len() == 40 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Tamaño total y última modificación de una carpeta (recursivo).
pub(crate) fn dir_usage(path: &Path) -> (u64, SystemTime) {
    let mut size = 0;
    let mut modified = SystemTime::UNIX_EPOCH;
    let mut pending = vec![path.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                pending.push(entry.path());
            } else {
                // En los sistemas que lo soportan, los archivos de los torrents
                // son "sparse": se cuenta lo que realmente ocupa en disco.
                size += disk_size(&meta);
                if let Ok(time) = meta.modified() {
                    modified = modified.max(time);
                }
            }
        }
    }
    (size, modified)
}

#[cfg(unix)]
pub(crate) fn disk_size(meta: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.blocks() * 512
}

#[cfg(not(unix))]
pub(crate) fn disk_size(meta: &fs::Metadata) -> u64 {
    meta.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mime_types() {
        assert_eq!(mime_type("Movie.2024.1080p.MKV"), "video/x-matroska");
        assert_eq!(mime_type("a/b/c.mp4"), "video/mp4");
        assert_eq!(mime_type("readme"), "application/octet-stream");
    }

    #[test]
    fn trims_oldest_first() {
        let dir = std::env::temp_dir().join(format!("rustream-cache-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let old = "a".repeat(40);
        let new = "b".repeat(40);
        let open = "c".repeat(40);
        for (name, wait) in [(&old, false), (&open, true), (&new, true)] {
            if wait {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            fs::create_dir_all(dir.join(name)).unwrap();
            fs::write(dir.join(name).join("file"), vec![1u8; 64 * 1024]).unwrap();
        }
        fs::write(dir.join("dht.json"), b"{}").unwrap();

        let open_set = HashSet::from([open.clone()]);
        // Entran dos carpetas: se va la más vieja que no está abierta.
        trim_cache(&dir, 2 * 64 * 1024 + 8192, &open_set).unwrap();
        assert!(!dir.join(&old).exists());
        assert!(dir.join(&new).exists());
        assert!(dir.join(&open).exists());
        assert!(dir.join("dht.json").exists());

        // Sin lugar: se borra todo lo que no está abierto.
        trim_cache(&dir, 0, &open_set).unwrap();
        assert!(!dir.join(&new).exists());
        assert!(dir.join(&open).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn moves_torrents_between_folders() {
        let dir = std::env::temp_dir().join(format!("rustream-move-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (from, to) = (dir.join("from"), dir.join("to"));
        let (one, both) = ("1".repeat(40), "2".repeat(40));
        fs::create_dir_all(from.join(&one).join("Season 1")).unwrap();
        fs::write(from.join(&one).join("Season 1").join("a.mkv"), b"uno").unwrap();
        fs::create_dir_all(from.join(&both)).unwrap();
        fs::write(from.join(&both).join("b.mkv"), b"viejo").unwrap();
        fs::write(from.join("notas.txt"), b"hola").unwrap();
        fs::create_dir_all(to.join(&both)).unwrap();
        fs::write(to.join(&both).join("b.mkv"), b"nuevo").unwrap();

        // La misma carpeta: no se toca nada.
        move_cache(&from, &from.join("..").join("from"), None).unwrap();
        assert!(from.join(&one).exists());

        // Solo las que se piden.
        move_cache(&from, &to, Some(&HashSet::from([both.clone()]))).unwrap();
        assert!(from.join(&one).exists() && !from.join(&both).exists());

        move_cache(&from, &to, None).unwrap();
        assert_eq!(
            fs::read(to.join(&one).join("Season 1").join("a.mkv")).unwrap(),
            b"uno"
        );
        assert_eq!(fs::read(to.join(&both).join("b.mkv")).unwrap(), b"nuevo");
        assert!(!from.join(&one).exists() && !from.join(&both).exists());
        assert!(from.join("notas.txt").exists());
        // Una carpeta que ya no existe no es un error.
        move_cache(&dir.join("nada"), &to, None).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn copies_keep_content_and_date() {
        let dir = std::env::temp_dir().join(format!("rustream-copy-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("a")).unwrap();
        // Datos, un hueco, datos y un final en cero.
        let mut data = vec![7u8; 100_000];
        data.extend(vec![0u8; 3_000_000]);
        data.extend(vec![9u8; 10]);
        data.extend(vec![0u8; 500_000]);
        fs::write(dir.join("a").join("x"), &data).unwrap();
        copy_dir(&dir.join("a"), &dir.join("b")).unwrap();
        assert_eq!(fs::read(dir.join("b").join("x")).unwrap(), data);
        let date = |name: &str| {
            let meta = fs::metadata(dir.join(name).join("x")).unwrap();
            meta.modified().unwrap()
        };
        assert_eq!(date("a"), date("b"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clears_only_torrent_folders() {
        let dir = std::env::temp_dir().join(format!("rustream-clear-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let closed = "d".repeat(40);
        let open = "e".repeat(40);
        for name in [&closed, &open, &"Mis fotos".to_string()] {
            fs::create_dir_all(dir.join(name)).unwrap();
            fs::write(dir.join(name).join("file"), vec![1u8; 64 * 1024]).unwrap();
        }
        fs::write(dir.join("notas.txt"), b"hola").unwrap();
        assert!(cache_usage(&dir, &HashSet::new()) >= 2 * 64 * 1024);

        let freed = clear_cache(&dir, &HashSet::from([open.clone()])).unwrap();
        assert!(freed >= 64 * 1024);
        assert!(!dir.join(&closed).exists());
        assert!(dir.join(&open).exists());
        // Lo que no es de un torrent queda como estaba.
        assert!(dir.join("Mis fotos").join("file").exists());
        assert!(dir.join("notas.txt").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}

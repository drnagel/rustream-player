//! Descarga de pósters y fondos, con caché en disco.
//!
//! Las imágenes se bajan en el runtime de tareas de `rustream-env`, se guardan tal cual en la
//! carpeta de caché y se decodifican y achican fuera del hilo de la interfaz. El resultado
//! (`SharedPixelBuffer`) se convierte en `slint::Image` en el hilo de la interfaz.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use rustream_env::DesktopEnv;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use tokio::sync::Semaphore;

/// Descargas simultáneas como máximo.
const MAX_DOWNLOADS: usize = 8;

/// Para qué se usa la imagen: define el tamaño máximo al que se achica.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Poster,
    Background,
    /// Miniatura de un episodio.
    Thumbnail,
}

impl Kind {
    fn max_size(self) -> (u32, u32) {
        match self {
            // El doble del tamaño de la tarjeta, para pantallas Retina.
            Kind::Poster => (308, 462),
            Kind::Background => (1600, 900),
            Kind::Thumbnail => (320, 180),
        }
    }
}

fn semaphore() -> &'static Semaphore {
    static SEMAPHORE: OnceLock<Semaphore> = OnceLock::new();
    SEMAPHORE.get_or_init(|| Semaphore::new(MAX_DOWNLOADS))
}

/// Imágenes que se decodifican a la vez: con muchas juntas (al abrir) ocuparían todos los núcleos.
static DECODERS: Semaphore = Semaphore::const_new(4);

/// Lo que puede ocupar la caché en disco. Al pasarse, al abrir se borra lo más viejo hasta
/// `DISK_TARGET`.
const DISK_LIMIT: u64 = 400 * 1024 * 1024;
const DISK_TARGET: u64 = 300 * 1024 * 1024;

/// Borra las imágenes más viejas si la caché en disco pasó el límite.
pub fn trim_cache(dir: &Path) {
    trim_to(dir, DISK_LIMIT, DISK_TARGET);
}

fn trim_to(dir: &Path, limit: u64, target: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "img"))
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
    if total <= limit {
        return;
    }
    files.sort_unstable_by_key(|(modified, ..)| *modified);
    for (_, size, path) in files {
        if total <= target {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

/// Descarga (o lee de la caché) y decodifica una imagen. `None` si falla.
pub async fn load(
    url: String,
    kind: Kind,
    cache_dir: PathBuf,
) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let path = cache_path(&cache_dir, &url);
    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(_) => {
            let _permit = semaphore().acquire().await.ok()?;
            let response = DesktopEnv::http()
                .get(&url)
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?;
            let bytes = response.bytes().await.ok()?.to_vec();
            let tmp = path.with_extension("tmp");
            if tokio::fs::write(&tmp, &bytes).await.is_ok() {
                let _ = tokio::fs::rename(&tmp, &path).await;
            }
            bytes
        }
    };
    let _permit = DECODERS.acquire().await.ok()?;
    let image = tokio::task::spawn_blocking(move || decode(&bytes, kind))
        .await
        .ok()?;
    if image.is_none() {
        // Un archivo dañado no se deja en la caché: así la próxima vez se vuelve a bajar.
        let _ = tokio::fs::remove_file(&path).await;
    }
    image
}

fn decode(bytes: &[u8], kind: Kind) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let image = image::load_from_memory(bytes).ok()?;
    let (max_w, max_h) = kind.max_size();
    let image = if image.width() > max_w || image.height() > max_h {
        image.thumbnail(max_w, max_h)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    Some(SharedPixelBuffer::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    ))
}

fn cache_path(dir: &Path, url: &str) -> PathBuf {
    dir.join(format!("{:016x}.img", fnv1a(url.as_bytes())))
}

/// Hash FNV-1a de 64 bits: estable entre versiones, para nombrar los archivos de la caché.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_is_stable() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn trims_the_oldest_images() {
        let dir = std::env::temp_dir().join(format!("rustream-images-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let start = std::time::SystemTime::now() - std::time::Duration::from_secs(1000);
        for i in 0..5u64 {
            let file = std::fs::File::create(dir.join(format!("{i}.img"))).unwrap();
            file.set_len(100).unwrap();
            file.set_modified(start + std::time::Duration::from_secs(i))
                .unwrap();
        }
        trim_to(&dir, 500, 300);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 5);
        trim_to(&dir, 450, 300);
        let mut left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, ["2.img", "3.img", "4.img"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn decodes_and_shrinks() {
        let mut png = Vec::new();
        image::RgbaImage::new(1000, 1500)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let buffer = decode(&png, Kind::Poster).unwrap();
        assert_eq!((buffer.width(), buffer.height()), (308, 462));
    }
}

//! Copia en disco de los catálogos de los addons.
//!
//! Al abrir la app, Inicio se arma enseguida con lo guardado y cada catálogo se vuelve a pedir por
//! detrás; si alguno cambió, se avisa para recargarlo. Sin conexión, se sigue usando lo guardado.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Mientras la app está abriendo se muestra lo guardado, tenga la edad que tenga.
const OPENING: Duration = Duration::from_secs(120);
/// Recién bajado: no hace falta volver a pedirlo.
const FRESH: Duration = Duration::from_secs(120);
/// Lo que no se pidió en este tiempo se borra al abrir.
const EXPIRES: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Los catálogos suelen terminar de actualizarse casi juntos: se avisa una sola vez.
const NOTIFY_DELAY: Duration = Duration::from_millis(1500);

pub struct CatalogCache {
    dir: PathBuf,
    opened: Instant,
    notifying: AtomicBool,
    on_change: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

/// Lo guardado de un catálogo.
pub struct Saved {
    pub bytes: Vec<u8>,
    /// Si alcanza con esto o hay que volver a pedirlo por detrás.
    pub fresh: bool,
    /// Si se puede mostrar sin esperar a la red.
    pub usable: bool,
}

impl CatalogCache {
    pub fn new(dir: PathBuf) -> Self {
        let old = dir.clone();
        std::thread::spawn(move || remove_expired(&old, EXPIRES));
        Self {
            dir,
            opened: Instant::now(),
            notifying: AtomicBool::new(false),
            on_change: OnceLock::new(),
        }
    }

    /// Dónde se guarda la respuesta, si la dirección es de un catálogo. Las búsquedas no.
    pub fn path(&self, url: &str) -> Option<PathBuf> {
        (url.contains("/catalog/") && !url.contains("search=")).then(|| {
            self.dir
                .join(format!("{:016x}.json", fnv1a(url.as_bytes())))
        })
    }

    pub async fn read(&self, path: &Path) -> Option<Saved> {
        let bytes = tokio::fs::read(path).await.ok()?;
        let saved_at = tokio::fs::metadata(path).await.ok()?.modified().ok()?;
        let fresh = saved_at.elapsed().is_ok_and(|age| age < FRESH);
        Some(Saved {
            bytes,
            fresh,
            usable: fresh || self.opened.elapsed() < OPENING,
        })
    }

    pub async fn write(&self, path: &Path, bytes: &[u8]) {
        let _ = tokio::fs::create_dir_all(&self.dir).await;
        let tmp = path.with_extension("tmp");
        if tokio::fs::write(&tmp, bytes).await.is_ok() {
            let _ = tokio::fs::rename(&tmp, path).await;
        }
    }

    pub fn on_change(&self, notify: impl Fn() + Send + Sync + 'static) {
        let _ = self.on_change.set(Box::new(notify));
    }

    /// Un catálogo que ya se mostró cambió.
    pub async fn changed(&self) {
        if self.notifying.swap(true, Ordering::Relaxed) {
            return;
        }
        tokio::time::sleep(NOTIFY_DELAY).await;
        self.notifying.store(false, Ordering::Relaxed);
        if let Some(notify) = self.on_change.get() {
            notify();
        }
    }
}

fn remove_expired(dir: &Path, expires: Duration) {
    for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = file
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > expires));
        if old && file.path().extension().is_some_and(|x| x == "json") {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// Hash FNV-1a de 64 bits: estable entre versiones. La dirección no va en el nombre del archivo
/// porque la de algunos addons incluye claves.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn saves_catalogs_but_not_searches() {
        let dir = tempfile::tempdir().unwrap();
        let cache = CatalogCache::new(dir.path().join("catalogs"));
        assert!(cache.path("https://a/meta/movie/tt1.json").is_none());
        assert!(cache
            .path("https://a/catalog/movie/top/search=x.json")
            .is_none());

        let path = cache.path("https://a/catalog/movie/top.json").unwrap();
        assert!(cache.read(&path).await.is_none());
        cache.write(&path, b"{}").await;
        let saved = cache.read(&path).await.unwrap();
        assert!(saved.fresh && saved.usable && saved.bytes == b"{}");

        // Uno viejo sirve mientras la app abre, pero hay que volver a pedirlo.
        let old = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let saved = cache.read(&path).await.unwrap();
        assert!(!saved.fresh && saved.usable);

        remove_expired(&cache.dir, Duration::from_secs(60));
        assert!(cache.read(&path).await.is_none());
    }
}

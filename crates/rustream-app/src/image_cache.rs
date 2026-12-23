//! Imágenes ya decodificadas, listas para la interfaz.
//!
//! Lo que se está usando en alguna pantalla no se descarta nunca; lo demás (fondos de títulos ya
//! cerrados, búsquedas anteriores…) se va borrando de lo menos usado cuando se pasa el límite.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Memoria que pueden ocupar las imágenes antes de empezar a descartar.
const LIMIT: usize = 96 * 1024 * 1024;
/// Reintentos de una imagen que falló y espera antes del primero (después se duplica).
const RETRIES: u32 = 3;
const RETRY: Duration = Duration::from_secs(20);

struct Entry {
    image: Image,
    bytes: usize,
    /// Refresco de la interfaz en el que se usó por última vez.
    used: u64,
}

enum Request {
    Loading { failures: u32 },
    Failed { failures: u32, retry: Instant },
}

#[derive(Default)]
pub struct ImageCache {
    entries: HashMap<String, Entry>,
    requests: HashMap<String, Request>,
    bytes: usize,
    refresh: u64,
}

impl ImageCache {
    pub fn get(&mut self, url: &str) -> Option<Image> {
        let entry = self.entries.get_mut(url)?;
        entry.used = self.refresh;
        Some(entry.image.clone())
    }

    /// Si hay que pedir la imagen ahora (no se está bajando ni acaba de fallar).
    pub fn request(&mut self, url: &str) -> bool {
        let failures = match self.requests.get(url) {
            None => 0,
            Some(Request::Failed { failures, retry })
                if *failures <= RETRIES && Instant::now() >= *retry =>
            {
                *failures
            }
            Some(_) => return false,
        };
        self.requests
            .insert(url.to_string(), Request::Loading { failures });
        true
    }

    /// Anota que no se pudo cargar. Devuelve cuánto esperar para reintentar, si se reintenta.
    pub fn failed(&mut self, url: &str) -> Option<Duration> {
        let failures = match self.requests.get(url) {
            Some(Request::Loading { failures } | Request::Failed { failures, .. }) => failures + 1,
            None => 1,
        };
        let wait = RETRY * 2u32.pow(failures.min(RETRIES) - 1);
        self.requests.insert(
            url.to_string(),
            Request::Failed {
                failures,
                retry: Instant::now() + wait,
            },
        );
        (failures <= RETRIES).then_some(wait)
    }

    pub fn insert(&mut self, url: String, buffer: SharedPixelBuffer<Rgba8Pixel>) {
        let bytes = buffer.width() as usize * buffer.height() as usize * 4;
        self.requests.remove(&url);
        let entry = Entry {
            image: Image::from_rgba8(buffer),
            bytes,
            used: self.refresh,
        };
        self.bytes += bytes;
        if let Some(old) = self.entries.insert(url, entry) {
            self.bytes -= old.bytes;
        }
    }

    /// Llamar al empezar cada refresco de la interfaz: descarta lo que sobra.
    pub fn next_refresh(&mut self) {
        self.trim(LIMIT);
        self.refresh += 1;
    }

    fn trim(&mut self, limit: usize) {
        if self.bytes <= limit {
            return;
        }
        let mut unused: Vec<(u64, String)> = self
            .entries
            .iter()
            .filter(|(_, e)| e.used < self.refresh)
            .map(|(url, e)| (e.used, url.clone()))
            .collect();
        unused.sort_unstable();
        for (_, url) in unused {
            if self.bytes <= limit {
                break;
            }
            if let Some(entry) = self.entries.remove(&url) {
                self.bytes -= entry.bytes;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_only_unused_images() {
        let mut cache = ImageCache::default();
        for url in ["a", "b", "c"] {
            assert!(cache.request(url));
            assert!(!cache.request(url));
            cache.insert(url.into(), SharedPixelBuffer::new(10, 10));
        }
        assert_eq!(cache.bytes, 1200);
        cache.refresh += 1;
        assert!(cache.get("a").is_some() && cache.get("c").is_some());
        cache.trim(100);
        assert!(cache.get("b").is_none());
        assert!(cache.get("a").is_some() && cache.get("c").is_some());
        assert_eq!(cache.bytes, 800);
        // Lo descartado se puede volver a pedir.
        assert!(cache.request("b"));
    }

    #[test]
    fn failed_images_wait_before_retrying() {
        let mut cache = ImageCache::default();
        assert!(cache.request("a"));
        assert_eq!(cache.failed("a"), Some(RETRY));
        assert!(!cache.request("a"));
        assert_eq!(cache.failed("a"), Some(RETRY * 2));
        assert_eq!(cache.failed("a"), Some(RETRY * 4));
        // Después del último reintento no se insiste más.
        assert_eq!(cache.failed("a"), None);
    }
}

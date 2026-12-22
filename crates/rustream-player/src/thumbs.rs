//! Miniaturas para la barra de tiempo: un segundo mpv, sin ventana ni sonido, que abre el mismo
//! archivo, salta a donde está el mouse y saca el cuadro clave más cercano.
//!
//! Solo para archivos que ya están en el disco: con uno remoto (o un torrent a medio bajar) cada
//! miniatura obligaría a descargar partes de más.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use libmpv2::events::Event;
use libmpv2::Mpv;

/// Ancho de las miniaturas, en píxeles (el doble del que se muestra, para pantallas densas).
const WIDTH: u32 = 400;
/// Si un salto no termina en este tiempo, se abandona.
const TIMEOUT: Duration = Duration::from_secs(4);

/// Saca miniaturas de un archivo en su propio hilo. Al soltarlo, el hilo termina.
pub struct Thumbnailer {
    requests: Sender<f64>,
}

impl Thumbnailer {
    /// `on_image` recibe (segundo pedido, JPEG) en el hilo de las miniaturas.
    pub fn new(path: PathBuf, on_image: impl Fn(f64, Vec<u8>) + Send + 'static) -> Self {
        let (requests, rx) = channel();
        std::thread::Builder::new()
            .name("rustream-thumbs".into())
            .spawn(move || {
                if let Err(error) = run(&path, &rx, &on_image) {
                    eprintln!("[miniaturas] {error}");
                }
            })
            .expect("no se pudo crear el hilo de miniaturas");
        Thumbnailer { requests }
    }

    /// Pide la miniatura de un segundo del video. Si llegan varios pedidos juntos, solo se hace
    /// el último.
    pub fn request(&self, seconds: f64) {
        let _ = self.requests.send(seconds);
    }
}

fn run(
    path: &std::path::Path,
    requests: &Receiver<f64>,
    on_image: &impl Fn(f64, Vec<u8>),
) -> Result<(), String> {
    // El primer pedido llega recién cuando el mouse pasa por la barra: hasta entonces no se abre
    // nada.
    let Ok(mut time) = requests.recv() else {
        return Ok(());
    };
    let mpv = Mpv::with_initializer(|init| {
        init.set_property("vo", "null")?;
        init.set_property("audio", "no")?;
        init.set_property("sid", "no")?;
        init.set_property("sub-auto", "no")?;
        init.set_property("pause", "yes")?;
        init.set_property("keep-open", "yes")?;
        init.set_property("hwdec", "no")?;
        init.set_property("ytdl", "no")?;
        init.set_property("vd-lavc-threads", 2)?;
        init.set_property("vd-lavc-skiploopfilter", "all")?;
        init.set_property("demuxer-max-bytes", "4MiB")?;
        init.set_property("demuxer-max-back-bytes", "0")?;
        init.set_property("screenshot-format", "jpg")?;
        init.set_property("screenshot-jpeg-quality", 80)?;
        init.set_property("vf", format!("scale={WIDTH}:-2:flags=fast_bilinear"))?;
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    mpv.command("loadfile", &[&path.to_string_lossy(), "replace"])
        .map_err(|e| e.to_string())?;
    if !wait_ready(&mpv) {
        return Err("no se pudo abrir el video".into());
    }
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let file = std::env::temp_dir().join(format!(
        "rustream-thumb-{}-{}.jpg",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    loop {
        while let Ok(newer) = requests.try_recv() {
            time = newer;
        }
        let target = format!("{time:.2}");
        let image = mpv
            .command("seek", &[&target, "absolute+keyframes"])
            .ok()
            .filter(|_| wait_ready(&mpv))
            .and_then(|_| {
                mpv.command("screenshot-to-file", &[&file.to_string_lossy(), "video"])
                    .ok()
            })
            .and_then(|_| std::fs::read(&file).ok());
        if let Some(image) = image {
            on_image(time, image);
        }
        match requests.recv() {
            Ok(next) => time = next,
            Err(_) => break,
        }
    }
    let _ = std::fs::remove_file(&file);
    Ok(())
}

/// Espera a que mpv tenga listo el cuadro después de abrir o de saltar.
fn wait_ready(mpv: &Mpv) -> bool {
    let start = Instant::now();
    while start.elapsed() < TIMEOUT {
        match mpv.wait_event(0.5) {
            Some(Ok(Event::PlaybackRestart)) => return true,
            Some(Ok(Event::EndFile(_)) | Err(_)) => return false,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `RUSTREAM_THUMB_FILE=video cargo test -p rustream-player thumbs -- --ignored --nocapture`
    #[test]
    #[ignore = "necesita un video"]
    fn makes_thumbnails() {
        let path = std::env::var("RUSTREAM_THUMB_FILE").expect("RUSTREAM_THUMB_FILE");
        let (tx, rx) = channel();
        let thumbs = Thumbnailer::new(path.into(), move |time, image| {
            let _ = tx.send((time, image));
        });
        for time in [1.0, 20.0, 5.0] {
            let start = Instant::now();
            thumbs.request(time);
            let (at, image) = rx.recv_timeout(Duration::from_secs(8)).unwrap();
            println!("{at} s: {} bytes en {:?}", image.len(), start.elapsed());
            assert_eq!(at, time);
            assert!(image.starts_with(&[0xff, 0xd8]));
            if let Ok(dir) = std::env::var("RUSTREAM_THUMB_OUT") {
                std::fs::write(format!("{dir}/thumb-{at}.jpg"), image).unwrap();
            }
        }
    }
}

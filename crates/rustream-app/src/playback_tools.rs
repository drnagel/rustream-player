//! Estadísticas del torrent y menú "⋯" del reproductor: copiar el enlace del stream, el magnet o
//! el infoHash, y descargar el video a un archivo.

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

use rustream_env::stremio_core::types::resource::{Stream, StreamSource as CoreSource};

use super::{with, Playback};
use crate::i18n::{tr, trf};
use crate::PlayerState;
use slint::ComponentHandle;

thread_local! {
    /// En Linux (X11) el contenido copiado vive mientras viva el `Clipboard`: se guarda uno.
    static CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
    /// Si hay una descarga en curso (una por vez).
    static DOWNLOADING: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn connect(state: &PlayerState) {
    state.on_copy_stream_link(|| {
        with(|p| {
            if let Some(url) = p.current_url.clone() {
                p.copy(&url, tr("Stream link copied"));
            }
        });
    });
    state.on_copy_magnet_link(|| {
        with(|p| {
            if let Some(magnet) = p.session.as_ref().and_then(|s| s.magnet.clone()) {
                p.copy(&magnet, tr("Magnet link copied"));
            }
        });
    });
    state.on_copy_info_hash(|| {
        with(|p| {
            if let Some((hash, _)) = p.session.as_ref().and_then(|s| s.torrent.clone()) {
                p.copy(&hash, tr("Info hash copied"));
            }
        });
    });
    state.on_download_video(download);
}

/// El enlace magnet de una fuente torrent: infoHash, nombre y trackers (los `tracker:` de los
/// addons; los `dht:` no van en un magnet).
pub(super) fn magnet(stream: &Stream) -> Option<String> {
    let CoreSource::Torrent {
        info_hash,
        announce,
        ..
    } = &stream.source
    else {
        return None;
    };
    let mut url =
        url::Url::parse(&format!("magnet:?xt=urn:btih:{}", super::hex(info_hash))).ok()?;
    {
        let mut query = url.query_pairs_mut();
        if let Some(name) = stream.behavior_hints.filename.as_deref() {
            query.append_pair("dn", name);
        }
        for tracker in announce {
            if let Some(tracker) = tracker.strip_prefix("tracker:") {
                query.append_pair("tr", tracker);
            } else if !tracker.starts_with("dht:") {
                query.append_pair("tr", tracker);
            }
        }
    }
    Some(url.to_string())
}

/// "3,41 MB/s"
fn speed(bytes_per_second: f64) -> String {
    crate::i18n::decimal(format!("{:.2} MB/s", bytes_per_second / 1_000_000.0))
}

impl Playback {
    /// Un aviso breve en el reproductor.
    pub(super) fn notify(&mut self, text: String) {
        if let Some(app) = self.app.upgrade() {
            app.global::<PlayerState>().set_toast(text.into());
        }
        if let Some(session) = self.session.as_mut() {
            session.toast_ticks = 12;
        }
    }

    fn copy(&mut self, text: &str, done: &str) {
        let result = CLIPBOARD.with(|cell| {
            let mut cell = cell.borrow_mut();
            if cell.is_none() {
                *cell = Some(arboard::Clipboard::new()?);
            }
            cell.as_mut().expect("recién creado").set_text(text)
        });
        match result {
            Ok(()) => self.notify(done.to_string()),
            Err(e) => self.notify(trf("Couldn't copy: {}", &[&e])),
        }
    }
}

/// Muestra las estadísticas del torrent (cada un segundo).
pub(super) fn show_stats(
    state: &PlayerState,
    session: &super::Session,
    status: Option<&rustream_server::TorrentStatus>,
) {
    let torrent = session.torrent.as_ref();
    state.set_is_torrent(torrent.is_some());
    state.set_has_magnet(session.magnet.is_some());
    state.set_info_hash(torrent.map(|(h, _)| h.clone()).unwrap_or_default().into());
    let (peers, rate, done) = match status {
        Some(s) if s.file_length > 0 => (
            s.peers.to_string(),
            speed(s.download_speed),
            crate::i18n::decimal(format!("{:.2} %", s.file_progress * 100.0)),
        ),
        _ => ("0".into(), speed(0.0), "0 %".into()),
    };
    state.set_stat_peers(peers.into());
    state.set_stat_speed(rate.into());
    state.set_stat_completed(done.into());
}

/// Nombre que se propone al guardar: el del archivo del torrent, el de la URL o el del título.
fn file_name(p: &Playback, url: &str) -> String {
    if let Some(name) = p.session.as_ref().and_then(|s| s.hints.filename.clone()) {
        return name;
    }
    // Un torrent: el nombre del archivo dentro del torrent.
    if let Some(name) = p
        .session
        .as_ref()
        .and_then(|s| s.torrent.as_ref())
        .and_then(|(hash, file)| p.server.as_ref()?.status(hash, *file)?.file_name)
    {
        let name = name.rsplit(['/', '\\']).next().unwrap_or(&name).to_string();
        if !name.is_empty() {
            return name;
        }
    }
    if let Some(name) = url::Url::parse(url)
        .ok()
        .and_then(|u| u.path_segments()?.next_back().map(str::to_string))
        .filter(|n| n.contains('.') && !n.ends_with(".m3u8"))
    {
        return name;
    }
    let title = p
        .app
        .upgrade()
        .map(|app| app.get_selected().name.to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "video".into());
    let title: String = title
        .chars()
        .map(|c| if "/\\:*?\"<>|".contains(c) { ' ' } else { c })
        .collect();
    format!("{}.mp4", title.trim())
}

/// "Descargar este video": se elige dónde guardarlo y se baja en otro hilo, con el avance en el
/// menú "⋯". Un torrent se baja del servidor local (se termina de bajar el archivo entero).
fn download() {
    if DOWNLOADING.with(Cell::get) {
        return;
    }
    let Some((url, name, weak)) = with(|p| {
        let url = p.current_url.clone()?;
        if !url.starts_with("http") || url.contains("youtube.com/") {
            p.notify(tr("This video can't be downloaded.").to_string());
            return None;
        }
        Some((url.clone(), file_name(p, &url), p.app.clone()))
    })
    .flatten() else {
        return;
    };
    let Some(path) = rfd::FileDialog::new()
        .set_title(tr("Save the video"))
        .set_file_name(&name)
        .save_file()
    else {
        return;
    };
    DOWNLOADING.with(|d| d.set(true));
    let status = move |weak: &slint::Weak<crate::AppWindow>, text: String, finished: bool| {
        let _ = weak.upgrade_in_event_loop(move |app| {
            let state = app.global::<PlayerState>();
            if finished {
                DOWNLOADING.with(|d| d.set(false));
                state.set_download_status("".into());
                with(|p| p.notify(text));
            } else {
                state.set_download_status(text.into());
            }
        });
    };
    status(&weak, tr("Downloading…").to_string(), false);
    std::thread::spawn(move || {
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let client = reqwest::blocking::Client::builder()
                .timeout(None::<Duration>)
                .build()?;
            let mut response = client.get(&url).send()?.error_for_status()?;
            let total = response.content_length().unwrap_or(0);
            let mut file = std::fs::File::create(&path)?;
            let mut buffer = vec![0; 256 * 1024];
            let mut written = 0u64;
            let mut last = Instant::now();
            loop {
                let n = response.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                file.write_all(&buffer[..n])?;
                written += n as u64;
                if last.elapsed() >= Duration::from_secs(1) {
                    last = Instant::now();
                    let text = match (written * 100).checked_div(total) {
                        Some(percent) => trf("Downloading… {} %", &[&percent]),
                        None => trf("Downloading… {}", &[&crate::streams::format_size(written)]),
                    };
                    status(&weak, text, false);
                }
            }
            file.flush()?;
            if total > 0 && written < total {
                return Err(tr("the download was interrupted").into());
            }
            Ok(())
        })();
        let text = match result {
            Ok(()) => trf("Saved to {}", &[&path.display()]),
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                trf("Couldn't download the video: {}", &[&e])
            }
        };
        status(&weak, text, true);
    });
}

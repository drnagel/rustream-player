//! Reproductor ↔ Chromecast: buscar dispositivos, mandar lo que se está viendo y manejarlo
//! con los mismos controles. Mientras se transmite, mpv queda en pausa; al dejar de
//! transmitir, sigue en la computadora desde donde iba el Chromecast.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustream_env::stremio_core::runtime::msg::ActionPlayer;
use slint::{ComponentHandle, ModelRc, VecModel};

use super::{with, Playback, DEVICE};
use crate::bridge;
use crate::cast::{self, Command, Device, Event, Media};
use crate::embedded_subs::{self, Source};
use crate::i18n::{tr, tr_error, trf};
use crate::{AppWindow, PlayerState, TrackItem};
use rustream_env::model::actions;
use rustream_player::TrackKind;

thread_local! {
    /// Número de transmisión, para ignorar avisos de una que ya se cerró.
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

pub(super) struct CastState {
    pub(super) session: cast::Session,
    generation: u64,
    status: cast::Status,
    /// Ya llegó algún estado del Chromecast.
    has_status: bool,
    /// "Conectando…", "Cargando…" o el error.
    message: String,
    failed: bool,
    /// Subtítulo que viene dentro de un torrent a medio bajar: se manda al completarse.
    waiting: Option<Embedded>,
}

/// Dónde está el subtítulo que se está viendo.
enum Subtitle {
    /// De un addon: hay que bajarlo.
    Download { url: String, language: String },
    /// Un archivo suelto en el disco.
    External { path: PathBuf, language: String },
    /// Dentro del video.
    Embedded(Embedded),
}

#[derive(Clone)]
struct Embedded {
    /// Qué subtítulo del archivo es (0 = el primero).
    ordinal: usize,
    language: String,
}

pub(super) fn connect(state: &PlayerState) {
    state.on_open_cast_menu(|| {
        with(Playback::search_cast_devices);
    });
    state.on_cast_to(|index| {
        with(|p| p.request_cast(index as usize));
    });
    state.on_confirm_cast(|| {
        with(|p| {
            if let Some(app) = p.app.upgrade() {
                let state = app.global::<PlayerState>();
                state.set_cast_warning("".into());
                p.start_cast(state.get_cast_warning_device() as usize);
            }
        });
    });
    state.on_stop_cast(|| {
        with(|p| p.stop_cast());
    });
}

impl Playback {
    fn search_cast_devices(&mut self) {
        if self.cast_searching {
            return;
        }
        self.cast_searching = true;
        self.show_cast_devices();
        cast::discover(
            Duration::from_secs(6),
            |device| {
                let _ = slint::invoke_from_event_loop(move || {
                    with(|p| {
                        if !p.cast_devices.iter().any(|d| d.ip == device.ip) {
                            p.cast_devices.push(device);
                            p.cast_devices.sort_by(|a, b| a.name.cmp(&b.name));
                        }
                        p.show_cast_devices();
                    });
                });
            },
            |error| {
                let _ = slint::invoke_from_event_loop(move || {
                    with(|p| {
                        p.cast_searching = false;
                        if let Some(error) = error {
                            eprintln!("[cast] {error}");
                        }
                        p.show_cast_devices();
                    });
                });
            },
        );
    }

    fn show_cast_devices(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let state = app.global::<PlayerState>();
        let current = self.cast.as_ref().map(|c| c.session.device.ip);
        let items: Vec<TrackItem> = self
            .cast_devices
            .iter()
            .enumerate()
            .map(|(i, d)| TrackItem {
                id: i as i32,
                label: d.name.as_str().into(),
                selected: current == Some(d.ip),
                ..Default::default()
            })
            .collect();
        state.set_cast_devices(ModelRc::new(VecModel::from(items)));
        state.set_cast_searching(self.cast_searching);
    }

    /// Lo que se está viendo, listo para el Chromecast (sin el subtítulo).
    fn cast_media(&self, device: &Device) -> Result<(Media, std::net::Ipv4Addr), String> {
        let url = self.current_url.clone().ok_or(tr("nothing is playing"))?;
        let ip = cast::local_ip_for(device.ip).ok_or(tr(
            "couldn't find the local network that reaches the Chromecast",
        ))?;
        let server = self.server.as_ref();
        let cast_url = if let Some(server) = server.filter(|s| url.starts_with(s.url())) {
            server.lan_url(ip, &url).map_err(|e| tr_error(&e))?
        } else if url.contains("youtube.com/") || url.contains("youtu.be/") {
            return Err(tr("YouTube videos can't be cast from Rustream").into());
        } else if url.starts_with("http") && !is_local_url(&url) {
            url.clone()
        } else if let (Some(path), Some(server)) = (local_file(&url), server) {
            server.lan_file(ip, &path).map_err(|e| tr_error(&e))?
        } else {
            return Err(tr("this stream can't be cast (it's on this computer)").into());
        };
        let file_name = self.cast_file_name();
        let app = self.app.upgrade().ok_or(tr("the window was closed"))?;
        let title = if app.get_playing_link() {
            app.get_link_item()
        } else {
            app.get_selected()
        };
        let episode = app.global::<PlayerState>().get_episode().to_string();
        let image = Some(title.poster_url.to_string()).filter(|u| u.starts_with("http"));
        let status = self.player.status();
        Ok((
            Media {
                url: cast_url,
                content_type: cast::content_type(&file_name).to_string(),
                title: if title.name.is_empty() {
                    "Rustream Player".into()
                } else {
                    title.name.to_string()
                },
                subtitle: episode,
                image,
                start: if status.duration > 0.0 && !status.eof {
                    status.position
                } else {
                    0.0
                },
                text_track: None,
            },
            ip,
        ))
    }

    /// El nombre del archivo que se está viendo (dice el formato).
    fn cast_file_name(&self) -> String {
        let session = self.session.as_ref();
        let torrent_name = session.and_then(|s| {
            let (hash, file) = s.torrent.as_ref()?;
            self.server.as_ref()?.status(hash, *file)?.file_name
        });
        session
            .and_then(|s| s.hints.filename.clone())
            .or(torrent_name)
            .or_else(|| self.current_url.clone())
            .unwrap_or_default()
    }

    /// Transmite, avisando antes si el formato probablemente no ande en ese Chromecast.
    fn request_cast(&mut self, index: usize) {
        let (Some(device), Some(app)) = (self.cast_devices.get(index), self.app.upgrade()) else {
            return;
        };
        let current = self.cast.as_ref().map(|c| c.session.device.ip);
        if current == Some(device.ip) {
            return;
        }
        let tracks = self.player.tracks();
        // La primera pista de cada tipo es la que reproduce el Chromecast.
        let codec = |kind| {
            let track = tracks.iter().find(|t| t.kind == kind)?;
            track.codec.as_deref()
        };
        let warnings = cast::warnings(
            &device.model,
            &self.cast_file_name(),
            codec(TrackKind::Video),
            codec(TrackKind::Audio),
        );
        if warnings.is_empty() {
            self.start_cast(index);
            return;
        }
        let state = app.global::<PlayerState>();
        state.set_cast_warning_device(index as i32);
        state.set_cast_warning_name(device.name.as_str().into());
        state.set_cast_warning(warnings.join("\n").into());
    }

    /// El subtítulo que se está viendo, si hay uno.
    fn cast_subtitle(&self) -> Option<Subtitle> {
        let session = self.session.as_ref()?;
        let option = session.sub_options.get(super::current_subtitle(session)?)?;
        let language = option.language.to_string();
        if !option.url.is_empty() {
            let url = option.url.to_string();
            return Some(Subtitle::Download { url, language });
        }
        let tracks = self.player.tracks();
        let mut subs = tracks.iter().filter(|t| t.kind == TrackKind::Subtitle);
        let track = subs.clone().find(|t| t.id == i64::from(option.track_id))?;
        if let Some(external) = &track.external {
            let path = local_file(external)?;
            return Some(Subtitle::External { path, language });
        }
        let ordinal = subs
            .by_ref()
            .filter(|t| t.external.is_none())
            .position(|t| t.id == track.id)?;
        Some(Subtitle::Embedded(Embedded { ordinal, language }))
    }

    /// De dónde leer el video para sacarle los subtítulos. `None`: un torrent sin terminar.
    fn embedded_source(&self) -> Option<Source> {
        let url = self.current_url.as_ref()?;
        if let Some((hash, file)) = self.session.as_ref().and_then(|s| s.torrent.as_ref()) {
            let path = self.server.as_ref()?.complete_file(hash, *file)?;
            return Some(Source::File(path));
        }
        Some(match local_file(url) {
            Some(path) => Source::File(path),
            None => Source::Url(url.clone()),
        })
    }

    /// Publica un subtítulo en la red local: URL, código de idioma y nombre.
    fn publish_subtitle(
        &self,
        ip: std::net::Ipv4Addr,
        name: &str,
        vtt: String,
        language: &str,
    ) -> Option<(String, String, String)> {
        let server = self.server.as_ref()?;
        let url = server.lan_subtitle(ip, name, vtt.into_bytes()).ok()?;
        let code = super::language_codes(language)
            .first()
            .map_or("und", |c| c)
            .to_string();
        Some((url, code, language.to_string()))
    }

    /// Saca del video el subtítulo que se está viendo y lo agrega a la transmisión en curso.
    fn add_embedded_subtitle(&mut self, source: Source, wanted: Embedded) {
        let Some(cast) = &self.cast else { return };
        let generation = cast.generation;
        let device = cast.session.device.ip;
        std::thread::spawn(move || {
            let result = embedded_subs::extract(&source, wanted.ordinal);
            let _ = slint::invoke_from_event_loop(move || {
                with(|p| {
                    if p.cast.as_ref().is_none_or(|c| c.generation != generation) {
                        return;
                    }
                    let track = result.map(|vtt| {
                        let ip = cast::local_ip_for(device)?;
                        let name = format!("{generation}.vtt");
                        p.publish_subtitle(ip, &name, vtt, &wanted.language)
                    });
                    match (track, &p.cast) {
                        (Ok(Some(track)), Some(cast)) => {
                            cast.session.send(Command::AddSubtitle(track));
                        }
                        (Err(error), _) => p.subtitle_failed(&error),
                        _ => p.subtitle_failed(&embedded_subs::Error::Unavailable),
                    }
                });
            });
        });
    }

    fn subtitle_failed(&mut self, error: &embedded_subs::Error) {
        let text = match error {
            embedded_subs::Error::Images => {
                tr("This subtitle is made of images and can't be sent to the Chromecast")
            }
            other => {
                eprintln!("[cast] subtítulo: {other:?}");
                tr("Couldn't send the file's subtitle to the Chromecast")
            }
        };
        self.toast(text);
    }

    fn start_cast(&mut self, index: usize) {
        let Some(device) = self.cast_devices.get(index).cloned() else {
            return;
        };
        if self
            .cast
            .as_ref()
            .is_some_and(|c| c.session.device.ip == device.ip)
        {
            return;
        }
        self.stop_cast();
        let (media, ip) = match self.cast_media(&device) {
            Ok(found) => found,
            Err(error) => {
                self.toast(&trf("Can't cast: {}", &[&error]));
                return;
            }
        };
        let _ = self.player.set_paused(true);
        // El subtítulo que se está viendo se pasa a WebVTT y se publica en la red local. Lo que
        // se consigue enseguida va con el video; lo que puede tardar se agrega después.
        let generation = GENERATION.with(|g| {
            g.set(g.get() + 1);
            g.get()
        });
        type Work = Box<dyn FnOnce() -> Result<String, embedded_subs::Error> + Send>;
        let (language, work): (String, Work) = match self.cast_subtitle() {
            None => return self.launch_cast(generation, device, media, None),
            Some(Subtitle::Download { url, language }) => (
                language,
                Box::new(move || {
                    let text = download_subtitle(&url).map_err(std::io::Error::other)?;
                    Ok(cast::to_vtt(&text))
                }),
            ),
            Some(Subtitle::External { path, language }) => (
                language,
                Box::new(move || Ok(embedded_subs::read_external(&path)?)),
            ),
            Some(Subtitle::Embedded(wanted)) => match self.embedded_source() {
                Some(source @ Source::File(_)) => (
                    wanted.language,
                    Box::new(move || embedded_subs::extract(&source, wanted.ordinal)),
                ),
                Some(source) => {
                    self.launch_cast(generation, device, media, None);
                    return self.add_embedded_subtitle(source, wanted);
                }
                None => {
                    self.launch_cast(generation, device, media, None);
                    if let Some(cast) = self.cast.as_mut() {
                        cast.waiting = Some(wanted);
                    }
                    self.toast(tr(
                        "The subtitles will be added when the torrent finishes downloading",
                    ));
                    return;
                }
            },
        };
        // Se reserva el lugar mientras se prepara el subtítulo.
        self.cast_pending(&device);
        std::thread::spawn(move || {
            let vtt = work();
            let _ = slint::invoke_from_event_loop(move || {
                with(|p| {
                    if GENERATION.with(Cell::get) != generation {
                        return;
                    }
                    let track = match vtt {
                        Ok(vtt) => {
                            p.publish_subtitle(ip, &format!("{generation}.vtt"), vtt, &language)
                        }
                        Err(error) => {
                            p.subtitle_failed(&error);
                            None
                        }
                    };
                    p.launch_cast(generation, device, media, track);
                });
            });
        });
    }

    /// Muestra "Conectando…" mientras se prepara la transmisión.
    fn cast_pending(&mut self, device: &Device) {
        if let Some(app) = self.app.upgrade() {
            let state = app.global::<PlayerState>();
            state.set_casting(true);
            state.set_cast_device(device.name.as_str().into());
            state.set_cast_message(tr("Preparing…").into());
            state.set_cast_failed(false);
        }
    }

    fn launch_cast(
        &mut self,
        generation: u64,
        device: Device,
        mut media: Media,
        track: Option<(String, String, String)>,
    ) {
        media.text_track = track;
        let name = device.name.clone();
        let session = cast::Session::start(device, media, move |event| {
            let _ = slint::invoke_from_event_loop(move || {
                with(|p| p.on_cast_event(generation, event));
            });
        });
        self.cast = Some(CastState {
            session,
            generation,
            status: cast::Status::default(),
            has_status: false,
            message: tr("Connecting…").into(),
            failed: false,
            waiting: None,
        });
        if let Some(app) = self.app.upgrade() {
            let state = app.global::<PlayerState>();
            state.set_casting(true);
            state.set_cast_device(name.into());
        }
        self.show_cast_state();
        self.show_cast_devices();
    }

    fn on_cast_event(&mut self, generation: u64, event: Event) {
        let Some(cast) = self.cast.as_mut().filter(|c| c.generation == generation) else {
            return;
        };
        match event {
            Event::Loading => cast.message = tr("Loading the video…").into(),
            Event::Status(status) => {
                if !cast.failed {
                    cast.message = if status.buffering {
                        tr("Loading the video…").into()
                    } else {
                        String::new()
                    };
                }
                cast.status = status;
                cast.has_status = true;
            }
            Event::Failed(message) => {
                cast.failed = true;
                cast.message = capitalize(&message);
            }
            Event::Closed(error) => {
                let time = cast.status.time;
                self.cast = None;
                self.finish_cast(time);
                match error {
                    Some(error) => self.toast(&trf("Casting stopped: {}", &[&error])),
                    None => self.toast(tr("Stopped casting")),
                }
                return;
            }
        }
        self.show_cast_state();
    }

    fn show_cast_state(&self) {
        let (Some(app), Some(cast)) = (self.app.upgrade(), self.cast.as_ref()) else {
            return;
        };
        let state = app.global::<PlayerState>();
        state.set_cast_message(cast.message.as_str().into());
        state.set_cast_failed(cast.failed);
    }

    /// Deja de transmitir (si se estaba transmitiendo).
    pub(super) fn stop_cast(&mut self) {
        GENERATION.with(|g| g.set(g.get() + 1));
        let time = self.cast.take().map(|c| c.status.time);
        self.finish_cast(time.unwrap_or(0.0));
    }

    /// Vuelve a la computadora: cierra el puerto de la red local y sigue desde `time`.
    fn finish_cast(&mut self, time: f64) {
        if let Some(server) = &self.server {
            server.stop_lan();
        }
        if time > 1.0 && self.current_url.is_some() {
            let _ = self.player.seek_to(time);
        }
        if let Some(app) = self.app.upgrade() {
            let state = app.global::<PlayerState>();
            if state.get_casting() {
                state.set_casting(false);
                state.set_ended(false);
            }
            state.set_cast_message("".into());
            state.set_cast_failed(false);
        }
        self.show_cast_devices();
    }

    /// Play/pausa en el Chromecast. `false` si no se está transmitiendo.
    pub(super) fn cast_toggle_play(&self) -> bool {
        let Some(cast) = &self.cast else {
            return false;
        };
        cast.session.send(if cast.status.playing {
            Command::Pause
        } else {
            Command::Play
        });
        true
    }

    /// Salta en el Chromecast: `by` segundos o a la fracción `to`. `false` si no se transmite.
    pub(super) fn cast_seek(&self, by: Option<f64>, to: Option<f64>) -> bool {
        let Some(cast) = &self.cast else {
            return false;
        };
        let duration = cast.status.duration;
        let time = match (by, to) {
            (Some(by), _) => cast.status.time + by,
            (_, Some(to)) => to * duration,
            _ => return true,
        };
        let time = if duration > 0.0 {
            time.clamp(0.0, duration)
        } else {
            time.max(0.0)
        };
        cast.session.send(Command::Seek(time));
        self.report_seek(time, duration);
        true
    }

    /// Actualiza los controles con el estado del Chromecast (en lugar del de mpv).
    pub(super) fn cast_tick(&mut self, app: &AppWindow) {
        // El torrent terminó de bajar: ya se le pueden sacar los subtítulos.
        if self.ticks.is_multiple_of(4) && self.cast.as_ref().is_some_and(|c| c.waiting.is_some()) {
            if let Some(source) = self.embedded_source() {
                let wanted = self.cast.as_mut().and_then(|c| c.waiting.take());
                if let Some(wanted) = wanted {
                    self.add_embedded_subtitle(source, wanted);
                }
            }
        }
        let Some(cast) = &self.cast else {
            return;
        };
        let status = cast.status.clone();
        let state = app.global::<PlayerState>();
        state.set_playing(status.playing);
        state.set_buffering(false);
        state.set_torrent_info("".into());
        state.set_volume(status.volume as f32);
        state.set_muted(status.muted);
        let position = if status.duration > 0.0 {
            (status.time / status.duration) as f32
        } else {
            0.0
        };
        state.set_position(position);
        state.set_time_label(
            format!(
                "{}  /  {}",
                crate::format_time(status.time),
                crate::format_time(status.duration)
            )
            .into(),
        );
        state.set_ended(status.finished);
        // Progreso en la biblioteca, igual que al ver en la computadora.
        let core = self.session.as_ref().is_some_and(|s| s.core);
        if core && self.ticks.is_multiple_of(4) && status.playing && status.duration > 0.0 {
            bridge::dispatch(actions::player(ActionPlayer::TimeChanged {
                time: (status.time * 1000.0) as u64,
                duration: (status.duration * 1000.0) as u64,
                device: DEVICE.into(),
            }));
        }
    }

    fn toast(&mut self, text: &str) {
        if let Some(app) = self.app.upgrade() {
            app.global::<PlayerState>().set_toast(text.into());
        }
        if let Some(session) = self.session.as_mut() {
            session.toast_ticks = 20;
        } else {
            // Sin sesión (video de prueba) el aviso se borra solo después de 5 s.
            let weak = self.app.clone();
            slint::Timer::single_shot(Duration::from_secs(5), move || {
                if let Some(app) = weak.upgrade() {
                    app.global::<PlayerState>().set_toast("".into());
                }
            });
        }
    }
}

/// El archivo de esta computadora que se está viendo (una ruta o una URL `file://`).
pub(super) fn local_file(url: &str) -> Option<PathBuf> {
    let path = match url::Url::parse(url) {
        Ok(url) if url.scheme() == "file" => url.to_file_path().ok()?,
        _ => Path::new(url).to_path_buf(),
    };
    path.is_file().then_some(path)
}

/// Si la URL apunta a esta computadora (el Chromecast no podría abrirla).
fn is_local_url(url: &str) -> bool {
    let host = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default();
    host == "localhost" || host.starts_with("127.") || host == "[::1]"
}

fn download_subtitle(url: &str) -> Result<String, String> {
    let response = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?
        .get(url)
        .send()
        .map_err(|e| e.to_string())?;
    let bytes = response.bytes().map_err(|e| e.to_string())?;
    Ok(embedded_subs::decode(bytes.to_vec()))
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn detects_local_urls() {
        assert!(super::is_local_url("http://127.0.0.1:11570/abc/1"));
        assert!(super::is_local_url("http://localhost/x.mp4"));
        assert!(!super::is_local_url("https://real-debrid.com/d/x.mkv"));
    }
}

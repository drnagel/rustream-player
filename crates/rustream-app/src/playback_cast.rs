//! Reproductor ↔ Chromecast: buscar dispositivos, mandar lo que se está viendo y manejarlo
//! con los mismos controles. Mientras se transmite, mpv queda en pausa; al dejar de
//! transmitir, sigue en la computadora desde donde iba el Chromecast.

use std::cell::Cell;
use std::time::Duration;

use rustream_env::stremio_core::runtime::msg::ActionPlayer;
use slint::{ComponentHandle, ModelRc, VecModel};

use super::{with, Playback, DEVICE};
use crate::bridge;
use crate::cast::{self, Command, Device, Event, Media};
use crate::i18n::{tr, trf};
use crate::{AppWindow, PlayerState, TrackItem};
use rustream_env::model::actions;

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
}

pub(super) fn connect(state: &PlayerState) {
    state.on_open_cast_menu(|| {
        with(Playback::search_cast_devices);
    });
    state.on_cast_to(|index| {
        with(|p| p.start_cast(index as usize));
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
            server.lan_url(ip, &url).map_err(|e| e.to_string())?
        } else if url.contains("youtube.com/") || url.contains("youtu.be/") {
            return Err(tr("YouTube videos can't be cast from Rustream").into());
        } else if url.starts_with("http") && !is_local_url(&url) {
            url.clone()
        } else {
            return Err(tr("this stream can't be cast (it's on this computer)").into());
        };
        // El nombre del archivo dice el formato.
        let session = self.session.as_ref();
        let torrent_name = session.and_then(|s| {
            let (hash, file) = s.torrent.as_ref()?;
            server?.status(hash, *file)?.file_name
        });
        let file_name = session
            .and_then(|s| s.hints.filename.clone())
            .or(torrent_name)
            .unwrap_or_else(|| url.clone());
        let app = self.app.upgrade().ok_or(tr("the window was closed"))?;
        let title = app.get_selected();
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
        // El subtítulo de un addon que se está viendo se baja, se pasa a WebVTT y se publica en
        // la red local; los que vienen dentro del archivo no se pueden enviar.
        let subtitle = self.session.as_ref().and_then(|session| {
            let option = session.sub_options.get(super::current_subtitle(session)?)?;
            (!option.url.is_empty()).then(|| (option.url.to_string(), option.language.to_string()))
        });
        let generation = GENERATION.with(|g| {
            g.set(g.get() + 1);
            g.get()
        });
        match subtitle {
            None => self.launch_cast(generation, device, media, None),
            Some((url, language)) => {
                // Se reserva el lugar mientras baja el subtítulo.
                self.cast_pending(&device);
                std::thread::spawn(move || {
                    let vtt = download_subtitle(&url).map(|text| cast::to_vtt(&text));
                    let _ = slint::invoke_from_event_loop(move || {
                        with(|p| {
                            if GENERATION.with(Cell::get) != generation {
                                return;
                            }
                            let track = vtt.ok().and_then(|vtt| {
                                let server = p.server.as_ref()?;
                                let sub_url = server
                                    .lan_subtitle(
                                        ip,
                                        &format!("{generation}.vtt"),
                                        vtt.into_bytes(),
                                    )
                                    .ok()?;
                                let code = super::language_codes(&language)
                                    .first()
                                    .map_or("und", |c| c)
                                    .to_string();
                                Some((sub_url, code, language))
                            });
                            p.launch_cast(generation, device, media, track);
                        });
                    });
                });
            }
        }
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
        if core && self.ticks % 4 == 0 && status.playing && status.duration > 0.0 {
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
    // Los subtítulos viejos suelen venir en Latin-1: si no es UTF-8, se convierte byte a byte.
    Ok(match String::from_utf8(bytes.to_vec()) {
        Ok(text) => text,
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    })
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

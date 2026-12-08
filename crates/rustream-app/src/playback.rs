//! Sesión de reproducción: une mpv con el modelo `Player` de stremio-core.
//!
//! - Al reproducir, abre la fuente en el core (progreso en la biblioteca, subtítulos de los
//!   addons, siguiente episodio) y en mpv.
//! - Cuatro veces por segundo actualiza los controles; una vez por segundo avisa al core el
//!   tiempo, la pausa y el fin, y refresca las pistas y los subtítulos disponibles.
//! - Si el título ya se había empezado, retoma desde donde quedó.
//! - Los torrents se reproducen a través del servidor local (`rustream-server`).

use std::cell::RefCell;
use std::collections::HashSet;

use rustream_env::model::actions;
use rustream_env::stremio_core::models::common::Loadable;
use rustream_env::stremio_core::models::player::Selected;
use rustream_env::stremio_core::runtime::msg::ActionPlayer;
use rustream_env::stremio_core::types::addon::ResourcePath;
use rustream_env::stremio_core::types::player::VideoParams;
use rustream_env::stremio_core::types::resource::{Stream, StreamSource as CoreSource};
use rustream_player::{Player, TrackKind};
use rustream_server::Server;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};

use crate::bridge::{self, PlayContext, PlayItem};
use crate::{AppWindow, Episode, PlayerState, SubItem, TrackItem};

const DEVICE: &str = "rustream";
/// Idiomas de subtítulos preferidos (para ordenar la lista y para mpv).
const PREFERRED_SUBS: [&str; 4] = ["spa", "es", "eng", "en"];

thread_local! {
    static PLAYBACK: RefCell<Option<Playback>> = const { RefCell::new(None) };
}

struct Playback {
    app: Weak<AppWindow>,
    player: Player,
    /// Servidor de torrents (si pudo arrancar).
    server: Option<Server>,
    session: Option<Session>,
    ticks: u64,
}

/// Datos del archivo que da el addon, para que OpenSubtitles encuentre los subtítulos.
#[derive(Default)]
struct FileHints {
    filename: Option<String>,
    size: Option<u64>,
    hash: Option<String>,
}

struct Session {
    context: PlayContext,
    /// Si la fuente se abrió en el modelo Player del core. Los tráileres no: si no, se guardarían
    /// como progreso de la película.
    core: bool,
    pending_seek: Option<f64>,
    sent_video_params: bool,
    last_paused: Option<bool>,
    ended: bool,
    tracks_key: String,
    subs_key: String,
    next_key: String,
    added_subs: HashSet<String>,
    /// Cuántos ciclos (de 250 ms) le quedan al aviso en pantalla.
    toast_ticks: u32,
    /// Si es un torrent: infoHash y archivo.
    torrent: Option<(String, Option<usize>)>,
    hints: FileHints,
    /// Si mpv ya empezó a abrir la fuente (dejó de estar inactivo).
    opened: bool,
    /// Si ya se mostró un error de apertura.
    failed: bool,
}

fn with<R>(f: impl FnOnce(&mut Playback) -> R) -> Option<R> {
    PLAYBACK.with(|cell| cell.borrow_mut().as_mut().map(f))
}

/// Conecta los controles del reproductor y arranca la actualización periódica.
pub fn init(app: &AppWindow, player: Player, server: Option<Server>) -> slint::Timer {
    let _ = player.set_preferred_languages("", &PREFERRED_SUBS.join(","));
    PLAYBACK.with(|cell| {
        *cell.borrow_mut() = Some(Playback {
            app: app.as_weak(),
            player,
            server,
            session: None,
            ticks: 0,
        })
    });

    let state = app.global::<PlayerState>();
    state.on_stop(stop);
    state.on_toggle_play(|| {
        with(|p| {
            let _ = p.player.toggle_pause();
        });
    });
    state.on_seek(|fraction| {
        with(|p| {
            let status = p.player.status();
            if status.duration > 0.0 {
                let time = f64::from(fraction) * status.duration;
                let _ = p.player.seek_to(time);
                p.report_seek(time, status.duration);
            }
        });
    });
    state.on_skip(|seconds| {
        with(|p| {
            let status = p.player.status();
            let _ = p.player.seek_by(f64::from(seconds));
            if status.duration > 0.0 {
                let time = (status.position + f64::from(seconds)).clamp(0.0, status.duration);
                p.report_seek(time, status.duration);
            }
        });
    });
    state.on_set_volume(|volume| {
        with(|p| {
            let _ = p.player.set_volume(f64::from(volume) * 100.0);
        });
    });
    state.on_toggle_mute(|| {
        with(|p| {
            let _ = p.player.toggle_mute();
        });
    });
    state.on_set_speed(|speed| {
        with(|p| {
            let _ = p.player.set_speed(f64::from(speed));
        });
    });
    state.on_select_audio(|id| {
        with(|p| {
            let _ = p.player.select_audio(i64::from(id));
            p.force_tracks_refresh();
        });
    });
    state.on_select_subtitle(|id| {
        with(|p| {
            let _ = p.player.select_subtitle((id >= 0).then_some(i64::from(id)));
            p.force_tracks_refresh();
        });
    });
    state.on_add_addon_subtitle(|url, label| {
        with(|p| p.add_addon_subtitle(&url, &label));
    });
    state.on_next(next);

    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(250),
        || {
            with(Playback::tick);
        },
    );
    timer
}

/// Reproduce la fuente `index` del detalle abierto.
pub fn play(index: i32) {
    if let Some((item, context)) = bridge::play_item(index) {
        start(item, context);
    }
}

/// Reproduce una URL suelta (solo para pruebas: `RUSTREAM_PAGE=2`).
pub fn play_url(url: &str) {
    with(|p| {
        p.session = None;
        p.player.set_active(true);
        let error = p.player.load(url).err().map(|e| e.to_string());
        p.show(error);
    });
}

/// Si la app sabe reproducir esta fuente.
pub(crate) fn is_playable(source: &CoreSource) -> bool {
    matches!(
        source,
        CoreSource::Url { .. } | CoreSource::YouTube { .. } | CoreSource::Torrent { .. }
    )
}

/// La URL que se le pasa a mpv. Los torrents van por el servidor local, con la misma forma de
/// URL que arma stremio-core: `/{infoHash}/{fileIdx}?tr=...&f=...`.
fn stream_url(stream: &Stream, server: Option<&str>) -> Result<String, String> {
    match &stream.source {
        CoreSource::Url { url } => Ok(url.to_string()),
        CoreSource::YouTube { yt_id } => Ok(format!("https://www.youtube.com/watch?v={yt_id}")),
        CoreSource::Torrent {
            info_hash,
            file_idx,
            announce,
            file_must_include,
        } => {
            let server = server.ok_or("el servidor de torrents no está funcionando")?;
            let mut url = url::Url::parse(server).map_err(|e| e.to_string())?;
            url.path_segments_mut()
                .map_err(|_| "URL del servidor inválida")?
                .pop_if_empty()
                .extend([
                    hex(info_hash),
                    file_idx.map_or_else(|| "-1".to_string(), |idx| idx.to_string()),
                ]);
            {
                let mut query = url.query_pairs_mut();
                for tracker in announce {
                    query.append_pair("tr", tracker);
                }
                for text in file_must_include {
                    query.append_pair("f", text);
                }
            }
            Ok(url.to_string().trim_end_matches('?').to_string())
        }
        _ => Err("tipo de fuente no soportado".into()),
    }
}

/// "12 peers · 2,4 MB/s · 3 %"
fn torrent_info(status: &rustream_server::TorrentStatus) -> String {
    if status.file_length == 0 {
        return "Buscando el torrent…".into();
    }
    let speed = status.download_speed / 1_000_000.0;
    let peers = match status.peers {
        1 => "1 peer".to_string(),
        n => format!("{n} peers"),
    };
    format!(
        "{peers} · {} MB/s · {} %",
        format!("{speed:.1}").replace('.', ","),
        (status.file_progress * 100.0).floor()
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn start(item: PlayItem, context: PlayContext) {
    let server = with(|p| p.server.as_ref().map(|s| s.url().to_string())).flatten();
    let url = stream_url(&item.stream, server.as_deref());
    let torrent = match &item.stream.source {
        CoreSource::Torrent {
            info_hash,
            file_idx,
            ..
        } => Some((hex(info_hash), file_idx.map(usize::from))),
        _ => None,
    };
    let hints = FileHints {
        filename: item.stream.behavior_hints.filename.clone(),
        size: item.stream.behavior_hints.video_size,
        hash: item.stream.behavior_hints.video_hash.clone(),
    };
    let url = match url {
        Ok(url) => url,
        Err(error) => {
            with(|p| {
                p.session = None;
                p.player.set_active(true);
                p.show(Some(error));
            });
            return;
        }
    };
    let core = item.request.is_some();
    let pending_seek = if core {
        resume_position(&context)
    } else {
        None
    };
    if core {
        bridge::dispatch(actions::load_player(Selected {
            stream: item.stream,
            stream_request: item.request,
            meta_request: context.meta_request.clone(),
            subtitles_path: Some(ResourcePath::without_extra(
                "subtitles",
                &context.kind,
                &context.video_id,
            )),
        }));
    }
    with(|p| {
        p.session = Some(Session {
            context,
            core,
            pending_seek,
            sent_video_params: false,
            last_paused: None,
            ended: false,
            tracks_key: String::new(),
            subs_key: String::new(),
            next_key: String::new(),
            added_subs: HashSet::new(),
            toast_ticks: 0,
            torrent,
            hints,
            opened: false,
            failed: false,
        });
        p.player.set_active(true);
        let error = p.player.load(&url).err().map(|e| e.to_string());
        p.show(error);
    });
}

/// Si el video ya se había empezado (y no terminado), desde qué segundo seguir.
fn resume_position(context: &PlayContext) -> Option<f64> {
    with_model(|model| {
        let item = model.ctx.library.items.get(&context.meta_id)?;
        let state = &item.state;
        let same_video = match &state.video_id {
            Some(video) => *video == context.video_id,
            None => context.video_id == context.meta_id,
        };
        let near_end = state.duration > 0 && state.time_offset * 100 >= state.duration * 95;
        (same_video && state.time_offset > 30_000 && !near_end)
            .then(|| state.time_offset as f64 / 1000.0)
    })
    .flatten()
}

fn with_model<R>(f: impl FnOnce(&rustream_env::model::DesktopModel) -> R) -> Option<R> {
    let runtime = bridge::with(|b| b.runtime().clone())?;
    let model = runtime.model().ok()?;
    Some(f(&model))
}

/// Al cerrar la app: si algo se estaba reproduciendo, guarda el progreso.
pub fn shutdown() {
    stop();
    if let Some(server) = with(|p| p.server.take()).flatten() {
        server.stop();
    }
}

fn stop() {
    let had_session = with(|p| {
        let _ = p.player.stop();
        p.player.set_active(false);
        if let Some(app) = p.app.upgrade() {
            app.window().set_fullscreen(false);
        }
        p.session.take().is_some_and(|s| s.core)
    })
    .unwrap_or(false);
    if had_session {
        bridge::dispatch(actions::unload_player());
    }
}

/// Pasa al siguiente episodio: si el core ya eligió una fuente del mismo addon, la reproduce;
/// si no, abre el episodio en el detalle para elegir una.
fn next() {
    let Some(context) = with(|p| p.session.as_ref().map(|s| s.context.clone())).flatten() else {
        return;
    };
    let next = with_model(|model| {
        let video = model.player.next_video.clone()?;
        let stream = model.player.next_stream.clone();
        let request = model
            .player
            .next_streams
            .as_ref()
            .map(|streams| streams.request.clone());
        Some((video, stream, request))
    })
    .flatten();
    let Some((video, stream, request)) = next else {
        return;
    };
    let playable = stream.as_ref().is_some_and(|s| is_playable(&s.source));
    match stream {
        Some(stream) if playable => {
            bridge::dispatch(actions::unload_player());
            let context = PlayContext {
                video_id: video.id.clone(),
                ..context
            };
            start(PlayItem { stream, request }, context);
        }
        _ => {
            stop();
            with(|p| {
                if let Some(app) = p.app.upgrade() {
                    app.set_page(1);
                    app.invoke_select_episode(Episode {
                        id: video.id.as_str().into(),
                        ..Default::default()
                    });
                }
            });
        }
    }
}

impl Playback {
    /// Muestra la pantalla del reproductor con los datos de la sesión.
    fn show(&self, error: Option<String>) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let state = app.global::<PlayerState>();
        state.set_error(
            error
                .map(|e| format!("No se pudo reproducir: {e}"))
                .unwrap_or_default()
                .into(),
        );
        state.set_position(0.0);
        state.set_time_label("".into());
        state.set_ended(false);
        state.set_has_next(false);
        state.set_next_label("".into());
        state.set_toast("".into());
        state.set_audio_tracks(ModelRc::default());
        state.set_sub_tracks(ModelRc::default());
        state.set_addon_subs(ModelRc::default());
        let episode = self
            .session
            .as_ref()
            .and_then(|s| episode_label(&s.context))
            .unwrap_or_default();
        state.set_episode(episode.into());
        app.set_page(2);
    }

    fn tick(&mut self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if app.get_page() != 2 {
            return;
        }
        self.ticks += 1;
        let status = self.player.status();
        let state = app.global::<PlayerState>();
        state.set_playing(!status.paused);
        // Mientras mpv abre la URL (un torrent puede tardar en encontrar peers) también es "cargando".
        let opening = self.session.is_some() && status.duration <= 0.0 && !status.eof;
        state.set_buffering(status.buffering || opening);
        state.set_volume((status.volume / 100.0) as f32);
        state.set_muted(status.muted);
        state.set_speed(status.speed as f32);
        let position = if status.duration > 0.0 {
            (status.position / status.duration) as f32
        } else {
            0.0
        };
        state.set_position(position);
        state.set_time_label(
            format!(
                "{}  /  {}",
                crate::format_time(status.position),
                crate::format_time(status.duration)
            )
            .into(),
        );

        let every_second = self.ticks % 4 == 0;
        let Some(session) = self.session.as_mut() else {
            state.set_torrent_info("".into());
            return;
        };

        // Estado del torrent, para mostrarlo mientras carga.
        let torrent_status = session
            .torrent
            .as_ref()
            .and_then(|(hash, file)| self.server.as_ref()?.status(hash, *file));
        if every_second || self.ticks == 1 {
            let info = match (&session.torrent, &torrent_status) {
                (Some(_), Some(status)) => torrent_info(status),
                // Todavía buscando los datos del torrent (DHT y trackers).
                (Some(_), None) => "Buscando peers…".to_string(),
                _ => String::new(),
            };
            state.set_torrent_info(info.into());
        }

        // mpv vuelve a quedar inactivo si no pudo abrir la fuente: mostrar el error en lugar de
        // "Cargando…" para siempre.
        if !status.idle {
            session.opened = true;
        } else if session.opened && !session.failed && !status.eof {
            session.failed = true;
            let message = match (&session.torrent, &torrent_status) {
                (Some(_), None) => {
                    "No se pudo reproducir: no se encontraron peers para este torrent. Probá con otra fuente (con más semillas)."
                }
                (Some(_), Some(_)) => {
                    "No se pudo reproducir: el torrent no mandó datos a tiempo. Probá de nuevo o con otra fuente."
                }
                _ => "No se pudo reproducir: no se pudo abrir la fuente.",
            };
            state.set_error(message.into());
        }

        // Retomar donde quedó, apenas se conoce la duración.
        if status.duration > 0.0 {
            if let Some(seconds) = session.pending_seek.take() {
                let _ = self.player.seek_to(seconds);
                state.set_toast(format!("Retomando desde {}", crate::format_time(seconds)).into());
                session.toast_ticks = 24;
            }
        }
        if session.toast_ticks > 0 {
            session.toast_ticks -= 1;
            if session.toast_ticks == 0 {
                state.set_toast("".into());
            }
        }

        // Datos del archivo para que el core pida subtítulos a los addons.
        if session.core && !session.sent_video_params && status.duration > 0.0 {
            session.sent_video_params = true;
            let info = self.player.media_info();
            // Para un torrent, mpv solo ve la URL del servidor: el nombre real lo da el servidor.
            let torrent_name = session.torrent.as_ref().and_then(|(hash, file)| {
                self.server
                    .as_ref()
                    .and_then(|server| server.status(hash, *file))
                    .and_then(|status| status.file_name)
            });
            bridge::dispatch(actions::player(ActionPlayer::VideoParamsChanged {
                video_params: Some(VideoParams {
                    hash: session.hints.hash.clone(),
                    size: session.hints.size.or(info.size),
                    filename: session
                        .hints
                        .filename
                        .clone()
                        .or(torrent_name)
                        .or(info.filename),
                    fps_milli: None,
                    embedded_subtitle_signature: None,
                }),
            }));
        }

        if session.core && session.last_paused != Some(status.paused) {
            session.last_paused = Some(status.paused);
            bridge::dispatch(actions::player(ActionPlayer::PausedChanged {
                paused: status.paused,
            }));
        }

        if status.eof && !session.ended {
            session.ended = true;
            state.set_ended(true);
            if session.core {
                bridge::dispatch(actions::player(ActionPlayer::Ended));
            }
        } else if !status.eof && session.ended {
            session.ended = false;
            state.set_ended(false);
        }

        let core = session.core;
        if every_second {
            if core && status.duration > 0.0 && !status.eof && !status.paused {
                bridge::dispatch(actions::player(ActionPlayer::TimeChanged {
                    time: (status.position * 1000.0) as u64,
                    duration: (status.duration * 1000.0) as u64,
                    device: DEVICE.into(),
                }));
            }
            self.refresh_tracks(&app);
            if core {
                self.refresh_core_data(&app);
            }
        }
    }

    fn report_seek(&self, time: f64, duration: f64) {
        if self.session.as_ref().is_some_and(|s| s.core) {
            bridge::dispatch(actions::player(ActionPlayer::Seek {
                time: (time * 1000.0) as u64,
                duration: (duration * 1000.0) as u64,
                device: DEVICE.into(),
            }));
        }
    }

    fn force_tracks_refresh(&mut self) {
        if let Some(session) = self.session.as_mut() {
            session.tracks_key.clear();
        }
        if let Some(app) = self.app.upgrade() {
            self.refresh_tracks(&app);
        }
    }

    /// Pistas de audio y subtítulos del archivo (incluidos los externos agregados).
    fn refresh_tracks(&mut self, app: &AppWindow) {
        let tracks = self.player.tracks();
        let key = format!("{tracks:?}");
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if key == session.tracks_key {
            return;
        }
        session.tracks_key = key;
        let item = |t: &rustream_player::Track, n: usize| TrackItem {
            id: t.id as i32,
            label: track_label(t, n).into(),
            selected: t.selected,
        };
        let audio: Vec<TrackItem> = tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .enumerate()
            .map(|(n, t)| item(t, n + 1))
            .collect();
        let subs: Vec<TrackItem> = tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Subtitle)
            .enumerate()
            .map(|(n, t)| item(t, n + 1))
            .collect();
        let state = app.global::<PlayerState>();
        state.set_subs_off(!subs.iter().any(|s| s.selected));
        state.set_audio_tracks(ModelRc::new(VecModel::from(audio)));
        state.set_sub_tracks(ModelRc::new(VecModel::from(subs)));
    }

    /// Subtítulos de los addons y siguiente episodio, desde el modelo del core.
    fn refresh_core_data(&mut self, app: &AppWindow) {
        let data = with_model(|model| {
            let mut subs: Vec<(String, String)> = model
                .player
                .subtitles
                .iter()
                .filter_map(|list| match &list.content {
                    Some(Loadable::Ready(subs)) => Some(subs),
                    _ => None,
                })
                .flatten()
                .map(|s| (s.lang.clone(), s.url.to_string()))
                .collect();
            subs.sort_by_key(|(lang, _)| (language_rank(lang), language_name(lang)));
            let next = model.player.next_video.as_ref().map(|video| {
                let name = if video.title.trim().is_empty() {
                    String::new()
                } else {
                    format!(" · {}", video.title)
                };
                match &video.series_info {
                    Some(info) => format!("T{} E{}{name}", info.season, info.episode),
                    None => name.trim_start_matches(" · ").to_string(),
                }
            });
            (subs, next)
        });
        let Some((subs, next)) = data else { return };
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let state = app.global::<PlayerState>();

        let key = subs.iter().map(|(_, url)| url.as_str()).collect::<String>();
        if key != session.subs_key {
            session.subs_key = key;
            // Numerar dentro de cada idioma: "Español 1", "Español 2"…
            let mut counts = std::collections::HashMap::<String, usize>::new();
            let items: Vec<SubItem> = subs
                .iter()
                .map(|(lang, url)| {
                    let name = language_name(lang);
                    let n = counts.entry(name.clone()).or_default();
                    *n += 1;
                    SubItem {
                        url: url.as_str().into(),
                        label: format!("{name} {n}").into(),
                    }
                })
                .collect();
            state.set_addon_subs(ModelRc::new(VecModel::from(items)));
        }

        let next_key = next.clone().unwrap_or_default();
        if next_key != session.next_key {
            session.next_key = next_key;
            state.set_has_next(next.is_some());
            state.set_next_label(next.unwrap_or_default().into());
        }
    }

    fn add_addon_subtitle(&mut self, url: &str, label: &SharedString) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.added_subs.insert(url.to_string()) {
            let _ = self.player.add_subtitle(url, label, "");
        } else if let Some(track) = self
            .player
            .tracks()
            .into_iter()
            .find(|t| t.external.as_deref() == Some(url))
        {
            let _ = self.player.select_subtitle(Some(track.id));
        }
        self.force_tracks_refresh();
    }
}

fn episode_label(context: &PlayContext) -> Option<String> {
    // Los ids de episodio de Cinemeta son "tt0903747:1:2".
    let mut parts = context.video_id.rsplitn(3, ':');
    let episode: u32 = parts.next()?.parse().ok()?;
    let season: u32 = parts.next()?.parse().ok()?;
    Some(format!("Temporada {season} · Episodio {episode}"))
}

fn track_label(track: &rustream_player::Track, n: usize) -> String {
    let mut parts = vec![];
    if let Some(lang) = &track.lang {
        parts.push(language_name(lang));
    }
    if let Some(title) = &track.title {
        if !parts.iter().any(|p| p.eq_ignore_ascii_case(title)) {
            parts.push(title.clone());
        }
    }
    if parts.is_empty() {
        parts.push(format!("Pista {n}"));
    }
    if let Some(codec) = &track.codec {
        parts.push(codec.to_uppercase());
    }
    parts.join(" · ")
}

fn language_rank(lang: &str) -> usize {
    PREFERRED_SUBS
        .iter()
        .position(|p| p.eq_ignore_ascii_case(lang))
        .map_or(PREFERRED_SUBS.len(), |i| i / 2)
}

/// Nombre en español de los códigos de idioma más comunes (ISO 639-1 y 639-2).
pub fn language_name(code: &str) -> String {
    let name = match code.to_ascii_lowercase().as_str() {
        "spa" | "es" | "spn" | "es-419" => "Español",
        "eng" | "en" => "Inglés",
        "por" | "pt" => "Portugués",
        "pob" | "pt-br" => "Portugués (Brasil)",
        "fre" | "fra" | "fr" => "Francés",
        "ger" | "deu" | "de" => "Alemán",
        "ita" | "it" => "Italiano",
        "jpn" | "ja" => "Japonés",
        "kor" | "ko" => "Coreano",
        "chi" | "zho" | "zh" => "Chino",
        "rus" | "ru" => "Ruso",
        "ara" | "ar" => "Árabe",
        "dut" | "nld" | "nl" => "Neerlandés",
        "pol" | "pl" => "Polaco",
        "tur" | "tr" => "Turco",
        "swe" | "sv" => "Sueco",
        "heb" | "he" => "Hebreo",
        "hin" | "hi" => "Hindi",
        "ukr" | "uk" => "Ucraniano",
        "cat" | "ca" => "Catalán",
        "rum" | "ron" | "ro" => "Rumano",
        "gre" | "ell" | "el" => "Griego",
        "und" | "" => "Sin idioma",
        _ => return code.to_string(),
    };
    name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages() {
        assert_eq!(language_name("spa"), "Español");
        assert_eq!(language_name("EN"), "Inglés");
        assert_eq!(language_name("xyz"), "xyz");
        assert!(language_rank("spa") < language_rank("eng"));
        assert!(language_rank("eng") < language_rank("fre"));
    }

    #[test]
    fn episode_labels() {
        let context = |video: &str| PlayContext {
            kind: "series".into(),
            meta_id: "tt0903747".into(),
            video_id: video.into(),
            meta_request: None,
        };
        assert_eq!(
            episode_label(&context("tt0903747:1:2")).as_deref(),
            Some("Temporada 1 · Episodio 2")
        );
        assert_eq!(episode_label(&context("tt0133093")), None);
    }
}

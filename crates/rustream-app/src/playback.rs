//! Sesión de reproducción: une mpv con el modelo `Player` de stremio-core.
//!
//! - Al reproducir, abre la fuente en el core (progreso en la biblioteca, subtítulos de los
//!   addons, siguiente episodio) y en mpv.
//! - Cuatro veces por segundo actualiza los controles; una vez por segundo avisa al core el
//!   tiempo, la pausa y el fin, y refresca las pistas y los subtítulos disponibles.
//! - Si el título ya se había empezado, retoma desde donde quedó.
//! - Los torrents se reproducen a través del servidor local (`rustream-server`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rustream_env::model::actions;
use rustream_env::stremio_core::models::common::Loadable;
use rustream_env::stremio_core::models::player::Selected;
use rustream_env::stremio_core::runtime::msg::{Action, ActionCtx, ActionPlayer};
use rustream_env::stremio_core::runtime::RuntimeAction;
use rustream_env::stremio_core::types::addon::ResourcePath;
use rustream_env::stremio_core::types::player::VideoParams;
use rustream_env::stremio_core::types::resource::{Stream, StreamSource as CoreSource};
use rustream_player::{Player, TrackKind};
use rustream_server::Server;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};

use crate::bridge::{self, PlayContext, PlayItem};
use crate::i18n::{tr, tr_error, trf};

#[path = "playback_cast.rs"]
mod cast_ui;
#[path = "playback_extras.rs"]
mod extras;
pub use extras::skip_ranges;
#[path = "playback_tools.rs"]
mod tools;
use crate::settings::{limit_bytes, Settings, SUBTITLES_OFF, SUB_BACKGROUNDS, SUB_COLORS};
use crate::title_prefs::{self, AudioChoice};
use crate::{AppWindow, Episode, PlayerState, SubLanguage, SubOption, TrackItem};

const DEVICE: &str = "rustream";
/// Un `.torrent` más grande que esto no lo es (los de temporadas enteras no llegan a 5 MB).
const MAX_TORRENT_FILE: u64 = 20 * 1024 * 1024;
/// Idiomas de subtítulos que se prefieren si nunca se eligió uno (claves de `LANGUAGES`): el de
/// la interfaz primero.
fn default_sub_languages() -> [&'static str; 2] {
    match crate::i18n::current() {
        crate::i18n::Language::Spanish => ["Spanish", "English"],
        crate::i18n::Language::English => ["English", "Spanish"],
    }
}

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
    settings: Rc<RefCell<Settings>>,
    /// Cuánto se suben los subtítulos (en % de la altura) mientras se ven los controles.
    sub_lift: i64,
    /// Si los controles del reproductor están a la vista.
    controls_visible: bool,
    /// URL que se le pasó a mpv (para enviarla a un Chromecast).
    current_url: Option<String>,
    /// Transmisión a un Chromecast en curso.
    cast: Option<cast_ui::CastState>,
    /// Chromecast encontrados en la red y si se está buscando.
    cast_devices: Vec<crate::cast::Device>,
    cast_searching: bool,
    /// El volumen cambió y todavía no se guardó.
    volume_changed: bool,
    /// Lo que se movió la rueda sin llegar a un 1 % de volumen.
    wheel: f64,
    /// Pantalla encendida, teclas multimedia, miniaturas y ventana flotante.
    extras: extras::Extras,
}

/// Un subtítulo que ofrece un addon (por ejemplo, OpenSubtitles).
#[derive(Clone, PartialEq)]
struct AddonSub {
    language: String,
    label: String,
    addon: String,
    url: String,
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
    next_key: String,
    added_subs: HashSet<String>,
    /// Subtítulos de los addons para este video.
    addon_subs: Vec<AddonSub>,
    /// Si en esta reproducción ya se eligió un subtítulo a mano.
    subtitles_chosen: bool,
    /// Si ya se intentó cargar solo el subtítulo del idioma preferido.
    auto_sub_done: bool,
    /// Si ya se eligió la pista de audio que se había elegido para este título.
    audio_done: bool,
    /// Retraso de los subtítulos en segundos (vale solo para este video).
    sub_delay: f64,
    /// Opciones de subtítulos en el orden del menú (idioma preferido primero).
    sub_options: Vec<SubOption>,
    /// Idiomas de subtítulos en el orden del menú.
    sub_languages: Vec<String>,
    /// Subtítulo de un addon que se está descargando, y desde cuándo.
    sub_loading: Option<(String, Instant)>,
    /// Último idioma elegido en esta reproducción (se sigue mostrando al apagar los subtítulos).
    last_sub_language: Option<String>,
    /// Cuántos ciclos (de 250 ms) le quedan al aviso en pantalla.
    toast_ticks: u32,
    /// Si es un torrent: infoHash y archivo.
    torrent: Option<(String, Option<usize>)>,
    /// Si es un torrent ya descargado, que se lee del disco sin pasar por el servidor.
    on_disk: bool,
    hints: FileHints,
    /// Si mpv ya empezó a abrir la fuente (dejó de estar inactivo).
    opened: bool,
    /// Si ya se mostró un error de apertura.
    failed: bool,
    /// Enlace magnet, si es un torrent de un addon.
    magnet: Option<String>,
    /// Si ya se marcó como visto al pasar el porcentaje de Ajustes.
    marked_watched: bool,
    /// Capítulos, retraso del audio y cuenta para el siguiente episodio.
    extras: extras::VideoExtras,
}

impl Session {
    fn new(
        context: PlayContext,
        core: bool,
        pending_seek: Option<f64>,
        torrent: Option<(String, Option<usize>)>,
        hints: FileHints,
    ) -> Self {
        Session {
            context,
            core,
            pending_seek,
            sent_video_params: false,
            last_paused: None,
            ended: false,
            tracks_key: String::new(),
            next_key: String::new(),
            added_subs: HashSet::new(),
            addon_subs: vec![],
            subtitles_chosen: false,
            auto_sub_done: false,
            audio_done: false,
            sub_delay: 0.0,
            sub_options: vec![],
            sub_languages: vec![],
            sub_loading: None,
            last_sub_language: None,
            toast_ticks: 0,
            torrent,
            on_disk: false,
            hints,
            opened: false,
            failed: false,
            magnet: None,
            marked_watched: false,
            extras: Default::default(),
        }
    }
}

fn with<R>(f: impl FnOnce(&mut Playback) -> R) -> Option<R> {
    PLAYBACK.with(|cell| cell.borrow_mut().as_mut().map(f))
}

/// Conecta los controles del reproductor y arranca la actualización periódica.
pub fn init(
    app: &AppWindow,
    player: Player,
    server: Option<Server>,
    settings: Rc<RefCell<Settings>>,
) -> slint::Timer {
    let state = app.global::<PlayerState>();
    {
        let settings = settings.borrow();
        let _ = player.set_subtitle_scale(settings.subtitle_scale);
        state.set_sub_scale(settings.subtitle_scale as f32);
        state.set_sub_pos(settings.subtitle_position as i32);
        let _ = player.set_volume(settings.volume);
        let _ = player.set_night_mode(settings.night_mode);
        state.set_night_mode(settings.night_mode);
    }
    PLAYBACK.with(|cell| {
        *cell.borrow_mut() = Some(Playback {
            app: app.as_weak(),
            player,
            server,
            session: None,
            ticks: 0,
            settings,
            sub_lift: 0,
            controls_visible: false,
            current_url: None,
            cast: None,
            cast_devices: Vec::new(),
            cast_searching: false,
            volume_changed: false,
            wheel: 0.0,
            extras: Default::default(),
        })
    });
    with(|p| {
        p.apply_sub_pos();
        p.apply_sub_style();
    });

    state.on_stop(stop);
    state.on_toggle_play(|| {
        with(|p| {
            if p.cast_toggle_play() {
                return;
            }
            let _ = p.player.toggle_pause();
        });
    });
    state.on_seek(|fraction| {
        with(|p| {
            if p.cast_seek(None, Some(f64::from(fraction))) {
                return;
            }
            let status = p.player.status();
            if status.duration > 0.0 {
                let time = f64::from(fraction) * status.duration;
                let _ = p.player.seek_to(time);
                // La barra queda donde se soltó hasta que mpv informe la posición nueva.
                if let Some(app) = p.app.upgrade() {
                    app.global::<PlayerState>().set_position(fraction);
                }
                p.report_seek(time, status.duration);
            }
        });
    });
    state.on_skip(|seconds| {
        with(|p| {
            if p.cast_seek(Some(f64::from(seconds)), None) {
                return;
            }
            let status = p.player.status();
            let _ = p.player.seek_by(f64::from(seconds));
            if status.duration > 0.0 {
                let time = (status.position + f64::from(seconds)).clamp(0.0, status.duration);
                p.report_seek(time, status.duration);
            }
        });
    });
    state.on_set_volume(|volume| {
        with(|p| p.set_volume(f64::from(volume)));
    });
    state.on_change_volume(|step| {
        with(|p| p.change_volume(f64::from(step)));
    });
    state.on_wheel_volume(|pixels| {
        #[cfg(target_os = "macos")]
        let pixels = if crate::macos::natural_scrolling() {
            -pixels
        } else {
            pixels
        };
        with(|p| p.wheel_volume(f64::from(pixels)));
    });
    state.on_toggle_night_mode(|| {
        with(|p| {
            let on = {
                let mut settings = p.settings.borrow_mut();
                settings.night_mode = !settings.night_mode;
                let _ = settings.save();
                settings.night_mode
            };
            p.apply_night_mode();
            p.notify(
                if on {
                    tr("Night mode on")
                } else {
                    tr("Night mode off")
                }
                .to_string(),
            );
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
            if let Some(session) = &p.session {
                let speed = (f64::from(speed) * 100.0).round() / 100.0;
                title_prefs::edit(&session.context.meta_id, |prefs| {
                    prefs.speed = (speed != 1.0).then_some(speed);
                });
            }
        });
    });
    state.on_select_audio(|id| {
        with(|p| {
            let _ = p.player.select_audio(i64::from(id));
            p.remember_audio(i64::from(id));
            p.force_tracks_refresh();
        });
    });
    state.on_step_subtitle(|step| {
        with(|p| p.step_subtitle(step, false));
    });
    state.on_step_sub_language(|step| {
        with(|p| p.step_sub_language(step));
    });
    state.on_choose_sub_language(|language| {
        with(|p| p.choose_sub_language(&language));
    });
    state.on_toggle_subtitles(|| {
        with(|p| p.toggle_subtitles(false));
    });
    state.on_cycle_subtitle(|| {
        with(|p| p.step_subtitle(1, true));
    });
    state.on_toggle_subtitles_key(|| {
        with(|p| p.toggle_subtitles(true));
    });
    state.on_reset_sub_style(|| {
        with(|p| p.reset_subtitle_style());
    });
    state.on_change_sub_delay(|step| {
        with(|p| p.set_sub_delay(None, f64::from(step)));
    });
    state.on_reset_sub_delay(|| {
        with(|p| p.set_sub_delay(Some(0.0), 0.0));
    });
    state.on_change_sub_scale(|step| {
        with(|p| {
            let scale = {
                let mut settings = p.settings.borrow_mut();
                let scale = ((settings.subtitle_scale + f64::from(step)) * 10.0).round() / 10.0;
                settings.subtitle_scale = scale.clamp(0.5, 2.5);
                let _ = settings.save();
                settings.subtitle_scale
            };
            let _ = p.player.set_subtitle_scale(scale);
            if let Some(app) = p.app.upgrade() {
                app.global::<PlayerState>().set_sub_scale(scale as f32);
            }
        });
    });
    state.on_change_sub_pos(|step| {
        with(|p| {
            let position = {
                let mut settings = p.settings.borrow_mut();
                settings.subtitle_position =
                    (settings.subtitle_position + i64::from(step)).clamp(40, 100);
                let _ = settings.save();
                settings.subtitle_position
            };
            p.apply_sub_pos();
            if let Some(app) = p.app.upgrade() {
                app.global::<PlayerState>().set_sub_pos(position as i32);
            }
        });
    });
    state.on_step_sub_color(|step| {
        with(|p| {
            {
                let mut settings = p.settings.borrow_mut();
                let keys: Vec<&str> = SUB_COLORS.iter().map(|(key, ..)| *key).collect();
                settings.subtitle_color = cycle(&keys, &settings.subtitle_color, step).to_string();
                let _ = settings.save();
            }
            p.apply_sub_style();
        });
    });
    state.on_step_sub_background(|step| {
        with(|p| {
            {
                let mut settings = p.settings.borrow_mut();
                let keys: Vec<&str> = SUB_BACKGROUNDS.iter().map(|(key, _)| *key).collect();
                settings.subtitle_background =
                    cycle(&keys, &settings.subtitle_background, step).to_string();
                let _ = settings.save();
            }
            p.apply_sub_style();
        });
    });
    state.on_controls_changed(|visible| {
        with(|p| {
            p.controls_visible = visible;
            p.update_sub_lift();
            // `mouse-cursor: none` de la interfaz solo se aplica cuando el mouse se mueve: si el
            // temporizador oculta los controles con el mouse quieto, el cursor queda a la vista.
            // El temporizador de la interfaz puede disparar después de cerrar el reproductor:
            // sin video abierto el cursor queda siempre a la vista.
            if let Some(app) = p.app.upgrade() {
                set_cursor_visible(app.window(), visible || p.session.is_none());
            }
        });
    });
    state.on_next(next);
    cast_ui::connect(&state);
    tools::connect(&state);
    extras::connect(&state);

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

/// Vuelve a aplicar los ajustes del reproductor (después de cambiarlos en Ajustes): tamaño,
/// altura, color y fondo de los subtítulos e idiomas preferidos.
pub fn settings_changed() {
    with(|p| {
        let (scale, position) = {
            let settings = p.settings.borrow();
            (settings.subtitle_scale, settings.subtitle_position)
        };
        let _ = p.player.set_subtitle_scale(scale);
        if let Some(app) = p.app.upgrade() {
            let state = app.global::<PlayerState>();
            state.set_sub_scale(scale as f32);
            state.set_sub_pos(position as i32);
        }
        p.apply_sub_pos();
        p.apply_sub_style();
        p.apply_subtitle_language(false);
        p.apply_fill();
        p.apply_night_mode();
        p.apply_limits();
    });
}

/// Un archivo que se soltó sobre la ventana y no es un video: si hay algo reproduciéndose, se
/// carga como subtítulos.
pub fn add_subtitle_file(path: &std::path::Path) {
    with(|p| {
        if p.session.is_some() {
            p.add_subtitle_file(path);
        }
    });
}

/// Los idiomas que se ofrecen en Ajustes (claves en inglés, sin "No language").
pub fn language_keys() -> Vec<&'static str> {
    LANGUAGES
        .iter()
        .map(|(key, _)| *key)
        .filter(|key| *key != "No language")
        .collect()
}

/// La clave en inglés de un idioma guardado (también acepta los nombres en español de antes).
pub fn saved_language_key(saved: &str) -> Option<&'static str> {
    language_key(saved)
}

/// Reproduce la fuente `index` del detalle abierto.
pub fn play(index: i32) {
    if let Some((item, context)) = bridge::play_item(index) {
        start(item, context);
    }
}

/// Reproduce una URL suelta (solo para pruebas: `RUSTREAM_PAGE=2`). `{server}/` se reemplaza
/// por la dirección del servidor de torrents (por ejemplo `{server}/{infoHash}/5`).
pub fn play_url(url: &str) {
    with(|p| {
        let server = p.server.as_ref().map(|s| s.url().to_string());
        let url = &match &server {
            Some(server) => url.replace("{server}/", server),
            None => url.to_string(),
        };
        p.stop_cast();
        // Una sesión sin core: así el menú CC ve los subtítulos que mpv carga solo (por
        // ejemplo, un .srt al lado del archivo) y se muestra el estado del torrent.
        let torrent = server
            .as_deref()
            .and_then(|server| url.strip_prefix(server))
            .and_then(|path| {
                let mut parts = path.split(['/', '?']);
                let hash = parts.next().filter(|h| h.len() == 40)?;
                let file = parts.next().and_then(|f| f.parse().ok());
                Some((hash.to_ascii_lowercase(), file))
            });
        let context = PlayContext {
            kind: String::new(),
            meta_id: String::new(),
            video_id: String::new(),
            meta_request: None,
        };
        p.session = Some(Session::new(
            context,
            false,
            None,
            torrent,
            FileHints::default(),
        ));
        p.current_url = Some(url.to_string());
        p.player.set_active(true);
        p.apply_subtitle_language(true);
        let _ = p.player.set_subtitle_delay(0.0);
        p.apply_speed();
        let error = p.player.load(url).err().map(|e| tr_error(&e));
        p.show(error);
    });
}

/// Lee un archivo `.torrent` y lo deja listo para reproducir por el servidor local.
pub fn read_torrent_file(path: &std::path::Path) -> Result<crate::open_link::Link, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_TORRENT_FILE {
        return Err(tr("this isn't a valid .torrent file").into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let added = with(|p| p.server.as_ref().map(|s| s.add_torrent_file(&bytes))).flatten();
    let (hash, name) = added
        .ok_or(tr("the torrent server isn't running"))?
        .map_err(|e| tr_error(&e))?;
    Ok(crate::open_link::Link::Torrent {
        hash,
        trackers: vec![],
        name,
    })
}

/// Muestra el reproductor con un error, sin nada para reproducir.
pub fn show_error(error: String) {
    with(|p| {
        p.stop_cast();
        p.session = None;
        let _ = p.player.stop();
        p.player.set_active(true);
        p.show(Some(error));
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
/// URL que arma stremio-core: `/{infoHash}/{fileIdx}?tr=...&f=...`. Uno que ya se descargó a mano
/// se lee del disco: el servidor lo revisaría entero antes de empezar y lo volvería a compartir.
fn stream_url(stream: &Stream, server: Option<&str>) -> Result<String, String> {
    let local = torrent_of(stream).and_then(|(hash, file)| crate::preload::local_file(&hash, file));
    if let Some(path) = local {
        return Ok(path.to_string_lossy().into_owned());
    }
    match &stream.source {
        CoreSource::Url { url } => Ok(url.to_string()),
        CoreSource::YouTube { yt_id } => Ok(format!("https://www.youtube.com/watch?v={yt_id}")),
        CoreSource::Torrent {
            info_hash,
            file_idx,
            announce,
            file_must_include,
        } => {
            let server = server.ok_or(tr("the torrent server isn't running"))?;
            let mut url = url::Url::parse(server).map_err(|e| e.to_string())?;
            url.path_segments_mut()
                .map_err(|_| tr("invalid server URL"))?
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
        _ => Err(tr("unsupported stream type").into()),
    }
}

/// "12 peers · 2.4 MB/s · 3 %"
fn torrent_info(status: &rustream_server::TorrentStatus) -> String {
    if status.file_length == 0 {
        return tr("Looking for the torrent…").into();
    }
    let speed = status.download_speed / 1_000_000.0;
    let peers = match status.peers {
        1 => "1 peer".to_string(),
        n => format!("{n} peers"),
    };
    format!(
        "{peers} · {} MB/s · {} %",
        crate::i18n::decimal(format!("{speed:.1}")),
        (status.file_progress * 100.0).floor()
    )
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Cuánto se bajó de un archivo de un torrent: lo que dice el servidor si el torrent sigue
/// abierto (y se anota) o, si no, lo último que se anotó.
pub fn torrent_progress(hash: &str, file: Option<usize>) -> Option<f32> {
    // `try_borrow`: el detalle se puede rearmar mientras playback está en uso.
    let live = PLAYBACK.with(|cell| {
        let p = cell.try_borrow().ok()?;
        p.as_ref()?.server.as_ref()?.status(hash, file)
    });
    match live {
        Some(status) if status.file_length > 0 => {
            crate::downloads::record(hash, file, status.file_progress);
            crate::downloads::get(hash, file).or(Some(status.file_progress as f32))
        }
        _ => crate::downloads::get(hash, file),
    }
}

/// Usa el servidor de torrents, si está andando.
pub fn with_server<T>(f: impl FnOnce(&Server) -> T) -> Option<T> {
    PLAYBACK.with(|cell| {
        let p = cell.try_borrow().ok()?;
        p.as_ref()?.server.as_ref().map(f)
    })
}

/// Lo que se está reproduciendo: `None` si nada, `Some(None)` si no es un torrent y, si lo es, su
/// clave (ver `downloads::key`).
pub fn playing() -> Option<Option<String>> {
    PLAYBACK.with(|cell| {
        let p = cell.try_borrow().ok()?;
        let session = p.as_ref()?.session.as_ref().filter(|s| !s.failed)?;
        let torrent = session.torrent.as_ref();
        Some(torrent.map(|(hash, file)| crate::downloads::key(hash, *file)))
    })
}

/// La clave de un torrent de una fuente (infoHash en hexadecimal y archivo).
pub fn torrent_of(stream: &Stream) -> Option<(String, Option<usize>)> {
    match &stream.source {
        CoreSource::Torrent {
            info_hash,
            file_idx,
            ..
        } => Some((hex(info_hash), file_idx.map(usize::from))),
        _ => None,
    }
}

/// Reproduce una fuente guardada (por ejemplo, la última de un título de Seguir viendo).
pub(crate) fn play_saved(item: PlayItem, context: PlayContext) {
    start(item, context);
}

fn start(item: PlayItem, context: PlayContext) {
    let server = with(|p| p.server.as_ref().map(|s| s.url().to_string())).flatten();
    let url = stream_url(&item.stream, server.as_deref());
    let torrent = torrent_of(&item.stream);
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
    let magnet = tools::magnet(&item.stream);
    let core = item.request.is_some();
    let pending_seek = if core {
        resume_position(&context)
    } else {
        None
    };
    if core {
        // Desde acá lo muestra el core en "Seguir viendo", con su progreso.
        crate::preload::leave_continue_watching(&context.meta_id, Some(&context.video_id));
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
        let mut session = Session::new(context, core, pending_seek, torrent, hints);
        session.magnet = magnet;
        session.on_disk = session.torrent.is_some() && cast_ui::local_file(&url).is_some();
        p.session = Some(session);
        p.stop_cast();
        p.current_url = Some(url.clone());
        p.player.set_active(true);
        p.apply_subtitle_language(true);
        let _ = p.player.set_subtitle_delay(0.0);
        p.apply_speed();
        let error = p.player.load(&url).err().map(|e| tr_error(&e));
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
            .then_some(state.time_offset as f64 / 1000.0)
    })
    .flatten()
}

/// La acción que marca como visto el video que se está reproduciendo, si no lo está ya. Un
/// episodio se marca en el modelo Player (así "Seguir viendo" pasa al siguiente); una película,
/// en la biblioteca.
fn watched_action(
    context: &PlayContext,
) -> Option<RuntimeAction<rustream_env::DesktopEnv, rustream_env::model::DesktopModel>> {
    with_model(|model| {
        let player = &model.player;
        if context.kind == "series" {
            if player
                .watched
                .as_ref()
                .is_some_and(|w| w.get_video(&context.video_id))
            {
                return None;
            }
            let video = player
                .meta_item
                .as_ref()
                .and_then(|m| match &m.content {
                    Some(Loadable::Ready(meta)) => Some(meta),
                    _ => None,
                })?
                .videos
                .iter()
                .find(|v| v.id == context.video_id)?
                .clone();
            return Some(actions::player(ActionPlayer::MarkVideoAsWatched(
                video, true,
            )));
        }
        let item = model.ctx.library.items.get(&context.meta_id);
        if item.is_some_and(|i| i.state.times_watched > 0) {
            return None;
        }
        let action = match item {
            Some(_) => ActionCtx::LibraryItemMarkAsWatched {
                id: context.meta_id.clone(),
                is_watched: true,
            },
            None => {
                let meta = player.meta_item.as_ref().and_then(|m| match &m.content {
                    Some(Loadable::Ready(meta)) => Some(meta),
                    _ => None,
                })?;
                ActionCtx::MetaItemMarkAsWatched {
                    meta_item: meta.preview.clone(),
                    is_watched: true,
                }
            }
        };
        Some(RuntimeAction {
            field: None,
            action: Action::Ctx(action),
        })
    })
    .flatten()
}

fn with_model<R>(f: impl FnOnce(&rustream_env::model::DesktopModel) -> R) -> Option<R> {
    let runtime = bridge::with(|b| b.runtime().clone())?;
    let model = runtime.model().ok()?;
    Some(f(&model))
}

/// Carpeta que usa el servidor de torrents (si arrancó).
pub fn torrent_cache_dir() -> Option<std::path::PathBuf> {
    with(|p| p.server.as_ref().map(|s| s.cache_dir().to_path_buf())).flatten()
}

/// Terminó de mover o borrar lo que quedó en la carpeta anterior de la caché: no hay que repetirlo.
pub fn old_cache_done() {
    with(|p| {
        let mut settings = p.settings.borrow_mut();
        settings.old_cache = None;
        let _ = settings.save();
    });
    crate::preload::moved();
    crate::downloads::moved();
    bridge::schedule_refresh();
}

/// Libera la caché de torrents (menos lo que se está reproduciendo). `done` recibe los bytes
/// liberados, en otro hilo. Devuelve `false` si el servidor no está andando.
pub fn clear_torrent_cache(done: impl FnOnce(u64) + Send + 'static) -> bool {
    with(|p| match &p.server {
        Some(server) => {
            server.clear_cache(done);
            true
        }
        None => false,
    })
    .unwrap_or(false)
}

/// Al cerrar la app: si algo se estaba reproduciendo, guarda el progreso.
pub fn shutdown() {
    stop();
    if let Some(server) = with(|p| p.server.take()).flatten() {
        server.stop();
    }
}

fn set_cursor_visible(window: &slint::Window, visible: bool) {
    use slint::winit_030::WinitWindowAccessor;
    window.with_winit_window(|w| w.set_cursor_visible(visible));
}

fn stop() {
    crate::downloads::flush();
    if let Some(app) = with(|p| p.app.upgrade()).flatten() {
        extras::leave_mini(&app);
    }
    let had_session = with(|p| {
        p.stop_cast();
        p.stop_extras();
        p.save_volume();
        p.current_url = None;
        let _ = p.player.stop();
        p.player.set_active(false);
        if let Some(app) = p.app.upgrade() {
            app.window().set_fullscreen(false);
            set_cursor_visible(app.window(), true);
        }
        p.session.take().is_some_and(|s| s.core)
    })
    .unwrap_or(false);
    if had_session {
        bridge::dispatch(actions::unload_player());
    }
}

/// La fuente del mismo addon con la que sigue el próximo episodio (ver `next_source.rs`).
/// `playing` es el idioma del audio que suena.
fn next_stream(
    model: &rustream_env::model::DesktopModel,
    playing: Option<&'static str>,
) -> Option<Stream> {
    let current = &model.player.selected.as_ref()?.stream;
    let episode = model.player.next_video.as_ref()?.series_info.as_ref();
    let Some(Loadable::Ready(streams)) = &model.player.next_streams.as_ref()?.content else {
        return None;
    };
    let playable: Vec<Stream> = streams
        .iter()
        .filter(|s| is_playable(&s.source))
        .cloned()
        .collect();
    let episode = episode.map(|i| (i.season, i.episode));
    crate::next_source::pick(current, &playable, playing, episode).cloned()
}

/// Pasa al siguiente episodio: si hay una fuente como la que se está viendo, la reproduce; si no,
/// abre el episodio en el detalle para elegir una.
fn next() {
    let Some(context) = with(|p| p.session.as_ref().map(|s| s.context.clone())).flatten() else {
        return;
    };
    let playing = with(|p| p.playing_language()).flatten();
    let next = with_model(|model| {
        let video = model.player.next_video.clone()?;
        let stream = next_stream(model, playing);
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
    match stream {
        Some(stream) => {
            bridge::dispatch(actions::unload_player());
            let context = PlayContext {
                video_id: video.id.clone(),
                ..context
            };
            start(PlayItem { stream, request }, context);
        }
        None => {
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
    fn show(&mut self, error: Option<String>) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let state = app.global::<PlayerState>();
        state.set_error(
            error
                .map(|e| trf("Couldn't play: {}", &[&e]))
                .unwrap_or_default()
                .into(),
        );
        state.set_position(0.0);
        state.set_time_label("".into());
        state.set_ended(false);
        state.set_has_next(false);
        state.set_next_label("".into());
        state.set_toast("".into());
        state.set_cast_warning("".into());
        state.set_audio_tracks(ModelRc::default());
        state.set_sub_languages(ModelRc::default());
        state.set_sub_variant("".into());
        state.set_sub_variant_position("".into());
        state.set_sub_loading(false);
        state.set_sub_language("".into());
        state.set_subs_off(true);
        state.set_sub_delay(0.0);
        state.set_sub_delay_label(delay_label(0.0).into());
        let episode = self
            .session
            .as_ref()
            .and_then(|s| episode_label(&s.context))
            .unwrap_or_default();
        state.set_episode(episode.into());
        self.reset_extras(&state);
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
        if self.ticks.is_multiple_of(4) {
            // Por si cambió el tamaño de la ventana con los controles a la vista.
            self.update_sub_lift();
            self.save_volume();
        }
        let state = app.global::<PlayerState>();
        // También cambia con el botón verde de la ventana, así que se lee de la ventana.
        state.set_fullscreen(app.window().is_fullscreen());
        if self.cast.is_some() {
            self.cast_tick(&app);
            self.tick_extras(&app, None);
            return;
        }
        let status = self.player.status();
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

        let every_second = self.ticks.is_multiple_of(4);
        let Some(session) = self.session.as_mut() else {
            state.set_torrent_info("".into());
            return;
        };

        // Estado del torrent, para mostrarlo mientras carga.
        let torrent = session.torrent.as_ref().filter(|_| !session.on_disk);
        let torrent_status =
            torrent.and_then(|(hash, file)| self.server.as_ref()?.status(hash, *file));
        if let (Some((hash, file)), Some(status)) = (torrent, &torrent_status) {
            if every_second {
                crate::downloads::record(hash, *file, status.file_progress);
                // Una descarga detenida que se terminó de bajar al mirarla.
                if status.file_progress >= 1.0 && crate::preload::is_stopped(hash, *file) {
                    let path = self
                        .server
                        .as_ref()
                        .and_then(|s| s.complete_file(hash, *file));
                    if let Some(path) = path {
                        crate::preload::finished(hash, *file, &path);
                    }
                }
            }
        }
        if every_second || self.ticks == 1 {
            let info = match (torrent, &torrent_status) {
                (Some(_), Some(status)) => torrent_info(status),
                // Todavía buscando los datos del torrent (DHT y trackers).
                (Some(_), None) => tr("Looking for peers…").to_string(),
                _ => String::new(),
            };
            state.set_torrent_info(info.into());
            tools::show_stats(&state, session, torrent_status.as_ref());
        }

        // mpv vuelve a quedar inactivo si no pudo abrir la fuente: mostrar el error en lugar de
        // "Cargando…" para siempre.
        // Si falla enseguida (un archivo dañado), nunca se lo ve abierto: lo dice el evento de mpv.
        let load_error = self.player.take_load_error();
        if load_error.is_none() && !status.idle {
            session.opened = true;
        } else if (load_error.is_some() || session.opened) && !session.failed && !status.eof {
            session.failed = true;
            let torrent = session.torrent.as_ref().filter(|_| !session.on_disk);
            let message = match (torrent, &torrent_status) {
                (None, _) if load_error.is_some() => {
                    let reason = load_error.map_or(String::new(), |e| tr_error(&e));
                    state.set_error(trf("Couldn't play: {}", &[&reason]).into());
                    return;
                }
                (Some(_), None) => {
                    tr("Couldn't play: no peers were found for this torrent. Try another stream (with more seeders).")
                }
                (Some(_), Some(_)) => {
                    tr("Couldn't play: the torrent didn't send data in time. Try again or try another stream.")
                }
                _ => tr("Couldn't play: the stream couldn't be opened."),
            };
            state.set_error(message.into());
        }

        // Retomar donde quedó, apenas se conoce la duración.
        if status.duration > 0.0 {
            if let Some(seconds) = session.pending_seek.take() {
                let _ = self.player.seek_to(seconds);
                state.set_toast(trf("Resuming from {}", &[&crate::format_time(seconds)]).into());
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
        self.tick_extras(&app, Some(&status));
        let Some(session) = self.session.as_mut() else {
            return;
        };

        let core = session.core;
        if every_second {
            if core && status.duration > 0.0 && !status.eof && !status.paused {
                bridge::dispatch(actions::player(ActionPlayer::TimeChanged {
                    time: (status.position * 1000.0) as u64,
                    duration: (status.duration * 1000.0) as u64,
                    device: DEVICE.into(),
                }));
            }
            // Visto al pasar el porcentaje de Ajustes (por los créditos), aunque se haya adelantado.
            let percent = self.settings.borrow().watched_percent as f64;
            if let Some(session) = self
                .session
                .as_mut()
                .filter(|s| s.core && !s.marked_watched)
            {
                if status.duration > 0.0 && status.position / status.duration * 100.0 >= percent {
                    session.marked_watched = true;
                    if let Some(action) = watched_action(&session.context) {
                        bridge::dispatch(action);
                    }
                }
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

    /// Pistas de audio y subtítulos: los del archivo más los de los addons.
    fn refresh_tracks(&mut self, app: &AppWindow) {
        let mut tracks = self.player.tracks();
        let preferred = self.preferred_language();
        let Some(session) = self.session.as_mut() else {
            return;
        };
        // La pista de audio elegida antes para este título (mpv solo sabe elegir por idioma).
        if !session.audio_done && tracks.iter().any(|t| t.kind == TrackKind::Audio) {
            session.audio_done = true;
            let choice = title_prefs::get(&session.context.meta_id).audio;
            if let Some(id) = choice.and_then(|choice| pick_audio(&tracks, &choice)) {
                let _ = self.player.select_audio(id);
                tracks = self.player.tracks();
            }
        }
        // El subtítulo que se estaba descargando ya está (o no llegó en 20 s).
        if let Some((url, since)) = &session.sub_loading {
            let arrived = tracks
                .iter()
                .any(|t| t.external.as_deref() == Some(url.as_str()));
            if arrived || since.elapsed() > SUB_LOADING_TIMEOUT {
                if !arrived {
                    let state = app.global::<PlayerState>();
                    state.set_toast(tr("Couldn't load the subtitle").into());
                    session.toast_ticks = 12;
                }
                session.sub_loading = None;
                session.tracks_key.clear();
            }
        }
        let key = format!(
            "{tracks:?}{}",
            session
                .addon_subs
                .iter()
                .map(|s| s.url.as_str())
                .collect::<String>()
        );
        if key == session.tracks_key {
            return;
        }
        session.tracks_key = key;

        let audio: Vec<TrackItem> = tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .enumerate()
            .map(|(n, t)| {
                let flag = track_flag(t);
                TrackItem {
                    id: t.id as i32,
                    label: track_label(t, n + 1).into(),
                    selected: t.selected,
                    has_flag: flag.is_some(),
                    flag: flag.unwrap_or_default(),
                }
            })
            .collect();

        let options = subtitle_options(&tracks, &session.addon_subs);
        let mut languages: Vec<SubLanguage> = vec![];
        for option in &options {
            match languages.iter_mut().find(|l| l.name == option.language) {
                Some(language) => {
                    language.count += 1;
                    language.selected |= option.selected;
                }
                None => languages.push(SubLanguage {
                    has_flag: language_flag(&option.language).is_some(),
                    flag: language_flag(&option.language).unwrap_or_default(),
                    name: option.language.clone(),
                    count: 1,
                    selected: option.selected,
                }),
            }
        }
        let rank = |name: &str| language_rank(name, preferred.as_deref());
        languages.sort_by(|a, b| {
            (rank(&a.name), a.name.as_str()).cmp(&(rank(&b.name), b.name.as_str()))
        });
        let mut options = options;
        options.sort_by_key(|o| rank(&o.language));
        let active = options
            .iter()
            .find(|o| o.selected)
            .map(|o| o.language.clone());
        session.sub_languages = languages.iter().map(|l| l.name.to_string()).collect();
        session.sub_options = options;

        let state = app.global::<PlayerState>();
        state.set_audio_tracks(ModelRc::new(VecModel::from(audio)));
        state.set_sub_languages(ModelRc::new(VecModel::from(languages)));
        show_subtitle_choice(&state, session, preferred.as_deref());

        // Si antes se eligió un idioma y el archivo no trae subtítulos en ese idioma, se
        // carga solo el primero de los addons (una vez, apenas el archivo está abierto).
        let loaded = tracks.iter().any(|t| t.kind == TrackKind::Video);
        let wanted = preferred.filter(|l| l != SUBTITLES_OFF);
        if loaded && !session.auto_sub_done && !session.subtitles_chosen {
            if let Some(wanted) = wanted {
                if active.is_some() {
                    session.auto_sub_done = true;
                } else if let Some(sub) = session
                    .addon_subs
                    .iter()
                    .find(|s| s.language == wanted)
                    .cloned()
                {
                    session.auto_sub_done = true;
                    session.added_subs.insert(sub.url.clone());
                    session.sub_loading = Some((sub.url.clone(), Instant::now()));
                    show_subtitle_choice(&state, session, Some(wanted.as_str()));
                    let code = language_codes(&sub.language).first().copied().unwrap_or("");
                    let _ = self.player.add_subtitle(&sub.url, &sub.label, code);
                }
            }
        }
    }

    /// Subtítulos de los addons y siguiente episodio, desde el modelo del core.
    fn refresh_core_data(&mut self, app: &AppWindow) {
        let data = with_model(|model| {
            let addons = &model.ctx.profile.addons;
            let mut subs: Vec<AddonSub> = vec![];
            for list in &model.player.subtitles {
                let Some(Loadable::Ready(items)) = &list.content else {
                    continue;
                };
                let addon = addons
                    .iter()
                    .find(|a| a.transport_url == list.request.base)
                    .map(|a| a.manifest.name.clone())
                    .unwrap_or_else(|| "Addon".into());
                for item in items {
                    subs.push(AddonSub {
                        language: language_name(&item.lang),
                        label: String::new(),
                        addon: addon.clone(),
                        url: item.url.to_string(),
                    });
                }
            }
            let next = model.player.next_video.as_ref().map(|video| {
                let name = if video.title.trim().is_empty() {
                    String::new()
                } else {
                    format!(" · {}", video.title)
                };
                match &video.series_info {
                    Some(info) => trf("S{} E{}", &[&info.season, &info.episode]) + &name,
                    None => name.trim_start_matches(" · ").to_string(),
                }
            });
            (subs, next)
        });
        let Some((mut subs, next)) = data else { return };
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let state = app.global::<PlayerState>();

        // Numerar dentro de cada idioma: "Subtítulo 1", "Subtítulo 2"…
        let mut counts = HashMap::<String, usize>::new();
        for sub in &mut subs {
            let n = counts.entry(sub.language.clone()).or_default();
            *n += 1;
            sub.label = trf("Subtitle {}", &[&n]);
        }
        if subs != session.addon_subs {
            session.addon_subs = subs;
            self.refresh_tracks(app);
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };

        let next_key = next.clone().unwrap_or_default();
        if next_key != session.next_key {
            session.next_key = next_key;
            state.set_has_next(next.is_some());
            state.set_next_label(next.unwrap_or_default().into());
        }
    }

    /// Volumen de 0 a 1 (hasta 1,3): el del Chromecast, si se está transmitiendo.
    fn set_volume(&mut self, volume: f64) {
        if let Some(cast) = &self.cast {
            cast.session
                .send(crate::cast::Command::Volume(volume.min(1.0)));
        } else {
            let volume = (volume * 100.0).round().clamp(0.0, 130.0);
            let _ = self.player.set_volume(volume);
            self.settings.borrow_mut().volume = volume;
            self.volume_changed = true;
        }
        if let Some(app) = self.app.upgrade() {
            let state = app.global::<PlayerState>();
            state.set_volume(volume as f32);
            state.set_muted(false);
        }
    }

    /// Sube o baja el volumen (teclas y rueda del mouse), con aviso en pantalla.
    fn change_volume(&mut self, step: f64) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let max = if self.cast.is_some() { 1.0 } else { 1.3 };
        let current = f64::from(app.global::<PlayerState>().get_volume());
        let volume = (((current + step) * 100.0).round() / 100.0).clamp(0.0, max);
        self.set_volume(volume);
        self.notify(trf("Volume: {} %", &[&(volume * 100.0).round()]));
    }

    /// Volumen con la rueda: un paso de la rueda (60 px) es un 5 %. Un trackpad manda muchos
    /// movimientos chicos, así que se juntan hasta llegar a un 1 %.
    fn wheel_volume(&mut self, pixels: f64) {
        if self.wheel * pixels < 0.0 {
            self.wheel = 0.0;
        }
        self.wheel += pixels / 12.0;
        let percent = self.wheel.trunc();
        if percent != 0.0 {
            self.wheel -= percent;
            self.change_volume(percent / 100.0);
        }
    }

    /// Guarda el volumen si cambió (no en cada paso de la rueda).
    fn save_volume(&mut self) {
        if std::mem::take(&mut self.volume_changed) {
            let _ = self.settings.borrow().save();
        }
    }

    fn apply_night_mode(&self) {
        let on = self.settings.borrow().night_mode;
        let _ = self.player.set_night_mode(on);
        if let Some(app) = self.app.upgrade() {
            app.global::<PlayerState>().set_night_mode(on);
            app.set_night_mode(on);
        }
    }

    /// Límites de velocidad de los torrents: se aplican en el momento.
    fn apply_limits(&self) {
        if let Some(server) = &self.server {
            let settings = self.settings.borrow();
            server.set_limits(
                limit_bytes(settings.download_limit),
                limit_bytes(settings.upload_limit),
            );
        }
    }

    /// Velocidad con la que se venía viendo este título (un enlace pegado, siempre normal).
    fn apply_speed(&self) {
        let id = self.session.as_ref().map(|s| s.context.meta_id.as_str());
        let speed = id.and_then(|id| title_prefs::get(id).speed);
        let _ = self.player.set_speed(speed.unwrap_or(1.0));
    }

    /// Guarda la pista de audio elegida, para los demás episodios.
    fn remember_audio(&mut self, id: i64) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        session.audio_done = true;
        let tracks = self.player.tracks();
        let track = tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio && t.id == id);
        let choice = track
            .map(|t| AudioChoice {
                language: track_language(t).map(str::to_string),
                title: t.title.clone(),
            })
            .filter(|c| c.language.is_some() || c.title.is_some());
        if choice.is_some() {
            title_prefs::edit(&session.context.meta_id, |prefs| prefs.audio = choice);
        }
    }

    /// El idioma de subtítulos preferido, como se muestra (o [`SUBTITLES_OFF`]): el elegido para
    /// este título o, si no, el de Ajustes.
    fn preferred_language(&self) -> Option<String> {
        let title = self
            .session
            .as_ref()
            .and_then(|s| title_prefs::get(&s.context.meta_id).subtitles);
        let saved = title.or_else(|| self.settings.borrow().subtitle_language.clone())?;
        Some(if saved == SUBTITLES_OFF {
            saved
        } else {
            display_language(&saved)
        })
    }

    /// Guarda el idioma de subtítulos elegido y lo usa para los próximos videos. Se guarda en
    /// inglés, así no depende del idioma de la interfaz.
    fn remember_subtitle_language(&mut self, language: &str) {
        if let Some(session) = self.session.as_mut() {
            session.subtitles_chosen = true;
        }
        if language.is_empty() {
            return;
        }
        let language = language_key(language).unwrap_or(language);
        if let Some(session) = &self.session {
            title_prefs::edit(&session.context.meta_id, |prefs| {
                prefs.subtitles = Some(language.to_string());
            });
        }
        {
            let mut settings = self.settings.borrow_mut();
            if settings.subtitle_language.as_deref() == Some(language) {
                return;
            }
            settings.subtitle_language = Some(language.to_string());
            let _ = settings.save();
        }
        self.apply_subtitle_language(false);
    }

    /// Le dice a mpv qué subtítulos del archivo elegir solo, según el idioma preferido. Con
    /// `starting` (antes de abrir un video) también prende o apaga la elección automática; durante
    /// la reproducción no se toca `sid`, porque mpv volvería a elegir y pisaría lo que se eligió.
    fn apply_subtitle_language(&self, starting: bool) {
        let preferred = self.preferred_language();
        let off = preferred.as_deref() == Some(SUBTITLES_OFF);
        let names: Vec<&str> = match preferred.as_deref() {
            Some(name) if !off => vec![name],
            _ => default_sub_languages().to_vec(),
        };
        let codes: Vec<&str> = names.iter().flat_map(|n| language_codes(n)).collect();
        // Audio: el idioma elegido para este título, el de Ajustes o, si no hay, el que el archivo
        // marca por defecto.
        let title = self
            .session
            .as_ref()
            .and_then(|s| title_prefs::get(&s.context.meta_id).audio?.language)
            .map(|language| language_codes(base_language(&language)))
            .filter(|codes| !codes.is_empty());
        let audio = title.unwrap_or_else(|| {
            self.settings
                .borrow()
                .audio_language
                .as_deref()
                .map(language_codes)
                .unwrap_or_default()
        });
        let _ = self
            .player
            .set_preferred_languages(&audio.join(","), &codes.join(","));
        if starting {
            let _ = self.player.set_auto_subtitles(!off);
        }
    }

    /// Cambia el retraso de los subtítulos: a `value` o sumándole `step`.
    fn set_sub_delay(&mut self, value: Option<f64>, step: f64) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let delay = value.unwrap_or(session.sub_delay + step);
        session.sub_delay = ((delay * 10.0).round() / 10.0).clamp(-60.0, 60.0);
        let _ = self.player.set_subtitle_delay(session.sub_delay);
        if let Some(app) = self.app.upgrade() {
            let state = app.global::<PlayerState>();
            let label = delay_label(session.sub_delay);
            state.set_sub_delay(session.sub_delay as f32);
            state.set_sub_delay_label(label.as_str().into());
            state.set_toast(trf("Subtitle delay: {}", &[&label]).into());
            session.toast_ticks = 8;
        }
    }

    /// Elige la opción `index` del menú de subtítulos (en el orden de `sub_options`).
    fn choose_subtitle(&mut self, index: usize, toast: bool) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(option) = session.sub_options.get(index).cloned() else {
            return;
        };
        session.last_sub_language = Some(option.language.to_string());
        if option.track_id >= 0 {
            session.sub_loading = None;
            let _ = self
                .player
                .select_subtitle(Some(i64::from(option.track_id)));
        } else {
            session.sub_loading = Some((option.url.to_string(), Instant::now()));
            self.add_addon_subtitle(&option.url, &option.label, &option.language);
        }
        self.remember_subtitle_language(&option.language);
        self.force_tracks_refresh();
        if toast {
            self.toast_subtitle();
        }
    }

    /// Pasa al subtítulo anterior o siguiente del mismo idioma (da la vuelta).
    fn step_subtitle(&mut self, step: i32, toast: bool) {
        let preferred = self.preferred_language();
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let Some(language) = shown_language(session, preferred.as_deref()) else {
            return;
        };
        let indices: Vec<usize> = session
            .sub_options
            .iter()
            .enumerate()
            .filter(|(_, o)| o.language == language.as_str())
            .map(|(i, _)| i)
            .collect();
        let position = current_subtitle(session).and_then(|c| indices.iter().position(|i| *i == c));
        let next = match position {
            Some(p) => (p as i32 + step).rem_euclid(indices.len() as i32) as usize,
            None => 0,
        };
        if let Some(index) = indices.get(next).copied() {
            self.choose_subtitle(index, toast);
        }
    }

    /// Pasa al idioma anterior o siguiente y elige su primer subtítulo.
    fn step_sub_language(&mut self, step: i32) {
        let preferred = self.preferred_language();
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let count = session.sub_languages.len() as i32;
        if count == 0 {
            return;
        }
        let shown = shown_language(session, preferred.as_deref());
        let position = shown.and_then(|l| session.sub_languages.iter().position(|n| *n == l));
        let next = match position {
            Some(p) => (p as i32 + step).rem_euclid(count) as usize,
            None => 0,
        };
        let language = session.sub_languages[next].clone();
        self.choose_sub_language(&language);
    }

    /// Elige el primer subtítulo de un idioma (si no es ya el idioma activo).
    fn choose_sub_language(&mut self, language: &str) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let current = current_subtitle(session).map(|i| session.sub_options[i].language.clone());
        if current.as_deref() == Some(language) {
            return;
        }
        if let Some(index) = session
            .sub_options
            .iter()
            .position(|o| o.language == language)
        {
            self.choose_subtitle(index, false);
        }
    }

    /// Prende (con el idioma que se muestra) o apaga los subtítulos.
    fn toggle_subtitles(&mut self, toast: bool) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if current_subtitle(session).is_some() {
            session.sub_loading = None;
            let _ = self.player.select_subtitle(None);
            self.remember_subtitle_language(SUBTITLES_OFF);
            self.force_tracks_refresh();
            if toast {
                self.toast_subtitle();
            }
        } else {
            self.step_subtitle(0, toast);
        }
    }

    /// Aviso en pantalla con el subtítulo elegido (para los atajos de teclado).
    fn toast_subtitle(&mut self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let state = app.global::<PlayerState>();
        let text = if state.get_subs_off() {
            tr("Subtitles off").to_string()
        } else {
            trf(
                "Subtitles: {} · {} ({})",
                &[
                    &state.get_sub_language(),
                    &state.get_sub_variant(),
                    &state.get_sub_variant_position(),
                ],
            )
        };
        state.set_toast(text.into());
        session.toast_ticks = 10;
    }

    /// Altura de los subtítulos: la elegida, más arriba mientras se ven los controles (si no,
    /// la barra de abajo los tapa).
    fn apply_sub_pos(&self) {
        let position = self.settings.borrow().subtitle_position;
        let _ = self
            .player
            .set_subtitle_position((position - self.sub_lift).max(0));
    }

    /// Recalcula cuánto subir los subtítulos según la altura de la ventana: la barra de
    /// controles ocupa unos 110 px desde abajo.
    fn update_sub_lift(&mut self) {
        let lift = match self.app.upgrade() {
            Some(app) if self.controls_visible => {
                let window = app.window();
                let height = window.size().height as f32 / window.scale_factor();
                if height > 0.0 {
                    (110.0 / height * 100.0).ceil() as i64
                } else {
                    0
                }
            }
            _ => 0,
        };
        // Si el usuario ya los subió por encima de la barra, no hace falta moverlos.
        let position = self.settings.borrow().subtitle_position;
        let lift = lift.min((position - (100 - lift)).max(0));
        if lift != self.sub_lift {
            self.sub_lift = lift;
            self.apply_sub_pos();
        }
    }

    /// Color y fondo de los subtítulos, desde los ajustes.
    fn apply_sub_style(&self) {
        let settings = self.settings.borrow();
        let (hex, color_name) = settings.sub_color();
        let (background, background_name) = settings.sub_background();
        let _ = self.player.set_subtitle_style(hex, background);
        if let Some(app) = self.app.upgrade() {
            let state = app.global::<PlayerState>();
            state.set_sub_color(color_name.into());
            state.set_sub_background(background_name.into());
            state.set_sub_style_default(
                settings.subtitle_color == SUB_COLORS[0].0
                    && settings.subtitle_background == SUB_BACKGROUNDS[0].0,
            );
        }
    }

    /// Vuelve tamaño, altura, color, fondo y retraso de los subtítulos a los valores normales.
    fn reset_subtitle_style(&mut self) {
        {
            let mut settings = self.settings.borrow_mut();
            settings.subtitle_scale = 1.0;
            settings.subtitle_position = 100;
            settings.subtitle_color = SUB_COLORS[0].0.to_string();
            settings.subtitle_background = SUB_BACKGROUNDS[0].0.to_string();
            let _ = settings.save();
        }
        let _ = self.player.set_subtitle_scale(1.0);
        self.apply_sub_pos();
        self.apply_sub_style();
        if let Some(app) = self.app.upgrade() {
            let state = app.global::<PlayerState>();
            state.set_sub_scale(1.0);
            state.set_sub_pos(100);
        }
        if let Some(session) = self.session.as_mut() {
            session.sub_delay = 0.0;
            let _ = self.player.set_subtitle_delay(0.0);
            if let Some(app) = self.app.upgrade() {
                let state = app.global::<PlayerState>();
                state.set_sub_delay(0.0);
                state.set_sub_delay_label(delay_label(0.0).as_str().into());
            }
        }
    }

    fn add_addon_subtitle(&mut self, url: &str, label: &SharedString, language: &str) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.added_subs.insert(url.to_string()) {
            let code = language_codes(language).first().copied().unwrap_or("");
            let _ = self.player.add_subtitle(url, label, code);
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

/// El elemento que está `step` lugares después de `current` (da la vuelta).
fn cycle<'a>(values: &[&'a str], current: &str, step: i32) -> &'a str {
    let len = values.len() as i32;
    let index = values.iter().position(|v| *v == current).unwrap_or(0) as i32;
    values[(index + step).rem_euclid(len) as usize]
}

fn episode_label(context: &PlayContext) -> Option<String> {
    // Los ids de episodio de Cinemeta son "tt0903747:1:2".
    let mut parts = context.video_id.rsplitn(3, ':');
    let episode: u32 = parts.next()?.parse().ok()?;
    let season: u32 = parts.next()?.parse().ok()?;
    Some(trf("Season {} · Episode {}", &[&season, &episode]))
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
        parts.push(trf("Track {}", &[&n]));
    }
    if let Some(codec) = &track.codec {
        parts.push(codec.to_uppercase());
    }
    parts.join(" · ")
}

/// "Spanish (Latin America)" → "Spanish".
fn base_language(language: &str) -> &str {
    language.split(" (").next().unwrap_or(language)
}

/// La pista que más se parece a la elegida antes para el mismo título: mismo idioma y nombre;
/// si no, el mismo idioma; si no, otra variante de ese idioma.
fn pick_audio(tracks: &[rustream_player::Track], choice: &AudioChoice) -> Option<i64> {
    let audio = || tracks.iter().filter(|t| t.kind == TrackKind::Audio);
    let same_title = |t: &&rustream_player::Track| t.title == choice.title;
    let Some(wanted) = choice.language.as_deref() else {
        return audio()
            .find(|t| choice.title.is_some() && same_title(t))
            .map(|t| t.id);
    };
    let exact = |t: &&rustream_player::Track| track_language(t) == Some(wanted);
    audio()
        .find(|t| exact(t) && same_title(t))
        .or_else(|| audio().find(exact))
        .or_else(|| {
            audio().find(|t| {
                track_language(t).is_some_and(|l| base_language(l) == base_language(wanted))
            })
        })
        .map(|t| t.id)
}

/// La bandera de una pista de audio, por su idioma.
fn track_flag(track: &rustream_player::Track) -> Option<slint::Image> {
    track_language(track).and_then(crate::flags::of_language)
}

/// El idioma de una pista de audio (una clave de [`LANGUAGES`]). En español y portugués el título
/// dice si es latino o de Brasil ("Latin American", "Brazilian").
fn track_language(track: &rustream_player::Track) -> Option<&'static str> {
    let code = track.lang.as_deref()?.to_ascii_lowercase();
    let key = LANGUAGES
        .iter()
        .find(|(_, codes)| codes.contains(&code.as_str()))?
        .0;
    let title = track.title.as_deref().unwrap_or_default().to_lowercase();
    Some(match key {
        "Spanish"
            if title.contains("latin") || matches!(code.as_str(), "es-419" | "es-mx" | "ea") =>
        {
            "Spanish (Latin America)"
        }
        "Portuguese" if title.contains("brazil") || title.contains("brasil") => {
            "Portuguese (Brazil)"
        }
        key => key,
    })
}

/// La bandera de un idioma tal como se muestra ("Español").
fn language_flag(name: &str) -> Option<slint::Image> {
    language_key(name).and_then(crate::flags::of_language)
}

/// Cuánto se espera a que se descargue un subtítulo de un addon.
const SUB_LOADING_TIMEOUT: Duration = Duration::from_secs(20);

/// El subtítulo que muestra el menú: el que se está descargando o, si no, el activo.
fn current_subtitle(session: &Session) -> Option<usize> {
    if let Some((url, _)) = &session.sub_loading {
        if let Some(i) = session
            .sub_options
            .iter()
            .position(|o| o.url == url.as_str())
        {
            return Some(i);
        }
    }
    session.sub_options.iter().position(|o| o.selected)
}

/// El idioma que muestra el menú: el del subtítulo actual o, con los subtítulos apagados, el
/// último elegido, el preferido (si este video los tiene) o el primero.
fn shown_language(session: &Session, preferred: Option<&str>) -> Option<String> {
    if let Some(i) = current_subtitle(session) {
        return Some(session.sub_options[i].language.to_string());
    }
    let find = |name: &str| session.sub_languages.iter().find(|l| *l == name);
    session
        .last_sub_language
        .as_deref()
        .and_then(find)
        .or_else(|| preferred.and_then(find))
        .or_else(|| session.sub_languages.first())
        .cloned()
}

/// Pasa al menú el idioma y el subtítulo que se muestran ("Subtítulo 3", "3 / 19").
fn show_subtitle_choice(state: &PlayerState, session: &Session, preferred: Option<&str>) {
    let current = current_subtitle(session);
    let language = shown_language(session, preferred).unwrap_or_default();
    let same: Vec<usize> = session
        .sub_options
        .iter()
        .enumerate()
        .filter(|(_, o)| o.language == language.as_str())
        .map(|(i, _)| i)
        .collect();
    state.set_subs_off(current.is_none());
    state.set_sub_loading(session.sub_loading.is_some());
    state.set_sub_language(language.as_str().into());
    state.set_sub_language_count(same.len() as i32);
    match current.and_then(|c| session.sub_options.get(c).map(|o| (c, o))) {
        Some((index, option)) => {
            let position = same.iter().position(|i| *i == index).map_or(0, |p| p + 1);
            state.set_sub_variant(option.label.clone());
            state.set_sub_variant_detail(option.detail.clone());
            state.set_sub_variant_position(format!("{position} / {}", same.len()).into());
        }
        None => {
            state.set_sub_variant(tr("Off").into());
            state.set_sub_variant_detail(SharedString::new());
            state.set_sub_variant_position(SharedString::new());
        }
    }
}

/// Las opciones de subtítulos: pistas del archivo y subtítulos de los addons (uno cargado en
/// mpv aparece una sola vez, con su pista).
fn subtitle_options(tracks: &[rustream_player::Track], addon_subs: &[AddonSub]) -> Vec<SubOption> {
    let mut options = vec![];
    let subs = tracks.iter().filter(|t| t.kind == TrackKind::Subtitle);
    for (n, track) in subs.enumerate() {
        let from_addon = track
            .external
            .as_deref()
            .is_some_and(|url| addon_subs.iter().any(|s| s.url == url));
        if from_addon {
            continue;
        }
        let mut detail = vec![if track.external.is_some() {
            tr("External").to_string()
        } else {
            tr("From the file").to_string()
        }];
        detail.extend(track.codec.as_ref().map(|c| c.to_uppercase()));
        options.push(SubOption {
            language: track
                .lang
                .as_deref()
                .map(language_name)
                .unwrap_or_else(|| tr("No language").into())
                .into(),
            label: track
                .title
                .clone()
                .unwrap_or_else(|| trf("Track {}", &[&(n + 1)]))
                .into(),
            detail: detail.join(" · ").into(),
            track_id: track.id as i32,
            url: SharedString::new(),
            selected: track.selected,
        });
    }
    for sub in addon_subs {
        let track = tracks
            .iter()
            .find(|t| t.external.as_deref() == Some(sub.url.as_str()));
        options.push(SubOption {
            language: sub.language.as_str().into(),
            label: sub.label.as_str().into(),
            detail: sub.addon.as_str().into(),
            track_id: track.map_or(-1, |t| t.id as i32),
            url: sub.url.as_str().into(),
            selected: track.is_some_and(|t| t.selected),
        });
    }
    options
}

/// "+0,3 s", "−1,2 s" o "0 s".
fn delay_label(seconds: f64) -> String {
    if seconds.abs() < 0.05 {
        "0 s".into()
    } else {
        crate::i18n::decimal(format!("{seconds:+.1} s")).replace('-', "−")
    }
}

/// Orden de los idiomas (por el nombre que se muestra): el preferido, los de
/// [`default_sub_languages`], el resto y "No language" al final.
fn language_rank(name: &str, preferred: Option<&str>) -> usize {
    let defaults = default_sub_languages();
    if preferred == Some(name) {
        0
    } else if let Some(i) = defaults.iter().position(|l| tr(l) == name) {
        1 + i
    } else if name == tr("No language") {
        defaults.len() + 2
    } else {
        defaults.len() + 1
    }
}

/// Idiomas comunes: nombre en inglés (se traduce al mostrarlo) y sus códigos (ISO 639-1 y 639-2).
const LANGUAGES: &[(&str, &[&str])] = &[
    (
        "Spanish",
        &["spa", "es", "spn", "es-419", "es-es", "es-mx", "ea"],
    ),
    ("English", &["eng", "en", "en-us", "en-gb"]),
    ("Portuguese", &["por", "pt", "pt-pt"]),
    ("Portuguese (Brazil)", &["pob", "pt-br", "pb"]),
    ("French", &["fre", "fra", "fr"]),
    ("German", &["ger", "deu", "de"]),
    ("Italian", &["ita", "it"]),
    ("Japanese", &["jpn", "ja"]),
    ("Korean", &["kor", "ko"]),
    ("Chinese", &["chi", "zho", "zh", "ze"]),
    ("Russian", &["rus", "ru"]),
    ("Arabic", &["ara", "ar"]),
    ("Dutch", &["dut", "nld", "nl"]),
    ("Polish", &["pol", "pl"]),
    ("Turkish", &["tur", "tr"]),
    ("Swedish", &["swe", "sv"]),
    ("Norwegian", &["nor", "nob", "no", "nb"]),
    ("Danish", &["dan", "da"]),
    ("Finnish", &["fin", "fi"]),
    ("Czech", &["cze", "ces", "cs"]),
    ("Hungarian", &["hun", "hu"]),
    ("Hebrew", &["heb", "he"]),
    ("Hindi", &["hin", "hi"]),
    ("Ukrainian", &["ukr", "uk"]),
    ("Catalan", &["cat", "ca"]),
    ("Romanian", &["rum", "ron", "ro"]),
    ("Greek", &["gre", "ell", "el"]),
    ("Vietnamese", &["vie", "vi"]),
    ("Thai", &["tha", "th"]),
    ("Indonesian", &["ind", "id"]),
    ("Bulgarian", &["bul", "bg"]),
    ("Latvian", &["lav", "lv"]),
    ("Lithuanian", &["lit", "lt"]),
    ("Estonian", &["est", "et"]),
    ("Albanian", &["alb", "sqi", "sq"]),
    ("Croatian", &["hrv", "scr", "hr"]),
    ("Serbian", &["srp", "scc", "sr"]),
    ("Bosnian", &["bos", "bs"]),
    ("Slovenian", &["slv", "sl"]),
    ("Slovak", &["slo", "slk", "sk"]),
    ("Macedonian", &["mac", "mkd", "mk"]),
    ("Icelandic", &["ice", "isl", "is"]),
    ("Persian", &["per", "fas", "fa"]),
    ("Malay", &["may", "msa", "ms"]),
    ("Filipino", &["tgl", "fil", "tl"]),
    ("Bengali", &["ben", "bn"]),
    ("Tamil", &["tam", "ta"]),
    ("Telugu", &["tel", "te"]),
    ("Urdu", &["urd", "ur"]),
    ("Galician", &["glg", "gl"]),
    ("Basque", &["baq", "eus", "eu"]),
    ("Georgian", &["geo", "kat", "ka"]),
    ("Armenian", &["arm", "hye", "hy"]),
    ("No language", &["und", ""]),
];

/// Nombre de un código de idioma, en el idioma de la interfaz (o el código, si no se conoce).
pub fn language_name(code: &str) -> String {
    let code = code.to_ascii_lowercase();
    LANGUAGES
        .iter()
        .find(|(_, codes)| codes.contains(&code.as_str()))
        // Un código desconocido se muestra en mayúsculas ("XYZ").
        .map_or(code.to_uppercase(), |(name, _)| tr(name).to_string())
}

/// El nombre en inglés de un idioma (la clave de [`LANGUAGES`]), a partir del nombre que se
/// muestra o de uno guardado en otro idioma (los ajustes de antes de 0.3.0 guardaban "Español").
fn language_key(name: &str) -> Option<&'static str> {
    LANGUAGES
        .iter()
        .map(|(key, _)| *key)
        .find(|key| *key == name || tr(key) == name || crate::i18n::spanish(key) == Some(name))
}

/// Cómo se muestra un idioma guardado en los ajustes (en inglés o, antes de 0.3.0, en español).
fn display_language(saved: &str) -> String {
    language_key(saved).map_or(saved.to_string(), |key| tr(key).to_string())
}

/// La clave en inglés de un idioma dicho de cualquier forma: la clave, su nombre o un código.
pub fn any_language_key(text: &str) -> Option<&'static str> {
    let code = text.to_ascii_lowercase();
    language_key(text).or_else(|| {
        let mut languages = LANGUAGES.iter();
        let found = languages.find(|(_, codes)| !code.is_empty() && codes.contains(&code.as_str()));
        found.map(|(key, _)| *key)
    })
}

/// El código con el que un navegador nombra un idioma ("es", "pt-br"). Si no se conoce, queda como
/// está.
pub fn language_tag(text: &str) -> String {
    let codes = any_language_key(text)
        .map(language_codes)
        .unwrap_or_default();
    let short = codes.iter().find(|c| c.len() == 2 || c.contains('-'));
    short.map_or_else(|| text.to_ascii_lowercase(), |code| code.to_string())
}

/// Los códigos de un idioma, para mpv (`slang`).
fn language_codes(name: &str) -> Vec<&'static str> {
    let Some(key) = language_key(name) else {
        return vec![];
    };
    LANGUAGES
        .iter()
        .find(|(n, _)| *n == key)
        .map(|(_, codes)| codes.iter().copied().filter(|c| !c.is_empty()).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_same_audio_track() {
        let track = |id, lang: &str, title: &str| rustream_player::Track {
            id,
            kind: TrackKind::Audio,
            title: (!title.is_empty()).then(|| title.to_string()),
            lang: (!lang.is_empty()).then(|| lang.to_string()),
            codec: None,
            selected: false,
            external: None,
        };
        let choice = |language: &str, title: &str| AudioChoice {
            language: (!language.is_empty()).then(|| language.to_string()),
            title: (!title.is_empty()).then(|| title.to_string()),
        };
        let tracks = [
            track(1, "eng", ""),
            track(2, "spa", "Castellano"),
            track(3, "spa", "Latin American"),
            track(4, "eng", "Commentary"),
        ];
        let pick = |language, title| pick_audio(&tracks, &choice(language, title));
        assert_eq!(pick("Spanish (Latin America)", "Latino 5.1"), Some(3));
        assert_eq!(pick("Spanish", "Castellano"), Some(2));
        assert_eq!(pick("English", "Commentary"), Some(4));
        assert_eq!(pick("English", "Stereo"), Some(1));
        assert_eq!(pick("Japanese", ""), None);
        assert_eq!(pick("", "Commentary"), Some(4));
        // Si el episodio solo trae otra variante del idioma, sirve.
        assert_eq!(
            pick_audio(&tracks[..2], &choice("Spanish (Latin America)", "")),
            Some(2)
        );
    }

    #[test]
    fn languages() {
        assert_eq!(language_name("spa"), "Spanish");
        assert_eq!(language_name("EN"), "English");
        assert_eq!(language_name("xyz"), "XYZ");
        assert_eq!(language_name("bul"), "Bulgarian");
        assert_eq!(delay_label(0.3), "+0.3 s");
        assert_eq!(delay_label(-1.2), "−1.2 s");
        assert_eq!(delay_label(0.0), "0 s");
        assert_eq!(language_name("pob"), "Portuguese (Brazil)");
        assert!(language_codes("Spanish").contains(&"spa"));
        // Los ajustes de antes de 0.3.0 guardaban el nombre en español.
        assert!(language_codes("Español").contains(&"spa"));
        assert_eq!(display_language("Español"), "Spanish");
        assert_eq!(language_key("Inglés"), Some("English"));
        assert!(language_rank("English", None) < language_rank("Spanish", None));
        assert!(language_rank("Spanish", None) < language_rank("French", None));
        assert!(language_rank("French", None) < language_rank("No language", None));
        assert_eq!(language_rank("French", Some("French")), 0);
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
            Some("Season 1 · Episode 2")
        );
        assert_eq!(episode_label(&context("tt0133093")), None);
    }
}

//! Reproductor (paso 4): progreso guardado en la biblioteca, reanudar, subtítulos de los addons
//! y próximo episodio. Media3 reproduce en Kotlin; acá se le cuenta al modelo `Player` del core
//! lo que pasa (tiempo, pausa, fin), igual que hace `playback.rs` en el escritorio con mpv.
//! El core marca como visto (y pasa "Seguir viendo" al episodio siguiente) solo.

use rustream_env::model::actions;
use rustream_env::stremio_core::models::common::Loadable;
use rustream_env::stremio_core::models::player::{Player, Selected};
use rustream_env::stremio_core::runtime::msg::ActionPlayer;
use rustream_env::stremio_core::types::addon::{Descriptor, ResourcePath, ResourceRequest};
use rustream_env::stremio_core::types::library::LibraryBucket;
use rustream_env::stremio_core::types::player::VideoParams;
use rustream_env::stremio_core::types::resource::{Stream, StreamSource as CoreSource};
use rustream_env::DesktopEnv;

use crate::chapters::{self, SkipRange};
use crate::title_prefs::{self, AudioChoice, TitlePrefs};
use crate::{core, dispatch, invalid, lock, next_source, torrents, CoreError};

/// Nombre del dispositivo en el progreso guardado.
const DEVICE: &str = "rustreamtv";
/// Desde cuántos ms se ofrece seguir donde se dejó (como en el escritorio).
const RESUME_AFTER_MS: u64 = 30_000;
/// Cerca del final (en %) ya no se reanuda: se empieza de nuevo.
const RESUME_UNTIL_PERCENT: u64 = 95;

/// Lo que Kotlin necesita para empezar a reproducir.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PlaybackStart {
    pub url: String,
    /// Título para mostrar ("Nombre · T1E2").
    pub title: String,
    /// Desde dónde seguir, si ya se había empezado.
    pub resume_ms: Option<u64>,
}

/// Un subtítulo que ofrece un addon.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SubtitleTrack {
    pub id: String,
    /// Código de idioma como lo da el addon (normalmente ISO 639-2, "spa").
    pub lang: String,
    pub url: String,
    pub label: Option<String>,
    pub addon: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NextEpisode {
    pub video_id: String,
    pub season: u32,
    pub episode: u32,
    pub title: String,
}

/// Estado del reproductor que le importa a la pantalla.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlayerState {
    pub subtitles: Vec<SubtitleTrack>,
    /// Algún addon todavía no respondió.
    pub subtitles_loading: bool,
    /// Si hay algún addon de subtítulos instalado (si no, el menú lo avisa).
    pub has_subtitle_addon: bool,
    pub next_episode: Option<NextEpisode>,
    /// La intro y otros tramos que se pueden saltar, si el archivo trae capítulos.
    pub skips: Vec<SkipRange>,
}

/// Lo que se está reproduciendo, para mandarle el progreso al core.
#[derive(Debug, Clone)]
pub(crate) struct Playing {
    kind: String,
    meta_id: String,
    video_id: String,
    pub(crate) url: String,
    meta_request: Option<ResourceRequest>,
    /// Ya se mandaron los datos del archivo (para pedir subtítulos).
    sent_params: bool,
    /// Datos del archivo que da el addon (ayudan a encontrar subtítulos).
    hints: FileHints,
    /// Ya se pidieron los capítulos del archivo.
    chapters_asked: bool,
    pub(crate) skips: Vec<SkipRange>,
}

#[derive(Debug, Clone, Default)]
struct FileHints {
    filename: Option<String>,
    size: Option<u64>,
    hash: Option<String>,
}

/// Empieza a reproducir la fuente `index` de la ficha abierta: un link directo o un torrent
/// (por el servidor local).
#[uniffi::export]
pub fn play_stream(index: u32) -> Result<PlaybackStart, CoreError> {
    let core = core()?;
    let (playable, kind, meta_id, video_id, title) = {
        let view = lock(&core.view);
        let playable = view
            .streams
            .get(index as usize)
            .cloned()
            .ok_or_else(|| invalid("unknown stream"))?;
        let (kind, meta_id) = view
            .open
            .clone()
            .ok_or_else(|| invalid("no title is open"))?;
        let details = view.details.as_ref();
        let video_id = details
            .and_then(|d| d.video_id.clone())
            .unwrap_or_else(|| meta_id.clone());
        let title = details
            .map(|d| {
                let episode = d.episodes.iter().find(|e| e.video_id == video_id);
                match episode {
                    Some(e) => format!("{} · S{}E{}", d.name, e.season, e.episode),
                    None => d.name.clone(),
                }
            })
            .unwrap_or_default();
        (playable, kind, meta_id, video_id, title)
    };
    if torrents::oversize(&playable.stream).is_some() {
        return Err(invalid("this source doesn't fit in the free space"));
    }
    let url = torrents::stream_url(&playable.stream)?;
    let resume_ms = core
        .runtime
        .model()
        .ok()
        .and_then(|m| resume_ms(&m.ctx.library, &meta_id, &video_id));
    start(
        playable.stream,
        Some(playable.request),
        playable.meta_request,
        Playing {
            kind,
            meta_id,
            video_id,
            url: url.clone(),
            meta_request: None,
            sent_params: false,
            hints: FileHints::default(),
            chapters_asked: false,
            skips: vec![],
        },
    )?;
    Ok(PlaybackStart {
        url,
        title,
        resume_ms,
    })
}

/// Solo para pruebas (Kotlin lo usa en los builds de debug): reproduce una URL como si fuera una
/// fuente del título `kind/meta_id` (o de su episodio `video_id`), para probar el progreso y
/// "Seguir viendo" sin un addon con fuentes directas. La ficha la da el primer addon que la
/// tenga (Cinemeta).
#[uniffi::export]
pub fn play_url(
    kind: String,
    meta_id: String,
    video_id: Option<String>,
    url: String,
) -> Result<PlaybackStart, CoreError> {
    let core = core()?;
    let parsed: url::Url = url.parse().map_err(|_| invalid("the URL isn't valid"))?;
    let video_id = video_id.unwrap_or_else(|| meta_id.clone());
    let (meta_request, resume_ms) = {
        let model = core
            .runtime
            .model()
            .map_err(|_| invalid("the core is busy"))?;
        let path = ResourcePath::without_extra("meta", &kind, &meta_id);
        let request = model
            .ctx
            .profile
            .addons
            .iter()
            .find(|a| a.manifest.is_resource_supported(&path))
            .map(|a| ResourceRequest {
                base: a.transport_url.clone(),
                path: path.clone(),
            });
        (request, resume_ms(&model.ctx.library, &meta_id, &video_id))
    };
    let stream = Stream {
        source: CoreSource::Url { url: parsed },
        name: None,
        description: None,
        thumbnail: None,
        subtitles: vec![],
        behavior_hints: Default::default(),
    };
    let title = format!("{kind}/{video_id}");
    // Pedido de fuentes armado a mano: el core solo calcula el próximo episodio cuando hay uno
    // (usa su `path.id` como episodio actual). No se pide nada con él.
    let stream_request = meta_request.as_ref().map(|meta| ResourceRequest {
        base: meta.base.clone(),
        path: ResourcePath::without_extra("stream", &kind, &video_id),
    });
    start(
        stream,
        stream_request,
        meta_request,
        Playing {
            kind,
            meta_id,
            video_id,
            url: url.clone(),
            meta_request: None,
            sent_params: false,
            hints: FileHints::default(),
            chapters_asked: false,
            skips: vec![],
        },
    )?;
    Ok(PlaybackStart {
        url,
        title,
        resume_ms,
    })
}

fn start(
    stream: Stream,
    stream_request: Option<ResourceRequest>,
    meta_request: Option<ResourceRequest>,
    mut playing: Playing,
) -> Result<(), CoreError> {
    log::info!("play {}/{}", playing.kind, playing.video_id);
    // Desde acá lo muestra el core en "Seguir viendo", con su progreso.
    crate::preload::leave_continue_watching(&playing.meta_id, Some(&playing.video_id));
    let stream_hints = stream.behavior_hints.clone();
    dispatch(actions::load_player(Selected {
        stream,
        stream_request,
        meta_request: meta_request.clone(),
        subtitles_path: Some(ResourcePath::without_extra(
            "subtitles",
            &playing.kind,
            &playing.video_id,
        )),
    }))?;
    playing.meta_request = meta_request;
    let hints = &stream_hints;
    playing.hints = FileHints {
        filename: hints.filename.clone(),
        size: hints.video_size,
        hash: hints.video_hash.clone(),
    };
    let core = core()?;
    let mut view = lock(&core.view);
    view.playing = Some(playing);
    view.player = None;
    Ok(())
}

/// Media3 ya sabe la duración: se mandan los datos del archivo para que el core pida
/// subtítulos a los addons (sin esto, un addon como OpenSubtitles no recibe nada).
#[uniffi::export]
pub fn player_loaded() -> Result<(), CoreError> {
    let (url, hints) = {
        let mut view = lock(&core()?.view);
        let Some(playing) = view.playing.as_mut().filter(|p| !p.sent_params) else {
            return Ok(());
        };
        playing.sent_params = true;
        (playing.url.clone(), playing.hints.clone())
    };
    // En otro hilo: el servidor puede estar esperando al disco.
    DesktopEnv::spawn(async move {
        // El nombre que da el addon; si no, el del torrent; si no, el de la URL. La URL de un
        // torrent termina en el número de archivo, que no sirve como nombre.
        let filename = hints
            .filename
            .or_else(|| torrents::torrent_file_name(&url))
            .or_else(|| file_name(&url).filter(|n| n.parse::<u32>().is_err()));
        // Mientras tanto se pudo pasar a otro video.
        let same = core().is_ok_and(|core| {
            let view = lock(&core.view);
            view.playing.as_ref().is_some_and(|p| p.url == url)
        });
        if !same {
            return;
        }
        let sent = dispatch(actions::player(ActionPlayer::VideoParamsChanged {
            video_params: Some(VideoParams {
                hash: hints.hash,
                size: hints.size,
                filename,
                fps_milli: None,
                embedded_subtitle_signature: None,
            }),
        }));
        if let Err(e) = sent {
            log::warn!("couldn't send the video params: {e}");
        }
    });
    Ok(())
}

/// El video ya arrancó: se leen los capítulos del archivo (una vez), para poder saltar la intro.
/// No se hace antes para no pedirle otra cosa al torrent mientras carga. Llegan con el estado del
/// reproductor.
#[uniffi::export]
pub fn load_chapters() -> Result<(), CoreError> {
    let url = {
        let mut view = lock(&core()?.view);
        let Some(playing) = view.playing.as_mut().filter(|p| !p.chapters_asked) else {
            return Ok(());
        };
        playing.chapters_asked = true;
        playing.url.clone()
    };
    DesktopEnv::spawn(async move {
        let skips = match chapters::skips(&url).await {
            Ok(skips) => skips,
            Err(e) => return log::warn!("couldn't read the chapters: {e}"),
        };
        log::info!("{} parts of the video can be skipped", skips.len());
        let Ok(core) = core() else {
            return;
        };
        {
            let mut view = lock(&core.view);
            // Mientras tanto se pudo pasar a otro video.
            let Some(playing) = view.playing.as_mut().filter(|p| p.url == url) else {
                return;
            };
            playing.skips = skips;
        }
        crate::refresh();
    });
    Ok(())
}

/// Lo que se eligió antes para el título que se reproduce (o para su serie).
#[uniffi::export]
pub fn playing_prefs() -> TitlePrefs {
    playing_id()
        .map(|id| title_prefs::get(&id))
        .unwrap_or_default()
}

/// Se eligió una pista de audio: los demás episodios siguen con la misma.
#[uniffi::export]
pub fn remember_audio(choice: AudioChoice) {
    if let Some(id) = playing_id() {
        title_prefs::edit(&id, |p| p.audio = Some(choice));
    }
}

/// Se eligió un idioma de subtítulos, u "off".
#[uniffi::export]
pub fn remember_subtitles(language: String) {
    if let Some(id) = playing_id() {
        title_prefs::edit(&id, |p| p.subtitles = Some(language));
    }
}

#[uniffi::export]
pub fn remember_speed(speed: f32) {
    if let Some(id) = playing_id() {
        title_prefs::edit(&id, |p| p.speed = (speed != 1.0).then_some(speed));
    }
}

fn playing_id() -> Option<String> {
    let view = lock(&core().ok()?.view);
    view.playing.as_ref().map(|p| p.meta_id.clone())
}

/// Progreso de la reproducción, cada segundo mientras se reproduce.
#[uniffi::export]
pub fn player_time(time_ms: u64, duration_ms: u64) -> Result<(), CoreError> {
    if !is_playing()? || duration_ms == 0 {
        return Ok(());
    }
    dispatch(actions::player(ActionPlayer::TimeChanged {
        time: time_ms,
        duration: duration_ms,
        device: DEVICE.into(),
    }))
}

/// El usuario adelantó o atrasó.
#[uniffi::export]
pub fn player_seek(time_ms: u64, duration_ms: u64) -> Result<(), CoreError> {
    if !is_playing()? || duration_ms == 0 {
        return Ok(());
    }
    dispatch(actions::player(ActionPlayer::Seek {
        time: time_ms,
        duration: duration_ms,
        device: DEVICE.into(),
    }))
}

#[uniffi::export]
pub fn player_paused(paused: bool) -> Result<(), CoreError> {
    if !is_playing()? {
        return Ok(());
    }
    dispatch(actions::player(ActionPlayer::PausedChanged { paused }))
}

#[uniffi::export]
pub fn player_ended() -> Result<(), CoreError> {
    if !is_playing()? {
        return Ok(());
    }
    log::info!("playback ended");
    dispatch(actions::player(ActionPlayer::Ended))
}

/// Se cerró el reproductor: el core guarda el progreso y descarga el modelo.
#[uniffi::export]
pub fn stop_playback() -> Result<(), CoreError> {
    let core = core()?;
    let was_playing = {
        let mut view = lock(&core.view);
        view.player = None;
        view.playing.take().is_some()
    };
    crate::downloads::flush();
    if was_playing {
        log::info!("stop playback");
        dispatch(actions::unload_player())?;
    }
    Ok(())
}

/// La fuente del mismo addon con la que sigue el próximo episodio (ver `next_source.rs`).
fn next_stream(player: &Player, playing: Option<&'static str>) -> Option<Stream> {
    let current = &player.selected.as_ref()?.stream;
    let episode = player.next_video.as_ref()?.series_info.as_ref();
    let Some(Loadable::Ready(streams)) = &player.next_streams.as_ref()?.content else {
        return None;
    };
    let playable: Vec<Stream> = streams
        .iter()
        .filter(|s| torrents::is_playable(s) && torrents::oversize(s).is_none())
        .cloned()
        .collect();
    let episode = episode.map(|i| (i.season, i.episode));
    next_source::pick(current, &playable, playing, episode).cloned()
}

/// Pasa al próximo episodio. Si hay una fuente como la que se está viendo (misma versión y mismo
/// idioma que `audio`, la pista que suena), la reproduce y devuelve cómo empezar; si no, abre sus
/// fuentes en la ficha y devuelve `None` (Kotlin vuelve a la ficha para elegir una).
#[uniffi::export]
pub fn play_next(audio: Option<AudioChoice>) -> Result<Option<PlaybackStart>, CoreError> {
    let core = core()?;
    let playing = lock(&core.view)
        .playing
        .clone()
        .ok_or_else(|| invalid("nothing is playing"))?;
    let language = audio.and_then(|a| {
        next_source::audio_language(&a.language?, a.label.as_deref().unwrap_or_default())
    });
    let (next, stream, request, name, resume) = {
        let model = core
            .runtime
            .model()
            .map_err(|_| invalid("the core is busy"))?;
        let player = &model.player;
        let next = player
            .next_video
            .clone()
            .ok_or_else(|| invalid("there's no next episode"))?;
        let name = player
            .meta_item
            .as_ref()
            .and_then(|m| match &m.content {
                Some(Loadable::Ready(meta)) => Some(meta.preview.name.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let request = player.next_streams.as_ref().map(|l| l.request.clone());
        let resume = resume_ms(&model.ctx.library, &playing.meta_id, &next.id);
        (next, next_stream(player, language), request, name, resume)
    };
    let title = match &next.series_info {
        Some(info) => format!("{name} · S{}E{}", info.season, info.episode),
        None => name,
    };
    if let Some((stream, url)) = stream.and_then(|s| torrents::stream_url(&s).ok().map(|u| (s, u)))
    {
        start(
            stream,
            request,
            playing.meta_request.clone(),
            Playing {
                video_id: next.id.clone(),
                url: url.clone(),
                sent_params: false,
                chapters_asked: false,
                skips: vec![],
                ..playing
            },
        )?;
        return Ok(Some(PlaybackStart {
            url,
            title,
            resume_ms: resume,
        }));
    }
    // Sin fuente: se cierra el reproductor y la ficha pide las fuentes del próximo episodio.
    stop_playback()?;
    {
        let mut view = lock(&core.view);
        view.open = Some((playing.kind.clone(), playing.meta_id.clone()));
        view.streams.clear();
    }
    log::info!("open next episode {}", next.id);
    dispatch(actions::load_video_streams(
        &playing.kind,
        &playing.meta_id,
        &next.id,
    ))?;
    Ok(None)
}

fn is_playing() -> Result<bool, CoreError> {
    Ok(lock(&core()?.view).playing.is_some())
}

/// El nombre del archivo en la URL, que ayuda a los addons de subtítulos a encontrarlo.
fn file_name(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    let name = url.path_segments()?.next_back()?;
    let name = percent_decode(name);
    (!name.is_empty()).then_some(name)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(byte) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Si el video ya se había empezado (y no terminado), desde qué ms seguir. Igual que
/// `resume_position` en el escritorio.
pub(crate) fn resume_ms(library: &LibraryBucket, meta_id: &str, video_id: &str) -> Option<u64> {
    let item = library.items.get(meta_id)?;
    let state = &item.state;
    let same_video = match &state.video_id {
        Some(video) => video == video_id,
        None => video_id == meta_id,
    };
    let near_end =
        state.duration > 0 && state.time_offset * 100 >= state.duration * RESUME_UNTIL_PERCENT;
    (same_video && state.time_offset > RESUME_AFTER_MS && !near_end).then_some(state.time_offset)
}

/// Arma el estado del reproductor a partir del modelo `Player`.
pub(crate) fn player_state(
    player: &Player,
    addons: &[Descriptor],
    skips: Vec<SkipRange>,
) -> PlayerState {
    let mut subtitles = vec![];
    let mut loading = false;
    for list in &player.subtitles {
        match &list.content {
            Some(Loadable::Ready(items)) => {
                let addon = crate::state::addon_name(addons, &list.request.base);
                subtitles.extend(items.iter().map(|s| SubtitleTrack {
                    id: s.id.clone(),
                    lang: s.lang.clone(),
                    url: s.url.to_string(),
                    label: s.label.clone(),
                    addon: addon.clone(),
                }));
            }
            Some(Loadable::Loading) | None => loading = true,
            Some(Loadable::Err(_)) => {}
        }
    }
    let next_episode = player.next_video.as_ref().and_then(|video| {
        let info = video.series_info.as_ref()?;
        Some(NextEpisode {
            video_id: video.id.clone(),
            season: info.season,
            episode: info.episode,
            title: video.title.clone(),
        })
    });
    PlayerState {
        subtitles,
        subtitles_loading: loading,
        has_subtitle_addon: addons
            .iter()
            .any(|a| a.manifest.resources.iter().any(|r| r.name() == "subtitles")),
        next_episode,
        skips,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustream_env::stremio_core::types::library::LibraryItem;

    fn item(json: &str) -> LibraryItem {
        serde_json::from_str(json).expect("item de prueba")
    }

    fn bucket(items: Vec<LibraryItem>) -> LibraryBucket {
        LibraryBucket::new(None, items)
    }

    const MOVIE: &str = r#"{"_id":"tt1","name":"Película","type":"movie","removed":false,
        "temp":false,"_ctime":"2026-01-01T00:00:00Z","_mtime":"2026-01-01T00:00:00Z",
        "state":{"timeOffset":TIME,"duration":6000000,"video_id":"tt1","timeWatched":0,
        "overallTimeWatched":0,"timesWatched":0,"flaggedWatched":0}}"#;

    #[test]
    fn resumes_only_in_the_middle() {
        let at = |ms: u64| bucket(vec![item(&MOVIE.replace("TIME", &ms.to_string()))]);
        assert_eq!(resume_ms(&at(600_000), "tt1", "tt1"), Some(600_000));
        // Recién empezado o casi terminado: desde el principio.
        assert_eq!(resume_ms(&at(10_000), "tt1", "tt1"), None);
        assert_eq!(resume_ms(&at(5_800_000), "tt1", "tt1"), None);
        // Otro episodio del mismo título.
        assert_eq!(resume_ms(&at(600_000), "tt1", "tt1:1:2"), None);
        assert_eq!(resume_ms(&at(600_000), "tt2", "tt2"), None);
    }

    #[test]
    fn file_name_from_url() {
        assert_eq!(
            file_name("https://archive.org/download/x/Night%20of%20the%20Dead.mp4?a=1").as_deref(),
            Some("Night of the Dead.mp4")
        );
        assert_eq!(file_name("https://example.com/"), None);
    }

    #[test]
    fn empty_player_has_no_subtitles() {
        let state = player_state(&Player::default(), &[], vec![]);
        assert!(state.subtitles.is_empty());
        assert!(!state.subtitles_loading);
        assert!(!state.has_subtitle_addon);
        assert_eq!(state.next_episode, None);
    }
}

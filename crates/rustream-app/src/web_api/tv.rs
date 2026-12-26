//! Pasar a un Chromecast lo que se mira en el navegador, que queda como control remoto.
//!
//! La transmisión la lleva esta computadora: busca los Chromecast (Safari no sabe), guarda el
//! avance y pasa al episodio siguiente. Así sigue aunque la tablet se bloquee, y la página, al
//! volver, encuentra lo que se está viendo.

use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::future::BoxFuture;
use rustream_server::hls::{Movie, Share, Source};
use serde_json::{json, Value};

use super::{
    about_playing, download_subtitle, episode, file_subtitles, formats, lock, next_of,
    offered_subtitles, probe, problem, record, skips, Api, Entry, Report, Shared, OPEN_TIMEOUT,
};
use crate::cast::{self, Command, Device, Event, Media, Session, Status};
use crate::embedded_subs;
use crate::playback::language_tag;
use crate::settings::SUBTITLES_OFF;

const SEARCH: Duration = Duration::from_secs(6);
/// Cuenta para el episodio siguiente.
const COUNTDOWN: Duration = Duration::from_secs(10);
/// Terminado y sin nada que siga, la TV se libera.
const IDLE: Duration = Duration::from_secs(5 * 60);
/// Lo que el video espera a su subtítulo antes de empezar sin él.
const SUBTITLE_WAIT: Duration = Duration::from_secs(6);
/// Cada cuánto se guarda el avance.
const SAVE_EVERY: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Tv {
    active: Option<Active>,
    devices: Vec<Device>,
    searching: bool,
    /// Cambia con cada pedido de empezar o terminar: si uno tarda y mientras tanto hubo otro, no
    /// vale más.
    turn: u64,
    /// Por qué se cortó la última, para avisarlo en la página.
    gone: Option<String>,
}

/// Una transmisión en curso.
struct Active {
    id: u64,
    session: Session,
    share: Arc<Share>,
    /// El código de la fuente.
    item: String,
    entry: Arc<Entry>,
    media: Media,
    /// Lo que la página muestra del video: nombre, episodio, subtítulos del archivo…
    about: Value,
    /// El idioma del audio: el Chromecast reproduce la primera pista.
    audio: Option<String>,
    /// El Chromecast ya recibió este video: lo que avise es de este.
    ready: bool,
    status: Status,
    time: f64,
    duration: f64,
    error: Option<String>,
    note: Option<&'static str>,
    closed: bool,
    subtitle: Option<String>,
    subtitle_language: String,
    /// Cuándo terminó.
    over: Option<Instant>,
    /// Cuándo empieza el que sigue.
    next_at: Option<Instant>,
    /// Se está abriendo el que sigue.
    busy: bool,
}

pub(super) fn router() -> Router<Arc<Api>> {
    Router::new()
        .route("/api/cast", get(state).post(control))
        .route("/api/cast/devices", get(devices))
        .route("/api/cast/{source}", post(send))
}

fn device_id(device: &Device) -> String {
    format!("{}:{}", device.ip, device.port)
}

impl Api {
    pub(super) fn casting(&self) -> bool {
        lock(&self.tv).active.is_some()
    }

    pub(super) fn stop_tv(&self) {
        let mut tv = lock(&self.tv);
        tv.turn += 1;
        tv.active = None;
    }

    /// Corre `work` con la transmisión `id`, si sigue siendo la que está en curso.
    fn with_tv<T>(&self, id: u64, work: impl FnOnce(&mut Active) -> T) -> Option<T> {
        let mut tv = lock(&self.tv);
        tv.active.as_mut().filter(|a| a.id == id).map(work)
    }
}

impl Active {
    fn on_event(&mut self, event: Event) {
        match event {
            Event::Loading => self.ready = true,
            Event::Status(status) if self.ready => {
                if status.duration > 0.0 {
                    self.duration = status.duration;
                }
                // Al cargar o al cerrarse avisa 0: eso no es por dónde va.
                let moving = status.playing && !status.buffering;
                if !status.finished && (moving || status.time > 0.0) {
                    self.time = status.time;
                }
                if moving {
                    self.error = None;
                }
                self.status = status;
            }
            Event::Status(_) => {}
            Event::Failed(error) => self.error = Some(error),
            Event::Closed(error) => {
                self.closed = true;
                self.error = error.or(self.error.take());
            }
        }
    }

    /// Vuelve a cargar el video desde donde va (para cambiar el subtítulo).
    fn reload(&mut self) {
        // Si todavía no empezó, tampoco está en pausa.
        let play = self.status.playing || !self.ready || self.duration == 0.0;
        self.media.start = self.time;
        self.load(play);
    }

    fn load(&mut self, play: bool) {
        self.ready = false;
        let media = Box::new(self.media.clone());
        self.session.send(Command::Load { media, play });
    }

    fn json(&self) -> Value {
        let state = if self.over.is_some() {
            "over"
        } else if !self.ready || self.status.buffering || self.duration == 0.0 {
            "loading"
        } else if self.status.playing {
            "playing"
        } else {
            "paused"
        };
        let left = |at: Instant| at.saturating_duration_since(Instant::now()).as_secs_f64();
        json!({
            "source": self.item,
            "device": self.session.device.name,
            "deviceId": device_id(&self.session.device),
            "about": self.about,
            "state": state,
            "busy": self.busy,
            "time": self.time,
            "duration": self.duration,
            "volume": self.status.volume,
            "error": self.error,
            "note": self.note,
            "subtitle": self.subtitle,
            "nextIn": self.next_at.map(|at| left(at).ceil()),
        })
    }
}

/// Lo que se ve en la TV.
async fn state(State(api): Shared) -> Json<Value> {
    let tv = lock(&api.tv);
    Json(match &tv.active {
        Some(active) => active.json(),
        None => json!({"state": "gone", "error": tv.gone}),
    })
}

/// Los Chromecast encontrados hasta ahora. Cada pedido busca de nuevo, si no se está buscando.
async fn devices(State(api): Shared) -> Json<Value> {
    let mut tv = lock(&api.tv);
    if !tv.searching {
        tv.searching = true;
        let (found, done) = (Arc::downgrade(&api), Arc::downgrade(&api));
        cast::discover(
            SEARCH,
            move |device| {
                let Some(api) = found.upgrade() else { return };
                let mut tv = lock(&api.tv);
                let id = device_id(&device);
                tv.devices.retain(|known| device_id(known) != id);
                tv.devices.push(device);
                tv.devices.sort_by(|a, b| a.name.cmp(&b.name));
            },
            move |error| {
                if let Some(error) = error {
                    eprintln!("[web] {error}");
                }
                if let Some(api) = done.upgrade() {
                    lock(&api.tv).searching = false;
                }
            },
        );
    }
    let list = tv.devices.iter();
    Json(
        list.map(|d| json!({"id": device_id(d), "name": d.name}))
            .collect(),
    )
}

/// Qué mandar y a dónde.
#[derive(serde::Deserialize)]
struct Send {
    device: String,
    /// Desde dónde, en segundos. Sin esto, desde donde había quedado.
    time: Option<f64>,
    /// `addon:{código}`, `file:{número}` u `off`. Sin esto se elige por el idioma.
    subtitle: Option<String>,
    language: Option<String>,
    /// Aunque el formato probablemente no ande.
    #[serde(default)]
    force: bool,
}

async fn send(State(api): Shared, Path(id): Path<String>, Json(request): Json<Send>) -> Response {
    let device = {
        let tv = lock(&api.tv);
        let mut known = tv.devices.iter();
        known.find(|d| device_id(d) == request.device).cloned()
    };
    let Some(device) = device else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // Aparte: si la tablet se bloquea mientras abre, sigue igual.
    let work = tokio::spawn({
        let api = api.clone();
        async move { start(&api, device, id, request).await }
    });
    match work.await {
        Ok(Ok(())) => state(State(api)).await.into_response(),
        Ok(Err(Refused::Problem(name))) => problem(name),
        Ok(Err(Refused::Warnings(list))) => {
            (StatusCode::CONFLICT, Json(json!({ "warnings": list }))).into_response()
        }
        Err(_) => problem("failed"),
    }
}

enum Refused {
    Problem(&'static str),
    Warnings(Vec<&'static str>),
}

/// El nombre de archivo (dice el formato) y los códecs, como los espera [`cast::warnings`].
fn describe(entry: &Entry, movie: Option<&Movie>) -> (String, Option<String>, Option<String>) {
    let hints = &entry.stream.behavior_hints;
    let link = match &entry.source {
        Source::Link(link) => url::Url::parse(&link.url).ok(),
        _ => None,
    };
    let name = hints.filename.clone();
    let name = name.or_else(|| link.map(|url| url.path().to_string()));
    let name = name.unwrap_or_default();
    if let Some(movie) = movie {
        let codecs = movie.codecs(0);
        let mut codecs = codecs.split(',').map(|codec| match codec.get(..4) {
            Some("avc1" | "avc3") => "h264".to_string(),
            Some("hvc1" | "hev1") => "hevc".to_string(),
            _ => codec.to_string(),
        });
        let name = if name.ends_with(".webm") {
            name
        } else {
            "video.mkv".into()
        };
        return (name, codecs.next(), codecs.next());
    }
    // Lo que se puede saber por el nombre.
    let stream = &entry.stream;
    let text = [&stream.name, &stream.description].map(|t| t.as_deref().unwrap_or_default());
    let found = formats(&format!("{} {} {name}", text[0], text[1]));
    let pick = |options: &[&str]| found.iter().find(|f| options.contains(f));
    let video = pick(&["hevc", "av1"]).map(|f| f.to_string());
    (name, video, pick(&["dts", "truehd"]).map(|f| f.to_string()))
}

/// La dirección que abre el Chromecast. Un enlace común lo lee él mismo; lo demás sale de acá.
fn address(source: &Source, share: &Share, mime: &'static str) -> String {
    if let Source::Link(link) = source {
        let url = url::Url::parse(&link.url).ok();
        let here = url.is_none_or(|url| match url.host() {
            Some(url::Host::Domain(name)) => name == "localhost",
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => true,
        });
        if link.headers.is_empty() && !here {
            return link.url.clone();
        }
    }
    share.video(source, mime)
}

async fn start(api: &Arc<Api>, device: Device, id: String, request: Send) -> Result<(), Refused> {
    let turn = {
        let mut tv = lock(&api.tv);
        tv.turn += 1;
        tv.gone = None;
        tv.turn
    };
    let entry = api.entry(&id).ok_or(Refused::Problem("failed"))?;
    let movie = match probe(api, &entry).await {
        Ok(movie) => movie,
        // El navegador no puede con ese formato, pero la TV quizás sí.
        Err("format") => None,
        Err(name) => return Err(Refused::Problem(name)),
    };
    let movie = movie.as_deref();
    let (file_name, video, audio) = describe(&entry, movie);
    if !request.force {
        let (video, audio) = (video.as_deref(), audio.as_deref());
        let warnings = cast::warnings(&device.model, &file_name, video, audio);
        if !warnings.is_empty() {
            return Err(Refused::Warnings(warnings));
        }
    }
    let mut about = about_playing(api, &entry).await;
    about["subtitles"] = movie.map_or(json!([]), file_subtitles);
    about["skips"] = movie.map_or(json!([]), skips);
    about["kind"] = entry.kind.as_str().into();
    about["id"] = entry.title.as_str().into();
    about["video"] = entry.video.as_str().into();
    let (mut title, mut subtitle_text) = ("Rustream".to_string(), String::new());
    let mut image = None;
    if let Some(meta) = api.meta(&entry.kind, &entry.title).await {
        title = meta.preview.name.clone();
        image = meta.preview.poster.as_ref().map(|url| url.to_string());
        let current = meta.videos.iter().find(|v| v.id == entry.video);
        if let Some(info) = current.and_then(|v| v.series_info.as_ref()) {
            let name = current.map_or("", |v| v.title.as_str());
            subtitle_text = format!("{}×{:02} · {name}", info.season, info.episode);
            about["episode"] = current.map(episode).into();
        }
    }
    about["title"] = title.as_str().into();
    about["poster"] = image.clone().into();

    let language = request
        .language
        .or_else(|| about["subtitleLanguage"].as_str().map(str::to_string))
        .unwrap_or_else(|| SUBTITLES_OFF.into());
    let key = match request.subtitle {
        Some(key) if key == SUBTITLES_OFF => None,
        Some(key) => Some(key),
        None if language == SUBTITLES_OFF => None,
        None => choose_subtitle(api, &entry, movie, &language).await,
    };
    let resume = about["resume"].as_f64().unwrap_or(0.0);
    // Otra fuente de lo mismo que se está viendo sigue desde donde va.
    let going = {
        let tv = lock(&api.tv);
        let active = tv.active.as_ref();
        let active = active.filter(|a| a.over.is_none() && a.entry.video == entry.video);
        active.map(|a| a.time)
    };
    let at = request.time.or(going).unwrap_or(resume).max(0.0);
    let ip = cast::local_ip_for(device.ip).ok_or(Refused::Problem("failed"))?;
    let same = |a: &Active| !a.closed && device_id(&a.session.device) == device_id(&device);
    let share = {
        let tv = lock(&api.tv);
        let active = tv.active.as_ref().filter(|a| same(a));
        active.map(|a| a.share.clone())
    };
    let share = match share {
        Some(share) => share,
        None => Arc::new(api.hls.share(ip).map_err(|error| {
            eprintln!("[web] {error}");
            Refused::Problem("failed")
        })?),
    };
    let mime = cast::content_type(&file_name);
    let mut media = Media {
        url: address(&entry.source, &share, mime),
        content_type: mime.into(),
        title,
        subtitle: subtitle_text,
        image,
        start: at,
        text_track: None,
    };
    // Lo que se consigue enseguida va con el video; lo demás se agrega cuando está.
    let mut note = None;
    let mut later = false;
    if let Some(key) = &key {
        match tokio::time::timeout(SUBTITLE_WAIT, read_subtitle(api, &entry, key)).await {
            Ok(Ok(Some(text))) => media.text_track = Some(track(&share, text, &language)),
            Ok(Err(name)) => note = Some(name),
            Ok(Ok(None)) | Err(_) => later = true,
        }
    }

    let old = {
        let tv = lock(&api.tv);
        if tv.turn != turn {
            return Err(Refused::Problem("replaced"));
        }
        tv.active
            .as_ref()
            .map(|a| (a.item.clone(), a.entry.clone(), a.report("time")))
    };
    if let Some((item, entry, report)) = old.filter(|(item, ..)| *item != id) {
        if report.duration > 0.0 {
            record(api, &entry, item, report).await;
        }
        api.stop();
    }
    let (cast_id, fresh) = {
        let mut tv = lock(&api.tv);
        if tv.turn != turn {
            return Err(Refused::Problem("replaced"));
        }
        let kept = tv.active.take().filter(same);
        let fresh = kept.is_none();
        let (cast_id, session, volume) = match kept {
            Some(old) => (old.id, old.session, old.status.volume),
            None => {
                let listener = Arc::downgrade(api);
                let session = Session::start(device.clone(), media.clone(), move |event| {
                    let api: Option<Arc<Api>> = Weak::upgrade(&listener);
                    if let Some(api) = api {
                        api.with_tv(turn, |active| active.on_event(event));
                    }
                });
                (turn, session, 0.0)
            }
        };
        let mut active = Active {
            id: cast_id,
            session,
            share,
            item: id.clone(),
            entry,
            media,
            about,
            audio: movie
                .and_then(|m| m.audio.first())
                .map(|track| language_tag(&track.language)),
            ready: false,
            status: Status {
                volume,
                ..Status::default()
            },
            time: at,
            duration: 0.0,
            error: None,
            note,
            closed: false,
            subtitle: key.clone(),
            subtitle_language: language,
            over: None,
            next_at: None,
            busy: false,
        };
        if !fresh {
            active.load(true);
        }
        tv.active = Some(active);
        (cast_id, fresh)
    };
    if fresh {
        tokio::spawn(follow(api.clone(), cast_id));
    }
    if let Some(key) = key.filter(|_| later) {
        tokio::spawn(add_subtitle(api.clone(), cast_id, id, key));
    }
    Ok(())
}

// --- Subtítulos -----------------------------------------------------------------------------

fn track(share: &Share, text: String, language: &str) -> (String, String, String) {
    let url = share.subtitle(text);
    (url, language.to_string(), language.to_string())
}

/// El primero del idioma pedido: antes los del archivo, después los de los complementos.
async fn choose_subtitle(
    api: &Api,
    entry: &Entry,
    movie: Option<&Movie>,
    language: &str,
) -> Option<String> {
    let base = |tag: &str| tag.split('-').next().unwrap_or_default().to_string();
    let best = |tags: Vec<String>| {
        let exact = tags.iter().position(|tag| tag == language);
        exact.or_else(|| tags.iter().position(|tag| base(tag) == base(language)))
    };
    let own = movie.map_or(&[][..], |m| &m.subtitles[..]);
    let tags = own.iter().map(|t| match t.forced {
        true => String::new(),
        false => language_tag(&t.language),
    });
    if let Some(number) = best(tags.collect()) {
        return Some(format!("file:{number}"));
    }
    let offered = offered_subtitles(api, entry).await;
    let text = |item: &Value, name: &str| item[name].as_str().unwrap_or_default().to_string();
    let number = best(offered.iter().map(|item| text(item, "language")).collect())?;
    Some(format!("addon:{}", text(&offered[number], "id")))
}

/// El subtítulo como WebVTT. `None`: hay que esperar a que el torrent termine de bajar.
async fn read_subtitle(
    api: &Api,
    entry: &Entry,
    key: &str,
) -> Result<Option<String>, &'static str> {
    const FAILED: &str = "subtitle-failed";
    if let Some(id) = key.strip_prefix("addon:") {
        return download_subtitle(api, id).await.map(Some).ok_or(FAILED);
    }
    let number = key.strip_prefix("file:").and_then(|n| n.parse().ok());
    let number: usize = number.ok_or(FAILED)?;
    let movie = api.hls.movie(&entry.source).await.map_err(|_| FAILED)?;
    let ordinal = movie.subtitles.get(number).ok_or(FAILED)?.ordinal;
    let source = match (api.hls.local_path(&entry.source), &entry.source) {
        (Some(path), _) => embedded_subs::Source::File(path),
        (None, Source::Link(link)) if link.headers.is_empty() => {
            embedded_subs::Source::Url(link.url.clone())
        }
        (None, Source::Torrent { .. }) => return Ok(None),
        _ => return Err(FAILED),
    };
    let work = move || embedded_subs::extract(&source, ordinal);
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(text)) => Ok(Some(text)),
        error => {
            // El detalle puede traer la dirección del video.
            let kind = matches!(error, Ok(Err(embedded_subs::Error::Unavailable)));
            eprintln!("[web] subtítulo para la TV: no se pudo sacar (sin datos: {kind})");
            Err(FAILED)
        }
    }
}

/// Consigue un subtítulo y lo agrega a lo que se está viendo, si todavía se quiere.
async fn add_subtitle(api: Arc<Api>, cast: u64, item: String, key: String) {
    let wanted = |a: &Active| a.item == item && a.subtitle.as_deref() == Some(&key);
    loop {
        let entry = api.with_tv(cast, |a| wanted(a).then(|| a.entry.clone()));
        let Some(Some(entry)) = entry else { return };
        let text = read_subtitle(&api, &entry, &key).await;
        let waiting = matches!(text, Ok(None));
        api.with_tv(cast, |a| {
            if !wanted(a) {
                return;
            }
            a.note = None;
            match text {
                Ok(Some(text)) => {
                    a.media.text_track = Some(track(&a.share, text, &a.subtitle_language));
                    a.reload();
                }
                Ok(None) => a.note = Some("subtitle-wait"),
                Err(name) => {
                    a.note = Some(name);
                    a.subtitle = None;
                }
            }
        });
        if !waiting {
            return;
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

// --- Seguir lo que pasa en la TV ------------------------------------------------------------

impl Active {
    fn report(&self, event: &str) -> Report {
        Report {
            event: event.into(),
            time: self.time,
            duration: self.duration,
        }
    }
}

enum Step {
    Wait,
    Report(&'static str),
    Finished,
    Next,
    Stop,
}

/// Mientras dure la transmisión `id`: guarda el avance y, al terminar, pasa al que sigue.
async fn follow(api: Arc<Api>, id: u64) {
    let (mut playing, mut saved) = (false, Instant::now());
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let step = api.with_tv(id, |a| {
            let now = a.status.playing && !a.status.buffering;
            let step = if a.closed || a.over.is_some_and(|at| at.elapsed() > IDLE && !a.busy) {
                Step::Stop
            } else if a.next_at.is_some_and(|at| at <= Instant::now()) {
                a.next_at = None;
                Step::Next
            } else if a.over.is_some() || !a.ready || a.duration == 0.0 {
                Step::Wait
            } else if a.status.finished {
                a.over = Some(Instant::now());
                a.time = a.duration;
                Step::Finished
            } else if now != playing && !a.status.buffering {
                playing = now;
                Step::Report(if now { "play" } else { "pause" })
            } else if now && saved.elapsed() >= SAVE_EVERY {
                Step::Report("time")
            } else {
                Step::Wait
            };
            let event = match step {
                Step::Report(event) => event,
                _ => "time",
            };
            (step, a.item.clone(), a.entry.clone(), a.report(event))
        });
        let Some((step, item, entry, report)) = step else {
            return;
        };
        match step {
            Step::Wait => {}
            Step::Report(_) => {
                saved = Instant::now();
                record(&api, &entry, item, report).await;
            }
            Step::Finished => {
                playing = false;
                let end = Report {
                    event: "end".into(),
                    ..report
                };
                record(&api, &entry, item.clone(), report).await;
                record(&api, &entry, item, end).await;
                offer_next(&api, id).await;
            }
            Step::Next => {
                tokio::spawn(go_next(api.clone(), id));
            }
            Step::Stop => return finish(&api, id).await,
        }
    }
}

/// Termina la transmisión y guarda por dónde iba.
async fn finish(api: &Api, id: u64) {
    let last = {
        let mut tv = lock(&api.tv);
        let Some(active) = tv.active.take_if(|a| a.id == id) else {
            return;
        };
        tv.turn += 1;
        tv.gone = active.error.clone().filter(|_| active.closed);
        active
    };
    let report = last.report("time");
    if last.over.is_none() && report.duration > 0.0 {
        record(api, &last.entry, last.item.clone(), report).await;
    }
    api.stop();
}

async fn offer_next(api: &Arc<Api>, id: u64) {
    let Some((entry, audio, more, auto)) = api.with_tv(id, |a| {
        let auto = a.about["autoNext"].as_bool().unwrap_or(false);
        let more = !a.about["next"].is_null();
        (a.entry.clone(), a.audio.clone(), more, auto)
    }) else {
        return;
    };
    if !more {
        return finish(api, id).await;
    }
    if auto {
        let next = next_of(api, &entry, audio.as_deref()).await;
        let found = next.is_some_and(|next| !next["source"].is_null());
        api.with_tv(id, |a| {
            // Mientras tanto se pudo haber elegido otra cosa.
            if found && a.over.is_some() && !a.busy {
                a.next_at = Some(Instant::now() + COUNTDOWN);
            }
        });
    }
}

/// En una caja porque empezar uno termina, más tarde, en volver a llamar a esta.
fn go_next(api: Arc<Api>, id: u64) -> BoxFuture<'static, ()> {
    Box::pin(async move {
        let started = api.with_tv(id, |a| {
            a.next_at = None;
            if std::mem::replace(&mut a.busy, true) {
                return None;
            }
            a.note = None;
            let device = a.session.device.clone();
            let language = a.subtitle_language.clone();
            Some((device, a.entry.clone(), a.audio.clone(), language))
        });
        let Some(Some((device, entry, audio, language))) = started else {
            return;
        };
        let next =
            tokio::time::timeout(OPEN_TIMEOUT, next_of(&api, &entry, audio.as_deref())).await;
        let source = next.ok().flatten().and_then(|next| {
            let source = next["source"]["id"].as_str();
            source.map(str::to_string)
        });
        let started = match source {
            Some(source) => {
                let request = Send {
                    device: String::new(),
                    time: None,
                    subtitle: None,
                    language: Some(language),
                    force: true,
                };
                start(&api, device, source, request).await.is_ok()
            }
            None => false,
        };
        if !started {
            api.with_tv(id, |a| {
                a.busy = false;
                a.note = Some("next-failed");
            });
        }
    })
}

// --- Órdenes de la página -------------------------------------------------------------------

#[derive(serde::Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
enum Order {
    Play,
    Pause,
    Seek {
        value: f64,
    },
    Volume {
        value: f64,
    },
    Subtitle {
        value: String,
        language: String,
    },
    Next,
    /// Deja de contar para el episodio siguiente.
    Cancel,
    Stop,
}

async fn control(State(api): Shared, Json(order): Json<Order>) -> Response {
    let Some(id) = lock(&api.tv).active.as_ref().map(|a| a.id) else {
        return state(State(api)).await.into_response();
    };
    match order {
        Order::Stop => finish(&api, id).await,
        Order::Next => {
            tokio::spawn(go_next(api.clone(), id));
        }
        Order::Play => {
            api.with_tv(id, |a| a.session.send(Command::Play));
        }
        Order::Pause => {
            api.with_tv(id, |a| a.session.send(Command::Pause));
        }
        Order::Cancel => {
            api.with_tv(id, |a| a.next_at = None);
        }
        Order::Volume { value } if value.is_finite() => {
            api.with_tv(id, |a| {
                a.status.volume = value.clamp(0.0, 1.0);
                a.session.send(Command::Volume(value));
            });
        }
        Order::Seek { value } if value.is_finite() => {
            let moved = api.with_tv(id, |a| {
                if a.duration == 0.0 || a.over.is_some() {
                    return None;
                }
                a.time = value.clamp(0.0, a.duration);
                a.session.send(Command::Seek(a.time));
                Some((a.item.clone(), a.entry.clone(), a.report("seek")))
            });
            if let Some(Some((item, entry, report))) = moved {
                record(&api, &entry, item, report).await;
            }
        }
        Order::Subtitle { value, language } => {
            let item = api.with_tv(id, |a| {
                a.note = None;
                a.subtitle_language = language;
                if value == SUBTITLES_OFF {
                    a.subtitle_language = SUBTITLES_OFF.into();
                    a.subtitle = None;
                    if a.media.text_track.take().is_some() {
                        a.reload();
                    }
                    return None;
                }
                a.subtitle = Some(value.clone());
                Some(a.item.clone())
            });
            if let Some(Some(item)) = item {
                tokio::spawn(add_subtitle(api.clone(), id, item, value));
            }
        }
        _ => return StatusCode::BAD_REQUEST.into_response(),
    }
    state(State(api)).await.into_response()
}

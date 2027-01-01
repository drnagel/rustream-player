//! Lo que ve la página web: catálogos, ficha, fuentes y los videos.
//!
//! No usa la ficha ni el reproductor del núcleo, que son uno solo y los maneja la ventana: cada
//! pedido va directo a los complementos, así mirar algo en la tablet no cambia nada en la
//! computadora. La biblioteca sí es la misma.
//!
//! Las direcciones de los complementos y de las fuentes nunca se mandan al navegador, porque
//! pueden tener claves: cada una se nombra con un código.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rustream_env::model::{actions, CoreRuntime, DesktopModelField};
use rustream_env::stremio_core::models::common::Loadable;
use rustream_env::stremio_core::models::player::Selected;
use rustream_env::stremio_core::runtime::msg::{Action, ActionCtx, ActionPlayer};
use rustream_env::stremio_core::runtime::{Env, RuntimeAction};
use rustream_env::stremio_core::types::addon::{
    Descriptor, ExtraValue, ResourcePath, ResourceRequest, ResourceResponse,
};
use rustream_env::stremio_core::types::library::LibraryItem;
use rustream_env::stremio_core::types::resource::{
    MetaItem, MetaItemPreview, Stream, StreamSource, Video,
};
use rustream_env::stremio_core::types::streams::StreamsItemKey;
use rustream_env::DesktopEnv;
use rustream_server::hls::{Error, Hls, Link, Movie, Reason, Source};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::playback::{any_language_key, language_tag, skip_ranges};
use crate::settings::{Settings, SUBTITLES_OFF};
use crate::streams::{self, Quality};
use crate::{addons, bridge, cast, downloads, embedded_subs, i18n, next_source, preload, related};

mod tv;

/// Títulos por fila en Inicio.
const ROW_ITEMS: usize = 20;
/// Fuentes que se recuerdan, para reproducirlas por su código.
const MAX_SOURCES: usize = 4000;
const MAX_METAS: usize = 20;
/// En la lista de complementos, lo que ya está bajado en la computadora.
const DOWNLOADED: &str = "downloaded";
/// Y la fuente con la que se vio la última vez, aunque su complemento todavía no contestó.
const LAST: &str = "last";
/// Lo que se espera a un complemento. Los que juntan torrents pueden tardar bastante.
const ADDON_TIMEOUT: Duration = Duration::from_secs(30);
/// Lo que se espera para abrir un video: un torrent sin gente que lo comparta no abre nunca.
const OPEN_TIMEOUT: Duration = Duration::from_secs(60);

/// Sin noticias del navegador por este tiempo, la computadora puede dormirse.
const QUIET: Duration = Duration::from_secs(90);
/// Y con este, se da por cerrado (la tablet se apagó o se fue de la red).
const GONE: Duration = Duration::from_secs(10 * 60);

pub struct Api {
    runtime: CoreRuntime,
    hls: Hls,
    data_dir: PathBuf,
    sources: Mutex<VecDeque<(String, Arc<Entry>)>>,
    metas: Mutex<VecDeque<MetaItem>>,
    /// Los subtítulos de complementos que se ofrecieron, por su código.
    subtitles: Mutex<VecDeque<(String, String)>>,
    watching: Mutex<Option<Watching>>,
    /// Lo que se mandó a un Chromecast.
    tv: Mutex<tv::Tv>,
}

/// Una fuente que se mostró: de qué video es y quién la dio.
struct Entry {
    source: Source,
    stream: Stream,
    /// El complemento que la dio; `None` si venía en la ficha.
    addon: Option<url::Url>,
    kind: String,
    title: String,
    video: String,
}

/// Lo que se está mirando desde el navegador.
struct Watching {
    source: String,
    /// La última vez que avanzó.
    seen: Instant,
    /// Ya se marcó como visto.
    marked: bool,
}

type Shared = State<Arc<Api>>;

impl Api {
    pub fn new(runtime: CoreRuntime, hls: Hls, data_dir: PathBuf) -> Arc<Self> {
        Arc::new(Api {
            runtime,
            hls,
            data_dir,
            sources: Mutex::default(),
            metas: Mutex::default(),
            subtitles: Mutex::default(),
            watching: Mutex::default(),
            tv: Mutex::default(),
        })
    }

    /// Si alguien está mirando algo ahora. Se llama cada tanto: si hace mucho que no hay noticias,
    /// guarda el progreso y cierra.
    pub fn in_use(&self) -> bool {
        let quiet = lock(&self.watching).as_ref().map(|w| w.seen.elapsed());
        if quiet.is_some_and(|quiet| quiet > GONE) {
            self.stop();
        }
        // Mientras la TV está en pausa nadie avisa nada, pero el video sale de esta computadora.
        let limit = if self.casting() { GONE } else { QUIET };
        quiet.is_some_and(|quiet| quiet < limit)
    }

    /// Termina todo, también lo que se vea en la TV.
    pub fn close(&self) {
        self.stop_tv();
        self.stop();
    }

    /// Cierra lo que se esté mirando y guarda por dónde iba.
    pub fn stop(&self) {
        if lock(&self.watching).take().is_some() {
            self.runtime
                .dispatch(actions::unload(DesktopModelField::WebPlayer));
        }
    }
}

pub fn router(api: Arc<Api>) -> Router {
    Router::new()
        .route("/api/home", get(home))
        .route("/api/library", get(library))
        .route("/api/search", get(search))
        .route("/api/title/{kind}/{id}", get(title))
        .route(
            "/api/streams/{addon}/{kind}/{title}/{video}",
            get(streams_of),
        )
        .route("/api/library/{kind}/{id}", post(toggle_library))
        .route("/api/open/{source}", post(open))
        .route("/api/watch/{source}", post(watch))
        .route("/api/next/{source}", get(next))
        .route("/api/subtitles/{source}", get(addon_subtitles))
        .route("/v/subtitles/{id}", get(subtitle_file))
        .route("/v/{source}/lines/{track}/{segment}", get(lines))
        .route("/v/{source}/direct", get(direct))
        .route("/v/{source}/{audio}/{name}", get(part))
        .merge(tv::router())
        .with_state(api)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Un código corto y siempre igual para algo que no se puede mostrar.
fn code(text: &str) -> String {
    let hash = Sha256::digest(text.as_bytes());
    hash[..12].iter().map(|b| format!("{b:02x}")).collect()
}

fn card(item: &MetaItemPreview) -> Value {
    json!({
        "kind": item.r#type,
        "id": item.id,
        "name": item.name,
        "year": item.release_info,
        "poster": item.poster,
    })
}

/// Cuánto se vio de lo que quedó empezado (0 a 1).
fn progress(item: &LibraryItem) -> f64 {
    let state = &item.state;
    if state.duration == 0 {
        return 0.0;
    }
    (state.time_offset as f64 / state.duration as f64).clamp(0.0, 1.0)
}

fn library_card(item: &LibraryItem) -> Value {
    json!({
        "kind": item.r#type,
        "id": item.id,
        "name": item.name,
        "poster": item.poster,
        "progress": progress(item),
        "video": item.state.video_id,
        "watched": item.r#type == "movie" && item.state.times_watched > 0,
    })
}

fn is_video(kind: &str) -> bool {
    matches!(kind, "movie" | "series")
}

impl Api {
    /// Los complementos habilitados, en el orden elegido en Ajustes.
    fn addons(&self) -> Vec<Descriptor> {
        let mut addons = match self.runtime.model() {
            Ok(model) => model.ctx.profile.addons.clone(),
            Err(_) => vec![],
        };
        let order = addons::order();
        let rank = |a: &Descriptor| order.iter().position(|u| u == a.transport_url.as_str());
        addons.sort_by_key(|a| rank(a).unwrap_or(usize::MAX));
        addons
    }

    async fn ask(&self, addon: &Descriptor, path: &ResourcePath) -> Option<ResourceResponse> {
        let request = DesktopEnv::addon_transport(&addon.transport_url).resource(path);
        tokio::time::timeout(ADDON_TIMEOUT, request)
            .await
            .ok()?
            .ok()
    }

    /// La ficha, del primer complemento que la tenga.
    async fn meta(&self, kind: &str, id: &str) -> Option<MetaItem> {
        let same = |m: &MetaItem| m.preview.id == id && m.preview.r#type == kind;
        if let Some(meta) = lock(&self.metas).iter().find(|m| same(m)) {
            return Some(meta.clone());
        }
        let path = ResourcePath::without_extra("meta", kind, id);
        for addon in self.addons() {
            if !addon.manifest.is_resource_supported(&path) {
                continue;
            }
            if let Some(ResourceResponse::Meta { meta }) = self.ask(&addon, &path).await {
                let mut metas = lock(&self.metas);
                metas.push_back(meta.clone());
                if metas.len() > MAX_METAS {
                    metas.pop_front();
                }
                return Some(meta);
            }
        }
        None
    }

    fn remember(&self, entry: Entry) -> String {
        // El mismo torrent de temporada sirve para varios episodios: cada uno tiene su código.
        let id = code(&format!("{:?} {}", entry.source, entry.video));
        let mut sources = lock(&self.sources);
        if !sources.iter().any(|(known, _)| *known == id) {
            sources.push_back((id.clone(), Arc::new(entry)));
            if sources.len() > MAX_SOURCES {
                sources.pop_front();
            }
        }
        id
    }

    fn entry(&self, id: &str) -> Option<Arc<Entry>> {
        let sources = lock(&self.sources);
        let (_, entry) = sources.iter().find(|(known, _)| known == id)?;
        Some(entry.clone())
    }

    fn settings(&self) -> Settings {
        Settings::load(&self.data_dir)
    }

    /// El complemento que da la ficha de un título.
    fn meta_request(&self, kind: &str, id: &str) -> Option<ResourceRequest> {
        let path = ResourcePath::without_extra("meta", kind, id);
        let mut addons = self.addons().into_iter();
        let addon = addons.find(|a| a.manifest.is_resource_supported(&path))?;
        Some(ResourceRequest {
            base: addon.transport_url,
            path,
        })
    }

    /// Las fuentes de un video que da un complemento (o la ficha, sin `addon`).
    async fn streams(
        &self,
        addon: Option<&url::Url>,
        kind: &str,
        title: &str,
        video: &str,
    ) -> Option<Vec<Stream>> {
        let Some(addon) = addon else {
            let videos = self.meta(kind, title).await?.videos;
            return Some(videos.into_iter().find(|v| v.id == video)?.streams);
        };
        let addon = self
            .addons()
            .into_iter()
            .find(|a| a.transport_url == *addon)?;
        let path = ResourcePath::without_extra("stream", kind, video);
        match self.ask(&addon, &path).await {
            Some(ResourceResponse::Streams { streams }) => Some(streams),
            _ => None,
        }
    }

    /// Por dónde iba este video, en segundos, si vale la pena retomarlo.
    fn resume(&self, entry: &Entry) -> f64 {
        let Some(item) = self.library_item(&entry.title) else {
            return 0.0;
        };
        let state = &item.state;
        let same = match &state.video_id {
            Some(video) => *video == entry.video,
            None => entry.video == entry.title,
        };
        let near_end = state.duration > 0 && state.time_offset * 100 >= state.duration * 95;
        if same && state.time_offset > 30_000 && !near_end {
            state.time_offset as f64 / 1000.0
        } else {
            0.0
        }
    }

    /// La fuente con la que se vio un video la última vez, y cuánto se vio.
    fn last_used(&self, title: String, video: String) -> Option<Value> {
        let key = StreamsItemKey {
            meta_id: title,
            video_id: video,
        };
        let used = self
            .runtime
            .model()
            .ok()?
            .ctx
            .streams
            .items
            .get(&key)
            .cloned()?;
        let StreamsItemKey { meta_id, video_id } = key;
        let watched = self.library_item(&meta_id).filter(|item| {
            let current = item.state.video_id.as_ref();
            current == Some(&video_id) || current.is_none() && video_id == meta_id
        });
        let place = Place {
            addon: Some(used.stream_transport_url),
            kind: used.r#type,
            title: meta_id,
            video: video_id,
        };
        let (_, mut row) = row(self, &used.stream, &place)?;
        row["watched"] = watched.as_ref().map_or(0.0, progress).into();
        Some(row)
    }

    fn library_item(&self, id: &str) -> Option<LibraryItem> {
        let model = self.runtime.model().ok()?;
        model.ctx.library.items.get(id).cloned()
    }
}

async fn home(State(api): Shared) -> Response {
    let Ok(model) = api.runtime.model() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let started = &model.continue_watching_preview.items;
    // Primero lo descargado que todavía no se empezó, como en la computadora.
    let mut watching: Vec<Value> = vec![];
    for item in preload::shared().into_iter().rev().filter(|i| i.waiting) {
        let shown = watching
            .iter()
            .any(|card| card["id"] == item.meta_id.as_str());
        if shown || started.iter().any(|i| i.library_item.id == item.meta_id) {
            continue;
        }
        watching.push(json!({
            "kind": item.kind,
            "id": item.meta_id,
            "name": item.name,
            "poster": item.poster,
            "video": item.video_id,
        }));
    }
    watching.extend(started.iter().map(|item| library_card(&item.library_item)));
    let order = addons::order();
    let mut rows = vec![];
    let mut loading = false;
    for page in model.board.catalogs.iter().filter_map(|c| c.first()) {
        let path = &page.request.path;
        if !is_video(&path.r#type) {
            continue;
        }
        let items = match &page.content {
            Some(Loadable::Ready(items)) if !items.is_empty() => items,
            Some(Loadable::Loading) => {
                loading = true;
                continue;
            }
            _ => continue,
        };
        let mut addons = model.ctx.profile.addons.iter();
        let addon = addons.find(|a| a.transport_url == page.request.base);
        let rank = order.iter().position(|u| u == page.request.base.as_str());
        let row = json!({
            "title": bridge::catalog_title(addon, &path.id, &path.r#type, false),
            "items": items.iter().take(ROW_ITEMS).map(card).collect::<Vec<_>>(),
        });
        rows.push((rank.unwrap_or(usize::MAX), row));
    }
    rows.sort_by_key(|(rank, _)| *rank);
    let rows: Vec<Value> = rows.into_iter().map(|(_, row)| row).collect();
    Json(json!({"watching": watching, "rows": rows, "loading": loading})).into_response()
}

async fn library(State(api): Shared) -> Json<Value> {
    let Ok(model) = api.runtime.model() else {
        return Json(json!([]));
    };
    let items = model.ctx.library.items.values();
    let mut items: Vec<&LibraryItem> = items
        .filter(|i| !i.removed && !i.temp && is_video(&i.r#type))
        .collect();
    items.sort_by_key(|i| std::cmp::Reverse(i.mtime));
    Json(items.into_iter().map(library_card).collect())
}

#[derive(serde::Deserialize)]
struct Search {
    q: String,
}

async fn search(State(api): Shared, Query(Search { q }): Query<Search>) -> Json<Value> {
    let addons = api.addons();
    let lists = ["movie", "series"].map(|kind| {
        let url = related::catalog_url(&addons, kind, "search", q.trim());
        async move {
            let items = match url {
                Some(url) => related::load_catalog(&url).await,
                None => vec![],
            };
            json!({"kind": kind, "items": items.iter().map(card).collect::<Vec<_>>()})
        }
    });
    Json(futures::future::join_all(lists).await.into())
}

async fn title(State(api): Shared, Path((kind, id)): Path<(String, String)>) -> Response {
    let Some(meta) = api.meta(&kind, &id).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let item = api.library_item(&id);
    let state = item.as_ref().map(|item| &item.state);
    let seen = state.map(|state| state.watched_bitfield(&meta.videos));
    let now = chrono::Utc::now();
    let current = state.and_then(|s| s.video_id.clone());
    let part = item.as_ref().map_or(0.0, progress);
    let mut episodes: Vec<_> = meta
        .videos
        .iter()
        .filter_map(|video| Some((video.series_info.as_ref()?, video)))
        .collect();
    // La temporada 0 (especiales) va al final.
    episodes.sort_by_key(|(info, _)| (info.season == 0, info.season, info.episode));
    let episodes: Vec<Value> = episodes
        .into_iter()
        .map(|(info, video)| {
            let watched = seen.as_ref().is_some_and(|seen| seen.get_video(&video.id));
            let started = !watched && current.as_deref() == Some(&video.id);
            json!({
                "id": video.id,
                "season": info.season,
                "episode": info.episode,
                "title": video.title,
                "overview": video.overview,
                "thumbnail": video.thumbnail,
                "released": video.released,
                "upcoming": video.released.is_some_and(|date| date > now),
                "watched": watched,
                "progress": if started { part } else { 0.0 },
            })
        })
        .collect();
    let mut out = card(&meta.preview);
    let (directors, cast) = related::people(&meta.preview);
    let video = |video: &str| ResourcePath::without_extra("stream", &kind, video);
    let example = episodes.first().and_then(|e| e["id"].as_str());
    let path = video(example.unwrap_or(&id));
    let mut sources: Vec<Value> = api
        .addons()
        .iter()
        .filter(|a| a.manifest.is_resource_supported(&path))
        .map(|a| json!({"id": code(a.transport_url.as_str()), "name": a.manifest.name}))
        .collect();
    let downloaded = |item: &preload::Shared| item.meta_id == id && item.path.is_some();
    if preload::shared().iter().any(downloaded) {
        sources.insert(0, json!({"id": DOWNLOADED, "name": ""}));
    }
    // Algunas fichas ya traen sus fuentes.
    if meta.videos.iter().any(|v| !v.streams.is_empty()) {
        sources.insert(0, json!({"id": "meta", "name": ""}));
    }
    let used = api.runtime.model().is_ok_and(|model| {
        let mut keys = model.ctx.streams.items.keys();
        keys.any(|key| key.meta_id == id)
    });
    if used {
        sources.insert(0, json!({"id": LAST, "name": ""}));
    }
    let extra = json!({
        "audioLanguage": api.settings().audio_language.as_deref().map(language_tag),
        "background": meta.preview.background,
        "logo": meta.preview.logo,
        "description": meta.preview.description,
        "runtime": meta.preview.runtime,
        "directors": directors,
        "cast": cast,
        "episodes": episodes,
        "sources": sources,
        "current": current,
        "next": bridge::up_next(
            &meta.videos,
            |id| seen.as_ref().is_some_and(|seen| seen.get_video(id)),
            current.as_deref(),
        ),
        "progress": part,
        "watched": kind == "movie" && state.is_some_and(|s| s.times_watched > 0),
        "inLibrary": item.as_ref().is_some_and(|i| !i.removed && !i.temp),
    });
    if let (Value::Object(out), Value::Object(extra)) = (&mut out, extra) {
        out.extend(extra);
    }
    Json(out).into_response()
}

async fn streams_of(
    State(api): Shared,
    Path((addon, kind, title, video)): Path<(String, String, String, String)>,
) -> Response {
    let mut from = None;
    if addon == DOWNLOADED {
        let items = preload::shared().into_iter();
        let items = items.filter(|i| i.meta_id == title && i.video_id == video && i.path.is_some());
        let rows = items.filter_map(|item| {
            let place = Place {
                addon: item.addon,
                kind: kind.clone(),
                title: title.clone(),
                video: video.clone(),
            };
            Some(row(&api, &item.stream?, &place)?.1)
        });
        return Json(rows.collect::<Value>()).into_response();
    }
    if addon == LAST {
        return Json(api.last_used(title, video).into_iter().collect::<Value>()).into_response();
    }
    if addon != "meta" {
        let mut addons = api.addons().into_iter();
        let Some(addon) = addons.find(|a| code(a.transport_url.as_str()) == addon) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        from = Some(addon.transport_url);
    }
    let found = api.streams(from.as_ref(), &kind, &title, &video).await;
    let Some(found) = found else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    let meta = api.meta(&kind, &title).await;
    let current = meta.iter().flat_map(|m| &m.videos).find(|v| v.id == video);
    let episode = current.and_then(|v| v.series_info.clone());
    let place = Place {
        addon: from,
        kind,
        title,
        video,
    };
    let mut rows = rows(&api, &found, &place);
    // Algunos complementos mandan también otros episodios: la página los aparta.
    for row in rows.as_array_mut().into_iter().flatten() {
        let file = row["file"].as_str().unwrap_or_default();
        let other = episode
            .as_ref()
            .and_then(|e| rustream_env::other_episode(file, e.season, e.episode));
        row["other"] = other.into();
    }
    Json(rows).into_response()
}

/// De dónde salen unas fuentes y para qué video son.
struct Place {
    addon: Option<url::Url>,
    kind: String,
    title: String,
    video: String,
}

fn rows(api: &Api, streams: &[Stream], place: &Place) -> Value {
    let mut rows: Vec<_> = streams.iter().filter_map(|s| row(api, s, place)).collect();
    rows.sort_by_key(|(key, _)| *key);
    rows.into_iter().map(|(_, row)| row).collect()
}

type Order = (
    Quality,
    bool,
    std::cmp::Reverse<Option<u32>>,
    std::cmp::Reverse<u64>,
);

/// Una fuente para la lista, si es de las que se pueden abrir, y su lugar.
fn row(api: &Api, stream: &Stream, place: &Place) -> Option<(Order, Value)> {
    let mut source = source_of(stream)?;
    // La parte ya bajada en la computadora.
    let mut downloaded = None;
    if let Source::Torrent { hash, file, .. } = &source {
        note_download(api, &source);
        downloaded = downloads::get(hash, *file);
        // Lo ya bajado se lee del disco, sin abrir el torrent.
        if let Some(path) = preload::shared_file(hash, *file) {
            source = Source::File(path);
            downloaded = Some(1.0);
        }
    }
    let name = stream.name.as_deref().unwrap_or_default();
    let description = stream.description.as_deref().unwrap_or_default();
    let hints = &stream.behavior_hints;
    let file = hints.filename.as_deref();
    let details = streams::parse(name, description, file, hints.video_size);
    let quality = Quality::of(&format!(
        "{name}\n{description}\n{}",
        file.unwrap_or_default()
    ));
    let order = (
        quality,
        !details.instant,
        std::cmp::Reverse(details.seeders),
        std::cmp::Reverse(details.size_bytes),
    );
    let formats = formats(&format!(
        "{name} {description} {}",
        file.unwrap_or_default()
    ));
    let title = if details.title.is_empty() {
        name
    } else {
        &details.title
    };
    let row = json!({
        "id": api.remember(Entry {
            source,
            stream: stream.clone(),
            addon: place.addon.clone(),
            kind: place.kind.clone(),
            title: place.title.clone(),
            video: place.video.clone(),
        }),
        "title": title,
        "file": file,
        "quality": (quality != Quality::Other).then(|| quality.label()),
        "size": details.size,
        "bytes": details.size_bytes,
        "huge": details.size_bytes > 25 << 30,
        "seeders": details.seeders,
        "origin": details.origin.as_deref().map(bridge::clean_text),
        "languages": details.languages,
        "tags": details.tags,
        "instant": details.instant,
        "downloaded": downloaded,
        "formats": formats,
    });
    Some((order, row))
}

/// Anota cuánto se bajó de un torrent abierto, para mostrarlo en las fuentes.
fn note_download(api: &Api, source: &Source) {
    if let (Source::Torrent { hash, file, .. }, Some(part)) = (source, api.hls.downloaded(source)) {
        downloads::record(hash, *file, part);
    }
}

fn source_of(stream: &Stream) -> Option<Source> {
    match &stream.source {
        StreamSource::Url { url } if matches!(url.scheme(), "http" | "https") => {
            // Una lista de reproducción no es un archivo que se pueda leer por partes.
            if url.path().ends_with(".m3u8") || url.path().ends_with(".mpd") {
                return None;
            }
            let headers = stream.behavior_hints.proxy_headers.as_ref();
            let mut headers: Vec<(String, String)> = headers
                .map(|h| h.request.clone().into_iter().collect())
                .unwrap_or_default();
            headers.sort();
            Some(Source::Link(Link {
                url: url.to_string(),
                headers,
            }))
        }
        StreamSource::Torrent {
            info_hash,
            file_idx,
            announce,
            file_must_include,
        } => {
            let mut query = url::form_urlencoded::Serializer::new(String::new());
            query.extend_pairs(announce.iter().map(|tracker| ("tr", tracker)));
            query.extend_pairs(file_must_include.iter().map(|text| ("f", text)));
            Some(Source::Torrent {
                hash: info_hash.iter().map(|b| format!("{b:02x}")).collect(),
                file: file_idx.map(usize::from),
                query: Some(query.finish()),
            })
        }
        _ => None,
    }
}

/// Los formatos que nombra el texto de una fuente. Con eso la página adivina si el navegador la
/// va a poder abrir; lo seguro se sabe recién al abrirla.
fn formats(text: &str) -> Vec<&'static str> {
    let text = text.to_lowercase();
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric() && c != '+')
        .collect();
    let any = |options: &[&str]| words.iter().any(|w| options.contains(w));
    // "DDP5.1" queda como "ddp5".
    let starts = |options: &[&str]| {
        let follows = |rest: &str| rest.chars().all(|c| c.is_ascii_digit());
        words.iter().any(|w| {
            options
                .iter()
                .any(|o| w.strip_prefix(o).is_some_and(follows))
        })
    };
    let mut out = vec![];
    let mut add = |name, found: bool| {
        if found {
            out.push(name);
        }
    };
    add(
        "hevc",
        any(&["hevc", "x265", "h265"]) || text.contains("h.265"),
    );
    add("av1", any(&["av1"]));
    add("dts", any(&["dts", "dtshd", "dtsx"]));
    add("truehd", starts(&["truehd"]));
    add(
        "eac3",
        starts(&["ddp", "dd+", "ddpa", "eac3"]) || text.contains("e-ac-3"),
    );
    add(
        "ac3",
        starts(&["ac3", "dd"]) || text.contains("ac-3") && !text.contains("e-ac-3"),
    );
    add("aac", starts(&["aac"]));
    add("old", any(&["avi", "wmv", "xvid", "divx"]));
    out
}

fn problem(name: &str) -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({ "error": name })),
    )
        .into_response()
}

/// Abre una fuente y dice cómo reproducirla.
async fn open(State(api): Shared, Path(id): Path<String>) -> Response {
    let Some(entry) = api.entry(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match probe(&api, &entry).await {
        Err(name) => problem(name),
        Ok(None) => {
            let mut out = about_playing(&api, &entry).await;
            out["direct"] = true.into();
            Json(out).into_response()
        }
        Ok(Some(movie)) => {
            let tracks = movie.audio.iter().enumerate();
            let audio: Vec<Value> = tracks
                .map(|(index, track)| {
                    json!({
                        "codecs": movie.codecs(index),
                        "language": language_tag(&track.language),
                        "name": track.name,
                        "channels": track.channels,
                        "default": track.default,
                    })
                })
                .collect();
            let mut out = about_playing(&api, &entry).await;
            out["codecs"] = movie.codecs(usize::MAX).into();
            out["audio"] = audio.into();
            out["subtitles"] = file_subtitles(&movie);
            out["skips"] = skips(&movie);
            out["durations"] = movie.durations().into();
            Json(out).into_response()
        }
    }
}

/// La intro, el resumen y los créditos, si el archivo trae capítulos con esos nombres.
fn skips(movie: &Movie) -> Value {
    let ranges = skip_ranges(&movie.chapters).into_iter();
    let ranges = ranges.map(|(kind, start, end)| json!({"kind": kind, "start": start, "end": end}));
    ranges.collect()
}

fn file_subtitles(movie: &Movie) -> Value {
    let tracks = movie.subtitles.iter().map(|track| {
        json!({
            "language": language_tag(&track.language),
            "name": track.name,
            "forced": track.forced,
        })
    });
    tracks.collect()
}

/// Lo que trae el video; `None` si es un MP4. Si no se puede, el motivo para la página.
async fn probe(api: &Api, entry: &Entry) -> Result<Option<Arc<Movie>>, &'static str> {
    let source = &entry.source;
    let opened = tokio::time::timeout(OPEN_TIMEOUT, async {
        match api.hls.movie(source).await {
            Err(Error::Unsupported(Reason::Container)) => {
                api.hls.is_mp4(source).await.map(|mp4| (None, mp4))
            }
            movie => movie.map(|movie| (Some(movie), false)),
        }
    });
    match opened.await {
        Err(_) => Err("slow"),
        Ok(Ok((None, true))) => Ok(None),
        Ok(Ok((None, false)) | Err(Error::Unsupported(_))) => Err("format"),
        Ok(Err(Error::Io(error))) => {
            eprintln!("[web] no se pudo abrir una fuente: {error}");
            Err("failed")
        }
        Ok(Ok((Some(movie), _))) => Ok(Some(movie)),
    }
}

async fn direct(State(api): Shared, Path(id): Path<String>, headers: HeaderMap) -> Response {
    match api.entry(&id) {
        Some(entry) => api.hls.direct(&entry.source, headers).await,
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn part(
    State(api): Shared,
    Path((id, audio, name)): Path<(String, usize, String)>,
    RawQuery(query): RawQuery,
) -> Response {
    let Some(entry) = api.entry(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let part = api.hls.part(&entry.source, audio, &name, query.as_deref());
    match part.await {
        Ok(Some(part)) => ([(header::CONTENT_TYPE, part.mime)], part.data).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(Error::Unsupported(_)) => problem("format"),
        Err(Error::Io(error)) => {
            eprintln!("[web] {name}: {error}");
            StatusCode::BAD_GATEWAY.into_response()
        }
    }
}

/// Lo que la página necesita para reproducir, además del video: por dónde iba, qué sigue y los
/// idiomas elegidos en Ajustes.
async fn about_playing(api: &Api, entry: &Entry) -> Value {
    let settings = api.settings();
    let interface = match i18n::current() {
        i18n::Language::English => "en",
        i18n::Language::Spanish => "es",
    };
    let subtitles = match settings.subtitle_language.as_deref() {
        Some(SUBTITLES_OFF) => "off".to_string(),
        Some(language) => language_tag(language),
        None => interface.to_string(),
    };
    let following = match api.meta(&entry.kind, &entry.title).await {
        Some(meta) => following(&meta, &entry.video).map(episode),
        None => None,
    };
    json!({
        "resume": api.resume(entry),
        "next": following,
        "autoNext": settings.auto_next,
        "subtitleLanguage": subtitles,
        "audioLanguage": settings.audio_language.as_deref().map(language_tag),
    })
}

fn episode(video: &Video) -> Value {
    let info = video.series_info.as_ref();
    json!({
        "id": video.id,
        "season": info.map(|i| i.season),
        "episode": info.map(|i| i.episode),
        "title": video.title,
    })
}

/// El episodio que sigue, si ya salió. De los especiales no se pasa a la serie ni al revés.
fn following<'a>(meta: &'a MetaItem, video: &str) -> Option<&'a Video> {
    let place = |v: &Video| v.series_info.as_ref().map(|i| (i.season, i.episode));
    let current = place(meta.videos.iter().find(|v| v.id == video)?)?;
    let now = chrono::Utc::now();
    let after = meta.videos.iter().filter(|v| {
        place(v).is_some_and(|at| at > current && (at.0 == 0) == (current.0 == 0))
            && v.released.is_none_or(|date| date <= now)
    });
    after.min_by_key(|v| place(v))
}

async fn toggle_library(State(api): Shared, Path((kind, id)): Path<(String, String)>) -> Response {
    let saved = api.library_item(&id).is_some_and(|i| !i.removed && !i.temp);
    let action = if saved {
        ActionCtx::RemoveFromLibrary(id)
    } else {
        match api.meta(&kind, &id).await {
            Some(meta) => ActionCtx::AddToLibrary(meta.preview),
            None => return StatusCode::NOT_FOUND.into_response(),
        }
    };
    api.runtime.dispatch(RuntimeAction {
        field: None,
        action: Action::Ctx(action),
    });
    Json(json!({ "inLibrary": !saved })).into_response()
}

/// Lo que pasa en el reproductor del navegador. Los tiempos, en segundos.
#[derive(serde::Deserialize)]
struct Report {
    event: String,
    #[serde(default)]
    time: f64,
    #[serde(default)]
    duration: f64,
}

async fn watch(
    State(api): Shared,
    Path(id): Path<String>,
    Json(report): Json<Report>,
) -> StatusCode {
    let Some(entry) = api.entry(&id) else {
        return StatusCode::NOT_FOUND;
    };
    // Lo que va por la TV lo anota la computadora: esto es de una página vieja.
    if !api.casting() {
        record(&api, &entry, id, report).await;
    }
    StatusCode::NO_CONTENT
}

/// Guarda en la biblioteca lo que se mira.
async fn record(api: &Api, entry: &Entry, id: String, report: Report) {
    note_download(api, &entry.source);
    let same = lock(&api.watching).as_ref().is_some_and(|w| w.source == id);
    if report.event == "stop" {
        // Si mientras tanto se abrió otra cosa, esto es de una página vieja.
        if same {
            api.stop();
        }
        return;
    }
    if !same {
        // También cuando se retoma algo que quedó mucho tiempo en pausa.
        let request = |path| {
            let base = entry.addon.clone();
            base.map(|base| ResourceRequest { base, path })
        };
        let meta_request = api.meta_request(&entry.kind, &entry.title);
        let path = ResourcePath::without_extra("stream", &entry.kind, &entry.video);
        let (title, video) = (entry.title.clone(), entry.video.clone());
        let _ = slint::invoke_from_event_loop(move || {
            preload::leave_continue_watching(&title, Some(&video));
        });
        api.runtime.dispatch(actions::load_web_player(Selected {
            stream: entry.stream.clone(),
            stream_request: request(path.clone()).or_else(|| {
                let base = meta_request.as_ref()?.base.clone();
                Some(ResourceRequest { base, path })
            }),
            meta_request,
            subtitles_path: None,
        }));
        *lock(&api.watching) = Some(Watching {
            source: id,
            seen: Instant::now(),
            marked: false,
        });
    }
    let millis = |seconds: f64| (seconds.max(0.0) * 1000.0) as u64;
    let (time, duration) = (millis(report.time), millis(report.duration));
    let device = "rustream-web".to_string();
    let action = match report.event.as_str() {
        "time" | "seek" if duration == 0 => return,
        "time" => ActionPlayer::TimeChanged {
            time,
            duration,
            device,
        },
        "seek" => ActionPlayer::Seek {
            time,
            duration,
            device,
        },
        "pause" => ActionPlayer::PausedChanged { paused: true },
        "play" => ActionPlayer::PausedChanged { paused: false },
        "end" => ActionPlayer::Ended,
        _ => return,
    };
    api.runtime.dispatch(actions::web_player(action));
    let percent = u64::from(api.settings().watched_percent);
    let far = duration > 0 && time * 100 >= duration * percent;
    let mark = {
        let mut watching = lock(&api.watching);
        let Some(watching) = watching.as_mut() else {
            return;
        };
        if report.event != "pause" {
            watching.seen = Instant::now();
        }
        far && !watching.marked
    };
    if mark && mark_watched(api, entry).await {
        if let Some(watching) = lock(&api.watching).as_mut() {
            watching.marked = true;
        }
    }
}

/// Marca como visto lo que se mira. `false` si todavía no se puede (el núcleo está cargando).
async fn mark_watched(api: &Api, entry: &Entry) -> bool {
    let Some(meta) = api.meta(&entry.kind, &entry.title).await else {
        return false;
    };
    if entry.kind == "series" {
        let Some(video) = meta.videos.into_iter().find(|v| v.id == entry.video) else {
            return true;
        };
        match api
            .runtime
            .model()
            .ok()
            .map(|m| m.web_player.watched.clone())
        {
            Some(Some(watched)) if watched.get_video(&video.id) => return true,
            Some(Some(_)) => {}
            _ => return false,
        }
        let action = ActionPlayer::MarkVideoAsWatched(video, true);
        api.runtime.dispatch(actions::web_player(action));
        return true;
    }
    let action = match api.library_item(&entry.title) {
        Some(item) if item.state.times_watched > 0 => return true,
        Some(item) => ActionCtx::LibraryItemMarkAsWatched {
            id: item.id,
            is_watched: true,
        },
        None => ActionCtx::MetaItemMarkAsWatched {
            meta_item: meta.preview,
            is_watched: true,
        },
    };
    api.runtime.dispatch(RuntimeAction {
        field: None,
        action: Action::Ctx(action),
    });
    true
}

#[derive(serde::Deserialize)]
struct Heard {
    /// El idioma del audio que suena, si se sabe.
    audio: Option<String>,
}

/// El episodio siguiente: sus fuentes del mismo complemento y la que más se parece a la actual
/// (ver `next_source.rs`), si hay una.
async fn next(State(api): Shared, Path(id): Path<String>, Query(heard): Query<Heard>) -> Response {
    let Some(entry) = api.entry(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match next_of(&api, &entry, heard.audio.as_deref()).await {
        Some(next) => Json(next).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn next_of(api: &Api, entry: &Entry, audio: Option<&str>) -> Option<Value> {
    let meta = api.meta(&entry.kind, &entry.title).await?;
    let video = following(&meta, &entry.video)?;
    let (addon, kind) = (entry.addon.clone(), entry.kind.clone());
    let streams = api.streams(addon.as_ref(), &kind, &entry.title, &video.id);
    let streams: Vec<Stream> = streams
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|s| source_of(s).is_some())
        .collect();
    let playing = audio.and_then(any_language_key);
    let place = video.series_info.as_ref().map(|i| (i.season, i.episode));
    let picked = next_source::pick(&entry.stream, &streams, playing, place);
    let place = Place {
        addon,
        kind,
        title: entry.title.clone(),
        video: video.id.clone(),
    };
    let picked = picked.and_then(|stream| row(api, stream, &place));
    Some(json!({
        "episode": episode(video),
        "source": picked.map(|(_, row)| row),
        "all": rows(api, &streams, &place),
    }))
}

/// Los subtítulos que ofrecen los complementos para un video.
async fn addon_subtitles(State(api): Shared, Path(id): Path<String>) -> Response {
    match api.entry(&id) {
        Some(entry) => Json(offered_subtitles(&api, &entry).await).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn offered_subtitles(api: &Api, entry: &Entry) -> Vec<Value> {
    let hints = &entry.stream.behavior_hints;
    let mut path = ResourcePath::without_extra("subtitles", &entry.kind, &entry.video);
    let mut extra = |name: &str, value: Option<String>| {
        let name = name.to_string();
        path.extra
            .extend(value.map(|value| ExtraValue { name, value }));
    };
    extra("videoHash", hints.video_hash.clone());
    extra("videoSize", hints.video_size.map(|size| size.to_string()));
    extra("filename", hints.filename.clone());
    let plain = ResourcePath::without_extra("subtitles", &entry.kind, &entry.video);
    let addons = api.addons();
    let lists = addons
        .iter()
        .filter(|a| a.manifest.is_resource_supported(&plain))
        .map(|a| api.ask(a, &path));
    let lists = futures::future::join_all(lists).await;
    let mut found = entry.stream.subtitles.clone();
    for list in lists.into_iter().flatten() {
        if let ResourceResponse::Subtitles { subtitles } = list {
            found.extend(subtitles);
        }
    }
    let mut known = lock(&api.subtitles);
    let out = found.iter().map(|subtitle| {
        let url = subtitle.url.to_string();
        let id = code(&url);
        if !known.iter().any(|(known, _)| *known == id) {
            known.push_back((id.clone(), url));
            if known.len() > MAX_SOURCES {
                known.pop_front();
            }
        }
        json!({"id": id, "language": language_tag(&subtitle.lang), "name": subtitle.label})
    });
    out.collect()
}

fn vtt(text: String) -> Response {
    let kind = [(header::CONTENT_TYPE, "text/vtt; charset=utf-8")];
    (kind, text).into_response()
}

/// Un subtítulo de un complemento, pasado a WebVTT.
async fn subtitle_file(State(api): Shared, Path(id): Path<String>) -> Response {
    match download_subtitle(&api, &id).await {
        Some(text) => vtt(text),
        None => StatusCode::BAD_GATEWAY.into_response(),
    }
}

async fn download_subtitle(api: &Api, id: &str) -> Option<String> {
    let url = {
        let known = lock(&api.subtitles);
        known.iter().find(|(known, _)| known == id)?.1.clone()
    };
    let download = async {
        let answer = DesktopEnv::http().get(&url).send().await?;
        answer.error_for_status()?.bytes().await
    };
    let bytes = tokio::time::timeout(ADDON_TIMEOUT, download).await.ok()?;
    let text = embedded_subs::decode(bytes.ok()?.to_vec());
    Some(cast::to_vtt(&text))
}

/// Los subtítulos del archivo que están en un segmento del video.
async fn lines(
    State(api): Shared,
    Path((id, track, segment)): Path<(String, usize, usize)>,
) -> Response {
    let Some(entry) = api.entry(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let ass = match api.hls.movie(&entry.source).await {
        Ok(movie) => movie.subtitles.get(track).is_some_and(|t| t.ass),
        Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
    };
    match api.hls.lines(&entry.source, track, segment).await {
        Ok(Some(found)) => Json(
            found
                .into_iter()
                .map(|line| {
                    let end = line.end.unwrap_or(line.start + 4000);
                    let text = embedded_subs::line_text(&line.text, ass);
                    json!([line.start as f64 / 1000.0, end as f64 / 1000.0, text])
                })
                .collect::<Value>(),
        )
        .into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(error) => {
            eprintln!("[web] subtítulos: {error}");
            StatusCode::BAD_GATEWAY.into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses_formats() {
        let of = |text| formats(text);
        assert_eq!(of("Movie.2024.1080p.WEB-DL.DDP5.1.H.264.mkv"), ["eac3"]);
        assert_eq!(of("Movie 2160p x265 TrueHD 7.1 Atmos"), ["hevc", "truehd"]);
        assert_eq!(of("Movie.BluRay.DTS-HD.MA.5.1.x264"), ["dts"]);
        assert_eq!(of("Movie 720p DD5.1 AAC2.0"), ["ac3", "aac"]);
        assert_eq!(of("Movie.HEVC.AV1.E-AC-3"), ["hevc", "av1", "eac3"]);
        assert_eq!(of("Old.Movie.XviD.AC3.avi"), ["ac3", "old"]);
        assert!(of("Daddy Added 1080p").is_empty());
    }

    #[test]
    fn finds_the_following_episode() {
        let meta: MetaItem = serde_json::from_value(json!({
            "id": "tt1", "type": "series", "name": "x", "videos": [
                {"id": "a", "title": "", "season": 1, "episode": 1, "released": "2020-01-01T00:00:00Z"},
                {"id": "s", "title": "", "season": 0, "episode": 1, "released": "2020-01-01T00:00:00Z"},
                {"id": "c", "title": "", "season": 2, "episode": 1, "released": "2020-02-01T00:00:00Z"},
                {"id": "b", "title": "", "season": 1, "episode": 2, "released": "2020-01-08T00:00:00Z"},
                {"id": "d", "title": "", "season": 2, "episode": 2, "released": "2999-01-01T00:00:00Z"},
            ]
        }))
        .unwrap();
        let after = |id| following(&meta, id).map(|v| v.id.as_str());
        assert_eq!((after("a"), after("b")), (Some("b"), Some("c")));
        // El que sigue todavía no salió; un especial no lleva a la serie; una película no tiene.
        assert_eq!((after("c"), after("s"), after("tt1")), (None, None, None));
    }

    #[test]
    fn sources_keep_their_address_private() {
        let stream = |text: &str| serde_json::from_str::<Stream>(text).unwrap();
        let torrent = stream(
            r#"{"infoHash":"0123456789abcdef0123456789abcdef01234567","fileIdx":3,"sources":["tracker:udp://a:1/x"]}"#,
        );
        let Some(Source::Torrent { hash, file, query }) = source_of(&torrent) else {
            panic!("no es un torrent");
        };
        assert_eq!((hash.len(), file), (40, Some(3)));
        assert_eq!(query.unwrap(), "tr=tracker%3Audp%3A%2F%2Fa%3A1%2Fx");
        let link = stream(r#"{"url":"https://x.example/secreto/v.mkv"}"#);
        let id = code(&format!("{:?}", source_of(&link).unwrap()));
        assert!(id.len() == 24 && !id.contains("secreto"));
        for other in [r#"{"url":"https://x.example/a.m3u8"}"#, r#"{"ytId":"abc"}"#] {
            assert!(source_of(&stream(other)).is_none());
        }
    }
}

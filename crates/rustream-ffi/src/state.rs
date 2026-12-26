//! Datos simples que se mandan a Kotlin y las funciones que los arman a partir del modelo.
//!
//! Ningún tipo de stremio-core cruza el puente: Kotlin solo ve estos registros.

use rustream_env::stremio_core::models::catalog_with_filters::CatalogWithFilters;
use rustream_env::stremio_core::models::catalogs_with_extra::Catalog;
use rustream_env::stremio_core::models::common::{Loadable, ResourceLoadable};
use rustream_env::stremio_core::models::continue_watching_preview::Item as ContinueItem;
use rustream_env::stremio_core::models::meta_details::MetaDetails;
use rustream_env::stremio_core::types::addon::{Descriptor, ResourceRequest};
use rustream_env::stremio_core::types::library::{LibraryBucket, LibraryItem};
use rustream_env::stremio_core::types::profile::Settings;
use rustream_env::stremio_core::types::resource::{MetaItemPreview, Stream};
use rustream_env::stremio_core::types::streams::{StreamsBucket, StreamsItemKey};

/// Cuántos títulos muestra cada fila de inicio (cada póster ocupa memoria en el stick).
pub const HOME_ROW_ITEMS: usize = 20;

/// Estado de carga de una pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LoadStatus {
    Loading,
    Ready,
    Error,
}

/// Un título en una fila (póster).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TitleCard {
    pub kind: String,
    pub id: String,
    pub name: String,
    pub year: Option<String>,
    pub poster_url: Option<String>,
}

/// Una fila de inicio. El título lo arma Kotlin (con sus textos traducidos) a partir del
/// catálogo: `catalog_id` y `kind` identifican los catálogos conocidos ("top", "imdbRating") y
/// `catalog_name` es el nombre que da el addon, si da uno.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatalogRow {
    /// Para "Ver todo": la URL del addon (con `kind` y `catalog_id` arma el pedido).
    pub addon_url: String,
    pub addon_name: String,
    pub catalog_id: String,
    pub catalog_name: Option<String>,
    pub kind: String,
    pub items: Vec<TitleCard>,
}

/// La pantalla de inicio.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HomeState {
    pub status: LoadStatus,
    pub rows: Vec<CatalogRow>,
    /// "Seguir viendo": títulos empezados de la biblioteca (vacío en la búsqueda).
    pub continue_watching: Vec<TitleCard>,
}

/// Un episodio de una serie.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Episode {
    pub video_id: String,
    pub season: u32,
    pub episode: u32,
    pub title: String,
    pub thumbnail_url: Option<String>,
    pub watched: bool,
    /// Cuánto se vio del que quedó empezado (0 a 1); 0 en los demás y en los vistos.
    pub progress: f32,
}

/// Una fuente de la ficha, tal como la da el addon. `index` es lo que se le pasa a
/// `stream_url`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct StreamItem {
    pub index: u32,
    pub addon: String,
    pub title: String,
    pub playable: bool,
    /// El tamaño en bytes, solo si es un torrent que no entra en la caché.
    pub oversize: Option<u64>,
    /// "4K", "1080p", "720p", "SD" o vacío.
    pub quality: String,
    /// El archivo (o la primera línea de la descripción); vacío si el addon no lo dice.
    pub file: String,
    /// Tamaño en bytes, si se sabe.
    pub size: Option<u64>,
    pub seeders: Option<u32>,
    /// El sitio o tracker de donde sale.
    pub origin: Option<String>,
    /// Países de las banderas ("GB", "ES"): los idiomas del audio.
    pub flags: Vec<String>,
    /// HDR, HEVC, REMUX, MULTI…
    pub tags: Vec<String>,
    /// Ya está en la caché de un servicio debrid.
    pub instant: bool,
    /// Es la fuente que se usó la última vez para este video.
    pub last_used: bool,
    /// Cuánto se vio de este video con esa fuente (0 a 1); 0 si no es la última usada.
    pub watched: f32,
    /// Cuánto del torrent está bajado (0 a 1); -1 si no se sabe o no es un torrent.
    pub downloaded: f32,
    /// Para bajarla antes de verla (`DownloadItem::key`); `None` si no es un torrent.
    pub download_key: Option<String>,
}

/// La ficha de un título con sus fuentes.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DetailsState {
    pub kind: String,
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub background_url: Option<String>,
    pub status: LoadStatus,
    pub streams: Vec<StreamItem>,
    /// Episodios, si es una serie (ordenados por temporada y número; los especiales al final).
    pub episodes: Vec<Episode>,
    /// El episodio elegido, cuyas fuentes están en `streams`.
    pub video_id: Option<String>,
    /// El episodio por el que se va (el empezado o el que sigue al último visto).
    pub current_video_id: Option<String>,
    pub in_library: bool,
    /// Una película ya vista. En una serie lo dice cada episodio.
    pub watched: bool,
}

impl DetailsState {
    /// Ficha vacía mientras carga.
    pub fn loading(kind: &str, id: &str) -> Self {
        DetailsState {
            kind: kind.into(),
            id: id.into(),
            name: String::new(),
            description: None,
            background_url: None,
            status: LoadStatus::Loading,
            streams: vec![],
            episodes: vec![],
            video_id: None,
            current_video_id: None,
            in_library: false,
            watched: false,
        }
    }
}

pub(crate) fn addon_name(addons: &[Descriptor], base: &url::Url) -> String {
    addons
        .iter()
        .find(|a| &a.transport_url == base)
        .map(|a| a.manifest.name.clone())
        .unwrap_or_else(|| "Addon".into())
}

/// Convierte un título de catálogo en una tarjeta.
pub fn title_card(item: &MetaItemPreview) -> TitleCard {
    TitleCard {
        kind: item.r#type.clone(),
        id: item.id.clone(),
        name: item.name.clone(),
        year: item.release_info.clone().filter(|y| !y.is_empty()),
        poster_url: item.poster.as_ref().map(|u| u.to_string()),
    }
}

/// Arma las filas de inicio: solo catálogos de películas o series ya cargados y con títulos,
/// como en el escritorio.
pub fn home_state(catalogs: &[Catalog<MetaItemPreview>], addons: &[Descriptor]) -> HomeState {
    let mut rows = vec![];
    let mut loading = false;
    for catalog in catalogs {
        let Some(page) = catalog.first() else {
            continue;
        };
        let items = match &page.content {
            Some(Loadable::Ready(items)) => items,
            Some(Loadable::Loading) | None => {
                loading = true;
                continue;
            }
            Some(Loadable::Err(_)) => continue,
        };
        let kind = page.request.path.r#type.as_str();
        if items.is_empty() || !matches!(kind, "movie" | "series") {
            continue;
        }
        let id = page.request.path.id.as_str();
        let addon = addons.iter().find(|a| a.transport_url == page.request.base);
        let catalog_name = addon
            .and_then(|a| {
                a.manifest
                    .catalogs
                    .iter()
                    .find(|c| c.id == id && c.r#type == kind)
            })
            .and_then(|c| c.name.clone());
        let row = CatalogRow {
            addon_url: page.request.base.to_string(),
            addon_name: addon_name(addons, &page.request.base),
            catalog_id: id.into(),
            catalog_name,
            kind: kind.into(),
            items: items.iter().take(HOME_ROW_ITEMS).map(title_card).collect(),
        };
        rows.push((crate::addons::rank(&page.request.base), row));
    }
    rows.sort_by_key(|(rank, _)| *rank);
    let rows: Vec<CatalogRow> = rows.into_iter().map(|(_, row)| row).collect();
    // Sigue en `Loading` mientras falte algún catálogo, aunque ya haya filas: así Kotlin pone
    // el foco inicial recién cuando el orden de las filas no va a cambiar.
    let status = if loading || catalogs.is_empty() {
        LoadStatus::Loading
    } else if !rows.is_empty() {
        LoadStatus::Ready
    } else {
        LoadStatus::Error
    };
    HomeState {
        status,
        rows,
        continue_watching: vec![],
    }
}

pub fn library_card(item: &LibraryItem) -> TitleCard {
    TitleCard {
        kind: item.r#type.clone(),
        id: item.id.clone(),
        name: item.name.clone(),
        year: None,
        poster_url: item.poster.as_ref().map(|u| u.to_string()),
    }
}

/// "Seguir viendo", en el orden del core.
pub fn continue_watching(items: &[ContinueItem]) -> Vec<TitleCard> {
    items
        .iter()
        .map(|i| library_card(&i.library_item))
        .collect()
}

/// La biblioteca: lo último que se agregó o se miró, primero.
pub fn library_cards(library: &LibraryBucket) -> Vec<TitleCard> {
    let mut items: Vec<&LibraryItem> = library
        .items
        .values()
        .filter(|i| !i.removed && !i.temp)
        .collect();
    items.sort_by_key(|i| std::cmp::Reverse(i.mtime));
    items.into_iter().map(library_card).collect()
}

/// Una opción de Descubrir (tipo, catálogo o género). En los tipos, `label` es el tipo tal
/// cual ("movie", "series") para que Kotlin lo traduzca; en los géneros, `None` es "todos".
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Choice {
    pub label: Option<String>,
    pub selected: bool,
}

/// Qué lista de Descubrir se toca.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DiscoverPick {
    Kind,
    Catalog,
    Genre,
}

/// La pantalla Descubrir ("Ver todo" de una fila de inicio).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DiscoverState {
    /// `Error` si no hay catálogos o el catálogo falló; `Ready` con `items` vacío si no tiene
    /// títulos.
    pub status: LoadStatus,
    pub kinds: Vec<Choice>,
    pub catalogs: Vec<Choice>,
    pub genres: Vec<Choice>,
    pub items: Vec<TitleCard>,
    pub can_load_more: bool,
    pub loading_more: bool,
}

/// Los pedidos detrás de cada opción de Descubrir, en el mismo orden (no cruzan el puente).
#[derive(Debug, Clone, Default)]
pub struct DiscoverRequests {
    pub kinds: Vec<ResourceRequest>,
    pub catalogs: Vec<ResourceRequest>,
    pub genres: Vec<ResourceRequest>,
}

impl DiscoverRequests {
    pub fn get(&self, pick: DiscoverPick, index: usize) -> Option<&ResourceRequest> {
        match pick {
            DiscoverPick::Kind => &self.kinds,
            DiscoverPick::Catalog => &self.catalogs,
            DiscoverPick::Genre => &self.genres,
        }
        .get(index)
    }
}

/// Arma Descubrir, como `refresh_discover` del escritorio: solo películas y series, sin guías
/// de TV, y con el nombre del addon cuando dos catálogos se llaman igual.
pub fn discover_state(
    discover: &CatalogWithFilters<MetaItemPreview>,
    addons: &[Descriptor],
) -> (DiscoverState, DiscoverRequests) {
    let selectable = &discover.selectable;
    let mut requests = DiscoverRequests::default();
    let kinds = selectable
        .types
        .iter()
        .filter(|t| matches!(t.r#type.as_str(), "movie" | "series"))
        .map(|t| {
            requests.kinds.push(t.request.clone());
            Choice {
                label: Some(t.r#type.clone()),
                selected: t.selected,
            }
        })
        .collect();
    let mut catalogs: Vec<_> = selectable
        .catalogs
        .iter()
        .filter(|c| !c.is_epg_guide)
        .collect();
    catalogs.sort_by_key(|c| crate::addons::rank(&c.request.base));
    // Sin nombre en el manifest, el core usa el id del catálogo ("publicdomainmovies"): ahí se
    // muestra el nombre del addon, como en las filas de Inicio.
    let catalog_name = |c: &&_| -> String {
        let c: &rustream_env::stremio_core::models::catalog_with_filters::SelectableCatalog = c;
        if c.catalog == c.request.path.id {
            addon_name(addons, &c.request.base)
        } else {
            c.catalog.clone()
        }
    };
    let names: Vec<String> = catalogs.iter().map(catalog_name).collect();
    let catalog_choices = catalogs
        .iter()
        .zip(&names)
        .map(|(c, name)| {
            requests.catalogs.push(c.request.clone());
            let repeated = names.iter().filter(|n| *n == name).count() > 1;
            let label = if repeated {
                format!("{name} · {}", addon_name(addons, &c.request.base))
            } else {
                name.clone()
            };
            Choice {
                label: Some(label),
                selected: c.selected,
            }
        })
        .collect();
    let genres = selectable
        .extra
        .iter()
        .find(|e| e.name == "genre")
        .map(|e| {
            e.options
                .iter()
                .map(|o| {
                    requests.genres.push(o.request.clone());
                    Choice {
                        label: o.value.clone(),
                        selected: o.selected,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let items: Vec<TitleCard> = discover
        .catalog
        .iter()
        .filter_map(|page| match &page.content {
            Some(Loadable::Ready(items)) => Some(items.iter()),
            _ => None,
        })
        .flatten()
        .map(title_card)
        .collect();
    let last = discover.catalog.last().and_then(|p| p.content.as_ref());
    let loading = matches!(last, None | Some(Loadable::Loading));
    let status = if discover.selected.is_none() && discover.catalog.is_empty() {
        if selectable.catalogs.is_empty() {
            LoadStatus::Error
        } else {
            LoadStatus::Loading
        }
    } else if !items.is_empty() {
        LoadStatus::Ready
    } else {
        match last {
            Some(Loadable::Err(_)) => LoadStatus::Error,
            Some(Loadable::Ready(_)) => LoadStatus::Ready,
            _ => LoadStatus::Loading,
        }
    };
    let state = DiscoverState {
        status,
        kinds,
        catalogs: catalog_choices,
        genres,
        can_load_more: selectable.next_page.is_some() && !items.is_empty(),
        loading_more: loading && !items.is_empty(),
        items,
    };
    (state, requests)
}

/// Los ajustes del núcleo que muestra la pantalla de Ajustes. Los idiomas van en ISO 639-2
/// ("spa", "eng"), como los guarda stremio-core; `None` es "el del video".
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SettingsState {
    pub audio_language: Option<String>,
    pub subtitles_language: Option<String>,
    pub binge_watching: bool,
    /// Tamaño de los subtítulos, en % del normal.
    pub subtitles_size: u8,
    /// Distancia de los subtítulos al borde de abajo, en % del alto.
    pub subtitles_offset: u8,
}

pub fn settings_state(settings: &Settings) -> SettingsState {
    SettingsState {
        audio_language: settings.audio_language.clone(),
        subtitles_language: settings.subtitles_language.clone(),
        binge_watching: settings.binge_watching,
        subtitles_size: settings.subtitles_size,
        subtitles_offset: settings.subtitles_offset,
    }
}

/// Copia en `settings` lo que se cambia desde Android.
pub fn apply_settings(settings: &mut Settings, state: &SettingsState) {
    settings.audio_language.clone_from(&state.audio_language);
    settings
        .subtitles_language
        .clone_from(&state.subtitles_language);
    settings.binge_watching = state.binge_watching;
    settings.subtitles_size = state.subtitles_size;
    settings.subtitles_offset = state.subtitles_offset;
}

/// Los recursos de addons que fallaron, como "URL del addon (tipo/id): error", para el log.
pub fn catalog_errors(catalogs: &[Catalog<MetaItemPreview>]) -> Vec<String> {
    catalogs
        .iter()
        .filter_map(|c| c.first())
        .filter_map(|page| match &page.content {
            Some(Loadable::Err(e)) => Some(format!(
                "{} ({}/{}): {e:?}",
                page.request.base, page.request.path.r#type, page.request.path.id
            )),
            _ => None,
        })
        .collect()
}

/// Lo mismo para la ficha abierta: la ficha y sus fuentes.
pub fn details_errors(details: &MetaDetails) -> Vec<String> {
    let meta = details.meta_items.iter().filter_map(|m| match &m.content {
        Some(Loadable::Err(e)) => Some(format!("{} (meta): {e:?}", m.request.base)),
        _ => None,
    });
    let streams = details.streams.iter().filter_map(|s| match &s.content {
        Some(Loadable::Err(e)) => Some(format!(
            "{} (streams {}): {e:?}",
            s.request.base, s.request.path.id
        )),
        _ => None,
    });
    meta.chain(streams).collect()
}

/// Texto de una fuente: nombre y descripción del addon, en una línea.
fn stream_title(stream: &Stream) -> String {
    let parts: Vec<String> = [stream.name.as_deref(), stream.description.as_deref()]
        .into_iter()
        .flatten()
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|t| !t.is_empty())
        .collect();
    if parts.is_empty() {
        "Stream".into()
    } else {
        parts.join(" · ")
    }
}

/// Arma la ficha abierta. Devuelve también las fuentes originales, en el mismo orden que
/// `streams`, para poder reproducirlas por índice.
/// Una fuente de la ficha, con lo que necesita el modelo del reproductor para guardar el
/// progreso y buscar subtítulos y el próximo episodio.
#[derive(Clone, Debug)]
pub struct PlayableStream {
    pub stream: Stream,
    /// El pedido al addon que dio la fuente.
    pub request: ResourceRequest,
    /// El pedido de la ficha (para el título y los episodios).
    pub meta_request: Option<ResourceRequest>,
}

pub fn details_state(
    details: &MetaDetails,
    kind: &str,
    id: &str,
    addons: &[Descriptor],
    used_streams: &StreamsBucket,
) -> (DetailsState, Vec<PlayableStream>) {
    let mut state = DetailsState::loading(kind, id);
    let Some(selected) = &details.selected else {
        return (state, vec![]);
    };
    // El core todavía puede tener la ficha anterior.
    if selected.meta_path.id != id {
        return (state, vec![]);
    }
    state.video_id = selected
        .stream_path
        .as_ref()
        .map(|p| p.id.clone())
        .filter(|v| v != id);
    let (meta, meta_request) = details
        .meta_items
        .iter()
        .find_map(|m| match &m.content {
            Some(Loadable::Ready(meta)) => Some((meta, m.request.clone())),
            _ => None,
        })
        .unzip();
    match meta {
        Some(meta) => {
            state.name = meta.preview.name.clone();
            state.description = meta.preview.description.clone();
            state.background_url = meta.preview.background.as_ref().map(|u| u.to_string());
            state.status = LoadStatus::Ready;
            // El episodio empezado, y cuánto se vio.
            let started = details
                .library_item
                .as_ref()
                .map(|item| &item.state)
                .filter(|s| s.time_offset > 0)
                .and_then(|s| {
                    let part = match s.duration {
                        0 => 0.0,
                        duration => s.time_offset as f32 / duration as f32,
                    };
                    Some((s.video_id.as_deref()?, part))
                });
            let mut episodes: Vec<Episode> = meta
                .videos
                .iter()
                .filter_map(|v| {
                    let info = v.series_info.as_ref()?;
                    let seen = details.watched.as_ref();
                    let watched = seen.is_some_and(|w| w.get_video(&v.id));
                    let progress = started
                        // Uno ya visto no muestra la barra (el core deja el último en 100 %).
                        .filter(|(id, part)| *id == v.id && !watched && *part < 0.95)
                        .map_or(0.0, |(_, part)| part);
                    Some(Episode {
                        video_id: v.id.clone(),
                        season: info.season,
                        episode: info.episode,
                        title: v.title.clone(),
                        thumbnail_url: v.thumbnail.clone(),
                        watched,
                        progress,
                    })
                })
                .collect();
            // La temporada 0 (especiales) va al final.
            episodes.sort_by_key(|e| (e.season == 0, e.season, e.episode));
            let now = <rustream_env::DesktopEnv as rustream_env::stremio_core::runtime::Env>::now();
            let seen: Vec<rustream_env::Seen> = episodes
                .iter()
                .map(|e| rustream_env::Seen {
                    id: &e.video_id,
                    season: e.season,
                    episode: e.episode,
                    watched: e.watched,
                    aired: meta
                        .videos
                        .iter()
                        .find(|v| v.id == e.video_id)
                        .and_then(|v| v.released)
                        .is_none_or(|date| date <= now),
                })
                .collect();
            // Si el último que se abrió ya está visto, el que sigue sin ver.
            state.current_video_id = rustream_env::up_next(&seen, started.map(|(id, _)| id))
                .map(str::to_string)
                // Sin empezar la serie, el que se bajó para ver.
                .or_else(|| crate::preload::waiting_video(id))
                .filter(|id| episodes.iter().any(|e| e.video_id == *id));
            state.episodes = episodes;
        }
        None => {
            let failed = !details.meta_items.is_empty()
                && details
                    .meta_items
                    .iter()
                    .all(|m| matches!(m.content, Some(Loadable::Err(_))));
            if failed {
                state.status = LoadStatus::Error;
            }
        }
    }
    let mut lists: Vec<&ResourceLoadable<Vec<Stream>>> = details
        .meta_streams
        .iter()
        .chain(details.streams.iter())
        .collect();
    lists.sort_by_key(|l| crate::addons::rank(&l.request.base));
    // La fuente que se usó la última vez para este video (la guarda el core al reproducir) y
    // cuánto se vio.
    let video_key = state.video_id.clone().unwrap_or_else(|| id.to_string());
    let last_used = used_streams
        .items
        .get(&StreamsItemKey {
            meta_id: id.to_string(),
            video_id: video_key.clone(),
        })
        .map(|item| item.stream.clone());
    let watched = details
        .library_item
        .as_ref()
        .map(|item| &item.state)
        .filter(|s| s.video_id.as_deref() == Some(video_key.as_str()) && s.duration > 0)
        .map_or(0.0, |s| {
            (s.time_offset as f32 / s.duration as f32).clamp(0.0, 1.0)
        });
    let mut originals = vec![];
    let place = state
        .episodes
        .iter()
        .find(|e| e.video_id == video_key)
        .map(|e| (e.season, e.episode));
    for list in lists {
        if let Some(Loadable::Ready(streams)) = &list.content {
            let addon = addon_name(addons, &list.request.base);
            // Algunos complementos mandan también otros episodios: van al final.
            let mut others = vec![];
            for stream in streams {
                let is_last_used = last_used.as_ref() == Some(stream);
                let file = stream.behavior_hints.filename.as_deref();
                let other = place.and_then(|(s, e)| rustream_env::other_episode(file?, s, e));
                let mut info = crate::stream_info::parse(
                    stream.name.as_deref().unwrap_or_default(),
                    stream.description.as_deref().unwrap_or_default(),
                    stream.behavior_hints.filename.as_deref(),
                    stream.behavior_hints.video_size,
                );
                let rows = match other {
                    Some(code) => {
                        info.tags.insert(0, code);
                        &mut others
                    }
                    None => &mut state.streams,
                };
                rows.push(StreamItem {
                    index: originals.len() as u32,
                    addon: addon.clone(),
                    title: stream_title(stream),
                    playable: crate::torrents::is_playable(stream),
                    oversize: crate::torrents::oversize(stream),
                    quality: info.quality,
                    file: info.file,
                    size: info.size,
                    seeders: info.seeders,
                    origin: info.origin,
                    flags: info.flags,
                    tags: info.tags,
                    instant: info.instant,
                    last_used: is_last_used,
                    watched: if is_last_used { watched } else { 0.0 },
                    downloaded: crate::torrents::downloaded(stream).unwrap_or(-1.0),
                    download_key: crate::torrents::download_key(stream),
                });
                originals.push(PlayableStream {
                    stream: stream.clone(),
                    request: list.request.clone(),
                    meta_request: meta_request.clone(),
                });
            }
            state.streams.append(&mut others);
        }
    }
    (state, originals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustream_env::stremio_core::types::addon::{ResourcePath, ResourceRequest};

    fn preview(json: &str) -> MetaItemPreview {
        serde_json::from_str(json).expect("título de prueba")
    }

    fn page(
        base: &str,
        kind: &str,
        id: &str,
        content: Option<Loadable<Vec<MetaItemPreview>, ()>>,
    ) -> Catalog<MetaItemPreview> {
        let content = content.map(|c| match c {
            Loadable::Ready(items) => Loadable::Ready(items),
            Loadable::Loading => Loadable::Loading,
            Loadable::Err(()) => Loadable::Err(
                rustream_env::stremio_core::models::common::ResourceError::EmptyContent,
            ),
        });
        vec![ResourceLoadable {
            request: ResourceRequest {
                base: base.parse().unwrap(),
                path: ResourcePath::without_extra("catalog", kind, id),
            },
            content,
        }]
    }

    const BASE: &str = "https://example.com/manifest.json";

    #[test]
    fn home_rows_skip_other_types_and_empty_catalogs() {
        let movie = preview(
            r#"{"id":"tt0063350","type":"movie","name":"Night of the Living Dead","releaseInfo":"1968","poster":"https://example.com/p.jpg"}"#,
        );
        let catalogs = vec![
            page(BASE, "movie", "top", Some(Loadable::Ready(vec![movie]))),
            page(BASE, "tv", "channels", Some(Loadable::Ready(vec![]))),
            page(BASE, "series", "top", Some(Loadable::Ready(vec![]))),
        ];
        let state = home_state(&catalogs, &[]);
        assert_eq!(state.status, LoadStatus::Ready);
        assert_eq!(state.rows.len(), 1);
        let row = &state.rows[0];
        assert_eq!(
            (row.catalog_id.as_str(), row.kind.as_str()),
            ("top", "movie")
        );
        assert_eq!(row.addon_name, "Addon");
        assert_eq!(
            row.items[0],
            TitleCard {
                kind: "movie".into(),
                id: "tt0063350".into(),
                name: "Night of the Living Dead".into(),
                year: Some("1968".into()),
                poster_url: Some("https://example.com/p.jpg".into()),
            }
        );
    }

    #[test]
    fn home_rows_are_limited() {
        let items: Vec<MetaItemPreview> = (0..30)
            .map(|i| preview(&format!(r#"{{"id":"tt{i}","type":"movie","name":"M{i}"}}"#)))
            .collect();
        let state = home_state(
            &[page(BASE, "movie", "top", Some(Loadable::Ready(items)))],
            &[],
        );
        assert_eq!(state.rows[0].items.len(), HOME_ROW_ITEMS);
    }

    #[test]
    fn home_status() {
        assert_eq!(home_state(&[], &[]).status, LoadStatus::Loading);
        let loading = [page(BASE, "movie", "top", Some(Loadable::Loading))];
        assert_eq!(home_state(&loading, &[]).status, LoadStatus::Loading);
        let failed = [page(BASE, "movie", "top", Some(Loadable::Err(())))];
        assert_eq!(home_state(&failed, &[]).status, LoadStatus::Error);
        let items = vec![preview(r#"{"id":"tt1","type":"movie","name":"M"}"#)];
        let partial = [
            page(BASE, "movie", "top", Some(Loadable::Ready(items))),
            page(BASE, "series", "top", Some(Loadable::Loading)),
        ];
        let state = home_state(&partial, &[]);
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.status, LoadStatus::Loading);
    }

    #[test]
    fn stream_titles_and_direct() {
        let direct: Stream = serde_json::from_str(
            r#"{"url":"https://example.com/v.mp4","name":"Public Domain\n720p","description":"Archive.org"}"#,
        )
        .unwrap();
        let torrent: Stream = serde_json::from_str(
            r#"{"infoHash":"08ada5a7a6183aae1e09d831df6748d566095a10","fileIdx":5}"#,
        )
        .unwrap();
        assert!(crate::torrents::is_playable(&direct));
        // Sin el servidor de torrents en marcha, un torrent no se puede reproducir.
        assert!(!crate::torrents::is_playable(&torrent));
        assert_eq!(stream_title(&direct), "Public Domain 720p · Archive.org");
        assert_eq!(stream_title(&torrent), "Stream");
    }

    #[test]
    fn details_without_selection_is_loading() {
        let (state, streams) = details_state(
            &MetaDetails::default(),
            "movie",
            "tt1",
            &[],
            &StreamsBucket::default(),
        );
        assert_eq!(state.status, LoadStatus::Loading);
        assert!(streams.is_empty());
    }

    #[test]
    fn discover_without_catalogs_is_an_error() {
        let (state, requests) = discover_state(&CatalogWithFilters::default(), &[]);
        assert_eq!(state.status, LoadStatus::Error);
        assert!(state.items.is_empty() && !state.can_load_more);
        assert!(requests.get(DiscoverPick::Catalog, 0).is_none());
    }

    #[test]
    fn settings_round_trip() {
        let mut settings = Settings::default();
        let state = SettingsState {
            audio_language: Some("spa".into()),
            subtitles_language: None,
            binge_watching: false,
            subtitles_size: 150,
            subtitles_offset: 10,
        };
        apply_settings(&mut settings, &state);
        assert_eq!(settings_state(&settings), state);
    }
}

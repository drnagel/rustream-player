//! Datos simples que se mandan a Kotlin y las funciones que los arman a partir del modelo.
//!
//! Ningún tipo de stremio-core cruza el puente: Kotlin solo ve estos registros.

use rustream_env::stremio_core::models::catalogs_with_extra::Catalog;
use rustream_env::stremio_core::models::common::{Loadable, ResourceLoadable};
use rustream_env::stremio_core::models::continue_watching_preview::Item as ContinueItem;
use rustream_env::stremio_core::models::meta_details::MetaDetails;
use rustream_env::stremio_core::types::addon::Descriptor;
use rustream_env::stremio_core::types::library::{LibraryBucket, LibraryItem};
use rustream_env::stremio_core::types::resource::{
    MetaItemPreview, Stream, StreamSource as CoreSource,
};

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
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Episode {
    pub video_id: String,
    pub season: u32,
    pub episode: u32,
    pub title: String,
    pub thumbnail_url: Option<String>,
}

/// Un addon instalado.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AddonItem {
    pub url: String,
    pub name: String,
    pub description: Option<String>,
    /// Los addons protegidos (Cinemeta, etc.) no se pueden desinstalar.
    pub removable: bool,
}

/// Una fuente de la ficha, tal como la da el addon. `index` es lo que se le pasa a
/// `stream_url`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StreamItem {
    pub index: u32,
    pub addon: String,
    pub title: String,
    pub direct: bool,
}

/// La ficha de un título con sus fuentes.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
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
    pub in_library: bool,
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
            in_library: false,
        }
    }
}

fn addon_name(addons: &[Descriptor], base: &url::Url) -> String {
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
        rows.push(CatalogRow {
            addon_name: addon_name(addons, &page.request.base),
            catalog_id: id.into(),
            catalog_name,
            kind: kind.into(),
            items: items.iter().take(HOME_ROW_ITEMS).map(title_card).collect(),
        });
    }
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

pub fn addon_items(addons: &[Descriptor]) -> Vec<AddonItem> {
    addons
        .iter()
        .map(|a| AddonItem {
            url: a.transport_url.to_string(),
            name: a.manifest.name.clone(),
            description: a.manifest.description.clone(),
            removable: !a.flags.protected,
        })
        .collect()
}

/// Se puede reproducir directo (sin servidor de torrents) en el paso 1.
pub fn is_direct(stream: &Stream) -> bool {
    matches!(stream.source, CoreSource::Url { .. })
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
pub fn details_state(
    details: &MetaDetails,
    kind: &str,
    id: &str,
    addons: &[Descriptor],
) -> (DetailsState, Vec<Stream>) {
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
    let meta = details.meta_items.iter().find_map(|m| match &m.content {
        Some(Loadable::Ready(meta)) => Some(meta),
        _ => None,
    });
    match meta {
        Some(meta) => {
            state.name = meta.preview.name.clone();
            state.description = meta.preview.description.clone();
            state.background_url = meta.preview.background.as_ref().map(|u| u.to_string());
            state.status = LoadStatus::Ready;
            let mut episodes: Vec<Episode> = meta
                .videos
                .iter()
                .filter_map(|v| {
                    let info = v.series_info.as_ref()?;
                    Some(Episode {
                        video_id: v.id.clone(),
                        season: info.season,
                        episode: info.episode,
                        title: v.title.clone(),
                        thumbnail_url: v.thumbnail.clone(),
                    })
                })
                .collect();
            // La temporada 0 (especiales) va al final.
            episodes.sort_by_key(|e| (e.season == 0, e.season, e.episode));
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
    let lists: Vec<&ResourceLoadable<Vec<Stream>>> = details
        .meta_streams
        .iter()
        .chain(details.streams.iter())
        .collect();
    let mut originals = vec![];
    for list in lists {
        if let Some(Loadable::Ready(streams)) = &list.content {
            let addon = addon_name(addons, &list.request.base);
            for stream in streams {
                state.streams.push(StreamItem {
                    index: originals.len() as u32,
                    addon: addon.clone(),
                    title: stream_title(stream),
                    direct: is_direct(stream),
                });
                originals.push(stream.clone());
            }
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
        assert!(is_direct(&direct));
        assert!(!is_direct(&torrent));
        assert_eq!(stream_title(&direct), "Public Domain 720p · Archive.org");
        assert_eq!(stream_title(&torrent), "Stream");
    }

    #[test]
    fn details_without_selection_is_loading() {
        let (state, streams) = details_state(&MetaDetails::default(), "movie", "tt1", &[]);
        assert_eq!(state.status, LoadStatus::Loading);
        assert!(streams.is_empty());
    }
}

//! Puente entre stremio-core y la interfaz Slint.
//!
//! Todo lo de este módulo corre en el hilo de la interfaz. Cada vez que el modelo de
//! stremio-core cambia (o llega una imagen) se agenda un `refresh`, que vuelve a armar lo que se
//! ve a partir del modelo. Las filas se actualizan en el lugar, para no perder el desplazamiento.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures::channel::mpsc::Receiver;
use futures::StreamExt;
use rustream_env::model::{actions, CoreEvent, CoreRuntime, DesktopModel, DesktopModelField};
use rustream_env::stremio_core::models::catalogs_with_extra::CatalogsWithExtra;
use rustream_env::stremio_core::models::common::{Loadable, ResourceLoadable};
use rustream_env::stremio_core::runtime::msg::{Action, ActionCtx, ActionMetaDetails};
use rustream_env::stremio_core::runtime::RuntimeAction;
use rustream_env::stremio_core::types::addon::{Descriptor, ResourcePath, ResourceRequest};
use rustream_env::stremio_core::types::library::LibraryItem;
use rustream_env::stremio_core::types::resource::{
    MetaItemPreview, Stream, StreamSource as CoreSource, Video,
};
use rustream_env::stremio_core::types::streams::StreamsItemKey;
use rustream_env::DesktopEnv;
use slint::{Color, ComponentHandle, Image, Model, ModelRc, SharedString, VecModel, Weak};

use crate::i18n::{tr, trf};
use crate::image_cache::ImageCache;
use crate::images::{self, Kind};
use crate::streams::{self, Quality};
use crate::{AppWindow, CatalogRow, Episode, LangFlag, StreamGroup, StreamSource, Title};

/// Cuántos catálogos de inicio se piden a los addons.
const BOARD_CATALOGS: usize = 20;
/// Demora para juntar varios cambios seguidos en un solo `refresh`.
const REFRESH_DELAY: Duration = Duration::from_millis(40);

thread_local! {
    static BRIDGE: RefCell<Option<Bridge>> = const { RefCell::new(None) };
}

/// Una fuente tal como la devolvió el addon, con el pedido que la trajo.
#[derive(Clone)]
pub(crate) struct PlayItem {
    pub stream: Stream,
    pub request: Option<ResourceRequest>,
}

/// El título y el episodio de las fuentes que se muestran.
#[derive(Clone)]
pub(crate) struct PlayContext {
    pub kind: String,
    pub meta_id: String,
    pub video_id: String,
    pub meta_request: Option<ResourceRequest>,
}

pub(crate) struct Bridge {
    app: Weak<AppWindow>,
    runtime: CoreRuntime,
    cache_dir: PathBuf,
    images: ImageCache,
    refresh_scheduled: bool,
    /// Mientras se recargan los catálogos de Inicio se dejan los que se están viendo (hasta esa
    /// hora como mucho).
    keep_board: Option<Instant>,

    rows: Rc<VecModel<CatalogRow>>,
    row_keys: Vec<String>,
    // Catálogo de cada fila de Inicio, para "Ver todo" (ninguno en "Seguir viendo").
    row_requests: Vec<Option<ResourceRequest>>,
    // Películas ya vistas (para el ojo de los pósters), según la biblioteca local.
    watched_movies: HashSet<String>,
    search_rows: Rc<VecModel<CatalogRow>>,
    search_keys: Vec<String>,

    /// Título abierto en el detalle: (tipo, id).
    open: Option<(String, String)>,
    detail_key: String,
    seasons: Vec<u32>,
    selected_season: usize,
    episodes_key: String,
    streams: Vec<StreamSource>,
    streams_key: String,
    play_items: Vec<PlayItem>,
    play_context: Option<PlayContext>,
    /// Calidad elegida en el filtro (`None` = todas).
    selected_quality: Option<String>,
    /// Orden de las fuentes: 0 recomendado, 1 más semillas, 2 menor tamaño, 3 mayor tamaño.
    stream_sort: i32,
    addons_key: String,

    /// Filtro de la biblioteca: 0 = todo, 1 = películas, 2 = series.
    library_filter: i32,
    /// Orden (clave de `settings::LIBRARY_SORTS`) y si se muestra solo lo no visto.
    library_sort: String,
    library_unwatched: bool,
    library_key: String,

    /// Títulos parecidos al abierto: para cuál se pidieron y los que llegaron.
    similar_of: String,
    similar: Vec<MetaItemPreview>,
    similar_key: String,

    /// Descubrir: los pedidos de cada chip (tipo, catálogo y género), para elegirlos.
    discover_types: Vec<ResourceRequest>,
    discover_catalogs: Vec<ResourceRequest>,
    discover_genres: Vec<ResourceRequest>,
    discover_key: String,
}

/// Arranca el puente: conecta los callbacks, pide los catálogos de inicio y escucha los cambios
/// del modelo.
pub fn start(app: &AppWindow, runtime: CoreRuntime, rx: Receiver<CoreEvent>, cache_dir: PathBuf) {
    let _ = std::fs::create_dir_all(&cache_dir);
    let images_dir = cache_dir.clone();
    std::thread::spawn(move || images::trim_cache(&images_dir));
    let rows = Rc::new(VecModel::<CatalogRow>::default());
    let search_rows = Rc::new(VecModel::<CatalogRow>::default());
    app.set_rows(ModelRc::from(rows.clone()));
    app.set_search_rows(ModelRc::from(search_rows.clone()));

    BRIDGE.with(|cell| {
        *cell.borrow_mut() = Some(Bridge {
            app: app.as_weak(),
            runtime: runtime.clone(),
            cache_dir,
            images: ImageCache::default(),
            refresh_scheduled: false,
            keep_board: None,
            rows,
            row_keys: vec![],
            row_requests: vec![],
            watched_movies: HashSet::new(),
            search_rows,
            search_keys: vec![],
            open: None,
            detail_key: String::new(),
            seasons: vec![],
            selected_season: 0,
            episodes_key: String::new(),
            streams: vec![],
            play_items: vec![],
            play_context: None,
            streams_key: String::new(),
            selected_quality: None,
            stream_sort: 0,
            addons_key: String::new(),
            library_filter: 0,
            library_sort: String::new(),
            library_unwatched: false,
            similar_of: String::new(),
            similar: vec![],
            similar_key: String::new(),
            library_key: String::new(),
            discover_types: vec![],
            discover_catalogs: vec![],
            discover_genres: vec![],
            discover_key: String::new(),
        })
    });

    app.on_open_title(open_title);
    app.on_search(search);
    app.on_select_season(|index| {
        with(|b| b.selected_season = index.max(0) as usize);
        schedule_refresh();
    });
    app.on_select_episode(select_episode);
    app.on_toggle_library(toggle_library);
    app.on_toggle_watched(|| {
        let watched = with(|b| b.app().is_some_and(|app| app.get_watched())).unwrap_or(false);
        dispatch(meta_details_action(ActionMetaDetails::MarkAsWatched(
            !watched,
        )));
    });
    app.on_toggle_episode_watched(|episode| {
        let video = with(|b| {
            let model = b.runtime.model().ok()?;
            open_meta_video(&model, &episode.id)
        })
        .flatten();
        if let Some(video) = video {
            dispatch(meta_details_action(ActionMetaDetails::MarkVideoAsWatched(
                video,
                !episode.watched,
            )));
        }
    });
    app.on_toggle_season_watched(|| {
        let season = with(|b| {
            let watched = b.app().is_some_and(|app| app.get_season_watched());
            Some((b.seasons.get(b.selected_season).copied()?, watched))
        })
        .flatten();
        if let Some((season, watched)) = season {
            dispatch(meta_details_action(ActionMetaDetails::MarkSeasonAsWatched(
                season, !watched,
            )));
        }
    });
    app.on_resume_title(resume_title);
    app.on_dismiss_title(dismiss_title);
    app.on_open_discover(|| {
        let loaded = with(|b| {
            b.runtime
                .model()
                .is_ok_and(|model| model.discover.selected.is_some())
        })
        .unwrap_or(false);
        if !loaded {
            dispatch(actions::load_discover(None));
        }
    });
    let select = |pick: fn(&Bridge) -> &Vec<ResourceRequest>| {
        move |index: i32| {
            let request = with(|b| pick(b).get(usize::try_from(index).ok()?).cloned()).flatten();
            if let Some(request) = request {
                dispatch(actions::load_discover(Some(request)));
            }
        }
    };
    app.on_select_discover_type(select(|b| &b.discover_types));
    app.on_select_discover_catalog(select(|b| &b.discover_catalogs));
    app.on_select_discover_genre(select(|b| &b.discover_genres));
    app.on_see_all(|index| {
        let request = with(|b| {
            b.row_requests
                .get(usize::try_from(index).ok()?)
                .cloned()
                .flatten()
        })
        .flatten();
        if let Some(request) = request {
            dispatch(actions::load_discover(Some(request)));
        }
    });
    app.on_similar_toggled(schedule_refresh);
    app.on_discover_load_more(|| dispatch(actions::discover_next_page()));
    app.on_select_library_filter(|filter| {
        with(|b| {
            b.library_filter = filter;
            b.library_key.clear();
        });
        schedule_refresh();
    });
    let weak = app.as_weak();
    app.on_open_similar(move |title| {
        let Some(app) = weak.upgrade() else { return };
        crate::history::open_from_detail(&app, &title);
        open_title(title);
    });
    let weak = app.as_weak();
    app.on_search_person(move |name| {
        let Some(app) = weak.upgrade() else { return };
        app.set_search_query(name.clone());
        search(name);
        app.set_page(3);
    });
    app.on_select_sort(|index| {
        with(|b| {
            b.stream_sort = index;
            b.streams_key.clear();
            if let Some(app) = b.app() {
                app.set_stream_sort(index);
            }
        });
        schedule_refresh();
    });
    app.on_select_quality(|index| {
        with(|b| {
            b.selected_quality = if index <= 0 {
                None
            } else {
                b.app().and_then(|app| {
                    app.get_qualities()
                        .row_data(index as usize)
                        .map(|q| q.to_string())
                })
            };
            b.streams_key.clear();
        });
        schedule_refresh();
    });

    // Los cambios del modelo llegan por este canal desde el runtime de tareas.
    let log_core = std::env::var_os("RUSTREAM_LOG_CORE").is_some();
    DesktopEnv::spawn(async move {
        let mut rx = rx;
        while let Some(event) = rx.next().await {
            match event {
                CoreEvent::NewState(..) => {
                    let _ = slint::invoke_from_event_loop(schedule_refresh);
                }
                CoreEvent::CoreEvent(event) if log_core => eprintln!("[core] {event:?}"),
                CoreEvent::CoreEvent(_) => {}
            }
        }
    });

    DesktopEnv::on_catalogs_changed(|| {
        let _ = slint::invoke_from_event_loop(replace_board);
    });
    runtime.dispatch(actions::load_board());
    runtime.dispatch(actions::load_catalogs_range(
        DesktopModelField::Board,
        0..BOARD_CATALOGS,
    ));
}

/// La fuente `index` del título abierto, con su contexto, para reproducirla.
pub(crate) fn play_item(index: i32) -> Option<(PlayItem, PlayContext)> {
    with(|b| {
        let item = b.play_items.get(usize::try_from(index).ok()?)?.clone();
        Some((item, b.play_context.clone()?))
    })
    .flatten()
}

/// La primera fuente reproducible del título abierto.
pub fn first_playable() -> Option<StreamSource> {
    with(|b| {
        // Primero las fuentes de los addons; el tráiler solo si no hay otra.
        b.streams
            .iter()
            .filter(|s| s.playable)
            .min_by_key(|s| s.addon == tr("Trailer"))
            .cloned()
    })
    .flatten()
}

/// Vuelve a pedir los catálogos de inicio (por ejemplo, después de instalar un addon).
pub(crate) fn reload_board() {
    dispatch(actions::load_board());
    dispatch(actions::load_catalogs_range(
        DesktopModelField::Board,
        0..BOARD_CATALOGS,
    ));
}

/// Los catálogos que se mostraron de la copia guardada tienen cambios: se cargan de nuevo, sin
/// vaciar la pantalla en el medio.
fn replace_board() {
    with(|b| b.keep_board = Some(Instant::now() + KEEP_BOARD));
    dispatch(actions::unload(DesktopModelField::Board));
    reload_board();
    // Si para entonces algo no llegó, se muestra lo que haya.
    slint::Timer::single_shot(KEEP_BOARD, schedule_refresh);
}

pub(crate) fn with<R>(f: impl FnOnce(&mut Bridge) -> R) -> Option<R> {
    BRIDGE.with(|cell| cell.borrow_mut().as_mut().map(f))
}

pub(crate) fn dispatch(action: RuntimeAction<DesktopEnv, DesktopModel>) {
    // Se clona el runtime para no tener el puente prestado mientras el core procesa la acción.
    if let Some(runtime) = with(|b| b.runtime.clone()) {
        runtime.dispatch(action);
    }
}

/// Cambió el idioma: se rearman todas las pantallas con los textos nuevos.
pub(crate) fn language_changed() {
    with(|b| {
        // Claves en blanco (sin cambiar cuántas hay: tienen que seguir al modelo de filas).
        b.row_keys.iter_mut().for_each(String::clear);
        b.search_keys.iter_mut().for_each(String::clear);
        for key in [
            &mut b.detail_key,
            &mut b.episodes_key,
            &mut b.streams_key,
            &mut b.addons_key,
            &mut b.library_key,
            &mut b.discover_key,
            &mut b.similar_key,
        ] {
            key.clear();
        }
    });
    crate::calendar::language_changed();
    schedule_refresh();
}

/// Cambió el orden de los addons: se rearman las pantallas donde se ve.
pub(crate) fn order_changed() {
    with(|b| b.streams_key.clear());
    schedule_refresh();
}

/// Orden y filtro de la biblioteca (de los ajustes).
pub(crate) fn library_options(sort: &str, unwatched: bool) {
    with(|b| {
        b.library_sort = sort.to_string();
        b.library_unwatched = unwatched;
    });
    schedule_refresh();
}

/// Avanzaron las descargas: se actualizan las filas de las fuentes a la vista, sin rearmarlas.
pub(crate) fn downloads_changed() {
    if let Some(app) = with(|b| b.app.upgrade()).flatten() {
        show_downloads(&app);
        crate::preload::show_usage(&app);
    }
}

fn show_downloads(app: &AppWindow) {
    for group in app.get_stream_groups().iter() {
        for (i, row) in group.streams.iter().enumerate() {
            let mut new = row.clone();
            crate::preload::describe(&mut new);
            if new != row {
                group.streams.set_row_data(i, new);
            }
        }
    }
}

pub(crate) fn schedule_refresh() {
    let first = with(|b| !std::mem::replace(&mut b.refresh_scheduled, true)).unwrap_or(false);
    if first {
        slint::Timer::single_shot(REFRESH_DELAY, || {
            with(|b| {
                b.refresh_scheduled = false;
                b.refresh();
            });
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Callbacks de la interfaz
// ---------------------------------------------------------------------------------------------

fn open_title(title: Title) {
    // Abierto de nuevo, empieza arriba (los botones atrás y adelante conservan la altura).
    crate::scroll_memory::forget(&format!("1/{}", title.id));
    let action = with(|b| {
        b.open = Some((title.kind.to_string(), title.id.to_string()));
        b.detail_key.clear();
        b.episodes_key.clear();
        b.streams_key.clear();
        b.streams.clear();
        b.seasons.clear();
        b.selected_season = 0;
        b.similar_of.clear();
        b.similar.clear();
        b.similar_key.clear();
        if let Some(app) = b.app.upgrade() {
            app.set_directors(ModelRc::default());
            app.set_cast_names(ModelRc::default());
            app.set_similar(ModelRc::default());
            app.set_show_similar(false);
            app.set_selected(title.clone());
            app.set_detail_status(SharedString::new());
            app.set_is_series(title.kind == "series");
            app.set_seasons(ModelRc::default());
            app.set_episodes(ModelRc::default());
            show_episode(&app, SharedString::new());
            app.set_show_sources(false);
            app.set_stream_groups(ModelRc::default());
            app.set_streams_status(tr("Looking for streams…").into());
            app.set_can_play(false);
        }
        actions::load_meta_details(&title.kind, &title.id)
    });
    if let Some(action) = action {
        dispatch(action);
        // Una serie sin empezar se abre en el episodio que se descargó.
        if let Some(video) = unstarted_download(&title) {
            select_episode(Episode {
                id: video.into(),
                ..Default::default()
            });
        }
        schedule_refresh();
    }
}

/// El episodio descargado de una serie que todavía no se empezó.
fn unstarted_download(title: &Title) -> Option<String> {
    let video = crate::preload::waiting_video(&title.id)?;
    let started = with(|b| {
        let model = b.runtime.model().ok()?;
        let item = model.ctx.library.items.get(title.id.as_str())?;
        item.state.video_id.clone()
    });
    (title.kind == "series" && started.flatten().is_none()).then_some(video)
}

fn search(query: SharedString) {
    let query = query.trim().to_string();
    if query.is_empty() {
        return;
    }
    crate::scroll_memory::forget("3");
    with(|b| {
        b.search_keys.clear();
        b.search_rows.set_vec(vec![]);
        if let Some(app) = b.app.upgrade() {
            app.set_search_status(tr("Searching…").into());
            app.set_searched(query.as_str().into());
        }
    });
    dispatch(actions::search(&query));
    dispatch(actions::load_catalogs_range(
        DesktopModelField::Search,
        0..BOARD_CATALOGS,
    ));
}

/// "Reproducir" en Seguir viendo: retoma el último video con la última fuente que se usó. Si
/// no hay una fuente guardada, abre el detalle en ese episodio para elegir una.
fn resume_title(title: Title) {
    // Lo que está en la fila solo por haberse descargado.
    let started = with(|b| {
        let model = b.runtime.model().ok()?;
        let mut items = model.continue_watching_preview.items.iter();
        Some(items.any(|item| item.library_item.id == title.id.as_str()))
    });
    if started.flatten() != Some(true) {
        if let Some((item, context)) = crate::preload::waiting_play(&title.id) {
            if let Some(app) = with(|b| b.app.upgrade()).flatten() {
                app.set_return_page(app.get_page());
                app.set_page(1);
            }
            open_title(title.clone());
            crate::playback::play_saved(item, context);
            return;
        }
    }
    let found = with(|b| {
        let model = b.runtime.model().ok()?;
        let item = model.ctx.library.items.get(title.id.as_str())?;
        let video_id = item
            .state
            .video_id
            .clone()
            .unwrap_or_else(|| item.id.clone());
        let saved = model
            .ctx
            .streams
            .items
            .get(&StreamsItemKey {
                meta_id: item.id.clone(),
                video_id: video_id.clone(),
            })
            .cloned();
        Some((item.r#type.clone(), video_id, saved))
    })
    .flatten();
    if let Some(app) = with(|b| b.app.upgrade()).flatten() {
        app.set_return_page(app.get_page());
        app.set_page(1);
    }
    open_title(title.clone());
    let Some((kind, video_id, saved)) = found else {
        return;
    };
    if kind == "series" && video_id != title.id.as_str() {
        select_episode(Episode {
            id: video_id.as_str().into(),
            ..Default::default()
        });
    }
    if let Some(saved) = saved {
        let item = PlayItem {
            stream: saved.stream,
            request: Some(ResourceRequest::new(
                saved.stream_transport_url,
                ResourcePath::without_extra("stream", &kind, &video_id),
            )),
        };
        let context = PlayContext {
            kind: kind.clone(),
            meta_id: title.id.to_string(),
            video_id,
            meta_request: Some(ResourceRequest::new(
                saved.meta_transport_url,
                ResourcePath::without_extra("meta", &kind, title.id.as_str()),
            )),
        };
        crate::playback::play_saved(item, context);
    }
}

/// "Quitar" en Seguir viendo: vuelve el progreso a cero (como Stremio); el título sigue en la
/// biblioteca si estaba.
fn dismiss_title(title: Title) {
    let id = title.id.to_string();
    // La descarga queda: solo deja de mostrarse en esa fila.
    crate::preload::leave_continue_watching(&id, None);
    for action in [
        ActionCtx::RewindLibraryItem(id.clone()),
        ActionCtx::DismissNotificationItem(id),
    ] {
        dispatch(RuntimeAction {
            field: None,
            action: Action::Ctx(action),
        });
    }
}

/// Marca el episodio elegido y muestra su número y su nombre arriba de las fuentes.
fn show_episode(app: &AppWindow, id: SharedString) {
    let episode = app.get_episodes().iter().find(|e| e.id == id);
    app.set_selected_episode(id);
    let (number, name) = episode.map(|e| (e.number, e.name)).unwrap_or_default();
    app.set_episode_number(number);
    app.set_episode_name(name);
}

fn select_episode(episode: Episode) {
    let action = with(|b| {
        let (kind, meta_id) = b.open.clone()?;
        b.streams_key.clear();
        b.streams.clear();
        if let Some(app) = b.app.upgrade() {
            show_episode(&app, episode.id.clone());
            app.set_show_sources(true);
            app.set_stream_groups(ModelRc::default());
            app.set_streams_status(tr("Looking for streams…").into());
            app.set_can_play(false);
        }
        Some(actions::load_video_streams(&kind, &meta_id, &episode.id))
    })
    .flatten();
    if let Some(action) = action {
        dispatch(action);
    }
}

fn meta_details_action(action: ActionMetaDetails) -> RuntimeAction<DesktopEnv, DesktopModel> {
    RuntimeAction {
        field: Some(DesktopModelField::MetaDetails),
        action: Action::MetaDetails(action),
    }
}

/// Un video (episodio) de la ficha abierta.
fn open_meta_video(model: &DesktopModel, video_id: &str) -> Option<Video> {
    model
        .meta_details
        .meta_items
        .iter()
        .find_map(|m| match &m.content {
            Some(Loadable::Ready(meta)) => Some(meta),
            _ => None,
        })?
        .videos
        .iter()
        .find(|v| v.id == video_id)
        .cloned()
}

/// Agrega el título abierto a la biblioteca o lo quita.
fn toggle_library() {
    let action = with(|b| {
        let (_, id) = b.open.clone()?;
        let model = b.runtime.model().ok()?;
        let action = if in_library(&model, &id) {
            ActionCtx::RemoveFromLibrary(id)
        } else {
            let meta = model
                .meta_details
                .meta_items
                .iter()
                .find_map(|m| match &m.content {
                    Some(Loadable::Ready(meta)) if meta.preview.id == id => Some(meta),
                    _ => None,
                })?;
            ActionCtx::AddToLibrary(meta.preview.clone())
        };
        Some(RuntimeAction {
            field: None,
            action: Action::Ctx(action),
        })
    })
    .flatten();
    if let Some(action) = action {
        dispatch(action);
    }
}

/// Si el título está en la biblioteca (los vistos sin agregarlos quedan como temporales).
fn in_library(model: &DesktopModel, id: &str) -> bool {
    model
        .ctx
        .library
        .items
        .get(id)
        .is_some_and(|item| !item.removed && !item.temp)
}

// ---------------------------------------------------------------------------------------------
// Del modelo a la interfaz
// ---------------------------------------------------------------------------------------------

impl Bridge {
    pub(crate) fn app(&self) -> Option<AppWindow> {
        self.app.upgrade()
    }

    pub(crate) fn runtime(&self) -> &CoreRuntime {
        &self.runtime
    }

    fn refresh_board(&mut self, app: &AppWindow, model: &DesktopModel) {
        let board = self.catalog_rows(&model.board, &model.ctx.profile.addons, false);
        let mut requests: Vec<Option<ResourceRequest>> = vec![];
        let mut rows = vec![];
        if let Some(row) = self.continue_watching_row(model) {
            rows.push(row);
            requests.push(None);
        }
        for (key, row, request) in board {
            rows.push((key, row));
            requests.push(Some(request));
        }
        self.row_requests = requests;
        app.set_home_status(
            match catalogs_state(&model.board) {
                _ if !rows.is_empty() => "",
                CatalogsState::Loading => tr("Loading catalogs…"),
                _ => tr("Couldn't load the catalogs. Check your internet connection."),
            }
            .into(),
        );
        sync_rows(&self.rows, &mut self.row_keys, rows);
    }

    fn refresh(&mut self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let runtime = self.runtime.clone();
        let Ok(model) = runtime.model() else { return };
        self.images.next_refresh();
        let addons = &model.ctx.profile.addons;
        self.watched_movies = model
            .ctx
            .library
            .items
            .values()
            .filter(|i| i.r#type == "movie" && i.watched())
            .map(|i| i.id.clone())
            .collect();

        // Inicio: "Seguir viendo" (de la biblioteca local) y después los catálogos.
        self.keep_board = self.keep_board.filter(|until| {
            Instant::now() < *until
                && matches!(catalogs_state(&model.board), CatalogsState::Loading)
        });
        if self.keep_board.is_none() {
            self.refresh_board(&app, &model);
        }
        crate::calendar::refresh(self, &app, &model);
        crate::calendar::refresh_notices(self, &app, &model);

        // Búsqueda
        if model.search.selected.is_some() {
            let rows: Vec<_> = self
                .catalog_rows(&model.search, addons, true)
                .into_iter()
                .map(|(key, row, _)| (key, row))
                .collect();
            app.set_search_status(
                match catalogs_state(&model.search) {
                    _ if !rows.is_empty() => "",
                    CatalogsState::Loading => tr("Searching…"),
                    _ => tr("No results."),
                }
                .into(),
            );
            sync_rows(&self.search_rows, &mut self.search_keys, rows);
        }

        // Addons
        let key = crate::addons::list_key(addons);
        if key != self.addons_key {
            self.addons_key = key;
            app.set_addons(ModelRc::new(VecModel::from(crate::addons::rows(addons))));
        }

        // Biblioteca y Descubrir
        self.refresh_library(&app, &model);
        self.refresh_discover(&app, &model, addons);

        // Detalle
        if let Some((_, id)) = &self.open {
            app.set_in_library(in_library(&model, id));
            app.set_watched(
                model
                    .ctx
                    .library
                    .items
                    .get(id)
                    .is_some_and(|item| item.watched()),
            );
        }
        self.refresh_detail(&app, &model, addons);
    }

    fn refresh_discover(&mut self, app: &AppWindow, model: &DesktopModel, addons: &[Descriptor]) {
        let discover = &model.discover;
        if discover.selected.is_none() && discover.catalog.is_empty() {
            app.set_discover_status(if discover.selectable.catalogs.is_empty() {
                tr("No catalogs. Install catalog addons from the Addons page.").into()
            } else {
                tr("Loading…").into()
            });
            return;
        }
        let selectable = &discover.selectable;

        // Tipos: la interfaz solo abre películas y series.
        let types: Vec<_> = selectable
            .types
            .iter()
            .filter(|t| matches!(t.r#type.as_str(), "movie" | "series"))
            .collect();
        let type_labels: Vec<String> = types
            .iter()
            .map(|t| type_label(&t.r#type).to_string())
            .collect();
        let selected_type = types.iter().position(|t| t.selected);

        // Catálogos del tipo elegido. Si dos se llaman igual, se agrega el nombre del addon.
        let mut catalogs: Vec<_> = selectable
            .catalogs
            .iter()
            .filter(|c| !c.is_epg_guide)
            .collect();
        catalogs.sort_by_key(|c| crate::addons::rank(&c.request.base));
        let catalog_labels: Vec<String> = catalogs
            .iter()
            .map(|c| {
                let repeated = catalogs.iter().filter(|o| o.catalog == c.catalog).count() > 1;
                let addon = addons
                    .iter()
                    .find(|a| a.transport_url == c.request.base)
                    .map(|a| a.manifest.name.as_str());
                match addon {
                    Some(addon) if repeated => format!("{} · {}", clean_text(&c.catalog), addon),
                    _ => clean_text(&c.catalog),
                }
            })
            .collect();
        let selected_catalog = catalogs.iter().position(|c| c.selected);

        // Géneros (opcional): "All genres" es la opción sin valor.
        let genres: Vec<_> = selectable
            .extra
            .iter()
            .find(|e| e.name == "genre")
            .map(|e| e.options.iter().collect())
            .unwrap_or_default();
        let genre_labels: Vec<String> = genres
            .iter()
            .map(|o| {
                o.value
                    .as_deref()
                    .map_or(tr("All genres").into(), clean_text)
            })
            .collect();
        let selected_genre = genres.iter().position(|o| o.selected);

        // Títulos de todas las páginas cargadas.
        let previews: Vec<_> = discover
            .catalog
            .iter()
            .filter_map(|page| match &page.content {
                Some(Loadable::Ready(items)) => Some(items.iter()),
                _ => None,
            })
            .flatten()
            .collect();
        let titles: Vec<Title> = previews.iter().map(|i| self.title(i)).collect();
        let last = discover.catalog.last().and_then(|p| p.content.as_ref());
        let loading = matches!(last, None | Some(Loadable::Loading));
        let status = match last {
            _ if !titles.is_empty() => "",
            Some(Loadable::Err(_)) => tr("Couldn't load this catalog."),
            Some(Loadable::Ready(_)) => tr("There are no titles in this catalog."),
            _ => tr("Loading…"),
        };
        app.set_discover_status(status.into());
        app.set_discover_loading_more(loading && !titles.is_empty());
        app.set_discover_can_load_more(selectable.next_page.is_some() && !titles.is_empty());

        let key = format!(
            "{type_labels:?}{selected_type:?}{catalog_labels:?}{selected_catalog:?}\
             {genre_labels:?}{selected_genre:?}|{}|{}|{}",
            titles.len(),
            titles.iter().filter(|t| t.has_poster).count(),
            titles.iter().filter(|t| t.watched).count()
        );
        if key == self.discover_key {
            return;
        }
        self.discover_key = key;
        let strings = |labels: Vec<String>| {
            ModelRc::new(VecModel::from(
                labels
                    .into_iter()
                    .map(SharedString::from)
                    .collect::<Vec<_>>(),
            ))
        };
        let index = |i: Option<usize>| i.map_or(-1, |i| i as i32);
        app.set_discover_types(strings(type_labels));
        app.set_discover_type(index(selected_type));
        app.set_discover_catalogs(strings(catalog_labels));
        app.set_discover_catalog(index(selected_catalog));
        app.set_discover_genres(strings(genre_labels));
        app.set_discover_genre(index(selected_genre));
        if let Some(items) = sync_items(&app.get_discover_items(), titles) {
            app.set_discover_items(items);
        }
        self.discover_types = types.iter().map(|t| t.request.clone()).collect();
        self.discover_catalogs = catalogs.iter().map(|c| c.request.clone()).collect();
        self.discover_genres = genres.iter().map(|o| o.request.clone()).collect();
    }

    fn refresh_library(&mut self, app: &AppWindow, model: &DesktopModel) {
        let kind = match self.library_filter {
            1 => Some("movie"),
            2 => Some("series"),
            _ => None,
        };
        let mut items: Vec<&LibraryItem> = model
            .ctx
            .library
            .items
            .values()
            .filter(|item| !item.removed && !item.temp)
            .filter(|item| kind.is_none_or(|k| item.r#type == k))
            .collect();
        let any = !items.is_empty();
        if self.library_unwatched {
            // Una serie está vista si no quedan episodios estrenados sin ver.
            items.retain(|item| {
                !crate::calendar::all_watched(item).unwrap_or_else(|| item.watched())
            });
        }
        match self.library_sort.as_str() {
            "name" => items.sort_by_cached_key(|item| item.name.to_lowercase()),
            // Lo que nunca se miró, al final.
            "watched" => items.sort_by_key(|item| {
                std::cmp::Reverse((item.state.last_watched, item.ctime.unwrap_or(item.mtime)))
            }),
            _ => items.sort_by_key(|item| std::cmp::Reverse(item.ctime.unwrap_or(item.mtime))),
        }
        let titles: Vec<Title> = items.iter().map(|i| self.library_title(i)).collect();
        let key = format!(
            "{}|{}|{}",
            self.library_filter,
            self.library_unwatched,
            titles
                .iter()
                .map(|t| format!(
                    "{}{}{}{}",
                    t.id,
                    t.has_poster,
                    t.watched,
                    (t.progress * 100.0) as u32
                ))
                .collect::<String>()
        );
        if key == self.library_key {
            return;
        }
        self.library_key = key;
        app.set_library_status(
            if !titles.is_empty() {
                ""
            } else if any {
                tr("You've already watched everything here.")
            } else if kind.is_some() {
                tr("There are no titles of this type in your library.")
            } else {
                tr("Your library is empty. Add titles with the \"My library\" button on their page.")
            }
            .into(),
        );
        app.set_library_filter(self.library_filter);
        if let Some(items) = sync_items(&app.get_library_items(), titles) {
            app.set_library_items(items);
        }
    }

    /// Un título de la biblioteca, con su progreso.
    fn library_title(&mut self, library_item: &LibraryItem) -> Title {
        let (c1, c2) = fallback_colors(&library_item.id);
        let poster = self.image_opt(library_item.poster.as_ref(), Kind::Poster);
        let state = &library_item.state;
        let progress = if state.duration > 0 {
            (state.time_offset as f32 / state.duration as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Title {
            id: library_item.id.as_str().into(),
            kind: library_item.r#type.as_str().into(),
            name: library_item.name.as_str().into(),
            c1,
            c2,
            progress,
            watched: library_item.r#type == "movie" && library_item.watched(),
            has_poster: poster.is_some(),
            poster: poster.unwrap_or_default(),
            poster_url: library_item
                .poster
                .as_ref()
                .map(|u| u.to_string())
                .unwrap_or_default()
                .into(),
            ..Default::default()
        }
    }

    /// Un título descargado que todavía no se empezó.
    fn waiting_title(&mut self, waiting: crate::preload::WaitingTitle) -> Title {
        let (c1, c2) = fallback_colors(&waiting.meta_id);
        let poster = self.image_opt(waiting.poster.as_ref(), Kind::Poster);
        Title {
            id: waiting.meta_id.into(),
            kind: waiting.kind.into(),
            name: waiting.name.into(),
            c1,
            c2,
            has_poster: poster.is_some(),
            poster: poster.unwrap_or_default(),
            poster_url: waiting.poster.unwrap_or_default().into(),
            ..Default::default()
        }
    }

    /// Convierte los catálogos ya cargados en filas, con una clave para saber si cambiaron.
    fn catalog_rows(
        &mut self,
        catalogs: &CatalogsWithExtra,
        addons: &[Descriptor],
        search: bool,
    ) -> Vec<(String, CatalogRow, ResourceRequest)> {
        let mut rows = vec![];
        for catalog in &catalogs.catalogs {
            let Some(page) = catalog.first() else {
                continue;
            };
            let Some(Loadable::Ready(items)) = &page.content else {
                continue;
            };
            let kind = page.request.path.r#type.as_str();
            if items.is_empty() || !matches!(kind, "movie" | "series") {
                continue;
            }
            let addon = addons.iter().find(|a| a.transport_url == page.request.base);
            let title = catalog_title(addon, &page.request.path.id, kind, search);
            // En Inicio cada fila muestra solo las primeras: cada póster cargado ocupa memoria
            // (unos 0,5 MB) y los catálogos traen hasta 100. El resto está en "Ver todo".
            let limit = if search { usize::MAX } else { HOME_ROW_ITEMS };
            let titles: Vec<Title> = items.iter().take(limit).map(|i| self.title(i)).collect();
            let mut key = title.clone();
            for t in &titles {
                key.push_str(&format!("|{}{}{}", t.id, t.has_poster, t.watched));
            }
            // "Ver todo" abre Descubrir en este catálogo, sin `skip` ni otros extras.
            let mut request = page.request.clone();
            request.path.extra.clear();
            rows.push((
                key,
                CatalogRow {
                    title: title.into(),
                    items: ModelRc::new(VecModel::from(titles)),
                    resumable: false,
                    see_all: !search,
                },
                request,
            ));
        }
        // En el orden elegido para los addons.
        rows.sort_by_key(|(_, _, request)| crate::addons::rank(&request.base));
        rows
    }

    fn refresh_detail(&mut self, app: &AppWindow, model: &DesktopModel, addons: &[Descriptor]) {
        let Some((kind, id)) = self.open.clone() else {
            return;
        };
        let details = &model.meta_details;
        let Some(selected) = &details.selected else {
            return;
        };
        // El core todavía puede tener la ficha anterior.
        if selected.meta_path.id != id {
            return;
        }

        // Ficha
        let meta = details.meta_items.iter().find_map(|m| match &m.content {
            Some(Loadable::Ready(meta)) => Some(meta),
            _ => None,
        });
        let videos: &[Video] = meta.map(|m| m.videos.as_slice()).unwrap_or_default();
        match meta {
            Some(meta) => {
                let mut title = self.title(&meta.preview);
                if let Some(image) =
                    self.image_opt(meta.preview.background.as_ref(), Kind::Background)
                {
                    title.background = image;
                    title.has_background = true;
                }
                let key = format!(
                    "{}|{}|{}|{}",
                    title.id,
                    title.has_poster,
                    title.has_background,
                    title.description.len()
                );
                if key != self.detail_key {
                    self.detail_key = key;
                    app.set_selected(title);
                    let names = |list: Vec<String>| {
                        ModelRc::new(VecModel::from(
                            list.into_iter().map(SharedString::from).collect::<Vec<_>>(),
                        ))
                    };
                    let (directors, cast) = crate::related::people(&meta.preview);
                    app.set_directors(names(directors));
                    app.set_cast_names(names(cast));
                }
                self.refresh_similar(app, &meta.preview, addons);
                app.set_detail_status(SharedString::new());
            }
            None => {
                let failed = !details.meta_items.is_empty()
                    && details
                        .meta_items
                        .iter()
                        .all(|m| matches!(m.content, Some(Loadable::Err(_))));
                app.set_detail_status(if failed {
                    tr("Couldn't load this title's information.").into()
                } else {
                    SharedString::new()
                });
            }
        }

        // Temporadas y episodios
        let mut seasons: Vec<u32> = videos
            .iter()
            .filter_map(|v| v.series_info.as_ref().map(|s| s.season))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        // Los especiales (temporada 0) van al final.
        seasons.sort_by_key(|s| if *s == 0 { u32::MAX } else { *s });
        let is_series = kind == "series" || !seasons.is_empty();
        app.set_is_series(is_series);
        let stream_video = selected.stream_path.as_ref().map(|p| p.id.clone());
        // El episodio que se está viendo (de la biblioteca) y su avance.
        let in_progress = details.library_item.as_ref().and_then(|item| {
            let state = &item.state;
            let video = state.video_id.clone()?;
            let progress = if state.duration > 0 && state.time_offset > 0 {
                (state.time_offset as f32 / state.duration as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            Some((video, progress))
        });
        if seasons != self.seasons {
            // Si ya hay un episodio elegido, se muestra su temporada; si no, la del que sigue.
            let current = in_progress.as_ref().map(|(video, _)| video.as_str());
            let next = up_next(
                videos,
                |id| details.watched.as_ref().is_some_and(|w| w.get_video(id)),
                current,
            );
            self.selected_season = stream_video
                .as_deref()
                .or(next.as_deref())
                .and_then(|vid| videos.iter().find(|v| v.id == vid))
                .and_then(|v| v.series_info.as_ref())
                .and_then(|info| seasons.iter().position(|s| *s == info.season))
                .unwrap_or(0);
            self.seasons = seasons.clone();
            let labels: Vec<SharedString> = seasons
                .iter()
                .map(|s| match s {
                    0 => tr("Specials").into(),
                    n => trf("Season {}", &[&n]).into(),
                })
                .collect();
            app.set_seasons(ModelRc::new(VecModel::from(labels)));
        }
        if let Some(season) = self.seasons.get(self.selected_season).copied() {
            let watched = details.watched.as_ref();
            let episodes: Vec<Episode> = videos
                .iter()
                .filter(|v| v.series_info.as_ref().map(|s| s.season) == Some(season))
                .map(|video| {
                    let mut episode = episode(video);
                    episode.watched = watched.is_some_and(|w| w.get_video(&video.id));
                    if let Some((_, progress)) =
                        in_progress.as_ref().filter(|(id, _)| *id == video.id)
                    {
                        // Uno ya visto no muestra la barra (el core deja el último en 100 %).
                        if !episode.watched && *progress < 0.95 {
                            episode.progress = *progress;
                        }
                    }
                    if let Some(image) = self.image_opt(video.thumbnail.as_ref(), Kind::Thumbnail) {
                        episode.thumbnail = image;
                        episode.has_thumbnail = true;
                    }
                    episode
                })
                .collect();
            // Las miniaturas llegan de a poco: la clave cuenta las que ya están.
            let thumbnails = episodes.iter().filter(|e| e.has_thumbnail).count();
            let seen = episodes.iter().filter(|e| e.watched).count();
            app.set_season_watched(!episodes.is_empty() && seen == episodes.len());
            let progress = in_progress
                .as_ref()
                .map(|(video, p)| format!("{video}{p:.2}"))
                .unwrap_or_default();
            let key = format!(
                "{id}|{season}|{}|{thumbnails}|{seen}|{progress}",
                episodes.len()
            );
            if key != self.episodes_key {
                self.episodes_key = key;
                app.set_selected_season(self.selected_season as i32);
                if let Some(items) = sync_items(&app.get_episodes(), episodes) {
                    app.set_episodes(items);
                }
            }
        }
        if is_series {
            if let Some(video) = &stream_video {
                show_episode(app, video.into());
            }
        }

        // Fuentes
        let mut lists: Vec<&ResourceLoadable<Vec<Stream>>> = details
            .meta_streams
            .iter()
            .chain(details.streams.iter())
            .collect();
        lists.sort_by_key(|list| crate::addons::rank(&list.request.base));
        // La fuente que se usó la última vez para este video (la guarda el core al reproducir)
        // y cuánto se vio.
        let video_key = stream_video.clone().unwrap_or_else(|| id.clone());
        let last_used = model
            .ctx
            .streams
            .items
            .get(&StreamsItemKey {
                meta_id: id.clone(),
                video_id: video_key.clone(),
            })
            .map(|item| item.stream.clone());
        let watched_part = details
            .library_item
            .as_ref()
            .map(|item| &item.state)
            .filter(|state| {
                state.video_id.as_deref() == Some(video_key.as_str()) && state.duration > 0
            })
            .map_or(0.0, |state| {
                (state.time_offset as f32 / state.duration as f32).clamp(0.0, 1.0)
            });
        // Una lista por addon, en el orden elegido para los addons. `items` guarda la fuente
        // original de stremio-core de cada fila, para reproducirla.
        let mut groups: Vec<(String, Vec<StreamSource>)> = vec![];
        let mut items: Vec<PlayItem> = vec![];
        let place = videos
            .iter()
            .find(|v| v.id == video_key)
            .and_then(|v| v.series_info.as_ref())
            .map(|info| (info.season, info.episode));
        let mut register = |addon: &str, stream: &Stream, request: Option<&ResourceRequest>| {
            let file = stream.behavior_hints.filename.as_deref();
            let other = place.and_then(|(s, e)| rustream_env::other_episode(file?, s, e));
            let mut row = stream_source(addon, stream);
            if let Some(code) = other {
                row.other_episode = true;
                let tags = [code.into()].into_iter().chain(row.tags.iter());
                row.tags = ModelRc::new(VecModel::from(tags.collect::<Vec<SharedString>>()));
            }
            if last_used.as_ref() == Some(stream) {
                row.last_used = true;
                row.watched = watched_part;
            }
            if let Some((hash, file)) = crate::playback::torrent_of(stream) {
                row.download_key = crate::downloads::key(&hash, file).into();
            }
            crate::preload::describe(&mut row);
            row.index = items.len() as i32;
            items.push(PlayItem {
                stream: stream.clone(),
                request: request.cloned(),
            });
            row
        };
        for list in &lists {
            if let Some(Loadable::Ready(items)) = &list.content {
                let addon = addons
                    .iter()
                    .find(|a| a.transport_url == list.request.base)
                    .map(|a| a.manifest.name.as_str())
                    .unwrap_or("Addon");
                // Los enlaces externos (tiendas, sitios web) no se pueden reproducir: se omiten.
                let streams: Vec<StreamSource> = items
                    .iter()
                    .filter(|s| !matches!(s.source, CoreSource::External { .. }))
                    .map(|s| register(addon, s, Some(&list.request)))
                    .collect();
                push_group(&mut groups, addon, streams);
            }
        }
        if let Some(meta) = meta {
            if !is_series || stream_video.is_some() {
                let trailers = meta
                    .preview
                    .trailer_streams
                    .iter()
                    .map(|s| register(tr("Trailer"), s, None))
                    .collect();
                push_group(&mut groups, tr("Trailer"), trailers);
            }
        }
        // Dentro de cada addon. Recomendado: calidad, después las instantáneas (debrid), los
        // seeders y el tamaño. Las que no dicen su tamaño van al final al ordenar por tamaño.
        let sort = self.stream_sort;
        for (_, streams) in &mut groups {
            match sort {
                1 => streams.sort_by_key(|s| (std::cmp::Reverse(s.seeders), quality_of(s))),
                2 => streams.sort_by_key(|s| (s.size_mb == 0, s.size_mb, quality_of(s))),
                3 => streams.sort_by_key(|s| (std::cmp::Reverse(s.size_mb), quality_of(s))),
                _ => streams.sort_by_key(|s| {
                    (
                        quality_of(s),
                        !s.instant,
                        std::cmp::Reverse(s.seeders),
                        std::cmp::Reverse(s.size_mb),
                    )
                }),
            }
        }

        // Algunos addons mandan también otros episodios: van al final.
        for (_, streams) in &mut groups {
            streams.sort_by_key(|s| s.other_episode);
        }

        // La fuente de la última vez va primera en su grupo, con cualquier orden.
        for (_, streams) in &mut groups {
            if let Some(i) = streams.iter().position(|s| s.last_used) {
                let row = streams.remove(i);
                streams.insert(0, row);
            }
        }

        // Filtro por calidad: "Any" más las calidades que aparecen.
        let mut present: Vec<Quality> = groups
            .iter()
            .flat_map(|(_, streams)| streams.iter().map(quality_of))
            .collect();
        present.sort();
        present.dedup();
        let mut qualities = vec![tr("Any").to_string()];
        qualities.extend(present.iter().map(|q| q.label().to_string()));
        let filter = self
            .selected_quality
            .as_ref()
            .and_then(|label| present.iter().find(|q| q.label() == label))
            .copied();
        let selected_quality = filter
            .and_then(|q| present.iter().position(|p| *p == q))
            .map_or(0, |i| i + 1);
        let visible: Vec<(String, Vec<StreamSource>)> = groups
            .iter()
            .map(|(addon, streams)| {
                let streams = streams
                    .iter()
                    .filter(|s| filter.is_none_or(|q| quality_of(s) == q))
                    .cloned()
                    .collect::<Vec<_>>();
                (addon.clone(), streams)
            })
            .filter(|(_, streams)| !streams.is_empty())
            .collect();

        let total: usize = groups.iter().map(|(_, s)| s.len()).sum();
        let loading = lists
            .iter()
            .any(|l| matches!(l.content, None | Some(Loadable::Loading)));
        let status = if is_series && stream_video.is_none() {
            tr("Pick an episode to see its streams.")
        } else if loading && total == 0 {
            tr("Looking for streams…")
        } else if total == 0 {
            tr("No streams found. Install stream addons from the Addons page.")
        } else {
            ""
        };
        app.set_streams_status(status.into());
        let key = format!(
            "{}|{selected_quality}|{sort}|{}",
            stream_video.unwrap_or_default(),
            visible
                .iter()
                .flat_map(|(_, streams)| streams.iter())
                .map(|s| {
                    format!(
                        "{}{}{}{}{}{}{:.2}",
                        s.addon, s.quality, s.title, s.info, s.url, s.last_used, s.watched
                    )
                })
                .collect::<Vec<_>>()
                .join("|")
        );
        if key == self.streams_key {
            // Lo descargado cambia seguido: se actualiza en cada fila.
            show_downloads(app);
        } else {
            self.streams_key = key;
            let flat: Vec<StreamSource> = visible
                .iter()
                .flat_map(|(_, streams)| streams.iter().cloned())
                .collect();
            app.set_can_play(flat.iter().any(|s| s.playable));
            app.set_qualities(ModelRc::new(VecModel::from(
                qualities
                    .into_iter()
                    .map(SharedString::from)
                    .collect::<Vec<_>>(),
            )));
            app.set_selected_quality(selected_quality as i32);
            let groups: Vec<StreamGroup> = visible
                .into_iter()
                .map(|(addon, streams)| StreamGroup {
                    addon: addon.into(),
                    streams: ModelRc::new(VecModel::from(streams)),
                })
                .collect();
            app.set_stream_groups(ModelRc::new(VecModel::from(groups)));
            self.streams = flat;
            self.play_items = items;
            self.play_context = Some(PlayContext {
                kind: kind.clone(),
                meta_id: id.clone(),
                video_id: selected
                    .stream_path
                    .as_ref()
                    .map(|p| p.id.clone())
                    .unwrap_or_else(|| id.clone()),
                meta_request: details.meta_items.iter().find_map(|m| match &m.content {
                    Some(Loadable::Ready(_)) => Some(m.request.clone()),
                    _ => None,
                }),
            });
        }
    }

    /// Títulos parecidos: se piden una vez por título; los pósters llegan después.
    fn refresh_similar(&mut self, app: &AppWindow, meta: &MetaItemPreview, addons: &[Descriptor]) {
        if self.similar_of != meta.id {
            self.similar_of = meta.id.clone();
            self.similar.clear();
            self.similar_key.clear();
            let urls = crate::related::similar_urls(addons, meta);
            if !urls.is_empty() {
                let meta = meta.clone();
                DesktopEnv::spawn(async move {
                    let id = meta.id.clone();
                    let items = crate::related::similar(meta, urls).await;
                    let _ = slint::invoke_from_event_loop(move || {
                        with(|b| {
                            if b.similar_of == id {
                                b.similar = items;
                            }
                        });
                        schedule_refresh();
                    });
                });
            }
        }
        // La cantidad alcanza para mostrar el botón; los pósters se bajan al abrir la lista.
        let shown = app.get_show_similar();
        let items = self.similar.clone();
        let titles: Vec<Title> = items
            .iter()
            .map(|item| {
                if shown {
                    self.title(item)
                } else {
                    Title::default()
                }
            })
            .collect();
        let key = format!(
            "{}|{}|{shown}|{}|{}",
            meta.id,
            titles.len(),
            titles.iter().filter(|t| t.has_poster).count(),
            titles.iter().filter(|t| t.watched).count()
        );
        if key != self.similar_key {
            self.similar_key = key;
            if let Some(items) = sync_items(&app.get_similar(), titles) {
                app.set_similar(items);
            }
        }
    }

    fn continue_watching_row(&mut self, model: &DesktopModel) -> Option<(String, CatalogRow)> {
        let items = &model.continue_watching_preview.items;
        // Primero lo que se descargó y todavía no se empezó, sin progreso.
        let mut titles: Vec<Title> = vec![];
        for waiting in crate::preload::waiting_titles() {
            if !items.iter().any(|i| i.library_item.id == waiting.meta_id) {
                titles.push(self.waiting_title(waiting));
            }
        }
        titles.extend(items.iter().map(|i| self.library_title(&i.library_item)));
        if titles.is_empty() {
            return None;
        }
        let key = format!(
            "cw|{}",
            titles
                .iter()
                .map(|t| format!("{}{}{}", t.id, t.has_poster, (t.progress * 100.0) as u32))
                .collect::<String>()
        );
        Some((
            key,
            CatalogRow {
                title: tr("Continue watching").into(),
                items: ModelRc::new(VecModel::from(titles)),
                resumable: true,
                see_all: false,
            },
        ))
    }

    fn title(&mut self, item: &MetaItemPreview) -> Title {
        let rating = item
            .links
            .iter()
            .find(|l| l.category == "imdb")
            .map(|l| l.name.clone())
            .unwrap_or_default();
        let genre = item
            .links
            .iter()
            .filter(|l| l.category == "Genres")
            .take(2)
            .map(|l| l.name.as_str())
            .collect::<Vec<_>>()
            .join(" / ");
        let (c1, c2) = fallback_colors(&item.id);
        let poster_url = item
            .poster
            .as_ref()
            .map(|u| u.to_string())
            .unwrap_or_default();
        let background_url = item
            .background
            .as_ref()
            .map(|u| u.to_string())
            .unwrap_or_default();
        let poster = self.image_opt(item.poster.as_ref(), Kind::Poster);
        // El fondo solo se descarga donde se usa (destacado y detalle).
        let background = self.images.get(&background_url);
        Title {
            id: item.id.as_str().into(),
            kind: item.r#type.as_str().into(),
            name: item.name.as_str().into(),
            year: item.release_info.clone().unwrap_or_default().into(),
            genre: genre.into(),
            rating: rating.into(),
            runtime: item.runtime.clone().unwrap_or_default().into(),
            description: item.description.clone().unwrap_or_default().into(),
            c1,
            c2,
            progress: 0.0,
            has_poster: poster.is_some(),
            poster: poster.unwrap_or_default(),
            poster_url: poster_url.into(),
            has_background: background.is_some(),
            background: background.unwrap_or_default(),
            background_url: background_url.into(),
            watched: item.r#type == "movie" && self.watched_movies.contains(&item.id),
        }
    }

    fn image_opt(&mut self, url: Option<&impl ToString>, kind: Kind) -> Option<Image> {
        self.image(&url?.to_string(), kind)
    }

    /// La imagen si ya está cargada; si no, la pide (una sola vez) y devuelve `None`.
    pub(crate) fn image(&mut self, url: &str, kind: Kind) -> Option<Image> {
        if url.is_empty() {
            return None;
        }
        if let Some(image) = self.images.get(url) {
            return Some(image);
        }
        if self.images.request(url) {
            let url = url.to_string();
            let dir = self.cache_dir.clone();
            DesktopEnv::spawn(async move {
                let Some(buffer) = images::load(url.clone(), kind, dir).await else {
                    let _ = slint::invoke_from_event_loop(move || {
                        let wait = with(|b| b.images.failed(&url)).flatten();
                        if let Some(wait) = wait {
                            slint::Timer::single_shot(wait, schedule_refresh);
                        }
                    });
                    return;
                };
                let _ = slint::invoke_from_event_loop(move || {
                    with(|b| b.images.insert(url, buffer));
                    schedule_refresh();
                });
            });
        }
        None
    }
}

/// Cuánto se espera, como mucho, a los catálogos nuevos antes de reemplazar los que se ven.
const KEEP_BOARD: Duration = Duration::from_secs(5);

/// Títulos por fila en Inicio.
const HOME_ROW_ITEMS: usize = 20;

enum CatalogsState {
    Loading,
    Done,
}

fn catalogs_state(catalogs: &CatalogsWithExtra) -> CatalogsState {
    let loading = catalogs.selected.is_none()
        || catalogs
            .catalogs
            .iter()
            .filter_map(|c| c.first())
            .any(|p| matches!(p.content, Some(Loadable::Loading)));
    if loading {
        CatalogsState::Loading
    } else {
        CatalogsState::Done
    }
}

/// Actualiza una lista en el lugar, tocando solo lo que cambió. Devuelve una lista nueva si la que
/// hay no se puede modificar (la primera vez).
fn sync_items<T: Clone + PartialEq + 'static>(
    current: &ModelRc<T>,
    items: Vec<T>,
) -> Option<ModelRc<T>> {
    let Some(model) = current.as_any().downcast_ref::<VecModel<T>>() else {
        return Some(ModelRc::new(VecModel::from(items)));
    };
    while model.row_count() > items.len() {
        model.remove(model.row_count() - 1);
    }
    let count = model.row_count();
    let mut items = items.into_iter();
    for (i, item) in items.by_ref().take(count).enumerate() {
        if model.row_data(i).as_ref() != Some(&item) {
            model.set_row_data(i, item);
        }
    }
    model.extend(items);
    None
}

/// Actualiza las filas en el lugar: solo cambia las que tienen una clave distinta.
fn sync_rows(
    model: &VecModel<CatalogRow>,
    keys: &mut Vec<String>,
    rows: Vec<(String, CatalogRow)>,
) {
    let count = rows.len();
    for (i, (key, row)) in rows.into_iter().enumerate() {
        if i < model.row_count() {
            if keys.get(i) != Some(&key) {
                keys[i] = key;
                let Some(old) = model.row_data(i) else {
                    continue;
                };
                // Los títulos se cambian de a uno, para no rearmar la fila entera por cada póster
                // que llega.
                let items = sync_items(&old.items, row.items.iter().collect());
                let same = items.is_none()
                    && old.title == row.title
                    && old.see_all == row.see_all
                    && old.resumable == row.resumable;
                if !same {
                    let items = items.unwrap_or(old.items);
                    model.set_row_data(i, CatalogRow { items, ..row });
                }
            }
        } else {
            model.push(row);
            keys.push(key);
        }
    }
    while model.row_count() > count {
        model.remove(model.row_count() - 1);
    }
    keys.truncate(count);
}

fn type_label(kind: &str) -> &str {
    match kind {
        "movie" => tr("Movies"),
        "series" => tr("Series"),
        other => other,
    }
}

pub(crate) fn catalog_title(
    addon: Option<&Descriptor>,
    id: &str,
    kind: &str,
    search: bool,
) -> String {
    let kind_label = match kind {
        "movie" => tr("Movies"),
        "series" => tr("Series"),
        other => other,
    };
    let addon_name = addon.map(|a| a.manifest.name.as_str()).unwrap_or("Addon");
    if search {
        return format!("{kind_label} · {addon_name}");
    }
    match (id, kind) {
        ("top", "movie") => tr("Popular movies").into(),
        ("top", "series") => tr("Popular series").into(),
        ("imdbRating", "movie") => tr("Top rated movies").into(),
        ("imdbRating", "series") => tr("Top rated series").into(),
        _ => {
            let name = addon
                .and_then(|a| {
                    a.manifest
                        .catalogs
                        .iter()
                        .find(|c| c.id == id && c.r#type == kind)
                })
                .and_then(|c| c.name.clone())
                .unwrap_or_else(|| id.to_string());
            format!("{name} · {kind_label}")
        }
    }
}

fn episode(video: &Video) -> Episode {
    let number = video.series_info.as_ref().map(|s| s.episode).unwrap_or(0);
    let name = if video.title.trim().is_empty() {
        trf("Episode {}", &[&number])
    } else {
        video.title.clone()
    };
    Episode {
        id: video.id.as_str().into(),
        number: number.to_string().into(),
        name: name.into(),
        overview: video
            .overview
            .as_deref()
            .unwrap_or_default()
            .replace('\n', " ")
            .into(),
        released: video
            .released
            // El formato de fecha también se traduce: "Jan 21, 2008" / "21/01/2008".
            .map(|d| d.format(tr("%b %-d, %Y")).to_string())
            .unwrap_or_default()
            .into(),
        upcoming: video.released.is_some_and(|d| d > chrono::Utc::now()),
        ..Default::default()
    }
}

/// Agrega un grupo de fuentes; si ya hay uno del mismo addon (por ejemplo, fuentes de la ficha y
/// del episodio), las suma ahí.
fn push_group(
    groups: &mut Vec<(String, Vec<StreamSource>)>,
    addon: &str,
    streams: Vec<StreamSource>,
) {
    if streams.is_empty() {
        return;
    }
    match groups.iter_mut().find(|(name, _)| name == addon) {
        Some((_, existing)) => existing.extend(streams),
        None => groups.push((addon.to_string(), streams)),
    }
}

/// Saca los emojis (la fuente de la interfaz no los tiene y saldrían como cuadritos).
/// El de semillas de Torrentio (👤) se reemplaza por texto.
pub(crate) fn clean_text(text: &str) -> String {
    let text = text.replace('👤', "Seeds ");
    let kept: String = text
        .chars()
        .filter(|c| {
            let c = *c as u32;
            !((0x1F000..=0x1FFFF).contains(&c)
                || (0x2600..=0x27BF).contains(&c)
                || (0x2B00..=0x2BFF).contains(&c)
                || (0xFE00..=0xFE0F).contains(&c)
                || c == 0x200D)
        })
        .collect();
    // Quitar los emojis de banderas deja separadores sueltos ("/ / /"): se descartan.
    kept.split_whitespace()
        .filter(|word| !word.chars().all(|c| matches!(c, '/' | '|' | '-')))
        .collect::<Vec<_>>()
        .join(" ")
}

/// La calidad de una fila (de su etiqueta).
fn quality_of(stream: &StreamSource) -> Quality {
    Quality::from_label(&stream.quality)
}

/// Convierte una fuente de stremio-core en una fila de la interfaz.
/// El episodio para seguir una serie (ver `rustream_env::up_next`).
pub fn up_next(
    videos: &[Video],
    watched: impl Fn(&str) -> bool,
    current: Option<&str>,
) -> Option<String> {
    let now = chrono::Utc::now();
    let episodes: Vec<rustream_env::Seen> = videos
        .iter()
        .filter_map(|v| {
            let info = v.series_info.as_ref()?;
            Some(rustream_env::Seen {
                id: &v.id,
                season: info.season,
                episode: info.episode,
                watched: watched(&v.id),
                aired: v.released.is_none_or(|date| date <= now),
            })
        })
        .collect();
    rustream_env::up_next(&episodes, current).map(str::to_string)
}

fn stream_source(addon: &str, stream: &Stream) -> StreamSource {
    let name = stream.name.clone().unwrap_or_default();
    let description = stream.description.clone().unwrap_or_default();
    let hints = &stream.behavior_hints;
    let details = streams::parse(
        &name,
        &description,
        hints.filename.as_deref(),
        hints.video_size,
    );

    // Calidad: de la etiqueta del addon ("Torrentio\n1080p") o, si no, del archivo.
    let quality = Quality::of(&format!("{name} {}", details.title));
    let label = match quality {
        Quality::Other => name
            .lines()
            .map(clean_text)
            .rfind(|l| !l.is_empty())
            .unwrap_or_default(),
        q => q.label().to_string(),
    };

    // Tamaño, seeders y origen van en columnas; si no se entendió nada, la descripción tal cual
    // en `info`.
    let origin = details
        .origin
        .as_deref()
        .map(clean_text)
        .unwrap_or_default();
    let understood = details.size.is_some() || details.seeders.is_some() || !origin.is_empty();
    let title = clean_text(&details.title);
    let mut info = if !understood {
        description
            .lines()
            .map(clean_text)
            .filter(|l| !l.is_empty() && *l != title)
            .collect::<Vec<_>>()
            .join(" · ")
    } else {
        String::new()
    };

    let (url, playable) = match &stream.source {
        CoreSource::Url { url } => (url.to_string(), true),
        CoreSource::YouTube { yt_id } => (format!("https://www.youtube.com/watch?v={yt_id}"), true),
        // Se reproducen a través del servidor local de torrents.
        CoreSource::Torrent { info_hash, .. } => (
            format!(
                "magnet:?xt=urn:btih:{}",
                info_hash
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            ),
            true,
        ),
        _ => {
            info = join_info(tr("Stream type not supported yet"), &info);
            (String::new(), false)
        }
    };
    let flags: Vec<LangFlag> = details
        .languages
        .iter()
        .filter_map(|key| {
            Some(LangFlag {
                flag: crate::flags::of_language(key)?,
                name: tr(key).into(),
            })
        })
        .collect();
    StreamSource {
        addon: addon.into(),
        quality: if label.is_empty() {
            "—".into()
        } else {
            label.into()
        },
        title: if title.is_empty() {
            clean_text(&name.replace('\n', " ")).into()
        } else {
            title.into()
        },
        info: info.into(),
        size: details
            .size
            .clone()
            .map(crate::i18n::decimal)
            .unwrap_or_default()
            .into(),
        origin: origin.into(),
        has_seeders: details.seeders.is_some(),
        flags: ModelRc::new(VecModel::from(
            flags.iter().take(MAX_FLAGS).cloned().collect::<Vec<_>>(),
        )),
        more_flags: flags.len().saturating_sub(MAX_FLAGS) as i32,
        languages: flags
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
            .into(),
        // Los idiomas sin bandera ("Multi audio") van como etiquetas.
        tags: ModelRc::new(VecModel::from(
            details
                .tags
                .iter()
                .map(SharedString::from)
                .chain(
                    details
                        .languages
                        .iter()
                        .filter(|key| crate::flags::country_of_language(key).is_none())
                        .map(|key| SharedString::from(tr(key))),
                )
                .collect::<Vec<_>>(),
        )),
        instant: details.instant,
        seeders: details.seeders.map_or(0, |s| s.min(i32::MAX as u32) as i32),
        size_mb: (details.size_bytes / (1024 * 1024)).min(i32::MAX as u64) as i32,
        url: url.into(),
        playable,
        index: -1,
        last_used: false,
        watched: 0.0,
        downloaded: -1.0,
        ..Default::default()
    }
}

/// Banderas que se muestran en una fuente (las demás se cuentan: "+3").
const MAX_FLAGS: usize = 10;

fn join_info(prefix: &str, info: &str) -> String {
    if info.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix} · {info}")
    }
}

/// Dos colores para el degradado de respaldo, elegidos a partir del id.
fn fallback_colors(id: &str) -> (Color, Color) {
    const PALETTE: [(u32, u32); 8] = [
        (0x4263eb, 0x1c2541),
        (0xae3ec9, 0x2b1a3d),
        (0xf76707, 0x3b1f0e),
        (0x0ca678, 0x0b2e24),
        (0xe03131, 0x3a1212),
        (0x1098ad, 0x0d2a33),
        (0xf59f00, 0x3a2a07),
        (0x7048e8, 0x1e1640),
    ];
    let hash = id
        .bytes()
        .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()));
    let (a, b) = PALETTE[hash as usize % PALETTE.len()];
    (
        Color::from_argb_encoded(0xff00_0000 | a),
        Color::from_argb_encoded(0xff00_0000 | b),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_change_in_place() {
        let first = sync_items(&ModelRc::default(), vec![1, 2, 3]).unwrap();
        for next in [vec![1, 5, 3, 4], vec![9], vec![], vec![7, 8]] {
            assert!(sync_items(&first, next.clone()).is_none());
            assert_eq!(first.iter().collect::<Vec<_>>(), next);
        }
    }

    #[test]
    fn catalog_titles() {
        assert_eq!(catalog_title(None, "top", "movie", false), "Popular movies");
        assert_eq!(
            catalog_title(None, "imdbRating", "series", false),
            "Top rated series"
        );
        assert_eq!(
            catalog_title(None, "other", "movie", false),
            "other · Movies"
        );
        assert_eq!(catalog_title(None, "top", "series", true), "Series · Addon");
    }

    #[test]
    fn cleans_emojis() {
        assert_eq!(
            clean_text("👤 12 💾 1.2 GB ⚙️ RARBG"),
            "Seeds 12 1.2 GB RARBG"
        );
        assert_eq!(clean_text("Multi Audio / 🇬🇧 / 🇪🇸"), "Multi Audio");
    }

    #[test]
    fn stream_names() {
        let stream: Stream = serde_json_like(
            r#"{"url":"https://example.com/v.mp4","name":"Torrentio\n4k HDR","description":"Movie.2024\n👤 10"}"#,
        );
        let row = stream_source("Torrentio", &stream);
        assert_eq!(row.quality, "4K");
        assert_eq!(row.title, "Movie.2024");
        assert_eq!(row.tags.row_data(0).as_deref(), Some("HDR"));
        assert_eq!(row.info, "");
        assert_eq!(row.seeders, 10);
        assert!(row.has_seeders);
        assert!(row.playable);

        let torrent: Stream = serde_json_like(
            r#"{"infoHash":"0123456789abcdef0123456789abcdef01234567","fileIdx":0,"name":"1080p"}"#,
        );
        let row = stream_source("Torrentio", &torrent);
        assert_eq!(row.quality, "1080p");
        assert_eq!(row.info, "");
        assert!(row.playable);
        assert_eq!(
            row.url,
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"
        );
    }

    fn serde_json_like(json: &str) -> Stream {
        serde_json::from_str(json).unwrap()
    }
}

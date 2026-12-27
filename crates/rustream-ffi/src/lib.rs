//! Puente entre el núcleo de Rustream (stremio-core) y la app de Android TV, con UniFFI.
//!
//! Hace en Android lo que `bridge.rs` hace en el escritorio: arranca el runtime una sola vez
//! por proceso, recibe las acciones de la interfaz y, cuando cambia el modelo, arma el estado
//! de las pantallas y se lo pasa a Kotlin por [`CoreListener`] (solo si cambió algo).
//!
//! Paso 1 (prueba de concepto): inicio, ficha de una película y fuentes directas.
//! Paso 3: búsqueda, biblioteca, "Seguir viendo", episodios de series, addons, Descubrir
//! ("Ver todo") y ajustes.
//! Paso 4 (en `player`): progreso, reanudar, subtítulos de addons y próximo episodio.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures::StreamExt;
use rustream_env::model::{
    actions, start_runtime, CoreEvent, CoreRuntime, DesktopModel, DesktopModelField,
};
use rustream_env::stremio_core::models::common::Loadable;
use rustream_env::stremio_core::runtime::msg::{Action, ActionCtx, ActionMetaDetails};
use rustream_env::stremio_core::runtime::RuntimeAction;
use rustream_env::stremio_core::types::addon::{ResourcePath, ResourceRequest};
use rustream_env::DesktopEnv;

mod addons;
mod chapters;
mod downloads;
mod next_source;
mod player;
mod preload;
mod state;
mod stream_info;
mod title_prefs;
mod torrents;

pub use addons::{AddonInstall, AddonItem};
pub use chapters::{SkipKind, SkipRange};
pub use title_prefs::{AudioChoice, TitlePrefs};

pub use player::{NextEpisode, PlaybackStart, PlayerState, SubtitleTrack};
pub use preload::{DownloadItem, DownloadStatus};
pub use torrents::TorrentInfo;

pub use state::{
    CatalogRow, Choice, DetailsState, DiscoverPick, DiscoverState, Episode, HomeState, LoadStatus,
    SettingsState, StreamItem, TitleCard,
};

uniffi::setup_scaffolding!();

/// Cuántos catálogos de inicio se piden a los addons (como en el escritorio).
const BOARD_CATALOGS: usize = 20;
/// Espera para juntar varios cambios del modelo en una sola actualización.
const REFRESH_DELAY: Duration = Duration::from_millis(40);

/// Recibe los cambios de estado. Kotlin lo implementa; se llama desde hilos de tokio.
#[uniffi::export(callback_interface)]
pub trait CoreListener: Send + Sync {
    fn home_changed(&self, state: HomeState);
    fn details_changed(&self, state: DetailsState);
    fn search_changed(&self, state: HomeState);
    fn library_changed(&self, items: Vec<TitleCard>);
    fn addons_changed(&self, addons: Vec<AddonItem>);
    fn addon_install_changed(&self, state: AddonInstall);
    fn discover_changed(&self, state: DiscoverState);
    fn settings_changed(&self, settings: SettingsState);
    fn player_changed(&self, state: PlayerState);
}

/// Errores que ve Kotlin. Los campos no se llaman `message` porque chocan con
/// `Throwable.message` en las excepciones que genera UniFFI.
#[derive(Debug, uniffi::Error)]
pub enum CoreError {
    /// Falta llamar a `start_core`.
    NotStarted,
    /// No se pudo arrancar el núcleo (carpeta de datos, almacenamiento).
    Init { reason: String },
    /// Pedido inválido (URL, índice de fuente).
    Invalid { reason: String },
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CoreError::NotStarted => write!(f, "the core isn't started"),
            CoreError::Init { reason } | CoreError::Invalid { reason } => f.write_str(reason),
        }
    }
}

impl std::error::Error for CoreError {}

fn invalid(reason: impl Into<String>) -> CoreError {
    CoreError::Invalid {
        reason: reason.into(),
    }
}

/// Estado del puente: vive todo el proceso.
struct Core {
    runtime: CoreRuntime,
    listener: Box<dyn CoreListener>,
    view: Mutex<View>,
}

/// Lo último que se mandó a Kotlin, para no repetir actualizaciones iguales.
#[derive(Default)]
struct View {
    home: Option<HomeState>,
    /// Mientras se recargan los catálogos se dejan los que se ven (hasta esa hora como mucho).
    keep_home: Option<Instant>,
    open: Option<(String, String)>,
    details: Option<DetailsState>,
    streams: Vec<state::PlayableStream>,
    search: Option<HomeState>,
    library: Option<Vec<TitleCard>>,
    addons: Option<Vec<AddonItem>>,
    discover: Option<DiscoverState>,
    discover_requests: state::DiscoverRequests,
    settings: Option<SettingsState>,
    /// Lo que se está reproduciendo y el último estado del reproductor mandado a Kotlin.
    playing: Option<player::Playing>,
    player: Option<PlayerState>,
    /// Errores de addons ya registrados en el log, para no repetirlos en cada refresco.
    logged_errors: HashSet<String>,
}

static CORE: OnceLock<Core> = OnceLock::new();

fn core() -> Result<&'static Core, CoreError> {
    CORE.get().ok_or(CoreError::NotStarted)
}

fn dispatch(action: RuntimeAction<DesktopEnv, DesktopModel>) -> Result<(), CoreError> {
    core()?.runtime.dispatch(action);
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Escribe un archivo propio de la app sin dejarlo a medias si se corta en el medio.
fn write_json(file: &Path, value: &impl serde::Serialize) -> std::io::Result<()> {
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(value)?)?;
    std::fs::rename(&tmp, file)
}

/// Escribe un archivo en otro hilo, en orden. Para los que están en el disco de los torrents: un USB
/// ocupado puede tardar segundos, y quien llama puede ser el hilo de la interfaz.
fn write_later(file: &Path, value: &impl serde::Serialize) {
    static WRITER: OnceLock<std::sync::mpsc::Sender<Write>> = OnceLock::new();
    let bytes = match serde_json::to_vec(value) {
        Ok(bytes) => bytes,
        Err(e) => return log::warn!("couldn't save {}: {e}", file.display()),
    };
    let writer = WRITER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Write>();
        let spawned = std::thread::Builder::new()
            .name("writer".into())
            .spawn(move || rx.into_iter().for_each(Write::run));
        if let Err(e) = spawned {
            log::error!("couldn't start the writer thread: {e}");
        }
        tx
    });
    let write = Write::File(file.to_path_buf(), bytes);
    // Sin el hilo (no se pudo crear) se escribe acá mismo.
    if let Err(std::sync::mpsc::SendError(write)) = writer.send(write) {
        write.run();
    }
    #[cfg(test)]
    {
        // Las pruebas leen lo guardado enseguida.
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = writer.send(Write::Done(tx));
        let _ = rx.recv();
    }
}

enum Write {
    File(PathBuf, Vec<u8>),
    #[cfg(test)]
    Done(std::sync::mpsc::Sender<()>),
}

impl Write {
    fn run(self) {
        match self {
            Write::File(file, bytes) => {
                let tmp = file.with_extension("tmp");
                let written =
                    std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, &file));
                if let Err(e) = written {
                    log::warn!("couldn't save {}: {e}", file.display());
                }
            }
            #[cfg(test)]
            Write::Done(tx) => drop(tx.send(())),
        }
    }
}

/// Arranca el núcleo con su carpeta de datos. Se puede llamar más de una vez: solo la primera
/// hace algo (el proceso de Android vive más que la Activity).
#[uniffi::export]
pub fn start_core(data_dir: String, listener: Box<dyn CoreListener>) -> Result<(), CoreError> {
    static START: Mutex<()> = Mutex::new(());
    let _guard = lock(&START);
    if CORE.get().is_some() {
        return Ok(());
    }
    let data_path = PathBuf::from(&data_dir);
    let catalog_dir = data_path.join("catalogs");
    addons::init(&data_path);
    title_prefs::init(&data_path);
    DesktopEnv::init(data_path, catalog_dir).map_err(|e| CoreError::Init {
        reason: e.to_string(),
    })?;
    let (runtime, rx) = start_runtime().map_err(|e| CoreError::Init {
        reason: e.to_string(),
    })?;
    init_logging();
    log::info!("starting the core in {data_dir}");
    let _ = CORE.set(Core {
        runtime,
        listener,
        view: Mutex::new(View::default()),
    });
    DesktopEnv::on_catalogs_changed(replace_home);
    DesktopEnv::spawn(async move {
        let mut rx = rx;
        while let Some(event) = rx.next().await {
            if let CoreEvent::NewState(..) = event {
                // Se juntan los cambios que lleguen en los próximos milisegundos.
                tokio::time::sleep(REFRESH_DELAY).await;
                while rx.try_recv().is_ok() {}
                refresh();
            }
        }
    });
    Ok(())
}

/// Cuánto se espera, como mucho, a los catálogos nuevos antes de reemplazar los que se ven.
const KEEP_HOME: Duration = Duration::from_secs(5);

/// Inicio se arma enseguida con la copia guardada de los catálogos; si alguno cambió, se cargan
/// de nuevo sin vaciar la pantalla en el medio (como en el escritorio).
fn replace_home() {
    let Ok(core) = core() else {
        return;
    };
    lock(&core.view).keep_home = Some(Instant::now() + KEEP_HOME);
    let _ = dispatch(actions::unload(DesktopModelField::Board));
    if let Err(e) = load_home() {
        log::warn!("couldn't reload the catalogs: {e}");
    }
    // Si para entonces algo no llegó, se muestra lo que haya.
    DesktopEnv::spawn(async {
        tokio::time::sleep(KEEP_HOME).await;
        refresh();
    });
}

/// Pide los catálogos de inicio.
#[uniffi::export]
pub fn load_home() -> Result<(), CoreError> {
    dispatch(actions::load_board())?;
    dispatch(actions::load_catalogs_range(
        DesktopModelField::Board,
        0..BOARD_CATALOGS,
    ))
}

/// Abre la ficha de un título (y, si es una película, pide sus fuentes).
#[uniffi::export]
pub fn open_title(kind: String, id: String) -> Result<(), CoreError> {
    let core = core()?;
    {
        let mut view = lock(&core.view);
        log::info!("open title {kind}/{id}");
        view.open = Some((kind.clone(), id.clone()));
        view.details = None;
        view.streams.clear();
    }
    core.listener
        .details_changed(DetailsState::loading(&kind, &id));
    dispatch(actions::load_meta_details(&kind, &id))
}

/// Pide las fuentes de un episodio de la serie abierta.
#[uniffi::export]
pub fn open_episode(video_id: String) -> Result<(), CoreError> {
    let core = core()?;
    let (kind, id) = {
        let mut view = lock(&core.view);
        // El mismo episodio otra vez: el core no cambia nada, así que las fuentes que hay valen (si
        // se vaciaran, nadie las volvería a llenar y OK no haría nada).
        let same = view
            .details
            .as_ref()
            .is_some_and(|d| d.video_id.as_deref() == Some(video_id.as_str()));
        if !same {
            view.streams.clear();
        }
        view.open
            .clone()
            .ok_or_else(|| invalid("no title is open"))?
    };
    log::info!("open episode {video_id}");
    dispatch(actions::load_video_streams(&kind, &id, &video_id))
}

/// Agrega a la biblioteca (o quita) el título abierto.
#[uniffi::export]
pub fn set_in_library(in_library: bool) -> Result<(), CoreError> {
    let core = core()?;
    let (_, id) = lock(&core.view)
        .open
        .clone()
        .ok_or_else(|| invalid("no title is open"))?;
    log::info!("set in library {id}: {in_library}");
    let action = if in_library {
        let preview = {
            let model = core
                .runtime
                .model()
                .map_err(|_| invalid("the core is busy"))?;
            model
                .meta_details
                .meta_items
                .iter()
                .find_map(|m| match &m.content {
                    Some(Loadable::Ready(meta)) if meta.preview.id == id => {
                        Some(meta.preview.clone())
                    }
                    _ => None,
                })
        };
        ActionCtx::AddToLibrary(preview.ok_or_else(|| invalid("the title hasn't loaded yet"))?)
    } else {
        ActionCtx::RemoveFromLibrary(id)
    };
    dispatch(RuntimeAction {
        field: None,
        action: Action::Ctx(action),
    })
}

/// Marca la película abierta como vista, o no.
#[uniffi::export]
pub fn mark_watched(watched: bool) -> Result<(), CoreError> {
    meta_details(ActionMetaDetails::MarkAsWatched(watched))
}

/// Marca un episodio de la serie abierta como visto, o no. Si era por el que se iba, "Seguir viendo"
/// pasa al siguiente.
#[uniffi::export]
pub fn mark_episode_watched(video_id: String, watched: bool) -> Result<(), CoreError> {
    let video = {
        let model = core()?
            .runtime
            .model()
            .map_err(|_| invalid("the core is busy"))?;
        let mut metas = model.meta_details.meta_items.iter();
        metas.find_map(|m| match &m.content {
            Some(Loadable::Ready(meta)) => meta.videos.iter().find(|v| v.id == video_id).cloned(),
            _ => None,
        })
    };
    let video = video.ok_or_else(|| invalid("unknown episode"))?;
    meta_details(ActionMetaDetails::MarkVideoAsWatched(video, watched))
}

/// Marca todos los episodios de una temporada de la serie abierta.
#[uniffi::export]
pub fn mark_season_watched(season: u32, watched: bool) -> Result<(), CoreError> {
    meta_details(ActionMetaDetails::MarkSeasonAsWatched(season, watched))
}

fn meta_details(action: ActionMetaDetails) -> Result<(), CoreError> {
    dispatch(RuntimeAction {
        field: Some(DesktopModelField::MetaDetails),
        action: Action::MetaDetails(action),
    })
}

/// Quita un título de "Seguir viendo", como el escritorio: olvida por dónde iba (y sus avisos).
/// Sigue en la biblioteca, y los episodios vistos siguen marcados.
#[uniffi::export]
pub fn remove_from_continue_watching(id: String) -> Result<(), CoreError> {
    log::info!("remove from continue watching {id}");
    preload::leave_continue_watching(&id, None);
    for action in [
        ActionCtx::RewindLibraryItem(id.clone()),
        ActionCtx::DismissNotificationItem(id),
    ] {
        dispatch(RuntimeAction {
            field: None,
            action: Action::Ctx(action),
        })?;
    }
    Ok(())
}

/// Busca en los addons que soportan búsqueda. El resultado llega por `search_changed`.
#[uniffi::export]
pub fn search(query: String) -> Result<(), CoreError> {
    let query = query.trim();
    if query.is_empty() {
        return Err(invalid("empty search"));
    }
    log::info!("search \"{query}\"");
    dispatch(actions::search(query))?;
    dispatch(actions::load_catalogs_range(
        DesktopModelField::Search,
        0..BOARD_CATALOGS,
    ))
}

/// Abre Descubrir. Si todavía no se eligió nada, o el addon del catálogo elegido ya no está (se
/// desinstaló o se deshabilitó), el núcleo elige el primer catálogo.
#[uniffi::export]
pub fn open_discover() -> Result<(), CoreError> {
    let loaded = core()?.runtime.model().is_ok_and(|model| {
        model.discover.selected.as_ref().is_some_and(|s| {
            let mut addons = model.ctx.profile.addons.iter();
            addons.any(|a| a.transport_url == s.request.base)
        })
    });
    if loaded {
        return Ok(());
    }
    log::info!("open discover");
    dispatch(actions::load_discover(None))
}

/// "Ver todo" de una fila de inicio: abre ese catálogo en Descubrir.
#[uniffi::export]
pub fn see_all(addon_url: String, kind: String, catalog_id: String) -> Result<(), CoreError> {
    let base: url::Url = addon_url
        .parse()
        .map_err(|e| invalid(format!("invalid addon URL: {e}")))?;
    log::info!("see all {addon_url} {kind}/{catalog_id}");
    dispatch(actions::load_discover(Some(ResourceRequest {
        base,
        path: ResourcePath::without_extra("catalog", &kind, &catalog_id),
    })))
}

/// Elige un tipo, un catálogo o un género en Descubrir (por su posición en la lista).
#[uniffi::export]
pub fn select_discover(pick: DiscoverPick, index: u32) -> Result<(), CoreError> {
    let request = lock(&core()?.view)
        .discover_requests
        .get(pick, index as usize)
        .cloned()
        .ok_or_else(|| invalid("unknown option"))?;
    log::info!("discover {pick:?} {index}");
    dispatch(actions::load_discover(Some(request)))
}

/// Pide la página siguiente de Descubrir.
#[uniffi::export]
pub fn discover_more() -> Result<(), CoreError> {
    dispatch(actions::discover_next_page())
}

/// Guarda los ajustes que se cambian desde Android (el resto queda como está).
#[uniffi::export]
pub fn update_settings(settings: SettingsState) -> Result<(), CoreError> {
    let mut current = core()?
        .runtime
        .model()
        .map_err(|_| invalid("the core is busy"))?
        .ctx
        .profile
        .settings
        .clone();
    state::apply_settings(&mut current, &settings);
    log::info!("update settings {settings:?}");
    dispatch(RuntimeAction {
        field: None,
        action: Action::Ctx(ActionCtx::UpdateSettings(current)),
    })
}

/// En Android los mensajes van a logcat con la etiqueta `RustreamCore`
/// (`adb logcat -s RustreamCore`). En otros sistemas no se inicializa nada.
fn init_logging() {
    #[cfg(target_os = "android")]
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("RustreamCore")
            .with_max_level(log::LevelFilter::Info)
            // La DHT de librqbit anota cada consulta: solo sus avisos.
            .with_filter(
                android_logger::FilterBuilder::new()
                    .parse("info,librqbit_dht=warn")
                    .build(),
            ),
    );
}

/// Rearma el estado de las pantallas y avisa a Kotlin lo que cambió.
fn refresh() {
    let Ok(core) = core() else {
        return;
    };
    let (open, playing) = {
        let view = lock(&core.view);
        (
            view.open.clone(),
            view.playing.as_ref().map(|p| p.skips.clone()),
        )
    };
    // Se arma todo con el modelo bloqueado y se llama a Kotlin después, sin el bloqueo.
    let (mut home, details, search, library, addon_list, discover, settings, player, errors) = {
        let Ok(model) = core.runtime.model() else {
            return;
        };
        let addons = &model.ctx.profile.addons;
        let mut home = state::home_state(&model.board.catalogs, addons);
        let started = state::continue_watching(&model.continue_watching_preview.items);
        home.continue_watching = preload::continue_watching(started);
        let details = open.as_ref().map(|(kind, id)| {
            let (mut details, streams) =
                state::details_state(&model.meta_details, kind, id, addons, &model.ctx.streams);
            let item = model.ctx.library.items.get(id);
            details.in_library = item.is_some_and(|i| !i.removed && !i.temp);
            details.watched = item.is_some_and(|i| i.watched());
            (details, streams)
        });
        let search = state::home_state(&model.search.catalogs, addons);
        let library = state::library_cards(&model.ctx.library);
        let addon_list = addons::items(addons);
        let discover = state::discover_state(&model.discover, addons);
        let settings = state::settings_state(&model.ctx.profile.settings);
        let player = playing.map(|skips| player::player_state(&model.player, addons, skips));
        let mut errors = state::catalog_errors(&model.board.catalogs);
        errors.extend(state::catalog_errors(&model.search.catalogs));
        errors.extend(state::details_errors(&model.meta_details));
        (
            home, details, search, library, addon_list, discover, settings, player, errors,
        )
    };
    let (discover, discover_requests) = discover;
    let (
        home_changed,
        details_changed,
        search_changed,
        library_changed,
        addons_changed,
        discover_changed,
        settings_changed,
        player_changed,
    ) = {
        let mut view = lock(&core.view);
        view.keep_home = view
            .keep_home
            .filter(|until| Instant::now() < *until && home.status == LoadStatus::Loading);
        if let (Some(_), Some(shown)) = (view.keep_home, &view.home) {
            home.status = shown.status;
            home.rows = shown.rows.clone();
        }
        let home_changed = view.home.as_ref() != Some(&home);
        if home_changed {
            view.home = Some(home.clone());
        }
        let mut details_changed = None;
        // Si mientras tanto se abrió otro título, este resultado ya no sirve.
        if let Some((state, streams)) = details.filter(|_| view.open == open) {
            view.streams = streams;
            if view.details.as_ref() != Some(&state) {
                view.details = Some(state.clone());
                details_changed = Some(state);
            }
        }
        let search_changed = changed(&mut view.search, &search);
        let library_changed = changed(&mut view.library, &library);
        let addons_changed = changed(&mut view.addons, &addon_list);
        view.discover_requests = discover_requests;
        let discover_changed = changed(&mut view.discover, &discover);
        let settings_changed = changed(&mut view.settings, &settings);
        // Si mientras tanto se cerró el reproductor, no se manda nada.
        let player = player.filter(|_| view.playing.is_some());
        let player_changed = player.filter(|p| changed(&mut view.player, p));
        for error in errors {
            if view.logged_errors.insert(error.clone()) {
                log::warn!("addon request failed: {error}");
            }
        }
        (
            home_changed,
            details_changed,
            search_changed,
            library_changed,
            addons_changed,
            discover_changed,
            settings_changed,
            player_changed,
        )
    };
    if home_changed {
        core.listener.home_changed(home);
    }
    if let Some(state) = details_changed {
        core.listener.details_changed(state);
    }
    if search_changed {
        core.listener.search_changed(search);
    }
    if library_changed {
        core.listener.library_changed(library);
    }
    if addons_changed {
        core.listener.addons_changed(addon_list);
    }
    if discover_changed {
        core.listener.discover_changed(discover);
    }
    if settings_changed {
        core.listener.settings_changed(settings);
    }
    if let Some(state) = player_changed {
        core.listener.player_changed(state);
    }
}

/// Guarda `new` en `last` si cambió; devuelve si cambió.
fn changed<T: PartialEq + Clone>(last: &mut Option<T>, new: &T) -> bool {
    if last.as_ref() == Some(new) {
        return false;
    }
    *last = Some(new.clone());
    true
}

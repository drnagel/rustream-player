//! Modelo de la app para stremio-core y arranque del runtime.

use futures::channel::mpsc::Receiver;
use stremio_core::constants::{
    CONTENT_SETTINGS_STORAGE_KEY, DISMISSED_EVENTS_STORAGE_KEY, LIBRARY_RECENT_STORAGE_KEY,
    LIBRARY_STORAGE_KEY, NOTIFICATIONS_STORAGE_KEY, PROFILE_STORAGE_KEY,
    SEARCH_HISTORY_STORAGE_KEY, STREAMING_SERVER_URLS_STORAGE_KEY, STREAMS_STORAGE_KEY,
    STREAM_PRESETS_STORAGE_KEY,
};
use stremio_core::models::catalog_with_filters::{self, CatalogWithFilters};
use stremio_core::models::catalogs_with_extra::{self, CatalogsWithExtra};
use stremio_core::models::continue_watching_preview::ContinueWatchingPreview;
use stremio_core::models::ctx::Ctx;
use stremio_core::models::meta_details::{self, MetaDetails};
use stremio_core::models::player::{self, Player};
use stremio_core::runtime::msg::{
    Action, ActionCatalogWithFilters, ActionCatalogsWithExtra, ActionLoad, ActionPlayer,
};
use stremio_core::runtime::{Env, EnvError, Runtime, RuntimeAction, RuntimeEvent};
use stremio_core::types::addon::{ExtraValue, ResourcePath};
use stremio_core::types::content_settings::ContentSettingsBucket;
use stremio_core::types::events::DismissedEventsBucket;
use stremio_core::types::library::LibraryBucket;
use stremio_core::types::notifications::NotificationsBucket;
use stremio_core::types::profile::Profile;
use stremio_core::types::resource::MetaItemPreview;
use stremio_core::types::search_history::SearchHistoryBucket;
use stremio_core::types::server_urls::ServerUrlsBucket;
use stremio_core::types::stream_presets::StreamPresetsBucket;
use stremio_core::types::streams::StreamsBucket;
use stremio_core::Model;

use crate::{DesktopEnv, InitError};

/// Estado completo de la app que maneja stremio-core.
///
/// Contexto (perfil, addons, biblioteca), "Seguir viendo", catálogos de inicio, búsqueda,
/// Descubrir (un catálogo con filtros), detalle y reproductor (progreso, subtítulos de addons,
/// siguiente episodio).
#[derive(Model, Clone)]
#[model(DesktopEnv)]
pub struct DesktopModel {
    pub ctx: Ctx,
    pub continue_watching_preview: ContinueWatchingPreview,
    pub board: CatalogsWithExtra,
    pub search: CatalogsWithExtra,
    pub discover: CatalogWithFilters<MetaItemPreview>,
    pub meta_details: MetaDetails,
    pub player: Player,
    /// Lo que se mira desde un navegador: aparte, para no pisar lo que se ve en la ventana.
    pub web_player: Player,
}

/// Runtime de stremio-core con nuestro entorno y modelo.
pub type CoreRuntime = Runtime<DesktopEnv, DesktopModel>;
/// Eventos que emite el runtime (cambios de estado y eventos del core).
pub type CoreEvent = RuntimeEvent<DesktopEnv, DesktopModel>;

/// Addons oficiales de stremio-core que no se instalan por defecto en Rustream:
/// - WatchHub (legacy): servicio de Stremio para ver dónde se puede mirar algo.
/// - YouTube: canales de `v3-channels.strem.io`; la interfaz no muestra canales.
/// - Archivos locales: lo responde el servidor cerrado de Stremio (`127.0.0.1:11470`), no el
///   nuestro.
const STREMIO_SERVER_ADDONS: [&str; 3] = [
    "https://watchhub.strem.io/manifest.json",
    "https://v3-channels.strem.io/manifest.json",
    "http://127.0.0.1:11470/local-addon/manifest.json",
];
/// Clave de almacenamiento que recuerda que los addons de arriba ya se quitaron.
const ADDONS_CLEANUP_STORAGE_KEY: &str = "rustream_addons_cleanup";
const ADDONS_CLEANUP_VERSION: u32 = 1;

fn remove_stremio_server_addons(profile: &mut Profile) {
    profile
        .addons
        .retain(|addon| !STREMIO_SERVER_ADDONS.contains(&addon.transport_url.as_str()));
}

/// Carga los datos guardados, arma el modelo y crea el runtime.
///
/// Requiere [`DesktopEnv::init`] antes. Bloquea el hilo actual mientras lee el disco.
pub fn start_runtime() -> Result<(CoreRuntime, Receiver<CoreEvent>), InitError> {
    let model = DesktopEnv::block_on(load_model()).map_err(|e| {
        InitError(format!(
            "no se pudieron cargar los datos guardados: {}",
            e.message()
        ))
    })?;
    let (runtime, rx) = Runtime::new(model, vec![], 1000);
    Ok((runtime, rx))
}

async fn load_model() -> Result<DesktopModel, EnvError> {
    DesktopEnv::migrate_storage_schema().await?;
    let (
        profile,
        recent_bucket,
        other_bucket,
        streams,
        content_settings,
        stream_presets,
        server_urls,
        notifications,
        search_history,
        dismissed_events,
    ) = futures::try_join!(
        DesktopEnv::get_storage::<Profile>(PROFILE_STORAGE_KEY),
        DesktopEnv::get_storage::<LibraryBucket>(LIBRARY_RECENT_STORAGE_KEY),
        DesktopEnv::get_storage::<LibraryBucket>(LIBRARY_STORAGE_KEY),
        DesktopEnv::get_storage::<StreamsBucket>(STREAMS_STORAGE_KEY),
        DesktopEnv::get_storage::<ContentSettingsBucket>(CONTENT_SETTINGS_STORAGE_KEY),
        DesktopEnv::get_storage::<StreamPresetsBucket>(STREAM_PRESETS_STORAGE_KEY),
        DesktopEnv::get_storage::<ServerUrlsBucket>(STREAMING_SERVER_URLS_STORAGE_KEY),
        DesktopEnv::get_storage::<NotificationsBucket>(NOTIFICATIONS_STORAGE_KEY),
        DesktopEnv::get_storage::<SearchHistoryBucket>(SEARCH_HISTORY_STORAGE_KEY),
        DesktopEnv::get_storage::<DismissedEventsBucket>(DISMISSED_EVENTS_STORAGE_KEY),
    )?;

    // Sin cuenta: el perfil por defecto trae los addons oficiales (Cinemeta, etc.), menos los
    // que dependen de servidores de Stremio. En los perfiles ya guardados se quitan una vez.
    let cleaned = DesktopEnv::get_storage::<u32>(ADDONS_CLEANUP_STORAGE_KEY).await?;
    let mut profile = profile.unwrap_or_default();
    if cleaned.is_none_or(|version| version < ADDONS_CLEANUP_VERSION) {
        remove_stremio_server_addons(&mut profile);
        DesktopEnv::set_storage(PROFILE_STORAGE_KEY, Some(&profile)).await?;
        DesktopEnv::set_storage(ADDONS_CLEANUP_STORAGE_KEY, Some(&ADDONS_CLEANUP_VERSION)).await?;
    }
    let uid = profile.uid();
    let mut library = LibraryBucket::new(uid.clone(), vec![]);
    if let Some(bucket) = recent_bucket {
        library.merge_bucket(bucket);
    }
    if let Some(bucket) = other_bucket {
        library.merge_bucket(bucket);
    }
    let ctx = Ctx::new(
        profile,
        library,
        streams.unwrap_or_else(|| StreamsBucket::new(uid.clone())),
        content_settings
            .filter(|bucket| bucket.uid == uid)
            .unwrap_or_else(|| ContentSettingsBucket::new(uid.clone())),
        stream_presets.unwrap_or_else(|| StreamPresetsBucket::new(uid.clone())),
        server_urls.unwrap_or_else(|| ServerUrlsBucket::new::<DesktopEnv>(uid.clone())),
        notifications
            .unwrap_or_else(|| NotificationsBucket::new::<DesktopEnv>(uid.clone(), vec![])),
        search_history.unwrap_or_else(|| SearchHistoryBucket::new(uid.clone())),
        dismissed_events.unwrap_or_else(|| DismissedEventsBucket::new(uid.clone())),
    );

    let (continue_watching_preview, _) =
        ContinueWatchingPreview::new(&ctx.library, &ctx.notifications);
    let (discover, _) = CatalogWithFilters::new(&ctx.profile);
    Ok(DesktopModel {
        ctx,
        continue_watching_preview,
        board: Default::default(),
        search: Default::default(),
        discover,
        meta_details: Default::default(),
        player: Default::default(),
        web_player: Default::default(),
    })
}

/// Acciones de alto nivel que usa la interfaz.
pub mod actions {
    use super::*;

    fn load(
        field: DesktopModelField,
        action: ActionLoad,
    ) -> RuntimeAction<DesktopEnv, DesktopModel> {
        RuntimeAction {
            field: Some(field),
            action: Action::Load(action),
        }
    }

    /// Vacía una parte del modelo (por ejemplo, para volver a cargarla de cero).
    pub fn unload(field: DesktopModelField) -> RuntimeAction<DesktopEnv, DesktopModel> {
        RuntimeAction {
            field: Some(field),
            action: Action::Unload,
        }
    }

    /// Carga los catálogos de la pantalla de inicio (todos los addons, todos los tipos).
    pub fn load_board() -> RuntimeAction<DesktopEnv, DesktopModel> {
        load(
            DesktopModelField::Board,
            ActionLoad::CatalogsWithExtra(catalogs_with_extra::Selected {
                r#type: None,
                extra: vec![],
            }),
        )
    }

    /// Pide a los addons el contenido de los catálogos `range` de inicio (`board`) o de la
    /// búsqueda (`search`). stremio-core solo descarga los catálogos que se piden así.
    pub fn load_catalogs_range(
        field: DesktopModelField,
        range: std::ops::Range<usize>,
    ) -> RuntimeAction<DesktopEnv, DesktopModel> {
        RuntimeAction {
            field: Some(field),
            action: Action::CatalogsWithExtra(ActionCatalogsWithExtra::LoadRange(range)),
        }
    }

    /// Busca en los catálogos de todos los addons que soportan búsqueda.
    pub fn search(query: &str) -> RuntimeAction<DesktopEnv, DesktopModel> {
        load(
            DesktopModelField::Search,
            ActionLoad::CatalogsWithExtra(catalogs_with_extra::Selected {
                r#type: None,
                extra: vec![ExtraValue {
                    name: "search".into(),
                    value: query.into(),
                }],
            }),
        )
    }

    /// Descubrir: carga el catálogo elegido (tipo, catálogo y género vienen en el pedido). Con
    /// `None` elige el primero.
    pub fn load_discover(
        request: Option<stremio_core::types::addon::ResourceRequest>,
    ) -> RuntimeAction<DesktopEnv, DesktopModel> {
        load(
            DesktopModelField::Discover,
            ActionLoad::CatalogWithFilters(
                request.map(|request| catalog_with_filters::Selected { request }),
            ),
        )
    }

    /// Descubrir: pide la página siguiente del catálogo.
    pub fn discover_next_page() -> RuntimeAction<DesktopEnv, DesktopModel> {
        RuntimeAction {
            field: Some(DesktopModelField::Discover),
            action: Action::CatalogWithFilters(ActionCatalogWithFilters::LoadNextPage),
        }
    }

    /// Carga la ficha de un título y, si es una película, sus fuentes.
    pub fn load_meta_details(r#type: &str, id: &str) -> RuntimeAction<DesktopEnv, DesktopModel> {
        load(
            DesktopModelField::MetaDetails,
            ActionLoad::MetaDetails(meta_details::Selected {
                meta_path: ResourcePath::without_extra("meta", r#type, id),
                stream_path: None,
                guess_stream: true,
            }),
        )
    }

    /// Abre una fuente en el modelo del reproductor (progreso, subtítulos, siguiente episodio).
    pub fn load_player(selected: player::Selected) -> RuntimeAction<DesktopEnv, DesktopModel> {
        load(
            DesktopModelField::Player,
            ActionLoad::Player(Box::new(selected)),
        )
    }

    /// Avisa al modelo del reproductor lo que pasa en mpv (tiempo, pausa, fin, etc.).
    pub fn player(action: ActionPlayer) -> RuntimeAction<DesktopEnv, DesktopModel> {
        RuntimeAction {
            field: Some(DesktopModelField::Player),
            action: Action::Player(action),
        }
    }

    /// Lo mismo que [`load_player`], para lo que se mira desde un navegador.
    pub fn load_web_player(selected: player::Selected) -> RuntimeAction<DesktopEnv, DesktopModel> {
        load(
            DesktopModelField::WebPlayer,
            ActionLoad::Player(Box::new(selected)),
        )
    }

    pub fn web_player(action: ActionPlayer) -> RuntimeAction<DesktopEnv, DesktopModel> {
        RuntimeAction {
            field: Some(DesktopModelField::WebPlayer),
            action: Action::Player(action),
        }
    }

    /// Cierra el reproductor (guarda el progreso).
    pub fn unload_player() -> RuntimeAction<DesktopEnv, DesktopModel> {
        RuntimeAction {
            field: Some(DesktopModelField::Player),
            action: Action::Unload,
        }
    }

    /// Carga las fuentes de un episodio o video concreto dentro de la ficha abierta.
    pub fn load_video_streams(
        r#type: &str,
        meta_id: &str,
        video_id: &str,
    ) -> RuntimeAction<DesktopEnv, DesktopModel> {
        load(
            DesktopModelField::MetaDetails,
            ActionLoad::MetaDetails(meta_details::Selected {
                meta_path: ResourcePath::without_extra("meta", r#type, meta_id),
                stream_path: Some(ResourcePath::without_extra("stream", r#type, video_id)),
                guess_stream: false,
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_stremio_server_addons() {
        let mut profile = Profile::default();
        let before = profile.addons.len();
        remove_stremio_server_addons(&mut profile);
        let urls: Vec<&str> = profile
            .addons
            .iter()
            .map(|a| a.transport_url.as_str())
            .collect();
        assert_eq!(urls.len(), before - STREMIO_SERVER_ADDONS.len());
        assert!(urls.contains(&"https://v3-cinemeta.strem.io/manifest.json"));
        assert!(urls.contains(&"https://opensubtitles-v3.strem.io/manifest.json"));
        assert!(!urls.iter().any(|u| STREMIO_SERVER_ADDONS.contains(u)));
    }
}

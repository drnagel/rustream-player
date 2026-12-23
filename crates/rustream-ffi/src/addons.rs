//! Los addons: instalar desde la URL del manifest, desinstalar, ordenar y deshabilitar.
//!
//! stremio-core no tiene cómo deshabilitar un addon ni cómo ordenarlos. Uno deshabilitado se quita
//! del perfil (así nada le pide datos: ni inicio, ni las fuentes, ni la búsqueda) y se guarda
//! entero en `rustream-addons.json`, para volver a ponerlo sin tener la URL. En el mismo archivo va
//! el orden, que se aplica al mostrar: reinstalarlos para ordenarlos haría que el core olvide la
//! última fuente usada de cada título.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rustream_env::stremio_core::runtime::msg::{Action, ActionCtx};
use rustream_env::stremio_core::runtime::RuntimeAction;
use rustream_env::stremio_core::types::addon::{Descriptor, Manifest};
use rustream_env::DesktopEnv;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{core, dispatch, invalid, lock, CoreError};

const FILE: &str = "rustream-addons.json";

/// Un addon de la lista, instalado o deshabilitado.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AddonItem {
    pub url: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    /// Lo que ofrece: "movie", "series", "channel", "tv"…
    pub kinds: Vec<String>,
    pub enabled: bool,
    /// Los addons protegidos (Cinemeta, etc.) no se pueden desinstalar, deshabilitar ni mover.
    pub removable: bool,
    pub can_up: bool,
    pub can_down: bool,
}

/// Cómo va la última instalación pedida.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum AddonInstall {
    Installing,
    Installed {
        name: String,
        /// Ya estaba: se actualizó.
        updated: bool,
    },
    /// Hay que crear la URL propia en la página de configuración del addon.
    NeedsConfiguration {
        name: String,
        page: String,
    },
    Failed {
        reason: String,
    },
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    /// Las URL en el orden en que se muestran; los que no están van al final.
    order: Vec<String>,
    disabled: Vec<Descriptor>,
}

#[derive(Default)]
struct Store {
    file: PathBuf,
    saved: Saved,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

impl Saved {
    fn rank(&self, url: &str) -> usize {
        self.order
            .iter()
            .position(|u| u == url)
            .unwrap_or(usize::MAX)
    }

    /// Los instalados y los deshabilitados, en el orden elegido.
    fn list<'a>(&'a self, installed: &'a [Descriptor]) -> Vec<(&'a Descriptor, bool)> {
        let mut list: Vec<_> = installed.iter().map(|a| (a, true)).collect();
        list.extend(
            self.disabled
                .iter()
                // Si está en los dos lados, manda el perfil.
                .filter(|d| !installed.iter().any(|a| a.transport_url == d.transport_url))
                .map(|a| (a, false)),
        );
        list.sort_by_key(|(a, _)| self.rank(a.transport_url.as_str()));
        list
    }

    /// Fija el orden que se ve ahora, para que lo que se quite conserve su lugar.
    fn keep_order(&mut self, installed: &[Descriptor]) {
        self.order = self
            .list(installed)
            .iter()
            .map(|(a, _)| a.transport_url.to_string())
            .collect();
    }

    fn forget(&mut self, url: &str) -> Option<Descriptor> {
        let index = self
            .disabled
            .iter()
            .position(|a| a.transport_url.as_str() == url)?;
        Some(self.disabled.remove(index))
    }

    /// Mueve un addon un lugar entre los que se pueden mover; devuelve si cambió algo.
    fn shift(&mut self, installed: &[Descriptor], url: &str, down: bool) -> bool {
        self.keep_order(installed);
        let movable: Vec<String> = self
            .list(installed)
            .iter()
            .filter(|(a, _)| !a.flags.protected)
            .map(|(a, _)| a.transport_url.to_string())
            .collect();
        let Some(from) = movable.iter().position(|u| u == url) else {
            return false;
        };
        let to = if down {
            Some(from + 1)
        } else {
            from.checked_sub(1)
        };
        let Some(other) = to.and_then(|to| movable.get(to)) else {
            return false;
        };
        let (a, b) = (self.rank(url), self.rank(other));
        self.order.swap(a, b);
        true
    }
}

pub(crate) fn init(data_dir: &Path) {
    let file = data_dir.join(FILE);
    let saved = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    *lock(&STORE) = Some(Store { file, saved });
}

/// Cambia lo guardado y lo escribe. Si no se pudo escribir devuelve el error, así no se quita del
/// perfil un addon que no quedó anotado en ningún lado.
fn edit<T>(change: impl FnOnce(&mut Saved) -> T) -> Result<T, CoreError> {
    let mut guard = lock(&STORE);
    let store = guard.as_mut().ok_or(CoreError::NotStarted)?;
    let result = change(&mut store.saved);
    crate::write_json(&store.file, &store.saved)
        .map_err(|e| invalid(format!("couldn't save the addons: {e}")))?;
    Ok(result)
}

/// El lugar de un addon en la lista, para ordenar lo que viene de cada uno.
pub(crate) fn rank(url: &Url) -> usize {
    lock(&STORE)
        .as_ref()
        .map_or(usize::MAX, |s| s.saved.rank(url.as_str()))
}

pub(crate) fn items(installed: &[Descriptor]) -> Vec<AddonItem> {
    let guard = lock(&STORE);
    let empty = Saved::default();
    let saved = guard.as_ref().map_or(&empty, |s| &s.saved);
    build_items(&saved.list(installed))
}

fn build_items(list: &[(&Descriptor, bool)]) -> Vec<AddonItem> {
    let movable = list.iter().filter(|(a, _)| !a.flags.protected).count();
    let mut position = 0;
    list.iter()
        .map(|(a, enabled)| {
            let removable = !a.flags.protected;
            position += usize::from(removable);
            AddonItem {
                url: a.transport_url.to_string(),
                name: a.manifest.name.clone(),
                version: a.manifest.version.to_string(),
                description: a
                    .manifest
                    .description
                    .as_deref()
                    .map(|d| d.split_whitespace().collect::<Vec<_>>().join(" "))
                    .filter(|d| !d.is_empty()),
                kinds: a.manifest.types.clone(),
                enabled: *enabled,
                removable,
                can_up: removable && position > 1,
                can_down: removable && position < movable,
            }
        })
        .collect()
}

fn installed() -> Result<Vec<Descriptor>, CoreError> {
    Ok(core()?
        .runtime
        .model()
        .map_err(|_| invalid("the core is busy"))?
        .ctx
        .profile
        .addons
        .clone())
}

fn ctx(action: ActionCtx) -> Result<(), CoreError> {
    dispatch(RuntimeAction {
        field: None,
        action: Action::Ctx(action),
    })
}

fn removable(installed: &[Descriptor], url: &str) -> Option<Descriptor> {
    installed
        .iter()
        .find(|a| a.transport_url.as_str() == url && !a.flags.protected)
        .cloned()
}

/// Desinstala un addon, habilitado o no (los protegidos no).
#[uniffi::export]
pub fn uninstall_addon(url: String) -> Result<(), CoreError> {
    let addon = removable(&installed()?, &url);
    let disabled = edit(|saved| {
        saved.order.retain(|u| *u != url);
        saved.forget(&url)
    })?;
    log::info!("uninstall addon {url}");
    match (addon, disabled) {
        (Some(addon), _) => {
            ctx(ActionCtx::UninstallAddon(addon))?;
            crate::load_home()
        }
        (None, Some(_)) => {
            crate::refresh();
            Ok(())
        }
        (None, None) => Err(invalid("unknown or protected addon")),
    }
}

/// Deshabilita un addon sin perder su URL ni su lugar, o lo vuelve a habilitar.
#[uniffi::export]
pub fn set_addon_enabled(url: String, enabled: bool) -> Result<(), CoreError> {
    let installed = installed()?;
    log::info!("addon {url} enabled: {enabled}");
    if enabled {
        // Se olvida recién cuando ya está en el perfil (o al deshabilitar otro): si la app se cierra
        // en el medio, sigue en la lista.
        let addon = lock(&STORE)
            .as_ref()
            .and_then(|s| {
                let mut disabled = s.saved.disabled.iter();
                disabled.find(|a| a.transport_url.as_str() == url).cloned()
            })
            .ok_or_else(|| invalid("unknown addon"))?;
        ctx(ActionCtx::InstallAddon(addon))?;
    } else {
        let addon =
            removable(&installed, &url).ok_or_else(|| invalid("unknown or protected addon"))?;
        edit(|saved| {
            saved.keep_order(&installed);
            saved
                .disabled
                .retain(|d| !installed.iter().any(|a| a.transport_url == d.transport_url));
            saved.disabled.push(addon.clone());
        })?;
        ctx(ActionCtx::UninstallAddon(addon))?;
    }
    crate::load_home()
}

/// Mueve un addon un lugar en la lista: es el orden de las fuentes y de las filas de inicio.
#[uniffi::export]
pub fn move_addon(url: String, down: bool) -> Result<(), CoreError> {
    let installed = installed()?;
    if edit(|saved| saved.shift(&installed, &url, down))? {
        crate::refresh();
    }
    Ok(())
}

/// Instala (o actualiza) un addon desde la URL de su manifest. La descarga sigue en segundo plano
/// y el resultado llega por `addon_install_changed`.
#[uniffi::export]
pub fn install_addon(manifest_url: String) -> Result<(), CoreError> {
    core()?;
    let url = normalize(&manifest_url)?;
    let notify = |state| {
        if let Ok(core) = core() {
            core.listener.addon_install_changed(state);
        }
    };
    notify(AddonInstall::Installing);
    DesktopEnv::spawn(async move {
        let result = install(&url).await;
        if let Err(e) = &result {
            log::warn!("couldn't install the addon {url}: {e}");
        }
        notify(result.unwrap_or_else(|reason| AddonInstall::Failed { reason }));
    });
    Ok(())
}

async fn install(url: &Url) -> Result<AddonInstall, String> {
    let manifest = fetch_manifest(url).await?;
    let name = manifest.name.clone();
    if manifest.behavior_hints.configuration_required {
        return Ok(AddonInstall::NeedsConfiguration {
            name,
            page: url.as_str().replace("manifest.json", "configure"),
        });
    }
    let updated = installed()
        .map(|list| list.iter().any(|a| a.transport_url == *url))
        .unwrap_or_default();
    ctx(ActionCtx::InstallAddon(Descriptor {
        manifest,
        transport_url: url.clone(),
        flags: Default::default(),
    }))
    .and_then(|()| crate::load_home())
    .map_err(|e| e.to_string())?;
    log::info!("addon installed: {url}");
    Ok(AddonInstall::Installed { name, updated })
}

/// Normaliza lo que se escribe, como el escritorio: `stremio://` pasa a `https://`, y si faltan el
/// `https://` o el `/manifest.json` se agregan.
fn normalize(input: &str) -> Result<Url, CoreError> {
    let input = input.trim();
    let text = match input.strip_prefix("stremio://") {
        Some(rest) => format!("https://{rest}"),
        None if !input.contains("://") => format!("https://{input}"),
        None => input.to_string(),
    };
    let mut url: Url = text.parse().map_err(|_| invalid("the URL isn't valid"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid("the URL has to start with https:// or http://"));
    }
    if !url.path().ends_with("manifest.json") {
        let path = format!("{}/manifest.json", url.path().trim_end_matches('/'));
        url.set_path(&path);
    }
    Ok(url)
}

async fn fetch_manifest(url: &Url) -> Result<Manifest, String> {
    let response = DesktopEnv::http()
        .get(url.as_str())
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let text = response.text().await.map_err(|e| e.to_string())?;
    serde_json::from_str::<Manifest>(&text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addon(name: &str, protected: bool) -> Descriptor {
        serde_json::from_value(serde_json::json!({
            "manifest": {
                "id": name, "version": "1.0.0", "name": name, "types": ["movie"],
                "resources": ["stream"], "catalogs": [],
            },
            "transportUrl": format!("https://{name}.example/manifest.json"),
            "flags": { "official": protected, "protected": protected },
        }))
        .unwrap()
    }

    fn url(name: &str) -> String {
        format!("https://{name}.example/manifest.json")
    }

    fn names(saved: &Saved, installed: &[Descriptor]) -> Vec<(String, bool)> {
        build_items(&saved.list(installed))
            .into_iter()
            .map(|a| (a.name, a.enabled))
            .collect()
    }

    #[test]
    fn a_disabled_addon_keeps_its_place() {
        let all = [
            addon("base", true),
            addon("a", false),
            addon("b", false),
            addon("c", false),
        ];
        let mut saved = Saved::default();
        saved.keep_order(&all);
        saved.disabled.push(all[1].clone());
        let without = [all[0].clone(), all[2].clone(), all[3].clone()];
        let named = |list: &[(&str, bool)]| -> Vec<(String, bool)> {
            list.iter().map(|(n, e)| (n.to_string(), *e)).collect()
        };
        assert_eq!(
            names(&saved, &without),
            named(&[("base", true), ("a", false), ("b", true), ("c", true)])
        );
        // Al volver, el core lo pone al final, pero se muestra donde estaba (y una sola vez).
        let back = [
            all[0].clone(),
            all[2].clone(),
            all[3].clone(),
            all[1].clone(),
        ];
        assert_eq!(
            names(&saved, &back),
            named(&[("base", true), ("a", true), ("b", true), ("c", true)])
        );
        // Lo guardado se lee igual.
        let json = serde_json::to_string(&saved).unwrap();
        let read: Saved = serde_json::from_str(&json).unwrap();
        assert_eq!(names(&read, &without), names(&saved, &without));
        assert!(saved.forget(&url("a")).is_some() && saved.forget(&url("a")).is_none());
    }

    #[test]
    fn moves_between_the_users_addons() {
        let all = [addon("base", true), addon("a", false), addon("b", false)];
        let mut saved = Saved::default();
        assert!(saved.shift(&all, &url("a"), true));
        let items = build_items(&saved.list(&all));
        let order: Vec<&str> = items.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(order, ["base", "b", "a"]);
        assert_eq!((items[1].can_up, items[1].can_down), (false, true));
        assert_eq!((items[2].can_up, items[2].can_down), (true, false));
        // No pasa del final, ni por encima de los protegidos, que no se mueven.
        assert!(!saved.shift(&all, &url("a"), true));
        assert!(!saved.shift(&all, &url("b"), false));
        assert!(!saved.shift(&all, &url("base"), true));
        assert!(!items[0].can_down && !items[0].removable);
    }

    #[test]
    fn normalizes_urls() {
        let ok = |s: &str| normalize(s).unwrap().to_string();
        assert_eq!(
            ok("stremio://a.example/manifest.json"),
            "https://a.example/manifest.json"
        );
        assert_eq!(
            ok("https://example.com/config=abc/"),
            "https://example.com/config=abc/manifest.json"
        );
        assert_eq!(ok(" example.com "), "https://example.com/manifest.json");
        assert!(normalize("").is_err());
        assert!(normalize("ftp://example.com/manifest.json").is_err());
    }
}

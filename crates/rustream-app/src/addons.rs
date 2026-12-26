//! Gestión de addons: instalar desde la URL del manifest, ordenar, desinstalar y configurar.
//!
//! Los instalados se guardan en el perfil local de stremio-core (no hay cuenta ni sincronización).
//! El core no tiene cómo deshabilitar un addon ni cómo ordenarlos. Uno deshabilitado se quita del
//! perfil (así nada le pide datos) y se guarda entero en `rustream-addons.json`, para volver a
//! ponerlo sin tener la URL. En el mismo archivo va el orden, que se aplica al mostrar:
//! reinstalarlos para ordenarlos haría que el core olvide la última fuente usada de cada título.
//! Es el mismo formato que en RustreamTV (`rustream-ffi/src/addons.rs`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rustream_env::stremio_core::runtime::msg::{Action, ActionCtx};
use rustream_env::stremio_core::runtime::RuntimeAction;
use rustream_env::stremio_core::types::addon::{Descriptor, Manifest};
use rustream_env::DesktopEnv;
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, SharedString};
use url::Url;

use crate::bridge::{self, with};
use crate::i18n::{tr, trf};
use crate::{AddonInfo, AppWindow};

/// Nombre del archivo, sin `.json` (también lo usa la copia de seguridad).
pub const KEY: &str = "rustream-addons";

#[derive(Clone, Default, Serialize, Deserialize)]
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

thread_local! {
    static STORE: RefCell<Store> = RefCell::new(Store::default());
}

impl Saved {
    fn rank(&self, url: &str) -> usize {
        let position = self.order.iter().position(|u| u == url);
        position.unwrap_or(usize::MAX)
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

    fn disabled(&self, url: &str) -> Option<&Descriptor> {
        let mut disabled = self.disabled.iter();
        disabled.find(|a| a.transport_url.as_str() == url)
    }

    fn disable(&mut self, installed: &[Descriptor], addon: Descriptor) {
        self.keep_order(installed);
        // Los que ya se volvieron a habilitar.
        self.disabled
            .retain(|d| !installed.iter().any(|a| a.transport_url == d.transport_url));
        self.disabled.push(addon);
    }

    /// Mueve un addon un lugar entre los que se pueden mover; devuelve si cambió algo.
    fn shift(&mut self, installed: &[Descriptor], url: &str, delta: i32) -> bool {
        self.keep_order(installed);
        let movable: Vec<String> = self
            .list(installed)
            .iter()
            .filter(|(a, _)| !a.flags.protected)
            .map(|(a, _)| a.transport_url.to_string())
            .collect();
        let from = movable.iter().position(|u| u == url);
        let to = from.and_then(|from| from.checked_add_signed(delta as isize));
        let Some(other) = to.and_then(|to| movable.get(to)) else {
            return false;
        };
        let (a, b) = (self.rank(url), self.rank(other));
        self.order.swap(a, b);
        true
    }
}

pub fn init(data_dir: &Path) {
    let file = data_dir.join(format!("{KEY}.json"));
    let saved = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    share_order(&saved);
    STORE.with(|s| *s.borrow_mut() = Store { file, saved });
}

/// Cambia lo guardado y lo escribe. Si no se pudo escribir no cambia nada y lo avisa: así no se
/// quita del perfil un addon que no quedó anotado en ningún lado.
fn edit<T>(change: impl FnOnce(&mut Saved) -> T) -> Option<T> {
    let result = STORE.with(|s| -> std::io::Result<T> {
        let mut store = s.borrow_mut();
        let mut saved = store.saved.clone();
        let result = change(&mut saved);
        let temp = store.file.with_extension("tmp");
        std::fs::write(&temp, serde_json::to_vec_pretty(&saved)?)?;
        std::fs::rename(&temp, &store.file)?;
        share_order(&saved);
        store.saved = saved;
        Ok(result)
    });
    result
        .inspect_err(|e| set_status(&trf("Couldn't save the change: {}", &[e]), true))
        .ok()
}

/// El lugar de un addon en la lista, para ordenar lo que viene de cada uno.
pub fn rank(url: &Url) -> usize {
    STORE.with(|s| s.borrow().saved.rank(url.as_str()))
}

/// El orden elegido, para los hilos que no son el de la interfaz (la página web).
static ORDER: Mutex<Vec<String>> = Mutex::new(vec![]);

pub fn order() -> Vec<String> {
    ORDER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn share_order(saved: &Saved) {
    *ORDER.lock().unwrap_or_else(|e| e.into_inner()) = saved.order.clone();
}

/// Cambia si hay que volver a mostrar la lista.
pub fn list_key(installed: &[Descriptor]) -> String {
    STORE.with(|s| {
        let store = s.borrow();
        let list = store.saved.list(installed);
        list.iter()
            .map(|(a, on)| format!("{}@{}{on}|", a.transport_url, a.manifest.version))
            .collect()
    })
}

/// Conecta los callbacks de la pantalla de addons.
pub fn connect(app: &AppWindow) {
    app.on_install_addon(install);
    app.on_uninstall_addon(|url| uninstall(&url));
    app.on_enable_addon(|url, on| set_enabled(&url, on));
    app.on_move_addon(|url, delta| {
        let installed = installed();
        if edit(|saved| saved.shift(&installed, &url, delta)) == Some(true) {
            set_status("", false);
            bridge::order_changed();
        }
    });
    app.on_configure_addon(|url| {
        if let Some(url) = configure_url(&url) {
            if let Err(e) = open_in_browser(&url) {
                set_status(&trf("Couldn't open the browser: {}", &[&e]), true);
            }
        }
    });
}

/// Muestra un enlace de instalación recibido (botón "Install" de un sitio de addons) para que
/// el usuario lo confirme. Nunca se instala sin confirmación.
pub fn offer_link(link: &str) {
    let url = crate::links::to_manifest_url(link);
    eprintln!("[links] enlace recibido: {link}");
    with(|b| {
        if let Some(app) = b.app() {
            app.window().set_minimized(false);
            app.set_nav(3);
            app.set_page(4);
            app.set_addon_url(url.into());
            app.set_addon_status(
                tr("A website asked to install this addon. Check the URL and click Install to confirm.")
                    .into(),
            );
            app.set_addon_status_error(false);
        }
    });
}

/// Los addons del perfil y los deshabilitados, como filas para la interfaz.
pub fn rows(installed: &[Descriptor]) -> Vec<AddonInfo> {
    STORE.with(|s| build_rows(&s.borrow().saved.list(installed)))
}

fn build_rows(list: &[(&Descriptor, bool)]) -> Vec<AddonInfo> {
    let user: Vec<&str> = list
        .iter()
        .filter(|(a, _)| !a.flags.protected)
        .map(|(a, _)| a.transport_url.as_str())
        .collect();
    list.iter()
        .map(|(a, enabled)| {
            let position = user.iter().position(|u| *u == a.transport_url.as_str());
            AddonInfo {
                enabled: *enabled,
                name: a.manifest.name.as_str().into(),
                version: a.manifest.version.to_string().into(),
                description: a
                    .manifest
                    .description
                    .as_deref()
                    .unwrap_or_default()
                    .replace('\n', " ")
                    .into(),
                url: a.transport_url.as_str().into(),
                types: types_label(&a.manifest.types).into(),
                protected: a.flags.protected,
                configurable: a.manifest.behavior_hints.configurable,
                can_up: matches!(position, Some(p) if p > 0),
                can_down: matches!(position, Some(p) if p + 1 < user.len()),
            }
        })
        .collect()
}

fn types_label(types: &[String]) -> String {
    types
        .iter()
        .map(|t| match t.as_str() {
            "movie" => tr("Movies"),
            "series" => tr("Series"),
            "channel" => tr("Channels"),
            "tv" => "TV",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

fn ctx(action: ActionCtx) -> RuntimeAction<DesktopEnv, rustream_env::model::DesktopModel> {
    RuntimeAction {
        field: None,
        action: Action::Ctx(action),
    }
}

fn set_status(text: &str, error: bool) {
    with(|b| {
        if let Some(app) = b.app() {
            app.set_addon_status(text.into());
            app.set_addon_status_error(error);
        }
    });
}

fn installed() -> Vec<Descriptor> {
    with(|b| {
        b.runtime()
            .model()
            .map(|m| m.ctx.profile.addons.clone())
            .unwrap_or_default()
    })
    .unwrap_or_default()
}

fn find(url: &str) -> Option<Descriptor> {
    installed()
        .into_iter()
        .find(|a| a.transport_url.as_str() == url)
}

/// Normaliza lo que pega el usuario: `stremio://` pasa a `https://` y, si falta, se agrega
/// `/manifest.json` al final.
pub fn normalize_manifest_url(input: &str) -> Result<Url, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err(tr("Paste the addon's manifest URL.").into());
    }
    let text = match input.strip_prefix("stremio://") {
        Some(rest) => format!("https://{rest}"),
        None if !input.contains("://") => format!("https://{input}"),
        None => input.to_string(),
    };
    let mut url = Url::parse(&text).map_err(|_| tr("The URL isn't valid.").to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(tr("The URL has to start with https://, http:// or stremio://.").into());
    }
    if !url.path().ends_with("manifest.json") {
        let path = format!("{}/manifest.json", url.path().trim_end_matches('/'));
        url.set_path(&path);
    }
    Ok(url)
}

/// La página de configuración de un addon (la URL del manifest con `configure` al final).
pub fn configure_url(manifest_url: &str) -> Option<String> {
    let base = manifest_url.strip_suffix("manifest.json")?;
    Some(format!("{base}configure"))
}

fn install(input: SharedString) {
    let url = match normalize_manifest_url(&input) {
        Ok(url) => url,
        Err(message) => return set_status(&message, true),
    };
    with(|b| {
        if let Some(app) = b.app() {
            app.set_addon_busy(true);
            app.set_addon_status("".into());
        }
    });
    DesktopEnv::spawn(async move {
        let result = fetch_manifest(&url).await;
        let _ = slint::invoke_from_event_loop(move || {
            with(|b| {
                if let Some(app) = b.app() {
                    app.set_addon_busy(false);
                }
            });
            let manifest = match result {
                Ok(manifest) => manifest,
                Err(message) => return set_status(&message, true),
            };
            if manifest.behavior_hints.configuration_required {
                let hint = configure_url(url.as_str())
                    .map(|c| trf(" Open {}, create your URL and paste it here.", &[&c]))
                    .unwrap_or_default();
                return set_status(
                    &(trf(
                        "{} needs to be configured before it's installed.",
                        &[&manifest.name],
                    ) + &hint),
                    true,
                );
            }
            let name = manifest.name.clone();
            let disabled = STORE.with(|s| s.borrow().saved.disabled(url.as_str()).is_some());
            let updated = disabled || find(url.as_str()).is_some();
            let descriptor = Descriptor {
                manifest,
                transport_url: url,
                flags: Default::default(),
            };
            bridge::dispatch(ctx(ActionCtx::InstallAddon(descriptor)));
            set_status(
                &if updated {
                    trf("{} was already installed: it was updated.", &[&name])
                } else {
                    trf("Installed {}.", &[&name])
                },
                false,
            );
            with(|b| {
                if let Some(app) = b.app() {
                    app.set_addon_url("".into());
                }
            });
            bridge::reload_board();
        });
    });
}

async fn fetch_manifest(url: &Url) -> Result<Manifest, String> {
    let response = DesktopEnv::http()
        .get(url.as_str())
        .send()
        .await
        .map_err(|e| trf("Couldn't connect to the addon: {}", &[&e]))?;
    if !response.status().is_success() {
        return Err(trf(
            "The addon responded with an error ({}). Check the URL.",
            &[&response.status()],
        ));
    }
    let text = response
        .text()
        .await
        .map_err(|e| trf("Couldn't read the manifest: {}", &[&e]))?;
    serde_json::from_str::<Manifest>(&text)
        .map_err(|_| tr("The URL doesn't return a valid addon manifest.").to_string())
}

/// Desinstala un addon, habilitado o no (los protegidos no).
fn uninstall(url: &str) {
    let addon = find(url);
    if addon.as_ref().is_some_and(|a| a.flags.protected) {
        return;
    }
    let forgotten = edit(|saved| {
        let disabled = saved.disabled(url).cloned();
        saved.order.retain(|u| u != url);
        saved.disabled.retain(|a| a.transport_url.as_str() != url);
        disabled
    });
    let Some(disabled) = forgotten else { return };
    if let Some(addon) = &addon {
        bridge::dispatch(ctx(ActionCtx::UninstallAddon(addon.clone())));
        bridge::reload_board();
    }
    if let Some(addon) = addon.or(disabled) {
        set_status(&trf("Uninstalled {}.", &[&addon.manifest.name]), false);
    }
    bridge::schedule_refresh();
}

/// Deshabilita un addon sin perder su URL ni su lugar, o lo vuelve a habilitar.
fn set_enabled(url: &str, on: bool) {
    if on {
        // Se olvida recién al deshabilitar otro: si la app se cierra en el medio, sigue en la lista.
        let addon = STORE.with(|s| s.borrow().saved.disabled(url).cloned());
        let Some(addon) = addon else { return };
        bridge::dispatch(ctx(ActionCtx::InstallAddon(addon)));
    } else {
        let Some(addon) = find(url).filter(|a| !a.flags.protected) else {
            return;
        };
        let installed = installed();
        if edit(|saved| saved.disable(&installed, addon.clone())).is_none() {
            return;
        }
        bridge::dispatch(ctx(ActionCtx::UninstallAddon(addon)));
    }
    set_status("", false);
    bridge::reload_board();
    bridge::schedule_refresh();
}

/// Abre una página en el navegador. Solo `http` y `https`: la dirección puede venir de un addon.
pub(crate) fn open_in_browser(url: &str) -> std::io::Result<()> {
    let url = web_url(url).ok_or(std::io::ErrorKind::InvalidInput)?;
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(target_os = "windows")]
    let mut command = {
        // No `cmd /C start`: con un `&` en la dirección, cmd ejecuta lo que sigue como comando.
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(url.as_str()).spawn().map(|_| ())
}

/// La dirección ya normalizada (sin espacios ni comillas sueltas), si es de una página web.
fn web_url(url: &str) -> Option<reqwest::Url> {
    reqwest::Url::parse(url)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_opens_web_pages() {
        let url = web_url("https://addon.example/a b/configure?x=1&calc").unwrap();
        assert_eq!(
            url.as_str(),
            "https://addon.example/a%20b/configure?x=1&calc"
        );
        for bad in [
            "file:///etc/passwd",
            "-a Calculator",
            "ms-settings:",
            "calc.exe",
        ] {
            assert!(web_url(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn normalizes_urls() {
        let ok = |s: &str| normalize_manifest_url(s).unwrap().to_string();
        assert_eq!(
            ok("stremio://torrentio.strem.fun/manifest.json"),
            "https://torrentio.strem.fun/manifest.json"
        );
        assert_eq!(
            ok("https://example.com/config=abc/"),
            "https://example.com/config=abc/manifest.json"
        );
        assert_eq!(ok(" example.com "), "https://example.com/manifest.json");
        assert!(normalize_manifest_url("").is_err());
        assert!(normalize_manifest_url("ftp://example.com/manifest.json").is_err());
    }

    #[test]
    fn configure_urls() {
        assert_eq!(
            configure_url("https://example.com/a/manifest.json").as_deref(),
            Some("https://example.com/a/configure")
        );
        assert_eq!(configure_url("https://example.com/a"), None);
    }

    fn addon(host: &str, protected: bool) -> Descriptor {
        serde_json::from_value(serde_json::json!({
            "manifest": {
                "id": host, "version": "1.0.0", "name": host,
                "resources": [], "types": ["movie"], "catalogs": []
            },
            "transportUrl": url(host),
            "flags": { "official": protected, "protected": protected }
        }))
        .unwrap()
    }

    fn url(host: &str) -> String {
        format!("https://{host}.example/manifest.json")
    }

    fn names(saved: &Saved, installed: &[Descriptor]) -> Vec<String> {
        let list = saved.list(installed);
        let name = |(a, on): &(&Descriptor, bool)| format!("{}{}", a.manifest.id, u8::from(*on));
        list.iter().map(name).collect()
    }

    #[test]
    fn a_disabled_addon_keeps_its_place() {
        let mut installed = vec![addon("core", true), addon("a", false), addon("b", false)];
        let mut saved = Saved::default();
        let a = installed.remove(1);
        installed.insert(1, a.clone());
        saved.disable(&installed, a.clone());
        installed.remove(1);
        assert_eq!(names(&saved, &installed), ["core1", "a0", "b1"]);
        // Se guarda entero y se lee igual (el mismo archivo que en la TV).
        let json = serde_json::to_string(&saved).unwrap();
        saved = serde_json::from_str(&json).unwrap();
        assert_eq!(saved.disabled(&url("a")), Some(&a));
        // Al volver, el core lo pone al final: se sigue mostrando en su lugar.
        installed.push(a);
        assert_eq!(names(&saved, &installed), ["core1", "a1", "b1"]);
        assert_eq!(saved.rank(&url("nuevo")), usize::MAX);
    }

    #[test]
    fn moves_between_the_users_addons() {
        let installed = vec![addon("a", false), addon("core", true), addon("b", false)];
        let mut saved = Saved::default();
        assert!(!saved.shift(&installed, &url("a"), -1));
        assert!(saved.shift(&installed, &url("a"), 1));
        assert_eq!(names(&saved, &installed), ["b1", "core1", "a1"]);
        assert!(!saved.shift(&installed, &url("a"), 1));
        assert!(!saved.shift(&installed, &url("core"), 1));
        let rows = build_rows(&saved.list(&installed));
        let moves: Vec<_> = rows.iter().map(|r| (r.can_up, r.can_down)).collect();
        assert_eq!(moves, [(false, true), (false, false), (true, false)]);
    }
}

//! Gestión de addons: instalar desde la URL del manifest, ordenar, desinstalar y configurar.
//!
//! Todo se guarda en el perfil local de stremio-core (no hay cuenta ni sincronización).

use rustream_env::stremio_core::runtime::msg::{Action, ActionCtx};
use rustream_env::stremio_core::runtime::RuntimeAction;
use rustream_env::stremio_core::types::addon::{Descriptor, Manifest};
use rustream_env::DesktopEnv;
use slint::{ComponentHandle, SharedString};
use url::Url;

use crate::bridge::{self, with};
use crate::i18n::{tr, trf};
use crate::{AddonInfo, AppWindow};

/// Conecta los callbacks de la pantalla de addons.
pub fn connect(app: &AppWindow) {
    app.on_install_addon(install);
    app.on_uninstall_addon(|url| {
        if let Some(addon) = find(&url) {
            if !addon.flags.protected {
                bridge::dispatch(ctx(ActionCtx::UninstallAddon(addon.clone())));
                set_status(&trf("Uninstalled {}.", &[&addon.manifest.name]), false);
                bridge::reload_board();
            }
        }
    });
    app.on_move_addon(|url, delta| move_addon(&url, delta));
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

/// Convierte la lista de addons del perfil en filas para la interfaz.
pub fn rows(addons: &[Descriptor]) -> Vec<AddonInfo> {
    let user: Vec<&str> = addons
        .iter()
        .filter(|a| !a.flags.protected)
        .map(|a| a.transport_url.as_str())
        .collect();
    addons
        .iter()
        .map(|a| {
            let position = user.iter().position(|u| *u == a.transport_url.as_str());
            AddonInfo {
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
            let updated = find(url.as_str()).is_some();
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

/// Mueve un addon del usuario una posición. stremio-core no tiene una acción para ordenar, así
/// que se desinstalan los addons del usuario y se vuelven a instalar en el orden nuevo. Los del
/// sistema (protegidos) no se tocan.
fn move_addon(url: &str, delta: i32) {
    let user: Vec<Descriptor> = installed()
        .into_iter()
        .filter(|a| !a.flags.protected)
        .collect();
    let Some(from) = user.iter().position(|a| a.transport_url.as_str() == url) else {
        return;
    };
    let to = from as i64 + i64::from(delta);
    if to < 0 || to as usize >= user.len() {
        return;
    }
    let mut reordered = user.clone();
    reordered.swap(from, to as usize);
    for addon in &user {
        bridge::dispatch(ctx(ActionCtx::UninstallAddon(addon.clone())));
    }
    for addon in reordered {
        bridge::dispatch(ctx(ActionCtx::InstallAddon(addon)));
    }
    // Al quitarlos y volver a ponerlos, Inicio pierde sus catálogos: hay que pedirlos.
    bridge::reload_board();
    set_status("", false);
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
}

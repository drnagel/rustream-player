//! Actualizaciones: busca en GitHub si hay una versión nueva y la instala.
//!
//! - La búsqueda se hace un rato después de abrir la app (`CHECK_DELAY`) y en otro hilo, así
//!   no retrasa el inicio. Se puede desactivar en Ajustes y repetir a mano en "Acerca de".
//! - Instalar baja el paquete de esta plataforma, verifica su SHA-256 (si GitHub lo informa) y:
//!   - macOS: reemplaza el `.app` con el del `.dmg` y vuelve a abrir la app;
//!   - Windows (instalado): ejecuta el instalador en silencio, que vuelve a abrir la app;
//!   - Linux (AppImage): reemplaza el archivo `.AppImage` y vuelve a abrir la app.
//!
//!   En los demás casos (versión portable, `cargo run`) abre la página del release.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use sha2::{Digest, Sha256};
use slint::ComponentHandle;

use crate::i18n::{tr, trf};
use crate::settings::Settings;
use crate::AppWindow;

const LATEST_URL: &str = "https://api.github.com/repos/drnagel/rustream-player/releases/latest";
const RELEASES_PAGE: &str = "https://github.com/drnagel/rustream-player/releases/latest";
/// Espera desde que se abre la ventana hasta buscar actualizaciones.
const CHECK_DELAY: Duration = Duration::from_secs(15);

/// Estado que muestra la interfaz (`update-state`).
const CHECKING: i32 = 1;
const AVAILABLE: i32 = 2;
const DOWNLOADING: i32 = 3;
const UP_TO_DATE: i32 = 4;
const FAILED: i32 = 5;

#[derive(Clone, Debug)]
struct Release {
    version: semver::Version,
    page: String,
    asset: Option<Asset>,
}

#[derive(Clone, Debug)]
struct Asset {
    name: String,
    url: String,
    size: u64,
    /// SHA-256 en hexadecimal, si GitHub lo informa (campo `digest`).
    sha256: Option<String>,
}

thread_local! {
    static FOUND: std::cell::RefCell<Option<Release>> = const { std::cell::RefCell::new(None) };
}

/// Conecta los botones y agenda la búsqueda automática.
pub fn install(app: &AppWindow, settings: Rc<std::cell::RefCell<Settings>>) -> slint::Timer {
    app.set_check_updates(settings.borrow().check_updates);
    app.on_set_check_updates({
        let weak = app.as_weak();
        let settings = settings.clone();
        move |on| {
            let mut settings = settings.borrow_mut();
            settings.check_updates = on;
            let _ = settings.save();
            if let Some(app) = weak.upgrade() {
                app.set_check_updates(on);
            }
        }
    });
    app.on_check_for_updates({
        let weak = app.as_weak();
        move || check(weak.clone(), true)
    });
    app.on_install_update({
        let weak = app.as_weak();
        move || install_found(weak.clone())
    });
    app.on_open_release_page(|| {
        let page = FOUND
            .with(|f| f.borrow().as_ref().map(|r| r.page.clone()))
            .unwrap_or_else(|| RELEASES_PAGE.to_string());
        let _ = crate::addons::open_in_browser(&page);
    });
    app.on_dismiss_update({
        let weak = app.as_weak();
        move || {
            if let Some(app) = weak.upgrade() {
                app.set_update_banner(false);
            }
        }
    });

    // Lo que quedó de una actualización anterior (el paquete bajado y su punto de montaje).
    std::thread::spawn(|| {
        let _ = std::fs::remove_dir_all(updates_dir());
    });

    let timer = slint::Timer::default();
    if settings.borrow().check_updates && std::env::var_os("RUSTREAM_NO_UPDATES").is_none() {
        let weak = app.as_weak();
        // Para probar: RUSTREAM_UPDATE_DELAY=segundos cambia la espera.
        let delay = std::env::var("RUSTREAM_UPDATE_DELAY")
            .ok()
            .and_then(|s| s.parse().ok())
            .map_or(CHECK_DELAY, Duration::from_secs);
        timer.start(slint::TimerMode::SingleShot, delay, move || {
            check(weak.clone(), false)
        });
    }
    timer
}

fn set_state(weak: &slint::Weak<AppWindow>, state: i32, message: String) {
    let weak = weak.clone();
    let _ = weak.upgrade_in_event_loop(move |app| {
        app.set_update_state(state);
        app.set_update_message(message.into());
    });
}

/// Busca la última versión en otro hilo. `manual`: lo pidió el usuario (se informa también si
/// no hay nada nuevo o si falla).
fn check(weak: slint::Weak<AppWindow>, manual: bool) {
    if manual {
        set_state(&weak, CHECKING, tr("Checking for updates…").into());
    }
    std::thread::spawn(move || {
        let result = latest_release();
        let _ = weak.clone().upgrade_in_event_loop(move |app| match result {
            Ok(release) => {
                let current = current_version();
                if release.version > current {
                    let version = release.version.to_string();
                    let can_install = release.asset.is_some() && install_method().is_some();
                    app.set_update_version(version.as_str().into());
                    app.set_update_can_install(can_install);
                    app.set_update_state(AVAILABLE);
                    app.set_update_message(
                        trf(
                            "A new version is available: {} (you have {}).",
                            &[&version, &current],
                        )
                        .into(),
                    );
                    app.set_update_banner(true);
                    FOUND.with(|f| *f.borrow_mut() = Some(release));
                } else if manual {
                    app.set_update_state(UP_TO_DATE);
                    app.set_update_message(
                        trf("You have the latest version ({}).", &[&current]).into(),
                    );
                }
            }
            Err(error) => {
                eprintln!("[updates] {error}");
                if manual {
                    app.set_update_state(FAILED);
                    app.set_update_message(trf("Couldn't check for updates: {}", &[&error]).into());
                }
            }
        });
    });
}

fn current_version() -> semver::Version {
    semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("versión del Cargo.toml")
}

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(concat!("RustreamPlayer/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())
}

fn latest_release() -> Result<Release, String> {
    // Para probar: RUSTREAM_UPDATE_URL apunta a otro JSON con el formato de la API de GitHub.
    let url = std::env::var("RUSTREAM_UPDATE_URL").unwrap_or_else(|_| LATEST_URL.to_string());
    let response = client()?
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(20))
        .send()
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(trf("GitHub responded {}", &[&response.status()]));
    }
    let json: serde_json::Value = response.json().map_err(|e| e.to_string())?;
    parse_release(&json, &asset_suffix())
}

fn parse_release(json: &serde_json::Value, suffix: &str) -> Result<Release, String> {
    let tag = json["tag_name"].as_str().ok_or("the release has no tag")?;
    let version = semver::Version::parse(tag.trim_start_matches('v'))
        .map_err(|_| trf("unknown version: {}", &[&tag]))?;
    let page = json["html_url"]
        .as_str()
        .unwrap_or(RELEASES_PAGE)
        .to_string();
    let asset = json["assets"].as_array().and_then(|assets| {
        assets.iter().find_map(|a| {
            let name = a["name"].as_str()?;
            if !name.ends_with(suffix) {
                return None;
            }
            Some(Asset {
                name: name.to_string(),
                url: a["browser_download_url"].as_str()?.to_string(),
                size: a["size"].as_u64().unwrap_or(0),
                sha256: a["digest"]
                    .as_str()
                    .and_then(|d| d.strip_prefix("sha256:"))
                    .map(str::to_lowercase),
            })
        })
    });
    Ok(Release {
        version,
        page,
        asset,
    })
}

/// Final del nombre del paquete de esta plataforma en los releases.
fn asset_suffix() -> String {
    if cfg!(target_os = "macos") {
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x86_64"
        };
        format!("-macos-{arch}.dmg")
    } else if cfg!(target_os = "windows") {
        "-windows-x64-setup.exe".into()
    } else {
        let arch = if cfg!(target_arch = "aarch64") {
            "aarch64"
        } else {
            "x86_64"
        };
        format!("-linux-{arch}.AppImage")
    }
}

/// Cómo se puede instalar en esta copia de la app, o `None` si hay que hacerlo a mano.
enum Method {
    /// Reemplazar este `.app`.
    MacBundle(PathBuf),
    /// Ejecutar el instalador (hay un desinstalador de Inno Setup junto al .exe).
    WindowsInstaller,
    /// Reemplazar este `.AppImage`.
    AppImage(PathBuf),
}

fn install_method() -> Option<Method> {
    let exe = std::env::current_exe().ok()?;
    if cfg!(target_os = "macos") {
        // .../Rustream Player.app/Contents/MacOS/rustream-player
        let bundle = exe.ancestors().nth(3)?;
        return (bundle.extension()? == "app").then(|| Method::MacBundle(bundle.to_path_buf()));
    }
    if cfg!(target_os = "windows") {
        return exe
            .parent()?
            .join("unins000.exe")
            .exists()
            .then_some(Method::WindowsInstaller);
    }
    std::env::var_os("APPIMAGE").map(|p| Method::AppImage(PathBuf::from(p)))
}

fn install_found(weak: slint::Weak<AppWindow>) {
    let Some(release) = FOUND.with(|f| f.borrow().clone()) else {
        return;
    };
    let (Some(asset), Some(method)) = (release.asset.clone(), install_method()) else {
        let _ = crate::addons::open_in_browser(&release.page);
        return;
    };
    set_state(&weak, DOWNLOADING, trf("Downloading {}…", &[&asset.name]));
    std::thread::spawn(move || {
        let result = download(&asset, &weak).and_then(|file| apply(&method, &file));
        match result {
            Ok(relaunch) => {
                set_state(
                    &weak,
                    DOWNLOADING,
                    tr("Done. Rustream will close and open again…").into(),
                );
                std::thread::sleep(Duration::from_millis(800));
                relaunch_after_exit(relaunch);
                let _ = slint::invoke_from_event_loop(|| {
                    let _ = slint::quit_event_loop();
                });
            }
            Err(error) => {
                eprintln!("[updates] {error}");
                set_state(&weak, FAILED, trf("Couldn't update: {}", &[&error]));
            }
        }
    });
}

/// Baja el paquete a la caché, mostrando el avance, y verifica el SHA-256.
fn download(asset: &Asset, weak: &slint::Weak<AppWindow>) -> Result<PathBuf, String> {
    let dir = updates_dir();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(&asset.name);
    let mut response = client()?
        .get(&asset.url)
        .send()
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(trf("the download responded {}", &[&response.status()]));
    }
    let total = response.content_length().unwrap_or(asset.size).max(1);
    let mut file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    let (mut done, mut last_percent) = (0u64, u64::MAX);
    loop {
        let n = response.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        hasher.update(&buffer[..n]);
        done += n as u64;
        let percent = done * 100 / total;
        if percent != last_percent {
            last_percent = percent;
            set_state(
                weak,
                DOWNLOADING,
                trf("Downloading the update… {}%", &[&percent.min(100)]),
            );
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    if let Some(expected) = &asset.sha256 {
        let actual: String = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if &actual != expected {
            let _ = std::fs::remove_file(&path);
            return Err(tr("the downloaded file doesn't match the release (SHA-256)").into());
        }
    }
    Ok(path)
}

fn updates_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("Rustream")
        .join("updates")
}

/// Lo que hay que ejecutar cuando esta instancia termine.
struct Relaunch {
    program: PathBuf,
    args: Vec<String>,
}

fn apply(method: &Method, file: &Path) -> Result<Relaunch, String> {
    match method {
        Method::MacBundle(bundle) => replace_mac_bundle(bundle, file),
        Method::WindowsInstaller => Ok(Relaunch {
            program: file.to_path_buf(),
            args: [
                "/SILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/CLOSEAPPLICATIONS",
                "/relaunch=1",
            ]
            .map(String::from)
            .to_vec(),
        }),
        Method::AppImage(current) => {
            let staged = current.with_extension("AppImage.new");
            std::fs::copy(file, &staged).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))
                    .map_err(|e| e.to_string())?;
            }
            std::fs::rename(&staged, current).map_err(|e| e.to_string())?;
            Ok(Relaunch {
                program: current.clone(),
                args: Vec::new(),
            })
        }
    }
}

/// Monta el `.dmg`, copia el `.app` nuevo al lado del actual y los intercambia.
fn replace_mac_bundle(bundle: &Path, dmg: &Path) -> Result<Relaunch, String> {
    let run = |program: &str, args: &[&std::ffi::OsStr]| -> Result<(), String> {
        let output = std::process::Command::new(program)
            .args(args)
            .output()
            .map_err(|e| format!("{program}: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "{program}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    };
    let mount = dmg.with_extension("mount");
    std::fs::create_dir_all(&mount).map_err(|e| e.to_string())?;
    // `diskutil image` reemplaza a `hdiutil` (obsoleto desde macOS 26). En macOS 15 existe pero
    // con otras opciones, así que si falla se usa hdiutil.
    let attached = run(
        "diskutil",
        &[
            "image".as_ref(),
            "attach".as_ref(),
            "--readOnly".as_ref(),
            "--nobrowse".as_ref(),
            "--mountPoint".as_ref(),
            mount.as_os_str(),
            dmg.as_os_str(),
        ],
    );
    if attached.is_err() {
        run(
            "hdiutil",
            &[
                "attach".as_ref(),
                "-nobrowse".as_ref(),
                "-readonly".as_ref(),
                "-mountpoint".as_ref(),
                mount.as_os_str(),
                dmg.as_os_str(),
            ],
        )?;
    }
    let result = (|| {
        let new_app = std::fs::read_dir(&mount)
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "app"))
            .ok_or(tr("the .dmg has no app"))?;
        let parent = bundle.parent().ok_or(tr("unknown app folder"))?;
        let staged = parent.join(".Rustream Player.app.new");
        let old = parent.join(".Rustream Player.app.old");
        let _ = std::fs::remove_dir_all(&staged);
        let _ = std::fs::remove_dir_all(&old);
        // ditto conserva enlaces, permisos y la firma.
        run("ditto", &[new_app.as_os_str(), staged.as_os_str()])
            .map_err(|e| trf("{} (is the app folder read-only?)", &[&e]))?;
        std::fs::rename(bundle, &old).map_err(|e| e.to_string())?;
        if let Err(e) = std::fs::rename(&staged, bundle) {
            let _ = std::fs::rename(&old, bundle);
            return Err(e.to_string());
        }
        let _ = std::fs::remove_dir_all(&old);
        Ok(open_bundle(bundle))
    })();
    let _ = run("diskutil", &["eject".as_ref(), mount.as_os_str()]);
    result
}

/// Vuelve a abrir esta misma copia de la app cuando termine (por ejemplo, para restaurar una
/// copia de seguridad).
pub fn restart_after_exit() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    relaunch_after_exit(match install_method() {
        Some(Method::MacBundle(bundle)) => open_bundle(&bundle),
        Some(Method::AppImage(path)) => Relaunch {
            program: path,
            args: vec![],
        },
        _ => Relaunch {
            program: exe,
            args: vec![],
        },
    });
}

/// Abre el `.app` con Launch Services.
fn open_bundle(bundle: &Path) -> Relaunch {
    let mut args = vec!["-n".to_string()];
    // Con un perfil de prueba, la app tiene que abrir el mismo perfil.
    if let Some(dir) = std::env::var_os("RUSTREAM_DATA_DIR") {
        args.push("--env".into());
        args.push(format!("RUSTREAM_DATA_DIR={}", dir.to_string_lossy()));
    }
    args.push(bundle.to_string_lossy().into_owned());
    Relaunch {
        program: "open".into(),
        args,
    }
}

/// Deja corriendo un proceso que espera a que esta instancia termine (la app es de instancia
/// única) y después ejecuta `relaunch`.
fn relaunch_after_exit(relaunch: Relaunch) {
    let pid = std::process::id();
    #[cfg(unix)]
    {
        let mut command = format!("while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; exec");
        for part in
            std::iter::once(relaunch.program.to_string_lossy().into_owned()).chain(relaunch.args)
        {
            command.push(' ');
            command.push_str(&shell_quote(&part));
        }
        let _ = std::process::Command::new("/bin/sh")
            .args(["-c", &command])
            .spawn();
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let args = relaunch
            .args
            .iter()
            .map(|a| format!("'{}'", a.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join(",");
        // `-ArgumentList` no acepta una lista vacía.
        let args = if args.is_empty() {
            args
        } else {
            format!(" -ArgumentList {args}")
        };
        let script = format!(
            "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; Start-Process -FilePath '{}'{args}",
            relaunch.program.to_string_lossy().replace('\'', "''")
        );
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

#[cfg(unix)]
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_release() {
        let json = serde_json::json!({
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/drnagel/rustream-player/releases/tag/v0.2.0",
            "assets": [
                {"name": "Rustream-Player-0.2.0-macos-arm64.dmg", "browser_download_url": "https://x/a.dmg", "size": 10, "digest": "sha256:ABC"},
                {"name": "Rustream-Player-0.2.0-windows-x64-setup.exe", "browser_download_url": "https://x/b.exe", "size": 20}
            ]
        });
        let release = parse_release(&json, "-macos-arm64.dmg").unwrap();
        assert_eq!(release.version, semver::Version::new(0, 2, 0));
        let asset = release.asset.unwrap();
        assert_eq!(asset.url, "https://x/a.dmg");
        assert_eq!(asset.sha256.as_deref(), Some("abc"));
        let release = parse_release(&json, "-windows-x64-setup.exe").unwrap();
        assert_eq!(release.asset.unwrap().sha256, None);
        assert!(parse_release(&json, "-linux-x86_64.AppImage")
            .unwrap()
            .asset
            .is_none());
    }

    #[cfg(unix)]
    #[test]
    fn quotes_for_shell() {
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
    }
}

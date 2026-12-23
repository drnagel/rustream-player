//! Enlaces de instalación de addons (`stremio://…/manifest.json` y `rustream://…`).
//!
//! - Registro opcional de Rustream como programa para `stremio://` (Windows: registro; Linux:
//!   `xdg-mime`; macOS: Launch Services, solo con la app empaquetada). Al desactivarlo se
//!   restaura el programa anterior.
//! - Instancia única: si Rustream ya está abierto, la nueva instancia le pasa el enlace por un
//!   socket local (`127.0.0.1`) y se cierra.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

/// Puerto local para pasar enlaces a la instancia abierta (11570 es el servidor de torrents; no se usan los puertos de Stremio).
const INSTANCE_PORT: u16 = 11471;
const SCHEMES: [&str; 2] = ["stremio://", "rustream://"];

/// El enlace de addon recibido como argumento, si hay uno.
pub fn from_args(args: impl IntoIterator<Item = String>) -> Option<String> {
    args.into_iter().find(|a| is_addon_link(a))
}

pub fn is_addon_link(text: &str) -> bool {
    SCHEMES.iter().any(|s| text.starts_with(s))
}

/// Convierte el enlace en la URL HTTPS del manifest.
pub fn to_manifest_url(link: &str) -> String {
    for scheme in SCHEMES {
        if let Some(rest) = link.strip_prefix(scheme) {
            return format!("https://{rest}");
        }
    }
    link.to_string()
}

/// Lo que contesta la instancia abierta cuando usa los mismos datos y se muestra ella.
const SHOWN: &str = "shown";

/// El resultado de [`claim`].
pub enum Instance {
    /// Es la primera: con esto se escuchan los pedidos de las que se abran después.
    First(TcpListener),
    /// Hay otra con otros datos (un perfil de prueba), u otro programa usa el puerto.
    Other,
    /// Ya hay una abierta con estos datos y se puso al frente: esta tiene que terminar.
    AlreadyRunning,
}

fn address() -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, INSTANCE_PORT))
}

/// Si ya hay un Rustream abierto, le pasa el enlace. Devuelve `true` si lo recibió.
pub fn forward_to_running(link: &str) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&address(), Duration::from_millis(300)) else {
        return false;
    };
    writeln!(stream, "{link}").is_ok()
}

/// Reserva el puerto de la instancia única. Dos copias con los mismos datos se pisarían la
/// biblioteca y los ajustes, y la segunda se quedaría sin torrents.
pub fn claim(data_dir: &Path) -> Instance {
    claim_at(address(), data_dir)
}

fn claim_at(address: SocketAddr, data_dir: &Path) -> Instance {
    match TcpListener::bind(address) {
        Ok(listener) => Instance::First(listener),
        Err(_) if ask_to_show(address, data_dir) => Instance::AlreadyRunning,
        Err(_) => Instance::Other,
    }
}

fn ask_to_show(address: SocketAddr, data_dir: &Path) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&address, Duration::from_millis(300)) else {
        return false;
    };
    // La otra puede estar todavía abriendo.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    if writeln!(stream, "{}", show_request(data_dir)).is_err() {
        return false;
    }
    let mut answer = String::new();
    BufReader::new(stream)
        .take(64)
        .read_line(&mut answer)
        .is_ok()
        && answer.trim() == SHOWN
}

/// El pedido de mostrar la ventana: lleva la carpeta de datos, para no confundir perfiles.
fn show_request(data_dir: &Path) -> String {
    let dir = data_dir
        .canonicalize()
        .unwrap_or_else(|_| data_dir.to_path_buf());
    format!("show {:?}", dir)
}

/// Escucha los enlaces y los pedidos de mostrar la ventana que mandan otras instancias.
pub fn listen(
    listener: TcpListener,
    data_dir: &Path,
    on_link: impl Fn(String) + Send + 'static,
    on_show: impl Fn() + Send + 'static,
) {
    let show = show_request(data_dir);
    std::thread::Builder::new()
        .name("rustream-links".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut line = String::new();
                let mut reader = BufReader::new(&stream).take(8192);
                if reader.read_line(&mut line).is_ok() {
                    let line = line.trim();
                    if is_addon_link(line) {
                        on_link(line.to_string());
                    } else if line == show {
                        on_show();
                        let _ = writeln!(&stream, "{SHOWN}");
                    }
                }
            }
        })
        .ok();
}

/// Si en este sistema se puede registrar el esquema `stremio://` desde la app.
pub fn can_register() -> bool {
    #[cfg(target_os = "macos")]
    return crate::macos::can_register();
    #[cfg(not(target_os = "macos"))]
    true
}

/// Registra Rustream para `stremio://`. Devuelve el programa que lo tenía antes (para restaurarlo).
pub fn register_stremio() -> Result<Option<String>, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    platform::register(&exe.to_string_lossy())
}

/// Quita el registro y, si había uno, vuelve a poner el programa anterior.
pub fn unregister_stremio(previous: Option<&str>) -> Result<(), String> {
    platform::unregister(previous)
}

#[cfg(target_os = "windows")]
mod platform {
    use std::process::Command;

    const KEY: &str = r"HKCU\Software\Classes\stremio";

    fn reg(args: &[&str]) -> Result<String, String> {
        let output = Command::new("reg")
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
        }
    }

    fn current_command() -> Option<String> {
        let output = reg(&["query", &format!(r"{KEY}\shell\open\command"), "/ve"]).ok()?;
        output
            .lines()
            .find_map(|line| line.split_once("REG_SZ").map(|(_, v)| v.trim().to_string()))
    }

    fn set_command(command: &str) -> Result<(), String> {
        reg(&["add", KEY, "/ve", "/d", "URL:Stremio Protocol", "/f"])?;
        reg(&["add", KEY, "/v", "URL Protocol", "/d", "", "/f"])?;
        reg(&[
            "add",
            &format!(r"{KEY}\shell\open\command"),
            "/ve",
            "/d",
            command,
            "/f",
        ])?;
        Ok(())
    }

    pub fn register(exe: &str) -> Result<Option<String>, String> {
        let command = format!("\"{exe}\" \"%1\"");
        let previous = current_command().filter(|c| *c != command);
        set_command(&command)?;
        Ok(previous)
    }

    pub fn unregister(previous: Option<&str>) -> Result<(), String> {
        match previous {
            Some(command) => set_command(command),
            None => reg(&["delete", KEY, "/f"]).map(|_| ()),
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use std::path::PathBuf;
    use std::process::Command;

    const DESKTOP_FILE: &str = "rustream-player-stremio.desktop";
    const MIME: &str = "x-scheme-handler/stremio";

    fn applications_dir() -> Result<PathBuf, String> {
        dirs::data_dir()
            .map(|d| d.join("applications"))
            .ok_or_else(|| crate::i18n::tr("couldn't find the applications folder").to_string())
    }

    fn xdg_mime(args: &[&str]) -> Result<String, String> {
        let output = Command::new("xdg-mime")
            .args(args)
            .output()
            .map_err(|e| crate::i18n::trf("couldn't run xdg-mime: {}", &[&e]))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
        }
    }

    pub fn register(exe: &str) -> Result<Option<String>, String> {
        let dir = applications_dir()?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Rustream Player\nExec=\"{exe}\" %u\n\
             NoDisplay=true\nMimeType={MIME};\n"
        );
        std::fs::write(dir.join(DESKTOP_FILE), entry).map_err(|e| e.to_string())?;
        let previous = xdg_mime(&["query", "default", MIME])
            .ok()
            .filter(|p| !p.is_empty() && p != DESKTOP_FILE);
        xdg_mime(&["default", DESKTOP_FILE, MIME])?;
        Ok(previous)
    }

    pub fn unregister(previous: Option<&str>) -> Result<(), String> {
        if let Some(previous) = previous {
            xdg_mime(&["default", previous, MIME])?;
        }
        let path = applications_dir()?.join(DESKTOP_FILE);
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    pub fn register(_exe: &str) -> Result<Option<String>, String> {
        crate::macos::register_stremio()
    }

    pub fn unregister(previous: Option<&str>) -> Result<(), String> {
        crate::macos::unregister_stremio(previous)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_links() {
        assert_eq!(
            to_manifest_url("stremio://torrentio.strem.fun/manifest.json"),
            "https://torrentio.strem.fun/manifest.json"
        );
        assert_eq!(
            to_manifest_url("rustream://example.com/a/manifest.json"),
            "https://example.com/a/manifest.json"
        );
        assert_eq!(
            from_args(["rustream-player".into(), "stremio://x/manifest.json".into()]),
            Some("stremio://x/manifest.json".into())
        );
        assert_eq!(from_args(["rustream-player".into()]), None);
    }

    #[test]
    fn a_second_copy_shows_the_first() {
        let dir = std::env::temp_dir();
        // Un puerto libre, para no chocar con una copia abierta de verdad.
        let Instance::First(listener) = claim_at((Ipv4Addr::LOCALHOST, 0).into(), &dir) else {
            panic!("no se pudo reservar un puerto");
        };
        let address = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let shown = tx.clone();
        listen(
            listener,
            &dir,
            move |link| tx.send(link).unwrap(),
            move || shown.send("show".into()).unwrap(),
        );
        assert!(matches!(claim_at(address, &dir), Instance::AlreadyRunning));
        assert_eq!(rx.recv().unwrap(), "show");
        // Con otros datos (un perfil de prueba) se pueden tener las dos abiertas.
        let other = dir.join("otro-perfil");
        assert!(matches!(claim_at(address, &other), Instance::Other));
        assert!(rx.try_recv().is_err());
    }
}

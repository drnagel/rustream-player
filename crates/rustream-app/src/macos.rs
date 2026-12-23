//! Integración con macOS que winit no expone.
//!
//! - Enlaces `rustream://` y `stremio://`: macOS no los pasa como argumento, sino con el evento
//!   de Apple "abrir URL" (`kInternetEventClass` / `kAEGetURL`), tanto si la app ya está abierta
//!   como si la abre el enlace.
//! - Programa por defecto para `stremio://`, con Launch Services (solo con la app empaquetada:
//!   el esquema tiene que estar declarado en el `Info.plist`).
//! - `PATH`: una app abierta desde el Finder no hereda el `PATH` de la terminal, y mpv necesita
//!   encontrar `yt-dlp` (Homebrew) para los tráilers.

use std::ffi::c_void;
use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{define_class, msg_send, sel, AnyThread};
use objc2_foundation::{NSAppleEventDescriptor, NSBundle, NSNotificationCenter, NSString};

/// 'GURL': clase e identificador del evento "abrir URL".
const GET_URL: u32 = u32::from_be_bytes(*b"GURL");
/// '----': el parámetro principal del evento (la URL).
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

static ON_URL: OnceLock<Box<dyn Fn(String) + Send + Sync>> = OnceLock::new();

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "RustreamUrlHandler"]
    struct UrlHandler;

    unsafe impl NSObjectProtocol for UrlHandler {}

    impl UrlHandler {
        #[unsafe(method(handleGetURLEvent:withReplyEvent:))]
        fn handle_get_url(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            let param: Option<Retained<NSAppleEventDescriptor>> =
                unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
            let Some(url) = param.and_then(|p| p.stringValue()) else {
                return;
            };
            if let Some(on_url) = ON_URL.get() {
                on_url(url.to_string());
            }
        }

        /// AppKit instala sus propios manejadores al terminar de arrancar: se vuelve a
        /// registrar el nuestro justo antes de que lleguen los eventos.
        #[unsafe(method(applicationWillFinishLaunching:))]
        fn will_finish_launching(&self, _notification: &AnyObject) {
            self.register();
        }
    }
);

impl UrlHandler {
    fn new() -> Retained<Self> {
        unsafe { msg_send![Self::alloc(), init] }
    }

    fn register(&self) {
        unsafe {
            let manager: Retained<AnyObject> =
                msg_send![objc2::class!(NSAppleEventManager), sharedAppleEventManager];
            let () = msg_send![
                &*manager,
                setEventHandler: self,
                andSelector: sel!(handleGetURLEvent:withReplyEvent:),
                forEventClass: GET_URL,
                andEventID: GET_URL
            ];
        }
    }
}

/// Recibe los enlaces que abre macOS. Hay que llamarla antes de arrancar el bucle de eventos.
pub fn listen_urls(on_url: impl Fn(String) + Send + Sync + 'static) {
    if ON_URL.set(Box::new(on_url)).is_err() {
        return;
    }
    let handler = UrlHandler::new();
    handler.register();
    unsafe {
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &handler,
            sel!(applicationWillFinishLaunching:),
            Some(&NSString::from_str(
                "NSApplicationWillFinishLaunchingNotification",
            )),
            None,
        );
    }
    // Ni el administrador de eventos ni el centro de notificaciones retienen al manejador.
    std::mem::forget(handler);
}

/// El identificador de la app, si corre empaquetada (`.app`).
fn bundle_id() -> Option<Retained<NSString>> {
    NSBundle::mainBundle().bundleIdentifier()
}

/// Si se puede elegir a Rustream como programa para `stremio://` (hace falta el `.app`).
pub fn can_register() -> bool {
    bundle_id().is_some()
}

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    // Obsoletas desde macOS 12 pero vigentes, y a diferencia de NSWorkspace son sincrónicas.
    fn LSSetDefaultHandlerForURLScheme(scheme: *const c_void, handler: *const c_void) -> i32;
    fn LSCopyDefaultHandlerForURLScheme(scheme: *const c_void) -> *mut c_void;
}

fn as_cf(string: &NSString) -> *const c_void {
    // NSString y CFString son intercambiables ("toll-free bridged").
    string as *const NSString as *const c_void
}

fn default_handler(scheme: &str) -> Option<String> {
    let scheme = NSString::from_str(scheme);
    let handler = unsafe { LSCopyDefaultHandlerForURLScheme(as_cf(&scheme)) };
    // La función devuelve una referencia propia (+1): Retained se encarga de liberarla.
    let handler = unsafe { Retained::from_raw(handler.cast::<NSString>()) }?;
    Some(handler.to_string())
}

fn set_default_handler(scheme: &str, bundle_id: &str) -> Result<(), String> {
    let scheme = NSString::from_str(scheme);
    let bundle_id = NSString::from_str(bundle_id);
    match unsafe { LSSetDefaultHandlerForURLScheme(as_cf(&scheme), as_cf(&bundle_id)) } {
        0 => Ok(()),
        status => Err(crate::i18n::trf(
            "Launch Services returned error {}",
            &[&status],
        )),
    }
}

/// Elige a Rustream para `stremio://`. Devuelve el identificador del programa anterior.
pub fn register_stremio() -> Result<Option<String>, String> {
    let own = bundle_id()
        .ok_or(crate::i18n::tr(
            "Rustream Player has to be opened from the packaged app (.app)",
        ))?
        .to_string();
    let previous = default_handler("stremio").filter(|p| !p.eq_ignore_ascii_case(&own));
    set_default_handler("stremio", &own)?;
    Ok(previous)
}

/// Devuelve `stremio://` al programa anterior, si había uno.
pub fn unregister_stremio(previous: Option<&str>) -> Result<(), String> {
    match previous {
        Some(previous) => set_default_handler("stremio", previous),
        None => Ok(()),
    }
}

/// Agrega las carpetas de Homebrew al `PATH` si faltan (para que mpv encuentre `yt-dlp`).
pub fn extend_path() {
    let current = std::env::var_os("PATH").unwrap_or_default();
    let mut paths: Vec<_> = std::env::split_paths(&current).collect();
    for dir in ["/opt/homebrew/bin", "/usr/local/bin"] {
        if !paths.iter().any(|p| p.as_os_str() == dir) {
            paths.push(dir.into());
        }
    }
    if let Ok(path) = std::env::join_paths(paths) {
        // Se hace al arrancar, antes de crear otros hilos.
        std::env::set_var("PATH", path);
    }
}

/// Si el desplazamiento "natural" está activado (el contenido sigue a los dedos): la rueda llega
/// al revés, y para el volumen hay que darla vuelta. macOS lo trae activado.
pub fn natural_scrolling() -> bool {
    use objc2_foundation::{NSString, NSUserDefaults};
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str("com.apple.swipescrolldirection");
    defaults.objectForKey(&key).is_none() || defaults.boolForKey(&key)
}

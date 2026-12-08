//! Le dice al linker dónde encontrar libmpv.
//!
//! - `MPV_LIB_DIR`: carpeta con libmpv (en Windows, con `mpv.lib`). Tiene prioridad.
//! - macOS: si no está definida, prueba las carpetas de Homebrew.
//! - Linux: libmpv se encuentra en las rutas del sistema (paquete `libmpv-dev`).

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-env-changed=MPV_LIB_DIR");
    if let Ok(dir) = std::env::var("MPV_LIB_DIR") {
        println!("cargo:rustc-link-search=native={dir}");
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        for dir in ["/opt/homebrew/lib", "/usr/local/lib"] {
            if Path::new(dir).join("libmpv.dylib").exists() {
                println!("cargo:rustc-link-search=native={dir}");
                break;
            }
        }
    }
}

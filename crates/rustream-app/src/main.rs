#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    println!(
        "Rustream Player {} (env {}, player {}, server {})",
        env!("CARGO_PKG_VERSION"),
        rustream_env::VERSION,
        rustream_player::VERSION,
        rustream_server::VERSION,
    );
    let app = AppWindow::new()?;
    // Solo para desarrollo: RUSTREAM_PAGE=1 abre el detalle, 2 el reproductor.
    if let Ok(page) = std::env::var("RUSTREAM_PAGE") {
        app.set_page(page.parse().unwrap_or(0));
    }
    app.run()
}

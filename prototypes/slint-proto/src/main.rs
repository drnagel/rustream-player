slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    let app = AppWindow::new()?;
    // Solo para capturas: RUSTREAM_PAGE=1 abre el detalle, 2 el reproductor.
    if let Ok(page) = std::env::var("RUSTREAM_PAGE") {
        app.set_page(page.parse().unwrap_or(0));
    }
    app.run()
}

fn main() {
    // Los textos de la interfaz están en inglés (`@tr`); las traducciones, en `lang/`. Sin
    // contexto por componente, así el mismo .po sirve para los textos de Rust (`i18n.rs`).
    println!("cargo:rerun-if-changed=lang");
    let config = slint_build::CompilerConfiguration::new()
        .with_bundled_translations("lang")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).expect("Slint build failed");

    // Windows: ícono y datos del programa dentro del .exe.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../../packaging/icons/icon.ico");
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("../../packaging/icons/icon.ico")
            .set("ProductName", "Rustream Player")
            .set("FileDescription", "Rustream Player");
        resource
            .compile()
            .expect("no se pudo agregar el ícono al .exe");
    }
}

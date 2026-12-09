fn main() {
    slint_build::compile("ui/app.slint").expect("Slint build failed");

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

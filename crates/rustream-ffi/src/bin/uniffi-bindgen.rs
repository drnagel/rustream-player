//! Genera los bindings de Kotlin a partir de la biblioteca compilada (modo `--library`).

fn main() {
    uniffi::uniffi_bindgen_main()
}

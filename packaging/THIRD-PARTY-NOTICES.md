# Avisos de terceros

Rustream Player se distribuye bajo la licencia MIT (ver `LICENSE`). Incluye o usa estos componentes, cada uno con su propia licencia:

- **stremio-core** (https://github.com/Stremio/stremio-core): licencia MIT. Copyright (c) Smart Code OOD.
- **Slint** (https://slint.dev): licencia Royalty-free de Slint. Hecho con Slint.
- **librqbit** (https://github.com/ikatson/rqbit): licencia Apache-2.0. Rustream incluye una copia modificada de `librqbit-dht` (ver `vendor/README.md` en el repositorio). Texto de la licencia: https://www.apache.org/licenses/LICENSE-2.0
- **mpv / libmpv** (https://mpv.io) y sus dependencias (FFmpeg, libass, libplacebo y otras): según cómo se compilaron, licencias GPL-2.0 o posterior o LGPL-2.1 o posterior. Las versiones para Linux y macOS usan el libmpv de la distribución o de Homebrew (GPL); la de Windows usa la compilación LGPL de https://github.com/zhongfly/mpv-winbuild. El código fuente de mpv está en https://github.com/mpv-player/mpv y el de Rustream en https://github.com/drnagel/rustream-player.
- **mdns-sd** (https://github.com/keepsimple1/mdns-sd): licencia MIT o Apache-2.0. Búsqueda de Chromecast en la red local.
- **rustls** (https://github.com/rustls/rustls): licencia MIT, Apache-2.0 o ISC. Conexión TLS con los Chromecast.
- Las demás bibliotecas de Rust que usa Rustream tienen licencias MIT, Apache-2.0 o similares; la lista completa está en `Cargo.lock` del repositorio.

Rustream no está afiliado a Stremio ni respaldado por Stremio. "Stremio" es una marca de sus respectivos dueños. Rustream no aloja ni provee contenido.

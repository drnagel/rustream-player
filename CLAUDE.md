# Rustream Player

Reproductor multimedia de escritorio escrito en Rust, basado en `stremio-core` (MIT) y compatible con el protocolo de addons de Stremio (Torrentio, TorrentsDB, Comet, NoTorrent, WatchHub, OpenSubtitles, etc.).

Idioma de trabajo con el usuario: español.

## Decisiones tomadas

- **Nombre:** Rustream Player (marca "Rustream"). Si más adelante hay versión para TV: "RustreamTV" (plan en `PLAN.md`, Fase 8, pendiente hasta tener los datos del equipo). No usar el nombre ni el logo de Stremio.
- **Plataformas:** macOS primero; Windows y Linux desde la misma base de código. Releases con GitHub Actions (matriz macOS/Windows/Linux).
- **Núcleo:** fork de `stremio-core` (MIT, Rust). Quitar:
  - telemetría (`src/analytics.rs`)
  - sincronización con `api.strem.io` (cuenta, biblioteca y addons en la nube) → guardar todo en local
  - funciones que dependen de servidores de Stremio (catálogos premium, calendario, TV en vivo, legacy watchhub)
- **Reproductor:** mpv vía `libmpv2-rs`. Con mpv no hace falta transcodificar.
- **Servidor de streaming propio en Rust** con `librqbit`, escuchando solo en `127.0.0.1`, para reemplazar el `server.js` cerrado de Stremio. El MVP solo necesita streaming de torrents por HTTP con soporte de rangos; quedan fuera transcodificación, casting y RAR/ZIP.
  - Rutas que espera `stremio-core`: `/{infoHash}/{fileIdx}`, `/{infoHash}/{fileIdx}/stats.json`, `/settings`. Puerto 11570 (no el 11470 de Stremio, para poder tener los dos abiertos; decidido el 2026-12-09). La app arma las URL con `Server::url()`, no con la del core.
- **Interfaz:** nativa con **Slint** (decidido el 2026-12-08, después de comparar prototipos visuales en `prototypes/`). El video de mpv se integra en la ventana con OpenGL (render API de libmpv), igual en macOS, Windows y Linux.
  - Iconos: usar iconos vectoriales (`Path`), no símbolos de texto: la fuente por defecto de Slint no tiene muchos símbolos Unicode y salen como cuadritos.
- **CI:** compilar en macOS, Windows y Linux desde el primer día (GitHub Actions); el empaquetado de Windows (instalador, firma) se hace al momento del release.
- **Rust en esta Mac:** instalado con Homebrew (`rustup`, keg-only); en el PATH hace falta `/opt/homebrew/opt/rustup/bin`.
- **Instalación de addons:** pegando la URL del manifest. Para los botones "Install" (enlaces `stremio://`), opción en Ajustes, desactivada por defecto, porque choca con Stremio si está instalado; al desactivarla se restaura el programa anterior. Un enlace nunca instala sin confirmación. `rustream://` se acepta siempre (decidido el 2026-12-08).
- **Idioma en GitHub:** todo lo público va en inglés (decidido el 2026-12-09): README, notas de release (`packaging/RELEASE_NOTES.md`), `THIRD-PARTY-NOTICES`, `SIGNING.md`, los README de `prototypes/` y `vendor/`, los nombres de los pasos de los workflows y los mensajes de commit. Los comentarios del código, `CLAUDE.md` y `PLAN.md` siguen en español.
- **Idiomas de la app:** inglés por defecto y español como traducción (decidido el 2026-12-09). Ajustes → Idioma: Automático (idioma del sistema, `sys-locale`), English o Español; se aplica en el momento. Ver "Traducciones" más abajo. El README muestra capturas de `docs/screenshots/` (ver Empaquetado).

## Estado actual (2026-12-10)

- **Versión publicada: 0.3.0** (release "Latest" del 2026-12-10, con los mismos paquetes que 0.2.0: `.dmg` arm64 e Intel desde macOS 15, instalador y zip portable para Windows y AppImage para Linux; notas con "What's new" en inglés). El primer intento del tag falló en los `.dmg` (`diskutil image` en macOS 15) y se volvió a crear el tag con el arreglo. Antes: 0.1.0, 0.1.1, 0.1.2 y 0.2.0. El código en `main` coincide con 0.3.0. Novedades de 0.3.0: interfaz en inglés y español (selector en Ajustes), README y todo lo público en GitHub en inglés con capturas, caché de torrents configurable (carpeta, liberar espacio, vaciar al cerrar), controles del reproductor que se ocultan solos y no desaparecen sobre la barra, flecha de atrás grande en el reproductor y arriba en el detalle, barra de desplazamiento en las pantallas, "Complementos" en español, subtítulos `.srt` con `RUSTREAM_VIDEO`, el fondo de "Transmitiendo a…" ya no pausa el Chromecast y `diskutil image` en lugar de `hdiutil`. Es la primera versión que llega por la actualización desde la app (desde 0.2.0); el usuario confirmó el 2026-12-10 que la actualización 0.2.0 → 0.3.0 desde la app funciona en macOS (en su Mac); falta probarla en Windows. La descripción y los temas del repo en GitHub también están en inglés.
- **Fases** (detalle en `PLAN.md`): 0, 2, 3, 4 y 5 completas; 1 funciona en macOS y un conocido del usuario ya la usa en Windows (falta confirmar instalador, zip portable y la actualización desde la app); 6 (pulido y releases) y 7 (pulido visual) en curso; 8 (RustreamTV) en pausa.
- **Cómo se trabaja:** el usuario prueba la app, manda capturas con lo que quiere cambiar y se pule de a una cosa. Se prueba en la app real (control de pantalla, perfil de prueba con `RUSTREAM_DATA_DIR`) antes de dar algo por hecho. Commit y push solo cuando el usuario lo pide; publicar un release también. Ojo: si el usuario tiene abierta la app de prueba del scratchpad, no cerrarla con `pkill` sin avisar.
- **Cómo sacar una versión:** subir `version` en el `Cargo.toml` raíz, commit, `git tag -a vX.Y.Z` y `git push origin vX.Y.Z`. El workflow arma los paquetes y deja el release en borrador con las notas de instalación (`packaging/RELEASE_NOTES.md`); antes de publicar, agregar arriba "What's new in X.Y.Z" (en inglés) con `gh release edit vX.Y.Z --notes-file …`, y publicar con `gh release edit vX.Y.Z --draft=false --latest`. Si un job de macOS se cancela por falta de máquinas en GitHub, `gh run rerun <id> --failed`.

## Próximos pasos (para arrancar 0.4.0)

Nada de esto está pedido todavía: al empezar una conversación nueva, mostrarle al usuario esta lista y que elija (así se trabajaron 0.2.0 y 0.3.0).

1. **SignPath:** el usuario mandó el formulario de alta el 2026-12-10 y la sección "Code signing policy" ya está en el README. Cuando llegue la aprobación (`packaging/windows/SIGNING.md`), configurar el proyecto en SignPath (incluye las restricciones de metadatos del `.exe`: nombre de producto y versión), cargar la variable y el secreto en GitHub y probar la firma en un release.
2. **Resultados de las pruebas del usuario:** Windows (un conocido ya la usa; confirmar instalador, zip portable, video dentro de la ventana y la actualización 0.2.0 → 0.3.0 desde la app, que en macOS ya anduvo) y Linux en una VM (AppImage). Arreglar lo que aparezca.
3. **Chromecast:** probar con un equipo real (solo se probó con un receptor simulado; el arreglo del clic en el fondo de "Transmitiendo a…" tampoco se probó); enviar también los subtítulos que vienen dentro del archivo (extraerlos con mpv o ffmpeg); enviar archivos locales; avisar antes si el formato probablemente no anda (HEVC, DTS, MKV en modelos viejos).
4. **Abrir un torrent o magnet pegándolo** (en la búsqueda o con `rustream://`), para probar torrents sin un complemento. Hoy solo se puede con `RUSTREAM_VIDEO={server}/infoHash/archivo` o con el complemento Public Domain Movies.
5. **Detalles pendientes:** al cambiar la carpeta de la caché, lo que quedó en la anterior no se borra solo (habría que ofrecer borrarlo o moverlo); el mensaje de estado de Ajustes aparece abajo de todo, lejos del botón que lo generó; los errores que vienen de `rustream-server` y de mpv siguen en español o en inglés según su origen, sin traducir.
6. **RustreamTV (Fase 8), en pausa:** el equipo (Onn Full HD con Google TV, 1,5 GB de RAM, 8 GB) ya está comprado. Caché de torrents de 4 a 5 GB que borre lo más viejo y se vacíe al salir (y al abrir). Enfoque propuesto: Kotlin + Compose for TV, ExoPlayer y el núcleo en Rust por JNI. Plan completo en `PLAN.md`. No arrancar sin que el usuario lo pida.

**Descartado por ahora:** firma y notarización de Apple (99 USD por año; el usuario no quiere pagarlo) y probar debrid (no le interesa por ahora).

## Repositorio y estructura

- GitHub (público): https://github.com/drnagel/rustream-player, licencia MIT.
- Workspace en `crates/`: `rustream-app` (binario `rustream-player`, interfaz Slint), `rustream-env` (Env de stremio-core), `rustream-player` (libmpv), `rustream-server` (librqbit). El plan por fases está en `PLAN.md`.
- `stremio-core` se usa como dependencia git fijada a un commit (en el `Cargo.toml` raíz), sin fork.
- La CI (`.github/workflows/ci.yml`) corre fmt, clippy con `-D warnings`, tests y build release en macOS, Windows y Linux. Antes de subir cambios: `cargo fmt --all` y `cargo clippy --workspace --all-targets -- -D warnings`.
- Los commits de este repo usan el email noreply de GitHub (configurado en el `.git/config` local), no el email personal.

## Reproductor (rustream-player)

- Slint con backend winit + renderer femtovg (`rustream_player::select_backend()`), obligatorio para que mpv dibuje en la ventana.
- mpv dibuja en el notificador `BeforeRendering` (Slint ya limpió la ventana y después dibuja la interfaz encima). Por eso `PlayerPage` tiene fondo transparente y el resto de la interfaz se oculta durante la reproducción.
- Controles del reproductor (`PlayerPage` en `player.slint`): se muestran al mover el mouse (`changed mouse-x/y` del `TouchArea` de fondo) y se ocultan a los 3 s con un `Timer`, junto con el cursor; sobre las barras de arriba y de abajo (`top-ta` / `bottom-ta`, que envuelven a sus controles) quedan visibles. Las páginas heredan de `ScrollPage` (`widgets.slint`: un `Flickable` con barra de desplazamiento propia), no de `Flickable`.
- El estado del reproductor se comunica con la interfaz por el global `PlayerState` (`ui/player.slint`), que actualiza `rustream-app/src/playback.rs` cada 250 ms.
- `playback.rs`: cada reproducción es una `Session`. Si el stream vino de un addon, carga el modelo `Player` del core (progreso en la biblioteca, subtítulos de addons, siguiente episodio) y le manda `TimeChanged`, `PausedChanged`, `VideoParamsChanged` y `Ended`. Los tráilers no pasan por el core (flag `core`), para no pisar el progreso. Retoma si hay más de 30 s guardados y menos del 95 %.
- Subtítulos: el menú CC junta las pistas del archivo y las de los addons por idioma (`subtitle_options` en `playback.rs`; nombres de idioma en la tabla `LANGUAGES`). Se recuerdan el último idioma elegido (o "off"), el tamaño y la altura en `rustream-settings.json`; si el archivo no trae ese idioma, se carga solo el primero de los addons. El retraso vale solo para el video actual (atajos `z` / `x`). El menú no tiene listas para recorrer: interruptor, Idioma y Subtítulo con flechas ‹ › (dan la vuelta; el idioma también abre una lista) y filas de retraso, tamaño y altura del mismo ancho (`SettingRow`). La lógica está en `step_subtitle` / `step_sub_language` / `toggle_subtitles` (las opciones ordenadas quedan en `Session::sub_options`); mientras se descarga un subtítulo de addon se muestra "Cargando…" (`sub_loading`, 20 s). Atajos `j` (siguiente) y `v` (prender/apagar), con aviso en pantalla. Ojo: `sid=auto` solo se pone antes de abrir un video; ponerlo durante la reproducción hace que mpv vuelva a elegir y pise la elección.
- Filas de fuentes (`StreamRow` en `cards.slint`): columnas fijas de calidad (color por calidad), archivo con etiquetas e idiomas, tamaño (naranja si pasa 25 GB), semillas (verde ≥ 50, amarillo ≥ 10, rojo) y origen, con encabezado `StreamHeader`. Orden elegible (`stream_sort` en `bridge.rs`). Los episodios muestran la miniatura (`Kind::Thumbnail`).
- Fuentes del detalle: `streams.rs` interpreta el texto libre de los addons (calidad, archivo, tamaño, seeders, origen, idiomas por bandera, HDR/HEVC, caché debrid `[RD+]`/⚡), con tests.
- Para probar subtítulos y torrents con contenido libre: *Night of the Living Dead* (`movie/tt0063350`, addon Public Domain Movies), que tiene subtítulos en OpenSubtitles.
- Pruebas del reproductor sin debrid: un addon local servido con `python3 -m http.server` que devuelve una URL directa (por ejemplo el tráiler de Sintel), instalado con `RUSTREAM_INSTALL` en un `RUSTREAM_DATA_DIR` de prueba, más `RUSTREAM_OPEN`, `RUSTREAM_AUTOPLAY` y `RUSTREAM_QUIT_AFTER`.
- Enlace con libmpv: `crates/rustream-player/build.rs` (`MPV_LIB_DIR`, o Homebrew en macOS). En Windows la CI usa el paquete LGPL de zhongfly/mpv-winbuild y genera `mpv.lib` con `dumpbin` + `lib`.
- Estilo de subtítulos: color y fondo en `rustream-settings.json` (`SUB_COLORS`, `SUB_BACKGROUNDS` en `settings.rs`), aplicados con `Player::set_subtitle_style` (usa los nombres viejos de las opciones de mpv, `sub-border-*` y `sub-shadow-*`, que siguen como alias y existen en el mpv 0.37 de Ubuntu). Mientras se ven los controles, `update_sub_lift` sube `sub-pos` lo que ocupa la barra (unos 110 px); la interfaz avisa con `controls-changed`.
- Chromecast: `cast.rs` es un cliente Cast v2 propio (TLS con rustls/aws-lc, protobuf mínimo escrito a mano, JSON) más la búsqueda con `mdns-sd`; `playback_cast.rs` lo conecta con el reproductor (mientras se transmite, mpv queda en pausa y los controles van al Chromecast). Los torrents se sirven al Chromecast con `Server::lan_url` (puerto aparte en la IP de la red local, clave al azar, CORS abierto, se cierra al dejar de transmitir); los subtítulos de addons se convierten a WebVTT y se publican con `Server::lan_subtitle`. En macOS hace falta `NSLocalNetworkUsageDescription` y `NSBonjourServices` en el `Info.plist` (ya en `bundle.py`): si una versión sin esas claves busca en la red, macOS la bloquea sin preguntar y lo recuerda por bundle id. Para probar sin Chromecast: un receptor simulado en Python (TLS en el 8009) anunciado con `dns-sd -R "X" _googlecast._tcp local 8009 fn=X`, y `cargo test -p rustream-app finds_devices -- --ignored --nocapture` para ver qué encuentra la búsqueda.
- Actualizaciones (`updates.rs`): ver Fase 6 en `PLAN.md`. Para probar: `RUSTREAM_UPDATE_URL` (un JSON con el formato de la API de releases de GitHub), `RUSTREAM_UPDATE_DELAY=segundos`, `RUSTREAM_NO_UPDATES=1`. El instalador de Windows acepta `/relaunch=1` para volver a abrir la app después de instalar en silencio.
- Depuración: `RUSTREAM_VIDEO` (acepta `{server}/infoHash/archivo` para un torrent por el servidor local), `RUSTREAM_PAGE=2` (o `7` para Descubrir), `RUSTREAM_MPV_LOG=v`, `RUSTREAM_OPEN=series/tt0903747[/tt0903747:1:1]`, `RUSTREAM_SEARCH=matrix`, `RUSTREAM_INSTALL=url`, `RUSTREAM_DATA_DIR=carpeta` (perfil de prueba, para no tocar el del usuario), `RUSTREAM_AUTOPLAY=1`, `RUSTREAM_QUIT_AFTER=segundos`, `RUSTREAM_LOG_FETCH=1`, `RUSTREAM_LOG_CORE=1`.

## Core e interfaz (rustream-env, rustream-app)

- `rustream-env`: `DesktopEnv` (Env de stremio-core: reqwest, un JSON por clave de almacenamiento, tokio) y `DesktopModel` (`ctx`, `board`, `search`, `meta_details`). Las acciones de alto nivel están en `model::actions`.
- `rustream-app/src/bridge.rs`: corre en el hilo de la interfaz. Cada `NewState` del core (o imagen que llega) agenda un `refresh` que rearma la pantalla desde el modelo; las filas se actualizan en el lugar con claves, para no perder el desplazamiento.
- stremio-core solo baja el contenido de los catálogos que se piden con `ActionCatalogsWithExtra::LoadRange`.
- Addons (`rustream-app/src/addons.rs`): el manifest se descarga desde Rust y se instala con `ActionCtx::InstallAddon`. Para ordenar se desinstalan y reinstalan los addons del usuario (el core no tiene acción de ordenar).
- Servidor de torrents (`rustream-server`): `start(Config)` lo arranca en su propio hilo con su runtime de tokio (axum + librqbit con rustls, sin OpenSSL). Una subcarpeta por infoHash en la caché (`~/Library/Caches/Rustream/torrents`, o `RUSTREAM_DATA_DIR/torrents`). `playback.rs` arma la URL del torrent igual que stremio-core y muestra el estado con `Server::status`. Para probarlo solo: `cargo run -p rustream-server --example serve -- carpeta` (con `RUSTREAM_IDLE_SECS`). Para pruebas usar torrents libres (Sintel: `08ada5a7a6183aae1e09d831df6748d566095a10`, archivo 5), no contenido con derechos, y probarlos sin trackers, porque Torrentio no los manda.
  - `vendor/librqbit-dht`: copia parcheada (con `[patch.crates-io]`) porque en macOS la DHT original se cae con "Can't assign requested address" y sin DHT los torrents de Torrentio no arrancan. Ver `vendor/README.md`. Además: `ipv4_only` y una lista de trackers públicos por defecto.
  - Cada lectura abierta de librqbit retiene un permiso de disco: el servidor corta las conexiones viejas de un mismo archivo (máximo 2) y sube los permisos a 64. Si no, mpv al saltar deja conexiones colgadas y el torrent deja de escribir.
- Enlaces e instancia única: `rustream-app/src/links.rs` (puerto local 11471). Ajustes propios en `rustream-settings.json` (`settings.rs`: enlaces `stremio://`, caché y cierre de torrents, que se aplican al reiniciar).
- Caché de torrents en Ajustes (`connect_cache_settings` en `main.rs`): carpeta elegible con `rfd` (`torrentDir`; se aplica al reiniciar y, si la carpeta ya no existe, se usa la de siempre), "Liberar espacio" (`Server::clear_cache`: cierra los torrents que no se están reproduciendo y borra sus carpetas) y "Vaciar la caché al cerrar" (`clearCacheOnExit`, también vacía al abrir por si la app se cerró de golpe). Solo se borran carpetas con nombre de infoHash, así que elegir una carpeta con otras cosas (Descargas) es seguro.
- Traducciones (`i18n.rs`): los textos del código están en inglés, `@tr("…")` en Slint y `tr("…")` / `trf("…", &[&a, &b])` en Rust (con `{}`). El español está en `crates/rustream-app/lang/es/LC_MESSAGES/rustream-app.po`, compilado en Slint **sin contexto** (`build.rs`) y leído también desde Rust (`include_str!`), así cada texto se traduce una sola vez. Plurales solo en Slint (`@tr("{n} stream" | "{n} streams" % n)`). El test `every_text_is_translated` falla si falta una traducción. Mismo texto en inglés = misma traducción: si en español hacen falta dos distintas, usar otro texto en inglés ("All" / "All genres" / "Any"). Números con `i18n::decimal` (coma en español) y fechas con el formato traducido. Los idiomas de subtítulos se guardan en inglés en los ajustes (se aceptan los nombres en español de antes). `bridge::language_changed` rearma las pantallas al cambiar de idioma (las claves de filas se dejan en blanco, no se vacía la lista).
- Con `RUSTREAM_VIDEO`, `play_url` crea una `Session` sin core (para que el menú CC vea los subtítulos que mpv carga solo y se muestre el estado del torrent).
- macOS (`rustream-app/src/macos.rs`, objc2): los enlaces llegan con el evento de Apple "abrir URL" (no como argumento), `stremio://` se elige con Launch Services (solo con el `.app`) y se agrega Homebrew al `PATH` (yt-dlp).
- Biblioteca: se muestran los ítems con `!removed && !temp`; el botón del detalle usa `AddToLibrary` / `RemoveFromLibrary`.
- Descubrir: modelo `discover` (`CatalogWithFilters<MetaItemPreview>`); cada chip guarda el `ResourceRequest` que se manda con `load_discover`. Solo tipos `movie` y `series`.
- Addons por defecto: `rustream-env/src/model.rs` quita WatchHub, YouTube y Archivos locales (una vez por perfil, clave `rustream_addons_cleanup`).
- Detalle de una serie: la lista de episodios y las fuentes del episodio se muestran en el mismo lugar, una por vez (`show-sources`, que Rust pone en `true` al elegir un episodio y en `false` al abrir otro título).
- Seguir viendo: las tarjetas (`resumable` en `CatalogRow`) tienen ✕, ▶ y menú ⋮. "Reproducir" (`resume_title` en `bridge.rs`) usa la última fuente guardada en `ctx.streams` (`StreamsItemKey`) y, si no hay, abre el detalle en ese episodio; "Quitar" manda `RewindLibraryItem` y `DismissNotificationItem`, como Stremio.
- Botones atrás / adelante del mouse: `history.rs` guarda las pantallas (la interfaz avisa con `changed page`); el reproductor no entra en el historial y "atrás" lo cierra.
- Botón del medio (`mouse.rs`): Slint no lo maneja, así que se miran los eventos de winit (`on_winit_window_event`, feature `unstable-winit-030`) y se mandan eventos de rueda en el punto donde se apretó. Mantenerlo apretado desplaza; un clic corto deja el modo prendido hasta el próximo clic.
- Colores (`ui/theme.slint`): fondos con un toque azulado y acento verde azulado como el ícono; los botones principales usan el degradado `accent-fill` con texto blanco.
- Grillas en Slint: la cantidad de columnas sale de un ancho que pasa la pantalla (`available-width`); usar el ancho del propio layout da un bucle de bindings.

## Empaquetado (`packaging/`, `.github/workflows/release.yml`)

- macOS: `python3 packaging/macos/bundle.py` (después de `cargo build --release -p rustream-app`) arma `dist/Rustream Player.app` y el `.dmg`; `--no-dmg` para solo el `.app`. Bundle id `io.github.drnagel.rustream-player`. Para probar con un perfil de prueba: `open --env RUSTREAM_DATA_DIR=… -a "dist/Rustream Player.app" "rustream://…"`. Ojo: abrir el `.app` lo registra en Launch Services para `rustream://`.
- Windows: Inno Setup (`packaging/windows/rustream.iss`); el ícono del `.exe` lo agrega `build.rs` con `winresource`. El runtime de C de MSVC va estático en el `.exe` (`.cargo/config.toml`, `+crt-static`), porque un Windows recién instalado no trae `VCRUNTIME140.dll`; la CI y el release fallan si el `.exe`, `libmpv-2.dll` o `vulkan-1.dll` dependen de `vcruntime`/`msvcp`. `libmpv-2.dll` necesita `vulkan-1.dll`, que viene con los drivers de video y no con Windows (falta en VM de Parallels): el release compila el cargador de Khronos (`Vulkan-Loader`, tag fijo, Apache-2.0) y lo incluye en el instalador y el zip. Linux: AppImage con linuxdeploy. Ícono en `packaging/icons` (verde azulado a azul, se regenera con `make_icon.py`); no usar naranja/rojo con ▶ (parece YouTube).
- El release se dispara con un tag `v*` y queda en borrador.
- Los clics en segundo plano (accesibilidad) no le llegan a Slint: para probar la interfaz hace falta control de pantalla o variables de entorno.
- Para probar un `.app` mientras el usuario tiene abierto el suyo: armarlo con `bundle.py --binary target/debug/rustream-player --no-dmg --out <scratchpad>`, cambiarle el `CFBundleIdentifier` (por ejemplo `….test`) y volver a firmarlo, así el control de pantalla no confunde las dos ventanas.
- `.dmg`: `bundle.py` y `updates.rs` prueban `diskutil image create/attach` (macOS 26+, donde `hdiutil` está obsoleto) y, si falla, usan `hdiutil` (en macOS 15 `diskutil image` existe pero con otras opciones: así falló el primer intento de 0.3.0); para desmontar, `diskutil eject`.
- Capturas del README (`docs/screenshots/*.jpg`): `.app` de prueba con perfil de prueba (`RUSTREAM_DATA_DIR`), una pantalla por vez con `RUSTREAM_OPEN` / `RUSTREAM_PAGE` (que también marca la barra lateral), `screencapture -o -x -l <windowID>` (el ID sale de `CGWindowListCopyWindowInfo`) y `sips` a JPEG. Contenido libre en las capturas que muestran video o fuentes: *Night of the Living Dead* y el tráiler de Sintel. No incluir capturas con rutas del usuario (por ejemplo, Ajustes).
- Releases: `.dmg` de Apple Silicon y de Intel armados en `macos-15` / `macos-15-intel` (sirven desde macOS 15); notas de instalación en `packaging/RELEASE_NOTES.md`; firma de Windows con SignPath (opcional, `packaging/windows/SIGNING.md`).
- La fuente de Slint no tiene emojis: los textos de los addons pasan por `clean_text` (bridge.rs).
- La interfaz está separada en `ui/` (`theme`, `widgets`, `types`, `cards`, `sidebar`, `pages`, `player`, `app`). En un componente que hereda de un layout no usar nombres de propiedad como `row` o `col` (ya existen).

## Licencias a respetar

- `stremio-core`: MIT, uso libre.
- Slint: licencia Royalty-free, que exige mostrar la atribución (badge en el README y, más adelante, en "Acerca de").
- `librqbit`: Apache-2.0, compatible con MIT; al distribuir, incluir su aviso de licencia.
- libmpv: en las compilaciones habituales es GPL; al distribuir binarios que lo incluyen, el código tiene que estar disponible (ya lo está, porque el repo es público y MIT es compatible).
- `stremio-web`, `stremio-linux-shell`, `stremio-service`, `stremio-shell`: GPL; si se reutiliza código y se distribuye, hay que publicar el código con la misma licencia.
- `stremio-shell-ng`, `stremio-video`: sin licencia declarada; no copiar código de ahí.

## Repositorios de referencia

- https://github.com/Stremio/stremio-core
- https://github.com/Stremio/stremio-linux-shell (shell en Rust: GTK4 + WebKit + mpv)
- https://github.com/Stremio/libmpv2-rs
- https://github.com/ikatson/rqbit (librqbit)

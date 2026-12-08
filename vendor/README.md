# Dependencias modificadas

## librqbit-dht 9.1.0

Copia de [`librqbit-dht`](https://crates.io/crates/librqbit-dht) 9.1.0, del proyecto
[rqbit](https://github.com/ikatson/rqbit) de Igor Katson, con licencia Apache-2.0
(ver `librqbit-dht/Cargo.toml`). Se usa con `[patch.crates-io]` en el `Cargo.toml` raíz.

**Cambio:** en `src/dht.rs`, `is_datagram_error` también ignora en macOS y Linux los errores
de un envío anterior que el sistema informa al recibir (por ejemplo `EADDRNOTAVAIL`,
"Can't assign requested address"). Sin el cambio, en macOS la DHT se detiene a los pocos
segundos de arrancar y los torrents sin trackers (como los de Torrentio) no encuentran peers.
El código original solo ignoraba esos errores en Windows.

Cuando una versión nueva de librqbit lo resuelva, borrar esta carpeta y el `[patch.crates-io]`.

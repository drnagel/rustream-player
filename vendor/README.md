# Patched dependencies

## librqbit-dht 9.1.0

A copy of [`librqbit-dht`](https://crates.io/crates/librqbit-dht) 9.1.0, from Igor Katson's
[rqbit](https://github.com/ikatson/rqbit) project, under the Apache-2.0 License
(see `librqbit-dht/Cargo.toml`). It is used through `[patch.crates-io]` in the root `Cargo.toml`.

**Change:** in `src/dht.rs`, `is_datagram_error` also ignores, on macOS and Linux, errors from an
earlier send that the system reports on the next receive (for example `EADDRNOTAVAIL`,
"Can't assign requested address"). Without this change the DHT stops a few seconds after
starting on macOS, and torrents without trackers (like Torrentio's) find no peers. The original
code only ignored these errors on Windows.

When a new librqbit release fixes this, delete this folder and the `[patch.crates-io]` entry.

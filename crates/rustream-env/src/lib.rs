//! Conecta stremio-core con el escritorio.
//!
//! - [`DesktopEnv`]: red (reqwest), almacenamiento local en JSON y tareas (tokio).
//!   Sin telemetría ni sincronización con api.strem.io (no hay inicio de sesión).
//! - [`model`]: el modelo de la app y el arranque del runtime de stremio-core.

mod catalog_cache;
mod env;
mod episodes;
pub mod model;

pub use env::{DesktopEnv, InitError, Recovered};
pub use episodes::{other_episode, up_next, Seen};

/// Versión del crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Re-exporta stremio-core para que el resto de la app use la misma versión.
pub use stremio_core;

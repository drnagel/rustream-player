//! Implementación del Env de stremio-core para escritorio
//!
//! Fase 2 del plan: red (reqwest), almacenamiento local en JSON y tareas (tokio). Sin telemetría ni sincronización con api.strem.io.

/// Versión del crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Re-exporta stremio-core para que el resto de la app use la misma versión.
pub use stremio_core;

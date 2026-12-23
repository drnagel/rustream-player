//! Prueba manual: carga los catálogos de inicio y una búsqueda, y muestra un resumen.
//!
//! `cargo run -p rustream-env --example board`
//! (con `RUSTREAM_LOG_FETCH=1` muestra cada pedido HTTP).

use std::time::Duration;

use futures::StreamExt;
use rustream_env::model::{actions, start_runtime, CoreEvent, DesktopModelField};
use rustream_env::stremio_core::models::common::Loadable;
use rustream_env::DesktopEnv;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join("rustream-env-example");
    DesktopEnv::init(dir.clone(), dir.join("catalogs"))?;
    let (runtime, mut rx) = start_runtime()?;
    runtime.dispatch(actions::load_board());
    runtime.dispatch(actions::load_catalogs_range(
        DesktopModelField::Board,
        0..20,
    ));
    runtime.dispatch(actions::search("matrix"));
    runtime.dispatch(actions::load_catalogs_range(
        DesktopModelField::Search,
        0..20,
    ));

    DesktopEnv::block_on(async {
        let _ = tokio::time::timeout(Duration::from_secs(8), async {
            while let Some(event) = rx.next().await {
                if let CoreEvent::CoreEvent(event) = event {
                    println!("evento: {event:?}");
                }
            }
        })
        .await;
    });

    let model = runtime.model().expect("model");
    println!("\naddons instalados: {}", model.ctx.profile.addons.len());
    for (name, catalogs) in [
        ("INICIO", &model.board.catalogs),
        ("BÚSQUEDA", &model.search.catalogs),
    ] {
        println!("\n== {name}: {} catálogos", catalogs.len());
        for catalog in catalogs.iter().take(8) {
            let Some(page) = catalog.first() else {
                continue;
            };
            let summary = match &page.content {
                Some(Loadable::Ready(items)) => format!(
                    "{} títulos, ej: {}",
                    items.len(),
                    items
                        .iter()
                        .take(3)
                        .map(|i| i.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Some(Loadable::Loading) => "cargando".into(),
                Some(Loadable::Err(e)) => format!("error: {e:?}"),
                None => "-".into(),
            };
            println!(
                "  {} / {} [{}]: {summary}",
                page.request.base, page.request.path.id, page.request.path.r#type
            );
        }
    }
    Ok(())
}

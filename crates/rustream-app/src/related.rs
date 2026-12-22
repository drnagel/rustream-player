//! Lo que acompaña a la ficha de un título: títulos parecidos, y reparto y dirección para buscar
//! con un clic.
//!
//! Los addons no dicen qué títulos se parecen: se piden los catálogos de sus géneros al primer
//! addon que los tenga (Cinemeta, normalmente) y se ordenan por lo que comparten.

use std::collections::HashSet;

use rustream_env::stremio_core::types::addon::{Descriptor, ExtraValue};
use rustream_env::stremio_core::types::resource::{Link, MetaItemPreview};
use rustream_env::DesktopEnv;

/// Títulos parecidos que se muestran.
const MAX_SIMILAR: usize = 14;
/// Géneros de los que se pide un catálogo.
const MAX_GENRES: usize = 2;
/// Actores que se muestran.
const MAX_CAST: usize = 8;

const CAST: [&str; 3] = ["cast", "actor", "actors"];
const DIRECTORS: [&str; 2] = ["director", "directors"];

/// La URL del catálogo de un addon con un filtro ("genre" o "search"): el primero que lo tenga
/// para ese tipo de título.
pub fn catalog_url(addons: &[Descriptor], kind: &str, extra: &str, value: &str) -> Option<String> {
    addons.iter().find_map(|addon| {
        let base = addon
            .transport_url
            .as_str()
            .strip_suffix("/manifest.json")?;
        let wanted = [ExtraValue {
            name: extra.into(),
            value: value.into(),
        }];
        let catalog = addon.manifest.catalogs.iter().find(|c| {
            c.r#type == kind
                && c.is_extra_supported(&wanted)
                && c.extra.iter().any(|prop| {
                    prop.name == extra
                        && (prop.options.is_empty() || prop.options.iter().any(|o| o == value))
                })
        })?;
        Some(format!(
            "{base}/catalog/{kind}/{}/{extra}={}.json",
            encode(&catalog.id),
            encode(value)
        ))
    })
}

fn encode(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

/// Los títulos de un catálogo. Uno mal formado no arruina los demás.
pub async fn load_catalog(url: &str) -> Vec<MetaItemPreview> {
    let response = async {
        DesktopEnv::http()
            .get(url)
            .timeout(std::time::Duration::from_secs(15))
            .send()
            .await?
            .error_for_status()?
            .json::<serde_json::Value>()
            .await
    };
    let Ok(mut value) = response.await else {
        return vec![];
    };
    match value.get_mut("metas").map(serde_json::Value::take) {
        Some(serde_json::Value::Array(items)) => items
            .into_iter()
            .filter_map(|item| serde_json::from_value(item).ok())
            .collect(),
        _ => vec![],
    }
}

fn names<'a>(links: &'a [Link], categories: &'a [&str]) -> impl Iterator<Item = String> + 'a {
    links
        .iter()
        .filter(|l| categories.contains(&l.category.to_lowercase().as_str()))
        .map(|l| unescape(&l.name))
}

/// Dirección y reparto de un título.
pub fn people(meta: &MetaItemPreview) -> (Vec<String>, Vec<String>) {
    let unique = |list: Vec<String>, max: usize| {
        let mut seen = HashSet::new();
        list.into_iter()
            .filter(|name| !name.is_empty() && seen.insert(name.clone()))
            .take(max)
            .collect()
    };
    (
        unique(names(&meta.links, &DIRECTORS).collect(), 3),
        unique(names(&meta.links, &CAST).collect(), MAX_CAST),
    )
}

/// Cinemeta manda algunos nombres con entidades de HTML ("O&apos;Dea").
fn unescape(text: &str) -> String {
    text.replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
        .trim()
        .to_string()
}

fn genres(meta: &MetaItemPreview) -> Vec<String> {
    names(&meta.links, &["genres", "genre"]).collect()
}

/// Los catálogos donde buscar títulos parecidos: uno por género.
pub fn similar_urls(addons: &[Descriptor], meta: &MetaItemPreview) -> Vec<String> {
    genres(meta)
        .iter()
        .filter_map(|genre| catalog_url(addons, &meta.r#type, "genre", genre))
        .take(MAX_GENRES)
        .collect()
}

/// Busca los títulos parecidos y los devuelve ordenados, el más parecido primero.
pub async fn similar(meta: MetaItemPreview, urls: Vec<String>) -> Vec<MetaItemPreview> {
    let pages = futures::future::join_all(urls.iter().map(|url| load_catalog(url))).await;
    rank(&meta, pages.into_iter().flatten().collect())
}

fn rank(meta: &MetaItemPreview, candidates: Vec<MetaItemPreview>) -> Vec<MetaItemPreview> {
    let own_genres: HashSet<String> = genres(meta).into_iter().collect();
    let all_people = |m: &MetaItemPreview| -> HashSet<String> {
        names(&m.links, &CAST)
            .chain(names(&m.links, &DIRECTORS))
            .collect()
    };
    let own_people = all_people(meta);
    let own_year = year(meta);
    let mut seen = HashSet::from([meta.id.clone()]);
    let mut scored: Vec<(usize, MetaItemPreview)> = candidates
        .into_iter()
        .filter(|c| seen.insert(c.id.clone()))
        .map(|c| {
            let shared = genres(&c)
                .iter()
                .filter(|g| own_genres.contains(*g))
                .count();
            let people = all_people(&c).intersection(&own_people).count();
            let near = matches!((own_year, year(&c)), (Some(a), Some(b)) if a.abs_diff(b) <= 8);
            (shared * 3 + people * 5 + usize::from(near) * 2, c)
        })
        .collect();
    // Con el mismo puntaje queda el orden del catálogo (por popularidad).
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    scored
        .into_iter()
        .take(MAX_SIMILAR)
        .map(|(_, c)| c)
        .collect()
}

fn year(meta: &MetaItemPreview) -> Option<u32> {
    meta.release_info.as_deref()?.get(..4)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(id: &str, year: &str, links: &[(&str, &str)]) -> MetaItemPreview {
        let links: Vec<_> = links
            .iter()
            .map(|(category, name)| {
                serde_json::json!({"name": name, "category": category, "url": "stremio:///search?search=x"})
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "id": id, "type": "movie", "name": id, "releaseInfo": year, "links": links,
        }))
        .unwrap()
    }

    #[test]
    fn people_and_entities() {
        let m = meta(
            "a",
            "1968",
            &[
                ("Cast", "Judith O&apos;Dea"),
                ("Cast", "Duane Jones"),
                ("Cast", "Duane Jones"),
                ("Directors", "George A. Romero"),
                ("Writers", "John A. Russo"),
            ],
        );
        let (directors, cast) = people(&m);
        assert_eq!(directors, ["George A. Romero"]);
        assert_eq!(cast, ["Judith O'Dea", "Duane Jones"]);
    }

    #[test]
    fn ranks_by_what_they_share() {
        let base = meta(
            "a",
            "1968",
            &[
                ("Genres", "Horror"),
                ("Genres", "Thriller"),
                ("Directors", "Romero"),
            ],
        );
        let ranked = rank(
            &base,
            vec![
                meta("one-genre", "2020", &[("Genres", "Horror")]),
                meta("a", "1968", &[("Genres", "Horror")]),
                meta(
                    "two-genres",
                    "2020",
                    &[("Genres", "Horror"), ("Genres", "Thriller")],
                ),
                meta(
                    "director",
                    "1978",
                    &[("Genres", "Horror"), ("Directors", "Romero")],
                ),
                meta("one-genre", "2020", &[("Genres", "Horror")]),
            ],
        );
        let ids: Vec<&str> = ranked.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["director", "two-genres", "one-genre"]);
    }

    #[test]
    fn catalog_urls() {
        let addon: Descriptor = serde_json::from_value(serde_json::json!({
            "transportUrl": "https://example.com/x/manifest.json",
            "flags": {},
            "manifest": {
                "id": "x", "version": "1.0.0", "name": "X", "types": ["movie"],
                "resources": ["catalog"],
                "catalogs": [
                    {"type": "movie", "id": "new", "extra": [{"name": "genre", "options": ["2024"], "isRequired": true}]},
                    {"type": "movie", "id": "top", "extra": [
                        {"name": "genre", "options": ["Sci-Fi", "Horror & Co"]}, {"name": "search"}
                    ]}
                ]
            }
        }))
        .unwrap();
        let addons = [addon];
        let url = |kind, extra, value| catalog_url(&addons, kind, extra, value);
        assert_eq!(
            url("movie", "genre", "Horror & Co").as_deref(),
            Some("https://example.com/x/catalog/movie/top/genre=Horror%20%26%20Co.json")
        );
        assert_eq!(
            url("movie", "search", "a/b").as_deref(),
            Some("https://example.com/x/catalog/movie/top/search=a%2Fb.json")
        );
        assert_eq!(url("movie", "genre", "Comedy"), None);
        assert_eq!(url("series", "search", "a"), None);
    }
}

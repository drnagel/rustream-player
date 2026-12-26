//! La fuente del episodio siguiente: la que más se parece a la que se está viendo.
//!
//! stremio-core elige la primera con el mismo `bingeGroup`, pero en un torrent de un solo episodio
//! esa etiqueta puede decir nada más que la calidad (`torrentsdb|2160p`), así que cambiaba de
//! versión y de idioma. Y en un torrent de temporada, la primera puede ser un extra.
//!
//! Acá se prefiere el mismo torrent y, si no trae el episodio, una fuente con el mismo idioma. Si
//! ninguna lo tiene no se elige nada: se muestra la lista en lugar de cambiar sin avisar.

use rustream_env::stremio_core::types::resource::{Stream, StreamSource};

use crate::streams::{self, Details, Quality};

/// Las etiquetas que no dicen qué idiomas son.
const GENERIC: [&str; 2] = ["Multi audio", "Dual audio"];

/// Lo que se compara de una fuente.
struct Source {
    details: Details,
    quality: Quality,
    /// El torrent (o el paquete de un servicio debrid), en minúsculas.
    pack: Option<String>,
    /// Quién publicó la versión ("x265-RARBG" → "rarbg").
    group: Option<String>,
    /// El archivo o, si no se sabe, el título.
    file: String,
}

impl Source {
    fn new(stream: &Stream) -> Source {
        let hints = &stream.behavior_hints;
        let name = stream.name.as_deref().unwrap_or_default();
        let description = stream.description.as_deref().unwrap_or_default();
        let details = streams::parse(
            name,
            description,
            hints.filename.as_deref(),
            hints.video_size,
        );
        let pack = match &stream.source {
            StreamSource::Torrent { info_hash, .. } => {
                Some(info_hash.iter().map(|b| format!("{b:02x}")).collect())
            }
            // Los enlaces de debrid no traen el infoHash, pero suele estar en el grupo.
            _ => hints
                .binge_group
                .as_deref()
                .and_then(|g| g.split('|').find(|p| is_hash(p)))
                .map(str::to_lowercase),
        };
        let first_line = description.lines().next().unwrap_or_default();
        Source {
            quality: Quality::of(&format!("{name} {}", details.title)),
            pack,
            group: release_group(&details.title).or_else(|| release_group(first_line)),
            file: details.title.to_lowercase(),
            details,
        }
    }

    /// Los idiomas que nombra, sin "Multi audio".
    fn languages(&self) -> Vec<&'static str> {
        let known = |l: &&&'static str| !GENERIC.contains(*l);
        self.details
            .languages
            .iter()
            .filter(known)
            .copied()
            .collect()
    }

    fn same_group(&self, other: &Source) -> bool {
        self.group.is_some() && self.group == other.group
    }
}

/// La fuente para seguir después de `current`. `playing` es el idioma del audio que suena (una
/// clave como "Spanish") y `episode`, la temporada y el número del que sigue.
pub fn pick<'a>(
    current: &Stream,
    options: &'a [Stream],
    playing: Option<&'static str>,
    episode: Option<(u32, u32)>,
) -> Option<&'a Stream> {
    let current = Source::new(current);
    let mut best: Option<(_, &Stream)> = None;
    for stream in options {
        let source = Source::new(stream);
        let same_pack = source.pack.is_some() && source.pack == current.pack;
        let named = episode.is_some_and(|(s, e)| mentions(&source.file, s, e));
        let (size, reference) = (source.details.size_bytes, current.details.size_bytes);
        // Un archivo mucho más chico que no nombra el episodio es un extra del torrent.
        let extra = !named && size > 0 && size < reference / 4;
        // Algunos complementos mandan también fuentes de otros episodios.
        let other = !same_pack
            && episode
                .is_some_and(|(s, e)| rustream_env::other_episode(&source.file, s, e).is_some());
        if extra || other || !(same_pack || speaks(&current, &source, playing)) {
            continue;
        }
        let group = source.same_group(&current);
        let shared = source
            .languages()
            .iter()
            .filter(|l| current.details.languages.contains(l))
            .count();
        let score = (
            same_pack,
            named,
            source.details.seeders != Some(0),
            group && source.quality == current.quality,
            quality_score(current.quality, source.quality),
            group,
            shared,
            std::cmp::Reverse(size_distance(size, reference)),
            source.details.seeders,
        );
        // Con el mismo puntaje queda la primera: el orden del addon.
        if best.as_ref().is_none_or(|(top, _)| score > *top) {
            best = Some((score, stream));
        }
    }
    best.map(|(_, stream)| stream)
}

/// Si `next` tiene (hasta donde se sabe) el idioma que se viene escuchando.
fn speaks(current: &Source, next: &Source, playing: Option<&'static str>) -> bool {
    let (declared, offered) = (current.languages(), next.languages());
    let related: Vec<_> = match playing {
        Some(p) if declared.contains(&p) && p.contains('(') => vec![p],
        Some(p) => declared
            .iter()
            .copied()
            .filter(|l| family(l) == family(p))
            .collect(),
        None => vec![],
    };
    if !related.is_empty() {
        return offered.iter().any(|l| related.contains(l)) || silent(next, current, &related);
    }
    match playing {
        // El texto no nombraba el idioma que suena: alcanza con que el otro tampoco lo contradiga.
        Some(p) => {
            offered.iter().any(|l| family(l) == family(p))
                || (offered.is_empty() && (declared.is_empty() || p == "English"))
        }
        // No se sabe qué suena: lo que distingue a la fuente es lo que no es inglés.
        None => {
            let mut wanted: Vec<_> = declared
                .iter()
                .copied()
                .filter(|l| *l != "English")
                .collect();
            if wanted.is_empty() {
                wanted = vec!["English"];
            }
            offered.iter().any(|l| wanted.contains(l)) || silent(next, current, &wanted)
        }
    }
}

/// `next` no nombra idiomas, pero se puede suponer: el inglés casi nunca se aclara, y "Dual audio"
/// del mismo grupo es la misma versión.
fn silent(next: &Source, current: &Source, wanted: &[&str]) -> bool {
    next.languages().is_empty()
        && (wanted == ["English"]
            || (!next.details.languages.is_empty() && next.same_group(current)))
}

/// "Spanish (Latin America)" → "Spanish".
fn family(language: &str) -> &str {
    language.split(" (").next().unwrap_or(language)
}

/// La misma calidad; si no, la más cercana hacia abajo, y recién después una más alta (pesa más).
fn quality_score(current: Quality, next: Quality) -> i32 {
    // `Quality` va de mejor a peor.
    let step = next as i32 - current as i32;
    if step >= 0 {
        -step
    } else {
        -10 + step
    }
}

/// Qué tan distinto es el tamaño, en escalones de un 25 %.
fn size_distance(a: u64, b: u64) -> u32 {
    if a == 0 || b == 0 {
        return u32::MAX;
    }
    ((a as f64 / b as f64).ln().abs() / 0.25) as u32
}

fn is_hash(text: &str) -> bool {
    text.len() == 40 && text.chars().all(|c| c.is_ascii_hexdigit())
}

/// Si el nombre del archivo dice ese episodio: "S01E02", "s1e2", "1x02".
fn mentions(file: &str, season: u32, episode: u32) -> bool {
    [
        format!("s{season:02}e{episode:02}"),
        format!("s{season}e{episode}"),
        format!("{season}x{episode:02}"),
        format!("{season:02}x{episode:02}"),
    ]
    .iter()
    .any(|code| {
        file.match_indices(code.as_str()).any(|(at, _)| {
            let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
            !digit(file[..at].chars().next_back()) && !digit(file[at + code.len()..].chars().next())
        })
    })
}

/// El grupo que publicó la versión: lo que sigue al último guion ("…x265-RARBG.mkv" → "rarbg").
fn release_group(title: &str) -> Option<String> {
    let mut title = title.trim();
    if let Some((stem, extension)) = title.rsplit_once('.') {
        if ["mkv", "mp4", "avi", "ts", "m4v", "webm"].contains(&extension.to_lowercase().as_str()) {
            title = stem;
        }
    }
    let (_, group) = title.rsplit_once('-')?;
    let group = group.split('[').next()?.trim();
    let valid = (2..=20).contains(&group.len())
        && group.chars().all(|c| c.is_ascii_alphanumeric())
        && !group.chars().all(|c| c.is_ascii_digit())
        && !["dl", "rip", "hd", "ray"].contains(&group.to_lowercase().as_str());
    valid.then(|| group.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATIN: &str = "Spanish (Latin America)";

    fn torrent(hash: char, text: &str, file: &str) -> Stream {
        serde_json::from_value(serde_json::json!({
            "name": if text.contains("2160p") { "TorrentsDB\n2160p" } else { "TorrentsDB\n1080p" },
            "description": text,
            "infoHash": hash.to_string().repeat(40),
            "behaviorHints": { "bingeGroup": "torrentsdb|1080p", "filename": file },
        }))
        .unwrap()
    }

    fn picked<'a>(
        current: &Stream,
        options: &'a [Stream],
        playing: Option<&'static str>,
    ) -> Option<&'a str> {
        pick(current, options, playing, Some((1, 2)))
            .and_then(|s| s.behavior_hints.filename.as_deref())
    }

    #[test]
    fn follows_the_season_torrent_and_skips_extras() {
        let current = torrent('a', "Show S01\n👤 9 💾 2 GB", "Show S01E01.mkv");
        let options = [
            torrent('b', "Show S01E02\n👤 900 💾 2 GB", "Other S01E02.mkv"),
            torrent('a', "Show S01\n👤 9 💾 109 MB", "Podcast 02.mkv"),
            torrent('a', "Show S01\n👤 9 💾 2.1 GB", "Show S01E02.mkv"),
        ];
        assert_eq!(picked(&current, &options, None), Some("Show S01E02.mkv"));
        // Si del torrent solo queda el extra, sirve otra fuente.
        assert_eq!(
            picked(&current, &options[..2], None),
            Some("Other S01E02.mkv")
        );
    }

    #[test]
    fn keeps_the_language() {
        let current = torrent(
            'a',
            "Show Latino\n💾 2 GB\n🇬🇧 / 🇲🇽",
            "Show.S01E01.1080p-LAT.mkv",
        );
        let english = torrent('b', "Show\n👤 900 💾 2 GB", "Show.S01E02.1080p-RARBG.mkv");
        let spain = torrent('c', "Show\n💾 2 GB\n🇬🇧 / 🇪🇸", "Show.S01E02.1080p-ESP.mkv");
        let latin = torrent('d', "Show\n👤 3 💾 1 GB\n🇲🇽", "Show.S01E02.720p-OTRO.mkv");
        let options = [english, spain, latin];
        for playing in [Some(LATIN), Some("Spanish"), None] {
            assert_eq!(
                picked(&current, &options, playing),
                Some("Show.S01E02.720p-OTRO.mkv")
            );
            assert_eq!(picked(&current, &options[..2], playing), None);
        }
        // Escuchando en inglés sirven todas: gana la que más idiomas comparte.
        assert_eq!(
            picked(&current, &options, Some("English")),
            Some("Show.S01E02.1080p-ESP.mkv")
        );
    }

    #[test]
    fn prefers_the_same_release() {
        let current = torrent('a', "Show\n💾 2 GB", "Show.S01E01.1080p.WEB.x265-GRP.mkv");
        let options = [
            torrent(
                'b',
                "Show 2160p\n👤 99 💾 9 GB",
                "Show.S01E02.2160p-GRP.mkv",
            ),
            torrent('c', "Show\n👤 900 💾 2 GB", "Show.S01E02.1080p-RARBG.mkv"),
            torrent(
                'd',
                "Show\n👤 5 💾 2 GB",
                "Show.S01E02.1080p.WEB.x265-GRP.mkv",
            ),
            torrent('e', "Show\n👤 5 💾 2 GB\n🇷🇺", "Show.S01E02.1080p-RUS.mkv"),
        ];
        assert_eq!(
            picked(&current, &options, Some("English")),
            Some("Show.S01E02.1080p.WEB.x265-GRP.mkv")
        );
        // Una versión que solo está en otro idioma no sirve.
        assert_eq!(picked(&current, &options[3..], Some("English")), None);
    }

    #[test]
    fn reads_episodes_and_groups() {
        assert!(mentions("show.s01e02.mkv", 1, 2) && mentions("show 1x02", 1, 2));
        assert!(!mentions("show.s01e021.mkv", 1, 2) && !mentions("show 11x02", 1, 2));
        assert_eq!(release_group("A.x265-RARBG.mkv").as_deref(), Some("rarbg"));
        assert_eq!(release_group("A 1080p WEB-DL.mkv"), None);
        assert_eq!(release_group("Show - Episode name.mkv"), None);
    }

    /// Para mirar qué se elige con respuestas reales de un addon:
    /// `NEXT_SOURCE="e1.json e2.json" cargo test -p rustream-app real_sources -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_sources() {
        let paths = std::env::var("NEXT_SOURCE").unwrap();
        let mut lists = paths.split_whitespace().map(|path| {
            let json: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            let streams = json["streams"].as_array().unwrap().iter();
            streams
                .filter_map(|s| serde_json::from_value(s.clone()).ok())
                .collect::<Vec<Stream>>()
        });
        let (first, second) = (lists.next().unwrap(), lists.next().unwrap());
        let show = |s: &Stream| {
            let source = Source::new(s);
            format!(
                "{:?} {:?} {}",
                source.quality,
                source.languages(),
                source.details.title
            )
        };
        for current in &first {
            let next = pick(current, &second, None, Some((1, 2))).map(show);
            println!(
                "{}\n   -> {}\n",
                show(current),
                next.unwrap_or("(a mano)".into())
            );
        }
    }
}

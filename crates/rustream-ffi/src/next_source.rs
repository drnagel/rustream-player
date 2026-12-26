//! La fuente del episodio siguiente: la que más se parece a la que se está viendo.
//!
//! stremio-core elige la primera con el mismo `bingeGroup`, pero en un torrent de un solo episodio
//! esa etiqueta puede decir nada más que la calidad (`torrentsdb|2160p`), así que cambiaba de
//! versión y de idioma. Y en un torrent de temporada, la primera puede ser un extra.
//!
//! Acá se prefiere el mismo torrent y, si no trae el episodio, una fuente con el mismo idioma. Si
//! ninguna lo tiene no se elige nada: se muestra la lista en lugar de cambiar sin avisar.
//!
//! Es el mismo criterio que `next_source.rs` del escritorio (que no se toca), con los datos de
//! `stream_info`.

use rustream_env::stremio_core::types::resource::{Stream, StreamSource};

use crate::stream_info::{self, StreamInfo};

/// Lo que se compara de una fuente.
struct Source {
    info: StreamInfo,
    /// Los idiomas que nombra (claves en inglés, como "Spanish").
    languages: Vec<&'static str>,
    /// Dice que trae varios audios, sin aclarar cuáles.
    several: bool,
    /// De mejor (0) a peor (4, no se sabe).
    quality: i32,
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
        let description = stream.description.as_deref().unwrap_or_default();
        let info = stream_info::parse(
            stream.name.as_deref().unwrap_or_default(),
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
        let mut languages: Vec<&'static str> = vec![];
        for country in &info.flags {
            if let Some(language) = country_language(country) {
                if !languages.contains(&language) {
                    languages.push(language);
                }
            }
        }
        let first_line = description.lines().next().unwrap_or_default();
        Source {
            languages,
            several: info.tags.iter().any(|t| t == "MULTI" || t == "DUAL"),
            quality: ["4K", "1080p", "720p", "SD"]
                .iter()
                .position(|q| *q == info.quality)
                .unwrap_or(4) as i32,
            pack,
            group: release_group(&info.file).or_else(|| release_group(first_line)),
            file: info.file.to_lowercase(),
            info,
        }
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
        let (size, reference) = (
            source.info.size.unwrap_or(0),
            current.info.size.unwrap_or(0),
        );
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
            .languages
            .iter()
            .filter(|l| current.languages.contains(l))
            .count();
        let score = (
            same_pack,
            named,
            source.info.seeders != Some(0),
            group && source.quality == current.quality,
            quality_score(current.quality, source.quality),
            group,
            shared,
            std::cmp::Reverse(size_distance(size, reference)),
            source.info.seeders,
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
    let (declared, offered) = (&current.languages, &next.languages);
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
    next.languages.is_empty()
        && (wanted == ["English"] || (next.several && next.same_group(current)))
}

/// "Spanish (Latin America)" → "Spanish".
fn family(language: &str) -> &str {
    language.split(" (").next().unwrap_or(language)
}

/// La misma calidad; si no, la más cercana hacia abajo, y recién después una más alta (pesa más).
fn quality_score(current: i32, next: i32) -> i32 {
    let step = next - current;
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

/// El idioma del audio que suena, a partir del código ("es", "spa", "es-419") y el nombre de la
/// pista. En español y portugués el nombre dice si es latino o de Brasil.
pub fn audio_language(code: &str, label: &str) -> Option<&'static str> {
    let code = code.to_ascii_lowercase();
    let label = label.to_lowercase();
    Some(match code.split('-').next().unwrap_or_default() {
        "es" | "spa" => {
            let latin = label.contains("latin") || matches!(code.as_str(), "es-419" | "es-mx");
            if latin {
                "Spanish (Latin America)"
            } else {
                "Spanish"
            }
        }
        "pt" | "por" | "pob" => {
            let brazil = label.contains("brazil")
                || label.contains("brasil")
                || matches!(code.as_str(), "pt-br" | "pob");
            if brazil {
                "Portuguese (Brazil)"
            } else {
                "Portuguese"
            }
        }
        "en" | "eng" => "English",
        "fr" | "fre" | "fra" => "French",
        "de" | "ger" | "deu" => "German",
        "it" | "ita" => "Italian",
        "ja" | "jpn" => "Japanese",
        "ko" | "kor" => "Korean",
        "zh" | "chi" | "zho" => "Chinese",
        "ru" | "rus" => "Russian",
        "uk" | "ukr" => "Ukrainian",
        "pl" | "pol" => "Polish",
        "nl" | "dut" | "nld" => "Dutch",
        "hi" | "hin" => "Hindi",
        "tr" | "tur" => "Turkish",
        "sv" | "swe" => "Swedish",
        "no" | "nb" | "nor" | "nob" => "Norwegian",
        "da" | "dan" => "Danish",
        "fi" | "fin" => "Finnish",
        "el" | "gre" | "ell" => "Greek",
        "hu" | "hun" => "Hungarian",
        "cs" | "cze" | "ces" => "Czech",
        "ro" | "rum" | "ron" => "Romanian",
        "he" | "heb" => "Hebrew",
        "ar" | "ara" => "Arabic",
        "th" | "tha" => "Thai",
        "vi" | "vie" => "Vietnamese",
        "id" | "ind" => "Indonesian",
        _ => return None,
    })
}

/// El idioma que se supone por la bandera de un país.
fn country_language(country: &str) -> Option<&'static str> {
    Some(match country {
        "GB" | "US" | "AU" | "CA" => "English",
        "ES" => "Spanish",
        "MX" | "AR" | "CO" | "CL" | "PE" => "Spanish (Latin America)",
        "FR" => "French",
        "DE" | "AT" => "German",
        "IT" => "Italian",
        "PT" => "Portuguese",
        "BR" => "Portuguese (Brazil)",
        "RU" => "Russian",
        "UA" => "Ukrainian",
        "PL" => "Polish",
        "NL" => "Dutch",
        "JP" => "Japanese",
        "KR" => "Korean",
        "CN" | "TW" | "HK" => "Chinese",
        "IN" => "Hindi",
        "TR" => "Turkish",
        "SE" => "Swedish",
        "NO" => "Norwegian",
        "DK" => "Danish",
        "FI" => "Finnish",
        "GR" => "Greek",
        "HU" => "Hungarian",
        "CZ" => "Czech",
        "RO" => "Romanian",
        "IL" => "Hebrew",
        "SA" | "AE" | "EG" => "Arabic",
        "TH" => "Thai",
        "VN" => "Vietnamese",
        "ID" => "Indonesian",
        _ => return None,
    })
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

    #[test]
    fn reads_the_audio_language() {
        assert_eq!(audio_language("es", "Latino"), Some(LATIN));
        assert_eq!(audio_language("es-419", ""), Some(LATIN));
        assert_eq!(audio_language("spa", "Castellano"), Some("Spanish"));
        assert_eq!(
            audio_language("pt-BR", "Dub 5.1"),
            Some("Portuguese (Brazil)")
        );
        assert_eq!(audio_language("xx", ""), None);
    }
}

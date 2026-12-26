//! Datos de una fuente a partir del texto libre que mandan los addons.
//!
//! No hay un formato estándar: cada addon arma `name` y `description` a su manera, con emojis
//! como etiquetas. Por ejemplo, Torrentio:
//!
//! ```text
//! name:        Torrentio\n1080p
//! description: Movie.2023.1080p.WEB-DL.x265\n👤 523 💾 2.1 GB ⚙️ ThePirateBay\n🇬🇧 / 🇪🇸
//! ```
//!
//! Se sacan la calidad, el archivo, el tamaño, los seeders, el origen, los idiomas (de las
//! banderas), etiquetas técnicas (HDR, HEVC…) y si está en la caché de un servicio debrid.

use crate::i18n::tr;

/// Calidad aproximada de una fuente.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Quality {
    Uhd,
    FullHd,
    Hd,
    Sd,
    Other,
}

impl Quality {
    pub fn of(text: &str) -> Quality {
        let text = text.to_lowercase();
        if text.contains("2160") || text.contains("4k") || text.contains("uhd") {
            Quality::Uhd
        } else if text.contains("1080") {
            Quality::FullHd
        } else if text.contains("720") {
            Quality::Hd
        } else if ["480", "576", "360", "dvd", "sdr "]
            .iter()
            .any(|k| text.contains(k))
        {
            Quality::Sd
        } else {
            Quality::Other
        }
    }

    /// La calidad de una etiqueta hecha con [`Quality::label`].
    pub fn from_label(label: &str) -> Quality {
        [Quality::Uhd, Quality::FullHd, Quality::Hd, Quality::Sd]
            .into_iter()
            .find(|q| q.label() == label)
            .unwrap_or(Quality::Other)
    }

    pub fn label(self) -> &'static str {
        match self {
            Quality::Uhd => "4K",
            Quality::FullHd => "1080p",
            Quality::Hd => "720p",
            Quality::Sd => "SD",
            Quality::Other => tr("Other"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    /// Nombre del archivo o título de la fuente.
    pub title: String,
    pub size: Option<String>,
    /// Tamaño en bytes (para ordenar).
    pub size_bytes: u64,
    pub seeders: Option<u32>,
    /// Sitio o tracker de donde sale (Torrentio: "⚙️ ThePirateBay").
    pub origin: Option<String>,
    /// Claves en inglés ("Spanish"), que se traducen al mostrarlas.
    pub languages: Vec<&'static str>,
    /// HDR, Dolby Vision, HEVC, REMUX…
    pub tags: Vec<String>,
    /// Ya está en la caché de un servicio debrid: arranca enseguida.
    pub instant: bool,
}

/// Interpreta una fuente. `filename` y `video_size` vienen de los `behaviorHints`, si el addon
/// los manda.
pub fn parse(
    name: &str,
    description: &str,
    filename: Option<&str>,
    video_size: Option<u64>,
) -> Details {
    let all = format!("{name}\n{description}\n{}", filename.unwrap_or_default());
    let mut details = Details {
        seeders: number_after(&all, &['👤']),
        origin: text_after(&all, &['⚙', '🔎', '🌐']),
        languages: languages(&all),
        tags: tags(&all),
        instant: is_instant(name),
        ..Default::default()
    };

    if let Some((text, bytes)) = size_after(&all) {
        details.size = Some(text);
        details.size_bytes = bytes;
    } else if let Some(bytes) = video_size.filter(|b| *b > 0) {
        details.size = Some(format_size(bytes));
        details.size_bytes = bytes;
    }

    // Título: el archivo si se conoce; si no, la primera línea de la descripción que no sea
    // solo de etiquetas (👤, 💾…).
    let first_line = description
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !starts_with_marker(l));
    details.title = filename
        .map(str::to_string)
        .or_else(|| first_line.map(str::to_string))
        .map(|t| t.replace(['\u{2063}', '\u{200b}'], ""))
        .unwrap_or_default();
    details
}

fn starts_with_marker(line: &str) -> bool {
    line.chars()
        .next()
        .is_some_and(|c| matches!(c, '👤' | '💾' | '⚙' | '🔎' | '🌐' | '📦') || is_flag_char(c))
}

/// El número que sigue a una de las marcas ("👤 523" → 523).
fn number_after(text: &str, marks: &[char]) -> Option<u32> {
    let start = text.find(|c| marks.contains(&c))?;
    let rest = &text[start..];
    let digits: String = rest
        .chars()
        .skip(1)
        .skip_while(|c| !c.is_ascii_digit() && !c.is_alphabetic() && *c != '\n')
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// El texto que sigue a una de las marcas, hasta el fin de línea o el siguiente emoji.
fn text_after(text: &str, marks: &[char]) -> Option<String> {
    let start = text.find(|c| marks.contains(&c))?;
    let value: String = text[start..]
        .chars()
        .skip(1)
        .skip_while(|c| c.is_whitespace() || is_emoji_modifier(*c))
        .take_while(|c| *c != '\n' && !is_emoji(*c))
        .collect();
    let value = value.trim().to_string();
    (!value.is_empty()).then_some(value)
}

/// "💾 2.1 GB" o cualquier "número + GB/MB/TB" del texto.
fn size_after(text: &str) -> Option<(String, u64)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    // También pegado a la unidad ("2.1GB").
    let glued = words.iter().filter_map(|word| {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        let at = word
            .find(|c: char| c.is_alphabetic())
            .filter(|at| *at > 0)?;
        Some(word.split_at(at))
    });
    let spaced = words.windows(2).map(|pair| (pair[0], pair[1]));
    for (number, unit) in spaced.chain(glued) {
        let unit = unit.trim_matches(|c: char| !c.is_alphanumeric());
        let factor: f64 = match unit.to_ascii_uppercase().as_str() {
            "TB" | "TIB" => 1024f64.powi(4),
            "GB" | "GIB" => 1024f64.powi(3),
            "MB" | "MIB" => 1024f64.powi(2),
            _ => continue,
        };
        let number = number.trim_start_matches(|c: char| !c.is_ascii_digit());
        if let Ok(value) = number.replace(',', ".").parse::<f64>() {
            let bytes = (value * factor) as u64;
            return Some((format_size(bytes), bytes));
        }
    }
    None
}

pub fn format_size(bytes: u64) -> String {
    let gb = bytes as f64 / 1024f64.powi(3);
    if gb >= 1.0 {
        crate::i18n::decimal(format!("{gb:.1} GB"))
    } else {
        format!("{:.0} MB", bytes as f64 / 1024f64.powi(2))
    }
}

fn is_flag_char(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

fn is_emoji(c: char) -> bool {
    let c = c as u32;
    (0x1F000..=0x1FFFF).contains(&c)
        || (0x2600..=0x27BF).contains(&c)
        || (0x2B00..=0x2BFF).contains(&c)
}

fn is_emoji_modifier(c: char) -> bool {
    matches!(c as u32, 0xFE00..=0xFE0F | 0x200D)
}

/// Idiomas a partir de las banderas (🇪🇸 → Spanish) y de algunas palabras, en inglés (claves
/// que se traducen al mostrarlas y que dan la bandera, ver `flags.rs`).
fn languages(text: &str) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = vec![];
    let mut push = |name: &'static str| {
        if !found.contains(&name) {
            found.push(name);
        }
    };
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i + 1 < chars.len() {
        if is_flag_char(chars[i]) && is_flag_char(chars[i + 1]) {
            let letter = |c: char| (b'A' + (c as u32 - 0x1F1E6) as u8) as char;
            let country: String = [letter(chars[i]), letter(chars[i + 1])].iter().collect();
            if let Some(name) = country_language(&country) {
                push(name);
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    let lower = text.to_lowercase();
    let multiple = ["dual", "multi"].iter().any(|w| lower.contains(w));
    let word = |w: &str| {
        lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|part| part == w)
    };
    // "LAT" solo también puede ser letón: se toma con "Dual-Lat".
    if lower.contains("latino") || word("latam") || (multiple && word("lat")) {
        push("Spanish (Latin America)");
    }
    if word("castellano") {
        push("Spanish");
    }
    if lower.contains("multi audio") || lower.contains("multi-audio") {
        push("Multi audio");
    } else if lower.contains("dual audio") || lower.contains("dual-audio") {
        push("Dual audio");
    }
    // Primero los que más se buscan; el resto queda en el orden del addon.
    found.sort_by_key(|name| match *name {
        "English" => 0,
        "Spanish" => 1,
        "Spanish (Latin America)" => 2,
        _ => 3,
    });
    found
}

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

/// Etiquetas técnicas que aparecen en el nombre del archivo o en la descripción.
fn tags(text: &str) -> Vec<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric() && c != '+')
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let has = |options: &[&str]| words.iter().any(|w| options.contains(&w.as_str()));
    let mut tags = vec![];
    if has(&["dv", "dovi", "dolbyvision"]) || text.to_lowercase().contains("dolby vision") {
        tags.push("Dolby Vision");
    }
    if has(&["hdr", "hdr10", "hdr10+"]) {
        tags.push("HDR");
    }
    if has(&["remux"]) {
        tags.push("REMUX");
    } else if has(&["bluray", "bdrip", "brrip"]) {
        tags.push("BluRay");
    } else if has(&["webdl", "webrip", "web"]) {
        tags.push("WEB");
    }
    if has(&["hevc", "x265", "h265"]) {
        tags.push("HEVC");
    } else if has(&["av1"]) {
        tags.push("AV1");
    }
    if has(&["atmos"]) {
        tags.push("Atmos");
    }
    // "TS" (telesync) no es lo mismo que la extensión de un archivo `.ts`.
    let ts = text
        .split_whitespace()
        .map(|w| w.strip_suffix(".ts").unwrap_or(w))
        .flat_map(|w| w.split(|c: char| !c.is_alphanumeric()))
        .any(|w| w.eq_ignore_ascii_case("ts"));
    if ts || has(&["cam", "camrip", "hdcam", "hdts", "telesync"]) {
        tags.push("CAM");
    }
    tags.into_iter().map(str::to_string).collect()
}

/// "[RD+]", "[TB+]", "⚡": el servicio debrid ya tiene el archivo.
fn is_instant(name: &str) -> bool {
    name.contains('⚡')
        || name
            .split('[')
            .skip(1)
            .filter_map(|part| part.split(']').next())
            .any(|tag| tag.ends_with('+'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ts_extension_is_not_a_cam() {
        assert!(tags("Movie.2024.1080p.WEB-DL.ts\n👤 5")
            .iter()
            .all(|t| t != "CAM"));
        assert!(tags("Movie.2024.HDTS.x264.mkv").contains(&"CAM".to_string()));
        assert!(tags("Movie.2024.TS.x264.ts").contains(&"CAM".to_string()));
    }

    #[test]
    fn size_glued_to_its_unit() {
        let size = |text| size_after(text).map(|(_, bytes)| bytes);
        assert_eq!(size("Movie 1080p [1.5GB]"), Some(1024 * 1024 * 1536));
        assert_eq!(size("👤 5 💾 700MB"), size("👤 5 💾 700 MB"));
        assert_eq!(size("Movie 1080p x264 5MB/s"), None);
    }

    #[test]
    fn parses_torrentio() {
        let d = parse(
            "Torrentio\n1080p",
            "The.Matrix.1999.1080p.BluRay.x265-RARBG\n👤 523 💾 2.1 GB ⚙️ ThePirateBay\nMulti Audio / 🇬🇧 / 🇪🇸 / 🇲🇽",
            None,
            None,
        );
        assert_eq!(d.title, "The.Matrix.1999.1080p.BluRay.x265-RARBG");
        assert_eq!(d.seeders, Some(523));
        assert_eq!(d.size.as_deref(), Some("2.1 GB"));
        assert_eq!(d.origin.as_deref(), Some("ThePirateBay"));
        assert_eq!(
            d.languages,
            [
                "English",
                "Spanish",
                "Spanish (Latin America)",
                "Multi audio"
            ]
        );
        assert_eq!(d.tags, ["BluRay", "HEVC"]);
        assert!(!d.instant);
    }

    #[test]
    fn parses_debrid_and_hints() {
        let d = parse(
            "[RD+] Torrentio\n4k DV | HDR",
            "Movie 2160p\n💾 40 GB",
            Some("Movie.2160p.REMUX.mkv"),
            None,
        );
        assert!(d.instant);
        assert_eq!(d.title, "Movie.2160p.REMUX.mkv");
        assert_eq!(d.tags, ["Dolby Vision", "HDR", "REMUX"]);
        let d = parse("Addon", "", None, Some(734 * 1024 * 1024));
        assert_eq!(d.size.as_deref(), Some("734 MB"));
        assert_eq!(d.title, "");
    }

    #[test]
    fn reads_spanish_variants() {
        let of = |text: &str| parse("Addon", text, None, None).languages;
        assert_eq!(of("Show 1080p-Dual-Lat"), ["Spanish (Latin America)"]);
        assert_eq!(of("Show [Castellano]"), ["Spanish"]);
        // Inglés, español y latino primero; el resto como venía.
        assert_eq!(
            of("Multi Audio / 🇫🇷 / 🇩🇪 / 🇲🇽 / 🇪🇸 / 🇮🇹 / 🇬🇧"),
            [
                "English",
                "Spanish",
                "Spanish (Latin America)",
                "French",
                "German",
                "Italian",
                "Multi audio"
            ]
        );
        assert!(of("Show LAT Latin Kings platinum").is_empty());
    }

    #[test]
    fn detects_quality() {
        assert_eq!(Quality::of("4k HDR"), Quality::Uhd);
        assert_eq!(Quality::of("WEB 1080p"), Quality::FullHd);
        assert_eq!(Quality::of("Sin datos"), Quality::Other);
    }
}

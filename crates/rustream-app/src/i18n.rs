//! Idioma de la interfaz.
//!
//! Los textos del código están en inglés. Las traducciones están en
//! `lang/<idioma>/LC_MESSAGES/rustream-app.po`, el mismo archivo que usa Slint para `@tr(...)`
//! (compilado sin contexto en `build.rs`; los plurales, solo en Slint): así cada texto se traduce una sola vez, sea de la
//! interfaz o de Rust. En Rust se usa [`tr`] para un texto fijo y [`trf`] para uno con `{}`.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

const SPANISH_PO: &str = include_str!("../lang/es/LC_MESSAGES/rustream-app.po");

/// Valor del ajuste `language`: el idioma del sistema.
pub const AUTO: &str = "auto";
/// Valores del ajuste `language`, en el orden de los botones de Ajustes.
pub const CHOICES: [&str; 3] = [AUTO, "en", "es"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English,
    Spanish,
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// El idioma que corresponde al ajuste (`auto`, `en` o `es`).
pub fn resolve(setting: &str) -> Language {
    match setting {
        "en" => Language::English,
        "es" => Language::Spanish,
        _ => system_language(),
    }
}

fn system_language() -> Language {
    match sys_locale::get_locale() {
        Some(locale) if locale.to_ascii_lowercase().starts_with("es") => Language::Spanish,
        _ => Language::English,
    }
}

/// Cambia el idioma de los textos de Rust y de la interfaz. Hay que llamarla después de crear la
/// ventana (Slint lo pide así).
pub fn apply(setting: &str) {
    let language = resolve(setting);
    CURRENT.store(language as u8, Ordering::Relaxed);
    let code = match language {
        Language::English => "en",
        Language::Spanish => "es",
    };
    if let Err(error) = slint::select_bundled_translation(code) {
        eprintln!("[i18n] no se pudo elegir el idioma {code}: {error:?}");
    }
}

pub fn current() -> Language {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Language::Spanish,
        _ => Language::English,
    }
}

/// Traduce un texto fijo al idioma actual (si no hay traducción, queda en inglés).
pub fn tr(english: &'static str) -> &'static str {
    match current() {
        Language::English => english,
        Language::Spanish => spanish(english).unwrap_or(english),
    }
}

/// Traduce un texto con `{}` y los reemplaza, en orden, por `args`.
pub fn trf(english: &'static str, args: &[&dyn Display]) -> String {
    let mut out = String::new();
    let mut args = args.iter();
    let mut parts = tr(english).split("{}");
    if let Some(first) = parts.next() {
        out.push_str(first);
    }
    for part in parts {
        if let Some(arg) = args.next() {
            out.push_str(&arg.to_string());
        }
        out.push_str(part);
    }
    out
}

/// Traduce el error de otro módulo (el servidor de torrents o mpv), que llega ya escrito en
/// inglés. Si no se conoce, queda como está.
pub fn tr_error(error: &dyn Display) -> String {
    let text = error.to_string();
    match current() {
        Language::Spanish => spanish(&text).map_or(text, str::to_string),
        Language::English => text,
    }
}

/// Un número ya escrito con punto decimal ("2.4"), con la coma en español ("2,4").
pub fn decimal(text: String) -> String {
    match current() {
        Language::English => text,
        Language::Spanish => text.replace('.', ","),
    }
}

/// La traducción al español de un texto, sin mirar el idioma actual (por ejemplo, para leer
/// ajustes que se guardaron en español).
pub fn spanish(english: &str) -> Option<&'static str> {
    static TABLE: OnceLock<HashMap<String, String>> = OnceLock::new();
    TABLE
        .get_or_init(|| parse_po(SPANISH_PO))
        .get(english)
        .map(String::as_str)
}

/// Lee los pares `msgid` / `msgstr` de un archivo .po (sin plurales ni contexto).
fn parse_po(text: &str) -> HashMap<String, String> {
    #[derive(PartialEq)]
    enum Field {
        None,
        Id,
        Str,
    }
    let mut table = HashMap::new();
    let (mut id, mut value, mut field) = (String::new(), String::new(), Field::None);
    let mut flush = |id: &mut String, value: &mut String| {
        if !id.is_empty() && !value.is_empty() {
            table.insert(std::mem::take(id), std::mem::take(value));
        }
        id.clear();
        value.clear();
    };
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("msgid ") {
            flush(&mut id, &mut value);
            id = unquote(rest);
            field = Field::Id;
        } else if let Some(rest) = line
            .strip_prefix("msgstr ")
            .or_else(|| line.strip_prefix("msgstr[0] "))
        {
            // Con plurales, Rust solo usa la forma singular (msgstr[0]).
            value = unquote(rest);
            field = Field::Str;
        } else if line.starts_with("msgid_plural ") || line.starts_with("msgstr[") {
            field = Field::None;
        } else if line.starts_with('"') {
            match field {
                Field::Id => id.push_str(&unquote(line)),
                Field::Str => value.push_str(&unquote(line)),
                Field::None => {}
            }
        } else if line.is_empty() || line.starts_with('#') {
            field = Field::None;
        }
    }
    flush(&mut id, &mut value);
    table
}

fn unquote(text: &str) -> String {
    let inner = text
        .trim()
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or("");
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_po() {
        let po = "msgid \"\"\nmsgstr \"Content-Type: text/plain\\n\"\n\n#: x\nmsgid \"Home\"\nmsgstr \"Inicio\"\n\nmsgid \"Say \\\"hi\\\"\"\nmsgstr \"\"\n\"Decí \"\n\"\\\"hola\\\"\"\n";
        let table = parse_po(po);
        assert_eq!(table.get("Home").map(String::as_str), Some("Inicio"));
        assert_eq!(
            table.get("Say \"hi\"").map(String::as_str),
            Some("Decí \"hola\"")
        );
        assert!(!table.contains_key(""));
    }

    #[test]
    fn formats() {
        CURRENT.store(Language::English as u8, Ordering::Relaxed);
        assert_eq!(trf("Version {}", &[&"1.2"]), "Version 1.2");
        assert_eq!(spanish("Version {}"), Some("Versión {}"));
    }

    /// Los errores del servidor de torrents y de mpv que se muestran también se traducen.
    #[test]
    fn other_modules_errors_are_translated() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let server = std::fs::read_to_string(root.join("../rustream-server/src/lib.rs")).unwrap();
        let mut texts: Vec<String> = rustream_player::ERROR_TEXTS
            .iter()
            .map(|(_, text)| text.to_string())
            .collect();
        for (start, marker) in server.match_indices(".context(") {
            let rest = server[start + marker.len()..].trim_start();
            let rest = rest.strip_prefix('"').expect("un texto fijo");
            texts.push(rest[..find_closing_quote(rest).unwrap()].to_string());
        }
        assert!(texts.len() > 10);
        for text in texts {
            assert!(spanish(&text).is_some(), "sin traducción: {text}");
        }
    }

    /// Cada texto de `tr(...)`, `trf(...)` y `@tr(...)` tiene que estar traducido en el .po.
    #[test]
    fn every_text_is_translated() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut missing = vec![];
        for dir in ["src", "ui"] {
            for entry in std::fs::read_dir(root.join(dir)).unwrap() {
                let path = entry.unwrap().path();
                // Solo los archivos de código (no `ui/fonts/` ni otros recursos).
                if !matches!(
                    path.extension().and_then(|e| e.to_str()),
                    Some("rs" | "slint")
                ) {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                for marker in ["tr(\"", "trf(\""] {
                    for (start, _) in text.match_indices(marker) {
                        // `tr(` o `@tr(` sueltos, no el final de otra función (`get_str("…")`).
                        let before = text[..start].chars().next_back();
                        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                            continue;
                        }
                        let rest = &text[start + marker.len()..];
                        let Some(end) = find_closing_quote(rest) else {
                            continue;
                        };
                        let english = unquote(&format!("\"{}\"", &rest[..end]));
                        if spanish(&english).is_none() {
                            missing.push(format!("{}: {english}", path.display()));
                        }
                    }
                }
            }
        }
        missing.sort();
        missing.dedup();
        assert!(
            missing.is_empty(),
            "sin traducción:\n{}",
            missing.join("\n")
        );
    }

    fn find_closing_quote(text: &str) -> Option<usize> {
        let mut escaped = false;
        for (i, c) in text.char_indices() {
            match c {
                '\\' if !escaped => escaped = true,
                '"' if !escaped => return Some(i),
                _ => escaped = false,
            }
        }
        None
    }
}

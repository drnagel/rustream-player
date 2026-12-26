//! Saca los subtítulos de texto que vienen dentro de un archivo (MKV/WebM o MP4) y los pasa a
//! WebVTT, para mandarlos al Chromecast: su receptor estándar no lee las pistas del archivo.
//!
//! Los subtítulos están repartidos por todo el video. En un archivo del disco se recorre entero,
//! saltando el video y el audio. En uno remoto eso sería bajarlo completo, así que solo se leen
//! los pedazos que indica el índice del archivo (los `Cues` de MKV o las tablas de MP4).

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::cast;

/// De dónde se lee el video.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    File(PathBuf),
    Url(String),
}

#[derive(Debug)]
pub enum Error {
    /// Subtítulos que son imágenes (PGS, VobSub): no se pueden pasar a texto.
    Images,
    /// No está la pista, el formato no se conoce o el archivo remoto no tiene índice.
    Unavailable,
    Io(io::Error),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::Io(error)
    }
}

/// Un subtítulo: inicio y fin en milisegundos, y el texto ya listo para WebVTT.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    start: u64,
    end: Option<u64>,
    text: String,
}

/// La pista de subtítulos número `ordinal` (0 = la primera del archivo), como WebVTT.
pub fn extract(source: &Source, ordinal: usize) -> Result<String, Error> {
    let lines = match source {
        Source::File(path) => read(BufReader::new(File::open(path)?), ordinal, true)?,
        Source::Url(url) => read(HttpFile::open(url)?, ordinal, false)?,
    };
    if lines.is_empty() {
        return Err(Error::Unavailable);
    }
    Ok(to_vtt(lines))
}

/// Un subtítulo suelto en el disco (SRT, WebVTT o ASS), como WebVTT.
pub fn read_external(path: &Path) -> io::Result<String> {
    let text = decode(std::fs::read(path)?);
    let is_ass = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ass" | "ssa"));
    Ok(if is_ass {
        to_vtt(ass_file(&text))
    } else {
        cast::to_vtt(&text)
    })
}

/// UTF-8 o, si no lo es, Latin-1 (los subtítulos viejos), byte a byte.
pub fn decode(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes)
        .unwrap_or_else(|error| error.as_bytes().iter().map(|&b| b as char).collect())
}

fn read<R: Read + Seek>(mut reader: R, ordinal: usize, scan: bool) -> Result<Vec<Line>, Error> {
    let mut magic = [0u8; 8];
    reader.read_exact(&mut magic)?;
    reader.seek(SeekFrom::Start(0))?;
    if magic[..4] == [0x1a, 0x45, 0xdf, 0xa3] {
        mkv::read(&mut reader, ordinal, scan)
    } else if &magic[4..] == b"ftyp" {
        mp4::read(&mut reader, ordinal)
    } else {
        Err(Error::Unavailable)
    }
}

fn to_vtt(mut lines: Vec<Line>) -> String {
    let time = |ms: u64| {
        format!(
            "{:02}:{:02}:{:02}.{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    };
    lines.sort_by_key(|line| line.start);
    lines.dedup();
    let mut out = String::from("WEBVTT\n\n");
    for (i, line) in lines.iter().enumerate() {
        // Sin duración, dura hasta el siguiente (4 segundos como mucho).
        let end = line.end.unwrap_or_else(|| {
            let next = lines[i + 1..].iter().find(|n| n.start > line.start);
            next.map_or(u64::MAX, |n| n.start).min(line.start + 4000)
        });
        if line.text.is_empty() || end <= line.start {
            continue;
        }
        out.push_str(&format!(
            "{} --> {}\n{}\n\n",
            time(line.start),
            time(end),
            line.text
        ));
    }
    out
}

/// Deja el texto listo para WebVTT: sin etiquetas que no entiende (`<font>`, `{\an8}`) ni líneas
/// vacías, que cortarían el subtítulo.
fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let skipped = match c {
            '{' if rest.starts_with("{\\") => rest.find('}').map(|end| end + 1),
            '<' => rest.find('>').and_then(|end| {
                let tag = &rest[..=end];
                let name = tag.trim_matches(['<', '>', '/']).to_ascii_lowercase();
                if matches!(name.as_str(), "i" | "b" | "u") {
                    out.push_str(&tag.to_ascii_lowercase());
                    return Some(end + 1);
                }
                name.starts_with(|c: char| c.is_ascii_alphabetic())
                    .then_some(end + 1)
            }),
            _ => None,
        };
        match skipped {
            Some(count) => rest = &rest[count..],
            None => {
                match c {
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '&' if !is_entity(rest) => out.push_str("&amp;"),
                    '\r' | '\0' => {}
                    c => out.push(c),
                }
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    let lines: Vec<&str> = out
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines.join("\n")
}

fn is_entity(text: &str) -> bool {
    ["&amp;", "&lt;", "&gt;", "&nbsp;", "&lrm;", "&rlm;"]
        .iter()
        .any(|entity| text.starts_with(entity))
}

/// El texto de una línea tal como está en un MKV, listo para mostrar.
pub fn line_text(text: &str, ass: bool) -> String {
    if !ass {
        return clean(text);
    }
    // ReadOrder, Layer, Style, Name, MarginL, MarginR, MarginV, Effect, Text
    ass_text(text.splitn(9, ',').nth(8).unwrap_or_default())
}

/// El texto de una línea de ASS, sin estilos ni dibujos.
fn ass_text(text: &str) -> String {
    // `{\p1}` empieza un dibujo vectorial: no es texto.
    let drawing = text
        .match_indices("\\p")
        .any(|(i, _)| matches!(text.as_bytes().get(i + 2), Some(b'1'..=b'9')));
    if drawing {
        return String::new();
    }
    // En ASS, lo que está entre llaves nunca se muestra, aunque no empiece con `\`.
    let mut plain = String::new();
    let mut inside = false;
    for c in text.chars() {
        match c {
            '{' => inside = true,
            '}' if inside => inside = false,
            c if !inside => plain.push(c),
            _ => {}
        }
    }
    clean(
        &plain
            .replace("\\N", "\n")
            .replace("\\n", "\n")
            .replace("\\h", " "),
    )
}

/// Las líneas `Dialogue:` de un archivo .ass.
fn ass_file(text: &str) -> Vec<Line> {
    let time = |text: &str| -> Option<u64> {
        // 0:01:02.34
        let mut parts = text.trim().splitn(3, ':');
        let hours: u64 = parts.next()?.parse().ok()?;
        let minutes: u64 = parts.next()?.parse().ok()?;
        let seconds: f64 = parts.next()?.parse().ok()?;
        Some((hours * 60 + minutes) * 60_000 + (seconds * 1000.0).round() as u64)
    };
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.strip_prefix("Dialogue:")?.splitn(10, ',').collect();
            Some(Line {
                start: time(fields.get(1)?)?,
                end: Some(time(fields.get(2)?)?),
                text: ass_text(fields.get(9)?),
            })
        })
        .collect()
}

fn bad(message: &str) -> Error {
    Error::Io(io::Error::new(io::ErrorKind::InvalidData, message))
}

fn read_vec<R: Read>(reader: &mut R, size: u64, limit: u64) -> Result<Vec<u8>, Error> {
    if size > limit {
        return Err(bad("element too large"));
    }
    let mut data = vec![0u8; size as usize];
    reader.read_exact(&mut data)?;
    Ok(data)
}

mod mkv {
    use super::*;

    const SEGMENT: u32 = 0x1853_8067;
    const SEEK_HEAD: u32 = 0x114d_9b74;
    const INFO: u32 = 0x1549_a966;
    const TRACKS: u32 = 0x1654_ae6b;
    const CUES: u32 = 0x1c53_bb6b;
    const CLUSTER: u32 = 0x1f43_b675;
    const TIMESTAMP: u32 = 0xe7;
    const SIMPLE_BLOCK: u32 = 0xa3;
    const BLOCK_GROUP: u32 = 0xa0;
    const BLOCK: u32 = 0xa1;
    const BLOCK_DURATION: u32 = 0x9b;
    /// Tamaño "desconocido" (videos grabados en vivo).
    const UNKNOWN: u64 = u64::MAX;
    /// Tope para lo que se carga en memoria: índices y subtítulos.
    const LIMIT: u64 = 64 << 20;

    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Format {
        Text,
        Ass,
    }

    #[derive(Clone, Debug)]
    enum Compression {
        None,
        Zlib,
        /// Bytes iguales en todos los bloques, guardados una sola vez.
        Header(Vec<u8>),
    }

    struct Track {
        number: u64,
        format: Format,
        compression: Compression,
        /// Nanosegundos por unidad de tiempo.
        scale: u64,
    }

    /// Un número de largo variable. Con `keep`, conserva la marca de largo (así son los ID).
    fn vint<R: Read>(reader: &mut R, keep: bool) -> io::Result<u64> {
        let mut first = [0u8; 1];
        reader.read_exact(&mut first)?;
        let length = first[0].leading_zeros() as usize;
        if length > 7 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid EBML"));
        }
        let mut value = u64::from(first[0]);
        if !keep {
            value &= (1 << (7 - length)) - 1;
        }
        let mut ones = !keep && value == (1 << (7 - length)) - 1;
        let mut rest = [0u8; 7];
        reader.read_exact(&mut rest[..length])?;
        for byte in &rest[..length] {
            ones &= *byte == 0xff;
            value = (value << 8) | u64::from(*byte);
        }
        Ok(if ones { UNKNOWN } else { value })
    }

    fn header<R: Read>(reader: &mut R) -> io::Result<(u32, u64)> {
        let id = vint(reader, true)? as u32;
        Ok((id, vint(reader, false)?))
    }

    /// Los elementos hijos de un elemento ya cargado en memoria.
    fn children(data: &[u8]) -> Vec<(u32, &[u8])> {
        let mut out = vec![];
        let mut rest = data;
        while let Ok((id, size)) = header(&mut rest) {
            let size = usize::try_from(size).unwrap_or(usize::MAX).min(rest.len());
            out.push((id, &rest[..size]));
            rest = &rest[size..];
        }
        out
    }

    fn uint(data: &[u8]) -> u64 {
        data.iter().take(8).fold(0, |n, b| (n << 8) | u64::from(*b))
    }

    fn child(data: &[u8], id: u32) -> Option<&[u8]> {
        children(data)
            .into_iter()
            .find(|(i, _)| *i == id)
            .map(|(_, d)| d)
    }

    fn number(data: &[u8], id: u32) -> Option<u64> {
        child(data, id).map(uint)
    }

    pub(super) fn read<R: Read + Seek>(
        reader: &mut R,
        ordinal: usize,
        scan_file: bool,
    ) -> Result<Vec<Line>, Error> {
        let (_, size) = header(reader)?;
        reader.seek_relative(size as i64)?;
        let (id, _) = header(reader)?;
        if id != SEGMENT {
            return Err(Error::Unavailable);
        }
        let segment = reader.stream_position()?;

        // Lo que va antes del primer cluster: tiempos, pistas y dónde está el índice.
        let mut scale = 1_000_000;
        let mut tracks = None;
        let mut cues_at = None;
        let mut tracks_at = None;
        let mut cues = None;
        let first_cluster = loop {
            let at = reader.stream_position()?;
            let (id, size) = match header(reader) {
                Ok(found) => found,
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break at,
                Err(e) => return Err(e.into()),
            };
            match id {
                CLUSTER => break at,
                INFO => {
                    let data = read_vec(reader, size, LIMIT)?;
                    scale = number(&data, 0x2a_d7b1).filter(|n| *n > 0).unwrap_or(scale);
                }
                TRACKS => tracks = Some(read_vec(reader, size, LIMIT)?),
                CUES => cues = Some(read_vec(reader, size, LIMIT)?),
                SEEK_HEAD => {
                    let data = read_vec(reader, size, LIMIT)?;
                    for (_, seek) in children(&data).iter().filter(|(id, _)| *id == 0x4dbb) {
                        let position = number(seek, 0x53ac).map(|p| segment + p);
                        match number(seek, 0x53ab).map(|id| id as u32) {
                            Some(CUES) => cues_at = position,
                            Some(TRACKS) => tracks_at = position,
                            _ => {}
                        }
                    }
                }
                _ if size == UNKNOWN => return Err(Error::Unavailable),
                _ => reader.seek_relative(size as i64)?,
            }
        };
        let mut load = |at: Option<u64>, wanted: u32| -> Result<Option<Vec<u8>>, Error> {
            let Some(at) = at else { return Ok(None) };
            reader.seek(SeekFrom::Start(at))?;
            let (id, size) = header(reader)?;
            if id != wanted {
                return Ok(None);
            }
            read_vec(reader, size, LIMIT).map(Some)
        };
        if tracks.is_none() {
            tracks = load(tracks_at, TRACKS)?;
        }
        let track = find_track(&tracks.ok_or(Error::Unavailable)?, ordinal, scale)?;
        if scan_file {
            reader.seek(SeekFrom::Start(first_cluster))?;
            return scan(reader, &track);
        }
        if cues.is_none() {
            cues = load(cues_at, CUES)?;
        }
        indexed(reader, &track, &cues.ok_or(Error::Unavailable)?, segment)
    }

    fn find_track(tracks: &[u8], ordinal: usize, scale: u64) -> Result<Track, Error> {
        let entry = children(tracks)
            .into_iter()
            .filter(|(id, _)| *id == 0xae)
            .map(|(_, entry)| entry)
            .filter(|entry| number(entry, 0x83) == Some(0x11))
            .nth(ordinal)
            .ok_or(Error::Unavailable)?;
        let codec = String::from_utf8_lossy(child(entry, 0x86).unwrap_or_default()).into_owned();
        let format = match codec.trim_end_matches('\0') {
            "S_TEXT/UTF8" | "S_TEXT/ASCII" | "S_TEXT/WEBVTT" => Format::Text,
            "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA" => Format::Ass,
            "S_HDMV/PGS" | "S_VOBSUB" | "S_DVBSUB" | "S_IMAGE/BMP" => return Err(Error::Images),
            _ => return Err(Error::Unavailable),
        };
        let encoding = child(entry, 0x6d80).and_then(|all| child(all, 0x6240));
        let compression = match encoding {
            None => Compression::None,
            // 1 = cifrado.
            Some(encoding) if number(encoding, 0x5033) == Some(1) => {
                return Err(Error::Unavailable)
            }
            Some(encoding) => {
                let settings = child(encoding, 0x5034).unwrap_or_default();
                match number(settings, 0x4254).unwrap_or(0) {
                    0 => Compression::Zlib,
                    3 => Compression::Header(child(settings, 0x4255).unwrap_or_default().to_vec()),
                    _ => return Err(Error::Unavailable),
                }
            }
        };
        Ok(Track {
            number: number(entry, 0xd7).ok_or(Error::Unavailable)?,
            format,
            compression,
            scale,
        })
    }

    impl Track {
        fn ms(&self, units: u64) -> u64 {
            (u128::from(units) * u128::from(self.scale) / 1_000_000) as u64
        }

        /// Un bloque: pista, tiempo relativo al cluster (2 bytes), banderas y los datos.
        /// `None` si es de otra pista.
        fn line(&self, block: &[u8], cluster: u64, duration: Option<u64>) -> Option<Line> {
            let mut data = block;
            if vint(&mut data, false).ok()? != self.number || data.len() < 3 {
                return None;
            }
            let relative = i64::from(i16::from_be_bytes([data[0], data[1]]));
            let start = cluster.saturating_add_signed(relative);
            let data = &data[3..];
            let bytes = match &self.compression {
                Compression::None => data.to_vec(),
                Compression::Header(prefix) => [prefix.as_slice(), data].concat(),
                Compression::Zlib => {
                    let mut out = vec![];
                    flate2::read::ZlibDecoder::new(data)
                        .take(LIMIT)
                        .read_to_end(&mut out)
                        .ok()?;
                    out
                }
            };
            let text = String::from_utf8_lossy(&bytes);
            Some(Line {
                start: self.ms(start),
                end: duration.map(|d| self.ms(start.saturating_add(d))),
                text: line_text(&text, self.format == Format::Ass),
            })
        }

        /// Un `BlockGroup` completo.
        fn group(&self, group: &[u8], cluster: u64) -> Option<Line> {
            self.line(child(group, BLOCK)?, cluster, number(group, BLOCK_DURATION))
        }
    }

    /// Recorre el archivo desde donde está `reader`. Los contenedores se "abren" y el resto se
    /// saltea, así también funciona con clusters de tamaño desconocido.
    fn scan<R: Read + Seek>(reader: &mut R, track: &Track) -> Result<Vec<Line>, Error> {
        let mut lines: Vec<Line> = vec![];
        let mut cluster = 0;
        // El bloque del grupo abierto, si es de la pista (falta su duración).
        let mut in_group = false;
        loop {
            let step = (|| -> Result<(), Error> {
                let (id, size) = header(reader)?;
                match id {
                    CLUSTER => in_group = false,
                    BLOCK_GROUP => in_group = false,
                    TIMESTAMP => cluster = uint(&read_vec(reader, size, 8)?),
                    BLOCK_DURATION => {
                        let duration = uint(&read_vec(reader, size, 8)?);
                        if let Some(line) = lines.last_mut().filter(|_| in_group) {
                            line.end = Some(line.start + track.ms(duration));
                        }
                    }
                    BLOCK | SIMPLE_BLOCK => {
                        // Con el principio alcanza para saber de qué pista es.
                        let mut data = read_vec(reader, size.min(8), 8)?;
                        let rest = size - data.len() as u64;
                        if vint(&mut data.as_slice(), false)? == track.number {
                            data.extend(read_vec(reader, rest, LIMIT)?);
                            if let Some(line) = track.line(&data, cluster, None) {
                                lines.push(line);
                                in_group = id == BLOCK;
                            }
                        } else {
                            in_group = false;
                            reader.seek_relative(rest as i64)?;
                        }
                    }
                    _ => reader.seek_relative(i64::try_from(size).map_err(|_| bad("size"))?)?,
                }
                Ok(())
            })();
            match step {
                Ok(()) => {}
                // El final, o un archivo cortado o dañado: sirve lo que se haya leído.
                Err(Error::Io(e)) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(lines),
                Err(_) if !lines.is_empty() => return Ok(lines),
                Err(error) => return Err(error),
            }
        }
    }

    /// Lee solo los bloques que indica el índice.
    fn indexed<R: Read + Seek>(
        reader: &mut R,
        track: &Track,
        cues: &[u8],
        segment: u64,
    ) -> Result<Vec<Line>, Error> {
        // (cluster, posición del bloque dentro del cluster, duración)
        let mut places = vec![];
        for (_, point) in children(cues).into_iter().filter(|(id, _)| *id == 0xbb) {
            for (_, position) in children(point).into_iter().filter(|(id, _)| *id == 0xb7) {
                if number(position, 0xf7) != Some(track.number) {
                    continue;
                }
                let (Some(cluster), Some(block)) = (number(position, 0xf1), number(position, 0xf0))
                else {
                    return Err(Error::Unavailable);
                };
                places.push((segment + cluster, block, number(position, 0xb2)));
            }
        }
        places.sort();
        places.dedup();

        let mut lines = vec![];
        // Inicio del contenido y tiempo del último cluster leído.
        let mut current: Option<(u64, u64, u64)> = None;
        for (cluster, block, duration) in places {
            let (content, time) = match current {
                Some((at, content, time)) if at == cluster => (content, time),
                _ => {
                    reader.seek(SeekFrom::Start(cluster))?;
                    if header(reader)?.0 != CLUSTER {
                        return Err(Error::Unavailable);
                    }
                    let content = reader.stream_position()?;
                    // El tiempo va primero (antes puede haber un CRC o relleno).
                    let time = loop {
                        let (id, size) = header(reader)?;
                        match id {
                            TIMESTAMP => break uint(&read_vec(reader, size, 8)?),
                            BLOCK_GROUP | SIMPLE_BLOCK | CLUSTER => return Err(Error::Unavailable),
                            _ => drop(read_vec(reader, size, 1 << 20)?),
                        }
                    };
                    current = Some((cluster, content, time));
                    (content, time)
                }
            };
            reader.seek(SeekFrom::Start(content + block))?;
            let (id, size) = header(reader)?;
            let line = match id {
                BLOCK_GROUP => track.group(&read_vec(reader, size, 1 << 20)?, time),
                SIMPLE_BLOCK => track.line(&read_vec(reader, size, 1 << 20)?, time, duration),
                _ => None,
            };
            lines.extend(line.map(|mut line| {
                line.end = line
                    .end
                    .or_else(|| duration.map(|d| line.start + track.ms(d)));
                line
            }));
        }
        Ok(lines)
    }
}

mod mp4 {
    use super::*;

    /// Tope para el índice (`moov`) de una película larga.
    const LIMIT: u64 = 128 << 20;

    fn be32(data: &[u8], at: usize) -> Option<u64> {
        let bytes = data.get(at..at + 4)?;
        Some(u64::from(u32::from_be_bytes(bytes.try_into().ok()?)))
    }

    fn be64(data: &[u8], at: usize) -> Option<u64> {
        Some((be32(data, at)? << 32) | be32(data, at + 4)?)
    }

    /// Las cajas que hay dentro de `data`: tipo y contenido.
    fn boxes(data: &[u8]) -> Vec<(&[u8], &[u8])> {
        let mut out = vec![];
        let mut rest = data;
        while let (Some(size), Some(kind)) = (be32(rest, 0), rest.get(4..8)) {
            let (start, size) = match size {
                0 => (8, rest.len()),
                1 => (16, be64(rest, 8).unwrap_or(0) as usize),
                size => (8, size as usize),
            };
            let Some(content) = rest.get(start..size) else {
                break;
            };
            out.push((kind, content));
            rest = &rest[size..];
        }
        out
    }

    fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
        path.iter().try_fold(data, |data, kind| {
            boxes(data)
                .into_iter()
                .find(|(k, _)| k == kind)
                .map(|(_, content)| content)
        })
    }

    pub(super) fn read<R: Read + Seek>(reader: &mut R, ordinal: usize) -> Result<Vec<Line>, Error> {
        let moov = loop {
            let mut head = [0u8; 16];
            match reader.read_exact(&mut head[..8]) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                    return Err(Error::Unavailable)
                }
                Err(e) => return Err(e.into()),
            }
            let mut size = be32(&head, 0).unwrap_or(0);
            let mut used = 8;
            if size == 1 {
                reader.read_exact(&mut head[8..])?;
                size = be64(&head, 8).unwrap_or(0);
                used = 16;
            }
            let content = size.checked_sub(used).ok_or(Error::Unavailable)?;
            if &head[4..8] == b"moov" {
                break read_vec(reader, content, LIMIT)?;
            }
            reader.seek_relative(i64::try_from(content).map_err(|_| bad("size"))?)?;
        };
        let traks: Vec<&[u8]> = boxes(&moov)
            .into_iter()
            .filter(|(kind, _)| *kind == b"trak")
            .map(|(_, content)| content)
            .collect();
        // Las pistas de texto que son la lista de capítulos no son subtítulos.
        let chapters: Vec<u64> = traks
            .iter()
            .filter_map(|trak| find(trak, &[b"tref", b"chap"]))
            .flat_map(|ids| (0..ids.len() / 4).filter_map(|i| be32(ids, i * 4)))
            .collect();
        let id = |trak: &[u8]| {
            let header = find(trak, &[b"tkhd"])?;
            be32(header, if header.first() == Some(&1) { 20 } else { 12 })
        };
        let trak = traks
            .into_iter()
            .filter(|trak| {
                let kind = find(trak, &[b"mdia", b"hdlr"]).and_then(|h| h.get(8..12));
                matches!(kind, Some(b"sbtl" | b"subt" | b"text" | b"subp"))
                    && id(trak).is_none_or(|id| !chapters.contains(&id))
            })
            .nth(ordinal)
            .ok_or(Error::Unavailable)?;
        let table = find(trak, &[b"mdia", b"minf", b"stbl"]).ok_or(Error::Unavailable)?;
        let codec = find(table, &[b"stsd"]).and_then(|d| d.get(12..16));
        match codec {
            Some(b"tx3g" | b"text") => {}
            Some(b"mp4s") => return Err(Error::Images),
            _ => return Err(Error::Unavailable),
        }
        let scale = |header: &[u8]| {
            be32(header, if header.first() == Some(&1) { 20 } else { 12 }).filter(|n| *n > 0)
        };
        let units = find(trak, &[b"mdia", b"mdhd"])
            .and_then(scale)
            .ok_or(Error::Unavailable)?;
        let movie_units = find(&moov, &[b"mvhd"]).and_then(scale).unwrap_or(1000);
        let delay = find(trak, &[b"edts", b"elst"]).map_or(0, start_delay) * 1000 / movie_units;

        let mut lines = vec![];
        let mut time = 0u64;
        for (offset, size, duration) in samples(table).ok_or(Error::Unavailable)? {
            let start = delay + time * 1000 / units;
            time += duration;
            // Dos bytes con el largo y el texto; vacío = pausa entre subtítulos.
            if size <= 2 {
                continue;
            }
            reader.seek(SeekFrom::Start(offset))?;
            let data = read_vec(reader, size, 1 << 20)?;
            let length = usize::from(u16::from_be_bytes([data[0], data[1]]));
            let text = data.get(2..2 + length).unwrap_or(&data[2..]);
            lines.push(Line {
                start,
                end: Some(delay + time * 1000 / units),
                text: clean(&String::from_utf8_lossy(text)),
            });
        }
        Ok(lines)
    }

    /// Lo que se atrasa la pista: los tramos vacíos al principio de la lista de edición.
    fn start_delay(list: &[u8]) -> u64 {
        let wide = list.first() == Some(&1);
        let entry = if wide { 20 } else { 12 };
        let count = be32(list, 4).unwrap_or(0) as usize;
        let mut delay = 0;
        for i in 0..count {
            let at = 8 + i * entry;
            let (duration, empty) = if wide {
                (be64(list, at), be64(list, at + 8) == Some(u64::MAX))
            } else {
                let media = be32(list, at + 4);
                (be32(list, at), media == Some(u64::from(u32::MAX)))
            };
            match duration {
                Some(duration) if empty => delay += duration,
                _ => break,
            }
        }
        delay
    }

    /// Posición, tamaño y duración de cada muestra.
    fn samples(table: &[u8]) -> Option<Vec<(u64, u64, u64)>> {
        let sizes = find(table, &[b"stsz"])?;
        let fixed = be32(sizes, 4)?;
        let count = be32(sizes, 8)? as usize;
        let size = |i: usize| match fixed {
            0 => be32(sizes, 12 + i * 4),
            fixed => Some(fixed),
        };

        let times = find(table, &[b"stts"])?;
        let mut durations = vec![];
        for i in 0..be32(times, 4)? as usize {
            let run = be32(times, 8 + i * 8)? as usize;
            let duration = be32(times, 12 + i * 8)?;
            durations.extend(std::iter::repeat_n(duration, run.min(count)));
        }

        let chunks: Vec<u64> = match find(table, &[b"stco"]) {
            Some(data) => (0..be32(data, 4)? as usize)
                .map(|i| be32(data, 8 + i * 4))
                .collect::<Option<_>>()?,
            None => {
                let data = find(table, &[b"co64"])?;
                (0..be32(data, 4)? as usize)
                    .map(|i| be64(data, 8 + i * 8))
                    .collect::<Option<_>>()?
            }
        };
        let map = find(table, &[b"stsc"])?;
        let runs: Vec<(u64, u64)> = (0..be32(map, 4)? as usize)
            .map(|i| Some((be32(map, 8 + i * 12)?, be32(map, 12 + i * 12)?)))
            .collect::<Option<_>>()?;

        let mut out = vec![];
        for (i, chunk) in chunks.iter().enumerate() {
            let number = i as u64 + 1;
            let (_, per_chunk) = runs.iter().rev().find(|(first, _)| *first <= number)?;
            let mut offset = *chunk;
            for _ in 0..*per_chunk {
                let index = out.len();
                if index >= count {
                    return Some(out);
                }
                let size = size(index)?;
                out.push((offset, size, durations.get(index).copied().unwrap_or(0)));
                offset += size;
            }
        }
        Some(out)
    }
}

/// Un archivo remoto que se lee por pedazos (cabecera `Range`).
struct HttpFile {
    client: reqwest::blocking::Client,
    url: String,
    length: u64,
    position: u64,
    buffer: Vec<u8>,
    /// Posición del archivo donde empieza `buffer`.
    start: u64,
    chunk: u64,
}

const MIN_CHUNK: u64 = 16 << 10;
const MAX_CHUNK: u64 = 1 << 20;

impl HttpFile {
    fn open(url: &str) -> Result<Self, Error> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(io::Error::other)?;
        let mut file = HttpFile {
            client,
            url: url.to_string(),
            length: u64::MAX,
            position: 0,
            buffer: vec![],
            start: 0,
            chunk: 64 << 10,
        };
        file.fetch()?;
        Ok(file)
    }

    fn fetch(&mut self) -> io::Result<()> {
        // Si se lee de corrido, pedazos cada vez más grandes; al saltar, chicos otra vez.
        let sequential = self.position == self.start + self.buffer.len() as u64;
        if !self.buffer.is_empty() {
            self.chunk = if sequential {
                (self.chunk * 2).min(MAX_CHUNK)
            } else {
                MIN_CHUNK
            };
        }
        let end = self.position.saturating_add(self.chunk).min(self.length) - 1;
        let response = self
            .client
            .get(&self.url)
            .header("Range", format!("bytes={}-{end}", self.position))
            .send()
            .map_err(io::Error::other)?;
        if response.status().as_u16() != 206 {
            return Err(io::Error::other(format!("HTTP {}", response.status())));
        }
        self.length = response
            .headers()
            .get("Content-Range")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit('/').next())
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| io::Error::other("no Content-Range"))?;
        self.start = self.position;
        self.buffer = response.bytes().map_err(io::Error::other)?.to_vec();
        Ok(())
    }
}

impl Read for HttpFile {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.position >= self.length || out.is_empty() {
            return Ok(0);
        }
        let inside =
            |f: &Self| f.position >= f.start && f.position < f.start + f.buffer.len() as u64;
        if !inside(self) {
            self.fetch()?;
            if !inside(self) {
                return Ok(0);
            }
        }
        let from = (self.position - self.start) as usize;
        let count = out.len().min(self.buffer.len() - from);
        out[..count].copy_from_slice(&self.buffer[from..from + count]);
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for HttpFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.position = match to {
            SeekFrom::Start(position) => Some(position),
            SeekFrom::Current(by) => self.position.checked_add_signed(by),
            SeekFrom::End(by) => self.length.checked_add_signed(by),
        }
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Un elemento de MKV con el tamaño en 8 bytes.
    fn el(id: u32, data: &[u8]) -> Vec<u8> {
        let bytes = id.to_be_bytes();
        let mut out = bytes[bytes.iter().take_while(|b| **b == 0).count()..].to_vec();
        out.extend((data.len() as u64 | 1 << 56).to_be_bytes());
        out.extend(data);
        out
    }

    fn group(track: u8, time: i16, text: &[u8], duration: u8) -> Vec<u8> {
        let mut block = vec![0x80 | track];
        block.extend(time.to_be_bytes());
        block.push(0);
        block.extend(text);
        el(0xa0, &[el(0xa1, &block), el(0x9b, &[duration])].concat())
    }

    /// Video (pista 1), texto (2) y ASS (3); un cluster en el segundo 10, con índice al final.
    fn sample() -> Vec<u8> {
        let track = |number: u8, kind: u8, codec: &str| {
            el(
                0xae,
                &[
                    el(0xd7, &[number]),
                    el(0x83, &[kind]),
                    el(0x86, codec.as_bytes()),
                ]
                .concat(),
            )
        };
        let info = el(0x1549_a966, &el(0x2a_d7b1, &1_000_000u32.to_be_bytes()));
        let tracks = el(
            0x1654_ae6b,
            &[
                track(1, 1, "V_MPEG4/ISO/AVC"),
                track(2, 0x11, "S_TEXT/UTF8"),
                track(3, 0x11, "S_TEXT/ASS"),
                track(4, 0x11, "S_HDMV/PGS"),
            ]
            .concat(),
        );
        let time = el(0xe7, &10_000u16.to_be_bytes());
        let video = el(0xa3, &[&[0x81, 0, 0, 0x80][..], &[0xa1; 5000]].concat());
        let text = group(
            2,
            500,
            "Hola <font color=\"red\">vos</font>".as_bytes(),
            200,
        );
        let ass = group(3, 700, br"0,0,Default,,0,0,0,,{\i1}Uno\NDos, tres", 100);
        let text_at = (time.len() + video.len()) as u32;
        let cluster = el(0x1f43_b675, &[time, video, text, ass].concat());
        // SeekHead con la posición del índice: su propio tamaño no depende del valor.
        let seek_head = |cues: u32| {
            let seek = [
                el(0x53ab, &0x1c53_bb6bu32.to_be_bytes()),
                el(0x53ac, &cues.to_be_bytes()),
            ];
            el(0x114d_9b74, &el(0x4dbb, &seek.concat()))
        };
        let cluster_at = (seek_head(0).len() + info.len() + tracks.len()) as u32;
        let position = [
            el(0xf7, &[2]),
            el(0xf1, &cluster_at.to_be_bytes()),
            el(0xf0, &text_at.to_be_bytes()),
        ];
        let cues = el(0x1c53_bb6b, &el(0xbb, &el(0xb7, &position.concat())));
        let head = seek_head(cluster_at + cluster.len() as u32);
        let segment = [head, info, tracks, cluster, cues].concat();
        [el(0x1a45_dfa3, &[0; 4]), el(0x1853_8067, &segment)].concat()
    }

    #[test]
    fn reads_mkv_text() {
        for scan in [true, false] {
            let lines = read(Cursor::new(sample()), 0, scan).unwrap();
            assert_eq!(
                to_vtt(lines),
                "WEBVTT\n\n00:00:10.500 --> 00:00:10.700\nHola vos\n\n",
                "scan: {scan}"
            );
        }
    }

    #[test]
    fn reads_mkv_ass_and_rejects_images() {
        let lines = read(Cursor::new(sample()), 1, true).unwrap();
        assert_eq!(lines[0].text, "Uno\nDos, tres");
        // Sin índice para esa pista, un archivo remoto no da nada.
        assert!(read(Cursor::new(sample()), 1, false).unwrap().is_empty());
        let images = read(Cursor::new(sample()), 2, true);
        assert!(matches!(images, Err(Error::Images)));
        let missing = read(Cursor::new(sample()), 3, true);
        assert!(matches!(missing, Err(Error::Unavailable)));
    }

    #[test]
    fn damaged_files_dont_panic() {
        let data = sample();
        for end in (0..data.len()).step_by(7) {
            let _ = read(Cursor::new(&data[..end]), 0, true);
            let _ = read(Cursor::new(&data[..end]), 0, false);
        }
        for at in 0..400 {
            let mut data = data.clone();
            data[at] ^= 0xff;
            let _ = read(Cursor::new(&data), 0, true);
            let _ = read(Cursor::new(&data), 0, false);
        }
    }

    #[test]
    fn cleans_text() {
        assert_eq!(clean("{\\an8}<I>Hola</I>\r\n\r\nvos"), "<i>Hola</i>\nvos");
        assert_eq!(clean("Tom & Jerry <3 &amp;"), "Tom &amp; Jerry &lt;3 &amp;");
        assert_eq!(ass_text("{\\p1}m 0 0 l 5 5"), "");
        assert_eq!(ass_text("{comentario}Hola\\hvos"), "Hola vos");
    }

    #[test]
    fn missing_duration_lasts_until_the_next() {
        let line = |start| Line {
            start,
            end: None,
            text: "x".into(),
        };
        assert_eq!(
            to_vtt(vec![line(1000), line(3000)]),
            "WEBVTT\n\n00:00:01.000 --> 00:00:03.000\nx\n\n00:00:03.000 --> 00:00:07.000\nx\n\n"
        );
    }

    #[test]
    fn reads_ass_files() {
        let lines = ass_file(
            "[Events]\nFormat: x\nDialogue: 0,0:00:01.50,0:01:02.00,Default,,0,0,0,,Hola, vos\n",
        );
        assert_eq!((lines[0].start, lines[0].end), (1500, Some(62_000)));
        assert_eq!(lines[0].text, "Hola, vos");
    }

    /// Con un archivo real: `SUBS_FILE=ruta-o-url SUBS_TRACK=0 cargo test -p rustream-app
    /// extracts_real_file -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn extracts_real_file() {
        let file = std::env::var("SUBS_FILE").unwrap();
        let track = std::env::var("SUBS_TRACK").map_or(0, |t| t.parse().unwrap());
        let source = if file.starts_with("http") {
            Source::Url(file)
        } else {
            Source::File(file.into())
        };
        let started = std::time::Instant::now();
        println!("{}", extract(&source, track).unwrap());
        println!("NOTE {:?}", started.elapsed());
    }
}

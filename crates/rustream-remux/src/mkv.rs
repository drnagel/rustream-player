//! Lectura del MKV: pistas, índice y los cuadros de un tramo.

use std::io::{self, BufReader, Read, Seek, SeekFrom};

use crate::{
    audio, bad, Audio, AudioCodec, Color, Error, Frame, Line, Movie, Packing, Reason, Segment,
    Subtitle, Video, VideoCodec, MIN_SEGMENT,
};

const EBML: u32 = 0x1a45_dfa3;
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
const REFERENCE: u32 = 0xfb;
const BLOCK_DURATION: u32 = 0x9b;
const CHAPTERS: u32 = 0x1043_a770;
/// Tope para la lista de capítulos: si es más grande, se sigue sin ella.
const CHAPTERS_LIMIT: u64 = 1 << 20;
/// Tamaño "desconocido" (videos grabados en vivo).
const UNKNOWN: u64 = u64::MAX;
/// Tope para lo que se carga en memoria de una vez: un índice o un cuadro.
const LIMIT: u64 = 64 << 20;
/// Tope de un segmento entero.
const SEGMENT_LIMIT: usize = 512 << 20;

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

fn read_vec<R: Read>(reader: &mut R, size: u64) -> Result<Vec<u8>, Error> {
    if size > LIMIT {
        return Err(bad("element too large"));
    }
    let mut data = vec![0u8; size as usize];
    reader.read_exact(&mut data)?;
    Ok(data)
}

fn skip<R: Read + Seek>(reader: &mut BufReader<R>, size: u64) -> Result<(), Error> {
    let size = i64::try_from(size).map_err(|_| bad("invalid size"))?;
    Ok(reader.seek_relative(size)?)
}

/// Los elementos hijos de un elemento ya cargado en memoria.
fn children(data: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let (id, size) = header(&mut rest).ok()?;
        let size = usize::try_from(size).unwrap_or(usize::MAX).min(rest.len());
        let (data, after) = rest.split_at(size);
        rest = after;
        Some((id, data))
    })
}

fn uint(data: &[u8]) -> u64 {
    data.iter().take(8).fold(0, |n, b| (n << 8) | u64::from(*b))
}

fn float(data: &[u8]) -> f64 {
    match data.len() {
        4 => f64::from(f32::from_be_bytes(data.try_into().unwrap())),
        8 => f64::from_be_bytes(data.try_into().unwrap()),
        _ => 0.0,
    }
}

fn child(data: &[u8], id: u32) -> Option<&[u8]> {
    children(data).find(|(i, _)| *i == id).map(|(_, d)| d)
}

fn number(data: &[u8], id: u32) -> Option<u64> {
    child(data, id).map(uint)
}

fn text(data: &[u8], id: u32) -> Option<String> {
    let text = String::from_utf8_lossy(child(data, id)?);
    Some(text.trim_end_matches('\0').to_string())
}

pub(crate) fn open<R: Read + Seek>(mut reader: R) -> Result<Movie, Error> {
    let size = reader.seek(SeekFrom::End(0))?;
    reader.seek(SeekFrom::Start(0))?;
    let mut reader = BufReader::with_capacity(64 * 1024, reader);
    let reader = &mut reader;
    let not_mkv = || Error::Unsupported(Reason::Container);
    match header(reader) {
        Ok((EBML, size)) => skip(reader, size)?,
        Err(e) if e.kind() != io::ErrorKind::InvalidData => return Err(e.into()),
        _ => return Err(not_mkv()),
    }
    if header(reader)?.0 != SEGMENT {
        return Err(not_mkv());
    }
    let base = reader.stream_position()?;

    // Lo que va antes del primer cluster, y dónde está lo que haya quedado al final.
    let (mut info, mut tracks, mut cues, mut chapters) = (None, None, None, None);
    let mut places = vec![];
    let first_cluster = loop {
        let at = reader.stream_position()?;
        let (id, size) = header(reader)?;
        match id {
            CLUSTER => break at,
            INFO => info = Some(read_vec(reader, size)?),
            TRACKS => tracks = Some(read_vec(reader, size)?),
            CUES => cues = Some(read_vec(reader, size)?),
            CHAPTERS if size <= CHAPTERS_LIMIT => chapters = Some(read_vec(reader, size)?),
            SEEK_HEAD => {
                let data = read_vec(reader, size)?;
                for (_, seek) in children(&data).filter(|(id, _)| *id == 0x4dbb) {
                    if let (Some(id), Some(at)) = (number(seek, 0x53ab), number(seek, 0x53ac)) {
                        places.push((id as u32, base.saturating_add(at)));
                    }
                }
            }
            _ => skip(reader, size)?,
        }
    };
    for (id, slot) in [
        (INFO, &mut info),
        (TRACKS, &mut tracks),
        (CUES, &mut cues),
        (CHAPTERS, &mut chapters),
    ] {
        let place = places.iter().find(|(i, _)| *i == id);
        if let (None, Some((_, at))) = (&slot, place) {
            reader.seek(SeekFrom::Start(*at))?;
            match header(reader) {
                Ok((CHAPTERS, size)) if size > CHAPTERS_LIMIT => {}
                Ok((found, size)) if found == id => *slot = Some(read_vec(reader, size)?),
                // Apunta más allá del final, o a otra cosa: es como si no estuviera.
                Err(e) if e.kind() != io::ErrorKind::UnexpectedEof => return Err(e.into()),
                _ => {}
            }
        }
    }

    let info = info.unwrap_or_default();
    let scale = number(&info, 0x2a_d7b1)
        .filter(|n| *n > 0)
        .unwrap_or(1_000_000);
    let duration = child(&info, 0x4489).map_or(0.0, float) * scale as f64 / 1e9;
    let tracks = tracks.ok_or_else(not_mkv)?;
    let entries: Vec<&[u8]> = children(&tracks)
        .filter(|(id, _)| *id == 0xae)
        .map(|(_, entry)| entry)
        .collect();
    let video = entries
        .iter()
        .find(|e| number(e, 0x83) == Some(1))
        .ok_or_else(|| Error::Unsupported(Reason::Video("none".into())))?;
    let video = video_track(video)?;
    let audio = audio_tracks(reader, &entries, first_cluster, scale)?;
    let subtitles = entries
        .iter()
        .filter(|e| number(e, 0x83) == Some(0x11))
        .enumerate()
        .filter_map(|(ordinal, e)| subtitle_track(e, ordinal))
        .collect();
    let cues = cues.ok_or(Error::Unsupported(Reason::NoIndex))?;
    let segments = segments(&cues, video.number, base, scale, duration);
    if segments.is_empty() || duration <= 0.0 {
        return Err(Error::Unsupported(Reason::NoIndex));
    }
    Ok(Movie {
        video,
        audio,
        subtitles,
        chapters: chapters.map(|c| chapter_list(&c)).unwrap_or_default(),
        duration,
        scale,
        segments,
        size,
    })
}

/// Los capítulos de la primera edición que no está oculta.
fn chapter_list(data: &[u8]) -> Vec<(f64, String)> {
    let shown = |data: &[u8], hidden| number(data, hidden) != Some(1);
    let mut editions = children(data).filter(|(id, _)| *id == 0x45b9);
    let Some((_, edition)) = editions.find(|(_, e)| shown(e, 0x45bd)) else {
        return vec![];
    };
    let atoms = children(edition).filter(|(id, atom)| *id == 0xb6 && shown(atom, 0x98));
    let mut chapters: Vec<(f64, String)> = atoms
        .filter_map(|(_, atom)| {
            // Vienen en nanosegundos.
            let start = number(atom, 0x91)? as f64 / 1e9;
            let name = child(atom, 0x80).and_then(|display| text(display, 0x85));
            Some((start, name.unwrap_or_default()))
        })
        .collect();
    chapters.sort_by(|a, b| a.0.total_cmp(&b.0));
    chapters
}

/// Los bytes iguales de todos los cuadros, que algunos MKV guardan una sola vez. `None` si la
/// pista está comprimida de otra forma o cifrada.
fn stripped(entry: &[u8]) -> Option<Vec<u8>> {
    let Some(encoding) = child(entry, 0x6d80).and_then(|all| child(all, 0x6240)) else {
        return Some(vec![]);
    };
    let settings = child(encoding, 0x5034)?;
    let header = number(encoding, 0x5033) != Some(1) && number(settings, 0x4254) == Some(3);
    header.then(|| child(settings, 0x4255).unwrap_or_default().to_vec())
}

fn subtitle_track(entry: &[u8], ordinal: usize) -> Option<Subtitle> {
    let ass = match text(entry, 0x86)?.as_str() {
        "S_TEXT/UTF8" | "S_TEXT/ASCII" | "S_TEXT/WEBVTT" => false,
        "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA" => true,
        _ => return None,
    };
    let packing = match stripped(entry) {
        Some(prefix) => Packing::Prefix(prefix),
        None => {
            let encoding = child(child(entry, 0x6d80)?, 0x6240)?;
            // 1 = cifrado. Sin decir cómo, la compresión es zlib.
            if number(encoding, 0x5033) == Some(1) {
                return None;
            }
            let method = child(encoding, 0x5034).and_then(|s| number(s, 0x4254));
            if method.unwrap_or(0) != 0 {
                return None;
            }
            Packing::Zlib
        }
    };
    Some(Subtitle {
        language: language(entry),
        name: text(entry, 0x536e).unwrap_or_default(),
        default: number(entry, 0x88).unwrap_or(1) == 1,
        forced: number(entry, 0x55aa) == Some(1),
        ass,
        ordinal,
        number: number(entry, 0xd7)?,
        packing,
    })
}

/// El idioma de una pista; si el archivo no lo dice, es inglés.
fn language(entry: &[u8]) -> String {
    text(entry, 0x22_b59d)
        .or_else(|| text(entry, 0x22_b59c))
        .unwrap_or_else(|| "eng".into())
}

fn video_track(entry: &[u8]) -> Result<Video, Error> {
    let id = text(entry, 0x86).unwrap_or_default();
    let unsupported = || Error::Unsupported(Reason::Video(id.clone()));
    let mut config = child(entry, 0x63a2).unwrap_or_default().to_vec();
    let codec = match id.as_str() {
        "V_MPEG4/ISO/AVC" if config.len() > 6 => VideoCodec::H264,
        "V_MPEGH/ISO/HEVC" if config.len() > 23 => VideoCodec::Hevc,
        _ => return Err(unsupported()),
    };
    match codec {
        // Perfiles High 10, High 4:2:2 y High 4:4:4.
        VideoCodec::H264 if matches!(config[1], 110 | 122 | 244) => {
            return Err(Error::Unsupported(Reason::TenBitH264));
        }
        VideoCodec::H264 => {}
        VideoCodec::Hevc => {
            // `hvc1` promete que los parámetros están completos acá, y no entre los cuadros.
            let mut at = 23;
            for _ in 0..config[22] {
                let Some(kind) = config.get_mut(at) else {
                    break;
                };
                *kind |= 0x80;
                let word =
                    |at: usize| Some(u16::from_be_bytes([*config.get(at)?, *config.get(at + 1)?]));
                let count = word(at + 1).unwrap_or(0);
                at += 3;
                for _ in 0..count {
                    at += 2 + usize::from(word(at).unwrap_or(0));
                }
            }
            if config[22] == 0 {
                return Err(unsupported());
            }
        }
    }
    for (_, mapping) in children(entry).filter(|(id, _)| *id == 0x41e4) {
        let dolby = matches!(number(mapping, 0x41e7), Some(0x6476_6343 | 0x6476_7643));
        let profile = child(mapping, 0x41ed)
            .and_then(|d| d.get(2))
            .map(|b| b >> 1);
        if dolby && profile == Some(5) {
            return Err(Error::Unsupported(Reason::DolbyVision));
        }
    }
    let settings = child(entry, 0xe0).ok_or_else(unsupported)?;
    let size = |id| number(settings, id).and_then(|n| u32::try_from(n).ok());
    let width = size(0xb0).filter(|n| *n > 0).ok_or_else(unsupported)?;
    let height = size(0xba).filter(|n| *n > 0).ok_or_else(unsupported)?;
    let display_width = match (size(0x54b0), size(0x54ba)) {
        (Some(w), Some(h)) if h > 0 && w > 0 => {
            (u64::from(height) * u64::from(w) / u64::from(h)) as u32
        }
        _ => width,
    };
    let color = child(settings, 0x55b0).and_then(|color| {
        // 2 = sin especificar.
        let value = |id| number(color, id).map_or(2, |n| n as u16);
        let color = Color {
            primaries: value(0x55bb),
            transfer: value(0x55ba),
            matrix: value(0x55b1),
            full_range: value(0x55b9) == 2 && number(color, 0x55b9).is_some(),
        };
        (color.primaries != 2 || color.transfer != 2).then_some(color)
    });
    Ok(Video {
        codec,
        width,
        height,
        display_width,
        number: number(entry, 0xd7).ok_or_else(unsupported)?,
        prefix: stripped(entry).ok_or_else(unsupported)?,
        config,
        color,
    })
}

/// Las pistas de audio que sirven. El primer cuadro de cada una dice lo que el encabezado del
/// MKV no trae (la configuración de AC-3) y desde cuándo suena.
fn audio_tracks<R: Read + Seek>(
    reader: &mut BufReader<R>,
    entries: &[&[u8]],
    first_cluster: u64,
    scale: u64,
) -> Result<Vec<Audio>, Error> {
    let all: Vec<&&[u8]> = entries
        .iter()
        .filter(|e| number(e, 0x83) == Some(2))
        .collect();
    let mut found = vec![];
    for entry in &all {
        let codec = match text(entry, 0x86).unwrap_or_default().as_str() {
            "A_AC3" => AudioCodec::Ac3,
            "A_EAC3" => AudioCodec::Eac3,
            id if id.starts_with("A_AAC") => AudioCodec::Aac,
            _ => continue,
        };
        if let (Some(number), Some(prefix)) = (number(entry, 0xd7), stripped(entry)) {
            found.push((**entry, codec, number, prefix));
        }
    }
    if found.is_empty() && !all.is_empty() {
        let names = all.iter().filter_map(|e| text(e, 0x86)).collect();
        return Err(Error::Unsupported(Reason::Audio(names)));
    }
    let mut first: Vec<Option<(i64, Vec<u8>)>> = vec![None; found.len()];
    if !found.is_empty() {
        reader.seek(SeekFrom::Start(first_cluster))?;
        let mut blocks = Blocks::new(reader, scale);
        // Una pista que empieza más tarde se descarta: buscarla sería leer (y bajar) todo.
        blocks.limit = 4;
        while first.iter().any(Option::is_none) {
            let wanted = |n: u64| {
                let at = found.iter().position(|(_, _, number, _)| *number == n);
                at.filter(|at| first[*at].is_none())
            };
            let Some(block) = blocks.next(|n| wanted(n).is_some())? else {
                break;
            };
            if let Some(at) = wanted(block.track) {
                let data = block.frames.first().map(|f| [&found[at].3, *f].concat());
                first[at] = data.map(|data| (block.time, data));
            }
        }
    }
    let mut out = vec![];
    for ((entry, codec, id, prefix), first) in found.into_iter().zip(first) {
        let Some((time, frame)) = first else { continue };
        let info = match codec {
            AudioCodec::Aac => audio::aac(child(entry, 0x63a2).unwrap_or_default()),
            AudioCodec::Ac3 => audio::ac3(&frame),
            AudioCodec::Eac3 => audio::eac3(&frame),
        };
        let Some(info) = info else { continue };
        out.push(Audio {
            codec,
            language: language(entry),
            name: text(entry, 0x536e).unwrap_or_default(),
            channels: info.channels,
            default: number(entry, 0x88).unwrap_or(1) == 1,
            number: id,
            prefix,
            rate: info.rate,
            frame: info.frame,
            config: info.config,
            start: samples(time, info.rate),
        });
    }
    Ok(out)
}

/// De nanosegundos a muestras.
pub(crate) fn samples(time: i64, rate: u32) -> i64 {
    let (time, rate) = (i128::from(time), i128::from(rate));
    ((time * rate + 500_000_000).div_euclid(1_000_000_000)) as i64
}

/// Dónde cortar: los cuadros completos del índice, separados por al menos [`MIN_SEGMENT`].
fn segments(cues: &[u8], video: u64, base: u64, scale: u64, duration: f64) -> Vec<Segment> {
    let mut points: Vec<Segment> = children(cues)
        .filter(|(id, _)| *id == 0xbb)
        .filter_map(|(_, point)| {
            let place = children(point)
                .filter(|(id, _)| *id == 0xb7)
                .find(|(_, place)| number(place, 0xf7) == Some(video))?
                .1;
            Some(Segment {
                time: number(point, 0xb3)?,
                position: base.saturating_add(number(place, 0xf1)?),
            })
        })
        .collect();
    points.sort_by_key(|p| p.time);
    let seconds = |time: u64| time as f64 * scale as f64 / 1e9;
    let mut out: Vec<Segment> = vec![];
    for point in points {
        let far = out
            .last()
            .is_none_or(|last| seconds(point.time - last.time) >= MIN_SEGMENT);
        // Un último tramo muy corto se deja pegado al anterior.
        if far && (out.is_empty() || duration - seconds(point.time) >= 1.0) {
            out.push(point);
        }
    }
    out
}

struct Block<'a> {
    track: u64,
    /// En nanosegundos.
    time: i64,
    /// En unidades del archivo.
    units: i64,
    key: bool,
    /// En unidades del archivo.
    duration: Option<u64>,
    frames: Vec<&'a [u8]>,
}

/// Recorre los bloques desde donde está el lector. Los contenedores se "abren" y el resto se
/// saltea, así también funciona con clusters de tamaño desconocido.
struct Blocks<'r, R: Read + Seek> {
    reader: &'r mut BufReader<R>,
    scale: u64,
    cluster: u64,
    clusters: usize,
    /// Cuántos clusters se leen, como mucho.
    limit: usize,
    /// La pista de la que solo interesan los tiempos: sus datos no se leen.
    peek: Option<u64>,
    data: Vec<u8>,
}

impl<'r, R: Read + Seek> Blocks<'r, R> {
    fn new(reader: &'r mut BufReader<R>, scale: u64) -> Self {
        Self {
            reader,
            scale,
            cluster: 0,
            clusters: 0,
            limit: usize::MAX,
            peek: None,
            data: vec![],
        }
    }

    /// El próximo bloque de una pista que interesa. `None` al final del archivo.
    fn next(&mut self, wanted: impl Fn(u64) -> bool) -> Result<Option<Block<'_>>, Error> {
        let mut duration;
        let key = loop {
            let (id, size) = match header(self.reader) {
                Ok(found) => found,
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
                Err(e) => return Err(e.into()),
            };
            match id {
                CLUSTER => {
                    self.clusters += 1;
                    if self.clusters > self.limit {
                        return Ok(None);
                    }
                }
                TIMESTAMP => self.cluster = uint(&read_vec(self.reader, size)?),
                SIMPLE_BLOCK => {
                    duration = None;
                    if self.load(size, &wanted)? {
                        break None;
                    }
                }
                BLOCK_GROUP => {
                    // Los hijos se leen de a uno: así no se carga el bloque de otra pista.
                    let end = self.reader.stream_position()?.saturating_add(size);
                    let (mut ours, mut key) = (false, true);
                    duration = None;
                    while self.reader.stream_position()? < end {
                        let (id, size) = header(self.reader)?;
                        match id {
                            BLOCK => ours = self.load(size, &wanted)?,
                            REFERENCE => {
                                key = false;
                                skip(self.reader, size)?;
                            }
                            BLOCK_DURATION => {
                                duration = Some(uint(&read_vec(self.reader, size)?));
                            }
                            _ => skip(self.reader, size)?,
                        }
                    }
                    if ours {
                        break Some(key);
                    }
                }
                _ => skip(self.reader, size)?,
            }
        };
        let mut rest = self.data.as_slice();
        let track = vint(&mut rest, false)?;
        let flags = rest[2];
        let units =
            (self.cluster as i64).saturating_add(i64::from(i16::from_be_bytes([rest[0], rest[1]])));
        Ok(Some(Block {
            track,
            time: units.saturating_mul(self.scale as i64),
            units,
            key: key.unwrap_or(flags & 0x80 != 0),
            duration,
            frames: if self.peek == Some(track) {
                vec![]
            } else {
                laced(&rest[3..], flags >> 1 & 3).ok_or_else(|| bad("invalid block"))?
            },
        }))
    }

    /// Carga el bloque si es de una pista que interesa; si no, lo saltea.
    fn load(&mut self, size: u64, wanted: &impl Fn(u64) -> bool) -> Result<bool, Error> {
        // Con el principio alcanza para saber de qué pista es.
        self.data = read_vec(self.reader, size.min(12))?;
        let mut start = self.data.as_slice();
        let track = vint(&mut start, false)?;
        if start.len() < 3 {
            return Err(bad("invalid block"));
        }
        let rest = size - self.data.len() as u64;
        if !wanted(track) {
            skip(self.reader, rest)?;
            return Ok(false);
        }
        if self.peek == Some(track) {
            skip(self.reader, rest)?;
            return Ok(true);
        }
        let rest = read_vec(self.reader, rest)?;
        self.data.extend(rest);
        Ok(true)
    }
}

/// Separa los cuadros de un bloque que trae varios.
fn laced(data: &[u8], kind: u8) -> Option<Vec<&[u8]>> {
    if kind == 0 {
        return Some(vec![data]);
    }
    let (count, mut rest) = data.split_first()?;
    let count = usize::from(*count) + 1;
    let mut sizes = vec![];
    match kind {
        // Todos iguales.
        2 => sizes = vec![rest.len() / count; count - 1],
        // Xiph: suma de bytes hasta uno que no sea 255.
        1 => {
            for _ in 1..count {
                let mut size = 0;
                loop {
                    let (byte, after) = rest.split_first()?;
                    rest = after;
                    size += usize::from(*byte);
                    if *byte != 255 {
                        break;
                    }
                }
                sizes.push(size);
            }
        }
        // EBML: el primero entero y después las diferencias.
        _ => {
            let mut size = 0i64;
            for index in 1..count {
                let length = rest.first()?.leading_zeros();
                let value = vint(&mut rest, false).ok()? as i64;
                size = if index == 1 {
                    value
                } else {
                    size.checked_add(value - ((1i64 << (6 + 7 * length)) - 1))?
                };
                sizes.push(usize::try_from(size).ok()?);
            }
        }
    }
    let mut out = vec![];
    for size in sizes {
        let (frame, after) = rest.split_at_checked(size)?;
        out.push(frame);
        rest = after;
    }
    out.push(rest);
    Some(out)
}

/// Los cuadros de un tramo. El corte es por orden en el archivo: desde el cuadro completo que
/// lo empieza hasta el que empieza el siguiente, así no se repite ni se pierde ninguno.
pub(crate) fn frames<R: Read + Seek>(
    reader: R,
    movie: &Movie,
    audio: Option<&Audio>,
    first: bool,
    from: &Segment,
    until: Option<u64>,
) -> Result<(Vec<Frame>, Vec<Frame>), Error> {
    let mut reader = BufReader::with_capacity(256 * 1024, reader);
    reader.seek(SeekFrom::Start(from.position))?;
    let video = &movie.video;
    let audio_number = audio.map(|a| a.number);
    let mut blocks = Blocks::new(&mut reader, movie.scale);
    let (mut pictures, mut sound) = (vec![], vec![]);
    let mut started = first;
    let mut total = 0;
    while let Some(block) = blocks.next(|n| n == video.number || Some(n) == audio_number)? {
        if block.track == video.number {
            if block.key && until.is_some_and(|until| block.units >= until as i64) {
                break;
            }
            started |= block.key && block.units >= from.time as i64;
        }
        if !started {
            continue;
        }
        total += block.frames.iter().map(|f| f.len()).sum::<usize>();
        if total > SEGMENT_LIMIT {
            return Err(bad("segment too large"));
        }
        let (prefix, out, step) = if block.track == video.number {
            (&video.prefix, &mut pictures, 0)
        } else {
            let audio = audio.expect("solo se piden bloques de esta pista");
            let step = i64::from(audio.frame) * 1_000_000_000 / i64::from(audio.rate);
            (&audio.prefix, &mut sound, step)
        };
        for (index, data) in block.frames.iter().enumerate() {
            out.push(Frame {
                time: block.time.saturating_add(step * index as i64),
                key: block.key,
                data: [prefix, *data].concat(),
            });
        }
    }
    Ok((pictures, sound))
}

/// Los subtítulos de un tramo, con el mismo corte que [`frames`].
pub(crate) fn lines<R: Read + Seek>(
    reader: R,
    movie: &Movie,
    track: &Subtitle,
    first: bool,
    from: &Segment,
    until: Option<u64>,
) -> Result<Vec<Line>, Error> {
    let mut reader = BufReader::with_capacity(64 * 1024, reader);
    reader.seek(SeekFrom::Start(from.position))?;
    let video = movie.video.number;
    let mut blocks = Blocks::new(&mut reader, movie.scale);
    blocks.peek = Some(video);
    let mut started = first;
    let mut out = vec![];
    while let Some(block) = blocks.next(|n| n == video || n == track.number)? {
        if block.track == video {
            if block.key && until.is_some_and(|until| block.units >= until as i64) {
                break;
            }
            started |= block.key && block.units >= from.time as i64;
            continue;
        }
        let Some(data) = block.frames.first().filter(|_| started) else {
            continue;
        };
        let data = match &track.packing {
            Packing::Prefix(prefix) => [prefix, *data].concat(),
            Packing::Zlib => {
                let mut out = vec![];
                let zlib = flate2::read::ZlibDecoder::new(*data);
                if zlib.take(1 << 20).read_to_end(&mut out).is_err() {
                    continue;
                }
                out
            }
        };
        let start = block.time.max(0) as u64;
        let length = block.duration.map(|d| d.saturating_mul(movie.scale));
        out.push(Line {
            start: start / 1_000_000,
            end: length.map(|length| start.saturating_add(length) / 1_000_000),
            text: String::from_utf8_lossy(&data).into_owned(),
        });
    }
    Ok(out)
}

//! Pasa un MKV a HLS con segmentos MP4 (fMP4), sin recomprimir ni el video ni el audio.
//!
//! Safari no abre MKV, pero sí lo que suele venir adentro (H.264 o HEVC con AAC, AC-3 o
//! E-AC-3). Acá solo se cambia el envase, a medida que se pide: la lista de segmentos sale del
//! índice del archivo (Cues) y cada segmento se arma leyendo nada más que su parte, así que
//! sirve también para un torrent a medio bajar.
//!
//! Todo trabaja sobre cualquier `Read + Seek` y es bloqueante.

mod audio;
mod mkv;
mod mp4;

use std::fmt::Write as _;
use std::io::{self, Read, Seek};

pub use audio::AudioCodec;

/// Duración mínima de un segmento, en segundos (salvo el último). Los cortes solo pueden caer
/// en un cuadro completo del índice, así que suelen durar algo más.
const MIN_SEGMENT: f64 = 4.0;
/// Unidades por segundo de los tiempos del video.
const VIDEO_SCALE: u32 = 90_000;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// El archivo está bien, pero tiene algo que no se puede mostrar en el navegador.
    Unsupported(Reason),
}

/// Por qué un archivo no se puede mostrar.
#[derive(Clone, Debug, PartialEq)]
pub enum Reason {
    /// No es un MKV.
    Container,
    /// El códec del video (el nombre de Matroska, como `V_AV1`).
    Video(String),
    /// H.264 de 10 bits: ningún equipo de Apple lo decodifica.
    TenBitH264,
    /// Dolby Vision sin una imagen común de respaldo (perfil 5): los colores salen mal.
    DolbyVision,
    /// No hay ninguna pista de audio que sirva (los nombres de Matroska de las que hay).
    Audio(Vec<String>),
    /// Sin índice no se puede saber dónde cortar sin leer el archivo entero.
    NoIndex,
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Error::Io(error)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(error) => error.fmt(f),
            Error::Unsupported(reason) => write!(f, "unsupported file: {reason:?}"),
        }
    }
}

impl std::error::Error for Error {}

pub(crate) fn bad(message: &str) -> Error {
    Error::Io(io::Error::new(io::ErrorKind::InvalidData, message))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VideoCodec {
    H264,
    Hevc,
}

/// La pista de video.
#[derive(Clone, Debug)]
pub struct Video {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    /// Ancho con el que se muestra (píxeles no cuadrados).
    pub display_width: u32,
    pub(crate) number: u64,
    pub(crate) prefix: Vec<u8>,
    /// `avcC` o `hvcC`, tal cual va en el MP4.
    pub(crate) config: Vec<u8>,
    pub(crate) color: Option<Color>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Color {
    pub primaries: u16,
    pub transfer: u16,
    pub matrix: u16,
    pub full_range: bool,
}

/// Una pista de audio que el navegador puede reproducir.
#[derive(Clone, Debug)]
pub struct Audio {
    pub codec: AudioCodec,
    /// Idioma como lo dice el archivo ("spa", "es-419"…).
    pub language: String,
    pub name: String,
    pub channels: u16,
    pub default: bool,
    pub(crate) number: u64,
    pub(crate) prefix: Vec<u8>,
    pub(crate) rate: u32,
    /// Muestras por cuadro.
    pub(crate) frame: u32,
    /// Contenido de `esds`, `dac3` o `dec3`.
    pub(crate) config: Vec<u8>,
    /// Tiempo del primer cuadro, en muestras.
    pub(crate) start: i64,
}

/// Cómo guarda el MKV los cuadros de una pista.
#[derive(Clone, Debug)]
pub(crate) enum Packing {
    /// Con estos bytes adelante (que el archivo guarda una sola vez).
    Prefix(Vec<u8>),
    Zlib,
}

/// Una pista de subtítulos de texto.
#[derive(Clone, Debug)]
pub struct Subtitle {
    pub language: String,
    pub name: String,
    pub default: bool,
    pub forced: bool,
    /// Formato ASS: cada línea trae sus estilos.
    pub ass: bool,
    /// Qué subtítulo del archivo es, contando también los que no son de texto (0 = el primero).
    pub ordinal: usize,
    pub(crate) number: u64,
    pub(crate) packing: Packing,
}

/// Una línea de subtítulos tal como está en el archivo. Los tiempos, en milisegundos.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: u64,
    pub end: Option<u64>,
    pub text: String,
}

/// Un tramo del video, entre dos cuadros completos del índice.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Segment {
    /// Posición del cluster donde empieza.
    pub position: u64,
    /// Tiempo del primer cuadro completo, en unidades del archivo.
    pub time: u64,
}

/// Un cuadro de una pista. El tiempo es el de mostrarlo, en nanosegundos.
pub(crate) struct Frame {
    pub time: i64,
    pub key: bool,
    pub data: Vec<u8>,
}

/// Un MKV abierto: qué trae y dónde se corta.
#[derive(Clone, Debug)]
pub struct Movie {
    pub video: Video,
    /// Las pistas que sirven, en el orden del archivo.
    pub audio: Vec<Audio>,
    /// Las pistas de subtítulos de texto (las que son imágenes no sirven).
    pub subtitles: Vec<Subtitle>,
    /// Los capítulos con su segundo de inicio y su nombre, en orden.
    pub chapters: Vec<(f64, String)>,
    /// En segundos.
    pub duration: f64,
    /// Nanosegundos por unidad de tiempo del archivo.
    pub(crate) scale: u64,
    pub(crate) segments: Vec<Segment>,
    size: u64,
}

impl Movie {
    /// Lee el encabezado, el índice y el primer cluster.
    pub fn open<R: Read + Seek>(reader: R) -> Result<Self, Error> {
        mkv::open(reader)
    }

    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    fn seconds(&self, time: u64) -> f64 {
        time as f64 * self.scale as f64 / 1e9
    }

    /// La lista principal: dice los códecs, que Safari necesita para HEVC y HDR.
    pub fn master_playlist(&self, audio: usize, media_url: &str) -> String {
        let mut codecs = mp4::video_codec_string(&self.video);
        if let Some(audio) = self.audio.get(audio) {
            let _ = write!(codecs, ",{}", audio.codec_string());
        }
        let bandwidth = (self.size as f64 * 8.0 / self.duration.max(1.0)) as u64;
        let range = match self.video.color.map(|c| c.transfer) {
            Some(16) => "PQ",
            Some(18) => "HLG",
            _ => "SDR",
        };
        format!(
            "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n\
             #EXT-X-STREAM-INF:BANDWIDTH={},AVERAGE-BANDWIDTH={},CODECS=\"{codecs}\",RESOLUTION={}x{},VIDEO-RANGE={range}\n{media_url}\n",
            (bandwidth * 2).max(1),
            bandwidth.max(1),
            self.video.width,
            self.video.height,
        )
    }

    /// Los códecs como los pide `MediaSource.isTypeSupported`.
    pub fn codecs(&self, audio: usize) -> String {
        let video = mp4::video_codec_string(&self.video);
        match self.audio.get(audio) {
            Some(audio) => format!("{video},{}", audio.codec_string()),
            None => video,
        }
    }

    /// Duración de cada segmento, en segundos.
    pub fn durations(&self) -> Vec<f64> {
        let starts = self.segments.iter().map(|s| self.seconds(s.time));
        let ends = starts.clone().skip(1).chain([self.duration]);
        starts.zip(ends).map(|(a, b)| (b - a).max(0.001)).collect()
    }

    /// La lista de segmentos. `init` y `segment` dan la dirección de cada parte.
    pub fn media_playlist(&self, init: &str, segment: impl Fn(usize) -> String) -> String {
        let durations = self.durations();
        let target = durations.iter().fold(1.0f64, |a, b| a.max(*b)).ceil();
        let mut out = format!(
            "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:{target}\n#EXT-X-MEDIA-SEQUENCE:0\n\
             #EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-MAP:URI=\"{init}\"\n"
        );
        for (index, duration) in durations.iter().enumerate() {
            let _ = write!(out, "#EXTINF:{duration:.5},\n{}\n", segment(index));
        }
        out.push_str("#EXT-X-ENDLIST\n");
        out
    }

    /// El encabezado MP4 común a todos los segmentos.
    pub fn init(&self, audio: usize) -> Vec<u8> {
        mp4::init(self, self.audio.get(audio))
    }

    /// Los subtítulos de la pista `track` que están en el segmento `index`. `None` si no existe.
    pub fn lines<R: Read + Seek>(
        &self,
        reader: R,
        track: usize,
        index: usize,
    ) -> Result<Option<Vec<Line>>, Error> {
        let (Some(track), Some(from)) = (self.subtitles.get(track), self.segments.get(index))
        else {
            return Ok(None);
        };
        let until = self.segments.get(index + 1).map(|s| s.time);
        mkv::lines(reader, self, track, index == 0, from, until).map(Some)
    }

    /// El segmento `index`, con el video y esa pista de audio. `None` si no existe.
    pub fn segment<R: Read + Seek>(
        &self,
        reader: R,
        audio: usize,
        index: usize,
    ) -> Result<Option<Vec<u8>>, Error> {
        let Some(from) = self.segments.get(index) else {
            return Ok(None);
        };
        let audio = self.audio.get(audio);
        let until = self.segments.get(index + 1).map(|s| s.time);
        let (video, sound) = mkv::frames(reader, self, audio, index == 0, from, until)?;
        Ok(Some(mp4::segment(index as u32 + 1, &video, audio, &sound)))
    }
}

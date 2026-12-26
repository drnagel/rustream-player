//! Lo que el MP4 necesita saber de cada códec de audio.

use crate::Audio;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AudioCodec {
    Aac,
    Ac3,
    Eac3,
}

impl Audio {
    pub(crate) fn codec_string(&self) -> String {
        match self.codec {
            // El tipo de objeto va dentro del `esds`, al principio de la configuración.
            AudioCodec::Aac => format!("mp4a.40.{}", self.config.first().map_or(2, |b| b >> 3)),
            AudioCodec::Ac3 => "ac-3".into(),
            AudioCodec::Eac3 => "ec-3".into(),
        }
    }
}

/// Lee bits de a uno, del más alto al más bajo.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, count: usize) -> Option<u32> {
        let mut out = 0;
        for _ in 0..count {
            let byte = self.data.get(self.at / 8)?;
            out = (out << 1) | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(out)
    }
}

struct Writer {
    out: Vec<u8>,
    bits: usize,
}

impl Writer {
    fn put(&mut self, value: u32, count: usize) {
        for i in (0..count).rev() {
            if self.bits.is_multiple_of(8) {
                self.out.push(0);
            }
            let bit = (value >> i & 1) as u8;
            *self.out.last_mut().unwrap() |= bit << (7 - self.bits % 8);
            self.bits += 1;
        }
    }
}

/// Lo que se saca de la configuración o del primer cuadro.
pub(crate) struct Info {
    pub config: Vec<u8>,
    pub rate: u32,
    pub channels: u16,
    pub frame: u32,
}

const RATES: [u32; 13] = [
    96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
];

/// `AudioSpecificConfig` de AAC.
pub(crate) fn aac(config: &[u8]) -> Option<Info> {
    let mut bits = Bits {
        data: config,
        at: 0,
    };
    let kind = bits.take(5)?;
    if kind == 31 {
        return None;
    }
    let rate = match bits.take(4)? {
        15 => bits.take(24)?,
        index => *RATES.get(index as usize)?,
    };
    let channels = match bits.take(4)? {
        7 => 8,
        0 => 2,
        n => n as u16,
    };
    Some(Info {
        config: config.to_vec(),
        rate,
        channels,
        frame: 1024,
    })
}

const AC3_RATES: [u32; 3] = [48000, 44100, 32000];
const AC3_CHANNELS: [u16; 8] = [2, 1, 2, 3, 3, 4, 4, 5];

/// AC-3: la configuración (`dac3`) sale del primer cuadro.
pub(crate) fn ac3(frame: &[u8]) -> Option<Info> {
    let mut bits = Bits { data: frame, at: 0 };
    if bits.take(16)? != 0x0b77 {
        return None;
    }
    bits.take(16)?;
    let fscod = bits.take(2)?;
    let size = bits.take(6)?;
    let bsid = bits.take(5)?;
    let bsmod = bits.take(3)?;
    let acmod = bits.take(3)?;
    if acmod & 1 != 0 && acmod != 1 {
        bits.take(2)?;
    }
    if acmod & 4 != 0 {
        bits.take(2)?;
    }
    if acmod == 2 {
        bits.take(2)?;
    }
    let lfe = bits.take(1)?;
    let mut out = Writer {
        out: vec![],
        bits: 0,
    };
    for (value, count) in [
        (fscod, 2),
        (bsid, 5),
        (bsmod, 3),
        (acmod, 3),
        (lfe, 1),
        (size >> 1, 5),
        (0, 5),
    ] {
        out.put(value, count);
    }
    Some(Info {
        config: out.out,
        rate: *AC3_RATES.get(fscod as usize)?,
        channels: AC3_CHANNELS[acmod as usize] + lfe as u16,
        frame: 1536,
    })
}

/// E-AC-3 (Dolby Digital Plus): un bloque puede traer varios cuadros, uno por "substream" (los
/// canales de más de un 7.1) o por tiempo.
pub(crate) fn eac3(block: &[u8]) -> Option<Info> {
    let mut rest = block;
    let mut first: Option<[u32; 5]> = None;
    let (mut samples, mut bytes, mut dependent) = (0, 0, 0);
    while rest.len() > 6 {
        let mut bits = Bits { data: rest, at: 0 };
        if bits.take(16)? != 0x0b77 {
            break;
        }
        let kind = bits.take(2)?;
        let substream = bits.take(3)?;
        let size = (bits.take(11)? as usize + 1) * 2;
        let fscod = bits.take(2)?;
        let code = bits.take(2)?;
        let blocks = if fscod == 3 {
            6
        } else {
            [1, 2, 3, 6][code as usize]
        };
        let acmod = bits.take(3)?;
        let lfe = bits.take(1)?;
        let bsid = bits.take(5)?;
        if kind == 1 {
            dependent = 1;
        } else if substream == 0 {
            samples += blocks * 256;
            first.get_or_insert([fscod, code, acmod, lfe, bsid]);
        }
        bytes += size;
        rest = rest.get(size..).unwrap_or_default();
    }
    let [fscod, code, acmod, lfe, bsid] = first?;
    let rate = if fscod == 3 {
        AC3_RATES.get(code as usize)? / 2
    } else {
        AC3_RATES[fscod as usize]
    };
    let kbps = (bytes as u64 * 8 * u64::from(rate) / u64::from(samples) / 1000) as u32;
    let mut out = Writer {
        out: vec![],
        bits: 0,
    };
    for (value, count) in [
        (kbps.min(0x1fff), 13),
        (0, 3),
        (fscod, 2),
        (bsid, 5),
        (0, 1),
        (0, 1),
        (0, 3),
        (acmod, 3),
        (lfe, 1),
        (0, 3),
        (dependent, 4),
    ] {
        out.put(value, count);
    }
    if dependent > 0 {
        // Los canales de más: traseros izquierdo y derecho.
        out.put(0b10, 9);
    } else {
        out.put(0, 1);
    }
    Some(Info {
        config: out.out,
        rate,
        channels: AC3_CHANNELS[acmod as usize] + lfe as u16 + 2 * dependent as u16,
        frame: samples,
    })
}

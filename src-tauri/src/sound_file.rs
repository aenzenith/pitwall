//! A sound file the user picked for an event (Settings › Notifications › Sounds), made into one of
//! Pitwall's own as it is added: 16-bit PCM WAV, mono, at the file's own rate, its first
//! `MAX_SECONDS` (faded out where it was cut), never louder than Pitwall's own sounds. Every
//! platform plays it as it plays those (`sound.rs`: WAV only), and nothing of the file it came
//! from is read again.

use std::io::{Cursor, ErrorKind};

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// What the system's dialog offers: WAV, AIFF, CAF, MP3, M4A (AAC or ALAC), AAC, FLAC and Ogg
/// Vorbis.
pub const EXTENSIONS: &[&str] = &["wav", "wave", "aif", "aiff", "aifc", "caf", "mp3", "m4a", "aac", "flac", "ogg", "oga"];
/// A larger file is refused before it is read.
pub const MAX_BYTES: u64 = 20 * 1024 * 1024;
/// How much of a sound is kept.
pub const MAX_SECONDS: u32 = 5;
/// The fade put on a sound that was cut.
const FADE_SECONDS: f32 = 0.15;
/// Pitwall's own sounds' peak (−4.4 dBFS): a louder file is brought down to it, a quieter one kept.
const PEAK: f32 = 0.6;
/// Below this nothing is heard.
const SILENT: f32 = 0.001;

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    /// No sound in it that Pitwall can read.
    NotAudio,
    /// Sound, but none to hear.
    Silent,
}

/// The file's bytes as Pitwall's own WAV; `extension` helps tell its kind.
pub fn convert(bytes: Vec<u8>, extension: Option<&str>) -> Result<Vec<u8>, Problem> {
    let (mut samples, rate) = decode(bytes, extension)?;
    let peak = samples.iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    if peak < SILENT {
        return Err(Problem::Silent);
    }
    if peak > PEAK {
        let gain = PEAK / peak;
        samples.iter_mut().for_each(|sample| *sample *= gain);
    }
    if samples.len() >= (rate * MAX_SECONDS) as usize {
        fade_out(&mut samples, rate);
    }
    Ok(wav(&samples, rate))
}

/// Its first `MAX_SECONDS`, its channels mixed into one, and its rate.
fn decode(bytes: Vec<u8>, extension: Option<&str>) -> Result<(Vec<f32>, u32), Problem> {
    let mut hint = Hint::new();
    if let Some(extension) = extension {
        hint.with_extension(extension);
    }
    let source = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let probed = symphonia::default::get_probe()
        .format(&hint, source, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|_| Problem::NotAudio)?;
    let mut format = probed.format;
    let track = format.tracks().iter().find(|track| track.codec_params.codec != CODEC_TYPE_NULL).ok_or(Problem::NotAudio)?;
    let track_id = track.id;
    let rate = track.codec_params.sample_rate.filter(|rate| (8_000..=192_000).contains(rate)).ok_or(Problem::NotAudio)?;
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).map_err(|_| Problem::NotAudio)?;

    let limit = (rate * MAX_SECONDS) as usize;
    let mut mono = Vec::with_capacity(limit);
    while mono.len() < limit {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => break,
            Err(_) => break,
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // A damaged packet: the next one may still play.
            Err(Error::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buffer.copy_interleaved_ref(decoded);
        for frame in buffer.samples().chunks(channels) {
            if mono.len() == limit {
                break;
            }
            mono.push(frame.iter().sum::<f32>() / channels as f32);
        }
    }

    if mono.is_empty() {
        return Err(Problem::NotAudio);
    }
    Ok((mono, rate))
}

fn fade_out(samples: &mut [f32], rate: u32) {
    let length = ((rate as f32 * FADE_SECONDS) as usize).min(samples.len());
    let start = samples.len() - length;
    for (i, sample) in samples[start..].iter_mut().enumerate() {
        let left = 1.0 - (i + 1) as f32 / length as f32;
        *sample *= left * left;
    }
}

/// A 16-bit PCM mono WAV.
fn wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A stereo WAV of a tone, `seconds` long, at full scale: what a picked file may be.
    pub(crate) fn loud_stereo(seconds: f32) -> Vec<u8> {
        let rate = 22_050_u32;
        let frames = (rate as f32 * seconds) as usize;
        let mut samples = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let v = (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin();
            samples.extend([v, v]);
        }
        let mut out = wav(&samples, rate);
        // Two channels: the header says so, the frames are interleaved.
        out[22..24].copy_from_slice(&2_u16.to_le_bytes());
        out[28..32].copy_from_slice(&(rate * 4).to_le_bytes());
        out[32..34].copy_from_slice(&4_u16.to_le_bytes());
        out
    }
}

//! Decoding with symphonia: WAV, FLAC, MP3, OGG/Vorbis, AAC/M4A, AIFF and more.

use std::fs::File;
use std::path::Path;

use infamous_application::{AudioDecoder, DecodeStream, DecodedInfo, PortError};
use infamous_domain::Channels;
use infamous_units::SampleRate;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// The symphonia-based decoder.
#[derive(Debug, Clone, Copy, Default)]
pub struct SymphoniaDecoder;

struct SymphoniaStream {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    info: DecodedInfo,
    /// Reused for every packet; it only grows when a packet is larger than any before.
    sample_buffer: Option<SampleBuffer<f32>>,
}

fn error(context: &str, e: impl std::fmt::Display) -> PortError {
    PortError(format!("{context}: {e}"))
}

impl SymphoniaStream {
    fn open(path: &Path) -> Result<Self, PortError> {
        let file =
            File::open(path).map_err(|e| error(&format!("cannot open {}", path.display()), e))?;
        let source = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(extension);
        }
        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                source,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|e| error("unsupported or damaged audio file", e))?;
        let format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| PortError("the file has no audio track".into()))?;
        let rate = track
            .codec_params
            .sample_rate
            .ok_or_else(|| PortError("the file does not state a sample rate".into()))?;
        let count = track
            .codec_params
            .channels
            .map(|c| c.count())
            .ok_or_else(|| PortError("the file does not state its channels".into()))?;
        let channels = Channels::from_count(count)
            .ok_or_else(|| PortError(format!("unsupported channel layout: {count} channels")))?;
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| error("unsupported codec", e))?;
        let track_id = track.id;
        Ok(Self {
            format,
            decoder,
            track_id,
            info: DecodedInfo {
                sample_rate: SampleRate(rate),
                channels,
            },
            sample_buffer: None,
        })
    }
}

impl AudioDecoder for SymphoniaDecoder {
    fn open(&self, path: &Path) -> Result<Box<dyn DecodeStream>, PortError> {
        Ok(Box::new(SymphoniaStream::open(path)?))
    }

    fn version(&self) -> u32 {
        1
    }
}

/// Maps a failed packet read: a clean end of file is `Ok(false)`, anything else is an error.
fn end_of_stream(e: SymphoniaError) -> Result<bool, PortError> {
    match e {
        SymphoniaError::IoError(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
        // A chained stream needs a new decoder; ending here would silently drop the rest.
        SymphoniaError::ResetRequired => Err(PortError(
            "the stream changes its codec parameters mid-file (decoder reset), which is not supported"
                .into(),
        )),
        e => Err(error("cannot read the audio stream", e)),
    }
}

impl DecodeStream for SymphoniaStream {
    fn info(&self) -> DecodedInfo {
        self.info
    }

    fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, PortError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(e) => return end_of_stream(e),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    let needed = decoded.capacity() * decoded.spec().channels.count();
                    let buffer = match &mut self.sample_buffer {
                        Some(buffer) if buffer.capacity() >= needed => buffer,
                        slot => slot.insert(SampleBuffer::new(
                            decoded.capacity() as u64,
                            *decoded.spec(),
                        )),
                    };
                    buffer.copy_interleaved_ref(decoded);
                    out.extend_from_slice(buffer.samples());
                    return Ok(true);
                }
                // A damaged packet is skipped, as players do.
                Err(SymphoniaError::DecodeError(_)) => continue,
                Err(e) => return Err(error("cannot decode the audio stream", e)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use symphonia::core::errors::Result as SymphoniaResult;
    use symphonia::core::formats::{Cue, Packet, SeekMode, SeekTo, SeekedTo, Track};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::Metadata;

    /// A format reader that hands out `packets` packets of `inner`, then asks for a decoder
    /// reset, like a chained stream does at the next link.
    struct ChainedFormat {
        inner: Box<dyn FormatReader>,
        packets: usize,
    }

    impl FormatReader for ChainedFormat {
        fn try_new(_: MediaSourceStream, _: &FormatOptions) -> SymphoniaResult<Self> {
            Err(SymphoniaError::Unsupported("built from a reader"))
        }

        fn cues(&self) -> &[Cue] {
            self.inner.cues()
        }

        fn metadata(&mut self) -> Metadata<'_> {
            self.inner.metadata()
        }

        fn seek(&mut self, mode: SeekMode, to: SeekTo) -> SymphoniaResult<SeekedTo> {
            self.inner.seek(mode, to)
        }

        fn tracks(&self) -> &[Track] {
            self.inner.tracks()
        }

        fn next_packet(&mut self) -> SymphoniaResult<Packet> {
            match self.packets.checked_sub(1) {
                Some(left) => {
                    self.packets = left;
                    self.inner.next_packet()
                }
                None => Err(SymphoniaError::ResetRequired),
            }
        }

        fn into_inner(self: Box<Self>) -> MediaSourceStream {
            self.inner.into_inner()
        }
    }

    fn write_wav(path: &Path, channels: u16, rate: u32, frames: usize) {
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for n in 0..frames {
            for c in 0..channels {
                w.write_sample((((n + usize::from(c)) % 100) as i16) * 100)
                    .unwrap();
            }
        }
        w.finalize().unwrap();
    }

    fn decode_all(path: &Path) -> (DecodedInfo, Vec<f32>) {
        let mut stream = SymphoniaDecoder.open(path).unwrap();
        let info = stream.info();
        let mut all = Vec::new();
        while stream.next_chunk(&mut all).unwrap() {}
        (info, all)
    }

    #[test]
    fn decodes_a_stereo_wav() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.wav");
        write_wav(&p, 2, 8_000, 500);
        let (info, samples) = decode_all(&p);
        assert_eq!(
            (info.sample_rate, info.channels),
            (SampleRate(8_000), Channels::Stereo)
        );
        assert_eq!(samples.len(), 1_000);
        assert!((samples[2] - (1.0 * 100.0 / 32_768.0)).abs() < 1e-6);
    }

    #[test]
    fn decodes_a_mono_wav() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("m.wav");
        write_wav(&p, 1, 44_100, 300);
        let (info, samples) = decode_all(&p);
        assert_eq!(
            (info.sample_rate, info.channels),
            (SampleRate(44_100), Channels::Mono)
        );
        assert_eq!(samples.len(), 300);
    }

    #[test]
    fn more_than_two_channels_is_a_typed_error() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("six.wav");
        write_wav(&p, 6, 48_000, 100);
        let err = SymphoniaDecoder.open(&p).err().unwrap();
        assert!(err.0.contains("unsupported channel layout"), "{}", err.0);
    }

    #[test]
    fn a_decoder_reset_is_an_error_not_the_end_of_the_stream() {
        let err = end_of_stream(SymphoniaError::ResetRequired).unwrap_err();
        assert!(err.0.contains("reset"), "{}", err.0);
    }

    #[test]
    fn a_decoder_reset_mid_file_fails_the_decode_instead_of_truncating_it() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("chained.wav");
        write_wav(&p, 1, 8_000, 500);
        let mut stream = SymphoniaStream::open(&p).unwrap();
        stream.format = Box::new(ChainedFormat {
            inner: stream.format,
            packets: 1,
        });
        let mut out = Vec::new();
        assert!(stream.next_chunk(&mut out).unwrap());
        let decoded = out.len();
        let err = stream.next_chunk(&mut out).unwrap_err();
        assert!(err.0.contains("reset"), "{}", err.0);
        assert_eq!(out.len(), decoded, "nothing is appended after the failure");
    }

    #[test]
    fn an_unexpected_eof_is_the_end_of_the_stream() {
        let eof = std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
        assert!(!end_of_stream(SymphoniaError::IoError(eof)).unwrap());
    }

    #[test]
    fn missing_and_garbage_files_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        assert!(SymphoniaDecoder.open(&dir.path().join("nope.wav")).is_err());
        let junk = dir.path().join("junk.wav");
        std::fs::write(&junk, vec![1_u8; 64]).unwrap();
        assert!(SymphoniaDecoder.open(&junk).is_err());
    }
}

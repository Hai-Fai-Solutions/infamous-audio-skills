//! WAV output through hound: 32-bit float or 24-bit PCM, written to a temporary name and renamed.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use hound::{SampleFormat, WavSpec, WavWriter};
use infamous_application::{OutputFile, OutputFileFactory, OutputFormat, PortError};
use infamous_units::SampleRate;

/// Creates stereo WAV files.
#[derive(Debug, Clone, Copy, Default)]
pub struct WavFileFactory;

struct WavFile {
    writer: Option<WavWriter<BufWriter<File>>>,
    temp: PathBuf,
    target: PathBuf,
    format: OutputFormat,
}

fn error(context: &str, e: impl std::fmt::Display) -> PortError {
    PortError(format!("{context}: {e}"))
}

impl OutputFileFactory for WavFileFactory {
    fn create(
        &self,
        path: &Path,
        rate: SampleRate,
        format: OutputFormat,
    ) -> Result<Box<dyn OutputFile>, PortError> {
        let temp = PathBuf::from(format!("{}.part", path.display()));
        let spec = match format {
            OutputFormat::Float32 => WavSpec {
                channels: 2,
                sample_rate: rate.0,
                bits_per_sample: 32,
                sample_format: SampleFormat::Float,
            },
            OutputFormat::Pcm24 => WavSpec {
                channels: 2,
                sample_rate: rate.0,
                bits_per_sample: 24,
                sample_format: SampleFormat::Int,
            },
        };
        let writer =
            WavWriter::create(&temp, spec).map_err(|e| error("cannot create the WAV file", e))?;
        Ok(Box::new(WavFile {
            writer: Some(writer),
            temp,
            target: path.to_path_buf(),
            format,
        }))
    }
}

impl OutputFile for WavFile {
    fn write(&mut self, interleaved_stereo: &[f32]) -> Result<(), PortError> {
        let writer = self
            .writer
            .as_mut()
            .ok_or_else(|| PortError("the file is already finished".into()))?;
        for sample in interleaved_stereo {
            let result = match self.format {
                OutputFormat::Float32 => writer.write_sample(*sample),
                OutputFormat::Pcm24 => {
                    writer.write_sample((sample.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32)
                }
            };
            result.map_err(|e| error("cannot write the WAV file", e))?;
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<(), PortError> {
        if let Some(writer) = self.writer.take() {
            if let Err(e) = writer.finalize() {
                let _ = fs::remove_file(&self.temp);
                return Err(error("cannot finish the WAV file", e));
            }
            if let Err(e) = fs::rename(&self.temp, &self.target) {
                let _ = fs::remove_file(&self.temp);
                return Err(error("cannot publish the WAV file", e));
            }
        }
        Ok(())
    }
}

impl Drop for WavFile {
    fn drop(&mut self) {
        if self.writer.is_some() {
            self.writer = None;
            let _ = fs::remove_file(&self.temp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_files_round_trip_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mix.wav");
        let mut file = WavFileFactory
            .create(&path, SampleRate(48_000), OutputFormat::Float32)
            .unwrap();
        let samples = [0.0_f32, 0.5, -0.25, 1.0, -1.0, 0.123];
        file.write(&samples).unwrap();
        file.finish().unwrap();
        let mut reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().channels, 2);
        assert_eq!(reader.spec().sample_rate, 48_000);
        let back: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
        assert_eq!(back, samples);
        assert!(!dir.path().join("mix.wav.part").exists());
    }

    #[test]
    fn pcm24_files_scale_and_clamp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mix24.wav");
        let mut file = WavFileFactory
            .create(&path, SampleRate(44_100), OutputFormat::Pcm24)
            .unwrap();
        file.write(&[0.5, -0.5, 2.0, -2.0]).unwrap();
        file.finish().unwrap();
        let mut reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().bits_per_sample, 24);
        let back: Vec<i32> = reader.samples::<i32>().map(Result::unwrap).collect();
        assert_eq!(back, vec![4_194_304, -4_194_304, 8_388_607, -8_388_607]);
    }

    #[test]
    fn an_unfinished_file_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gone.wav");
        {
            let mut file = WavFileFactory
                .create(&path, SampleRate(48_000), OutputFormat::Float32)
                .unwrap();
            file.write(&[0.1, 0.1]).unwrap();
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_failed_publish_removes_the_part_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mix.wav");
        // The target path is a directory, so the rename must fail.
        std::fs::create_dir(&path).unwrap();
        let mut file = WavFileFactory
            .create(&path, SampleRate(48_000), OutputFormat::Float32)
            .unwrap();
        file.write(&[0.1, 0.1]).unwrap();
        assert!(file.finish().is_err());
        assert!(!dir.path().join("mix.wav.part").exists());
    }
}

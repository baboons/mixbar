//! Recording system audio (or a single app) to a 32-bit float stereo WAV file.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};

use crate::dsp::{PeakMeter, Recorder};
use crate::hal::Device;
use crate::protocol::RecordingInfo;
use crate::sys::AudioObjectID;
use crate::tap::{Mute, ProcessTap, TapSession, TapTarget};

pub enum Source {
    /// Everything except these process objects.
    System { exclude: Vec<AudioObjectID> },
    /// Only one app's processes.
    App { name: String, processes: Vec<AudioObjectID> },
}

pub struct Recording {
    session: Option<TapSession>,
    writer: Option<JoinHandle<Result<()>>>,
    stop: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
    dropped: Arc<AtomicU64>,
    peak: Arc<PeakMeter>,
    level: f32,
    path: PathBuf,
    app: Option<String>,
    sample_rate: f64,
}

impl Recording {
    pub fn start(path: &Path, source: Source, output: &Device) -> Result<Recording> {
        if !path.is_absolute() {
            bail!("recording path must be absolute: {}", path.display());
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let (tap, app) = match source {
            Source::System { exclude } => (ProcessTap::new("Mixbar recording", &exclude, TapTarget::ExcludeGlobal, Mute::No)?, None),
            Source::App { name, processes } => {
                (ProcessTap::new(&format!("Mixbar recording {name}"), &processes, TapTarget::Include, Mute::No)?, Some(name))
            }
        };
        let rate = if tap.format.mSampleRate > 0.0 { tap.format.mSampleRate } else { 48_000.0 };
        // Four seconds of slack between the IO thread and the disk.
        let (producer, mut consumer) = rtrb::RingBuffer::<f32>::new((rate as usize) * 2 * 4);
        let dropped = Arc::new(AtomicU64::new(0));
        let peak = Arc::new(PeakMeter::default());
        let (d, p) = (dropped.clone(), peak.clone());
        let mut session = TapSession::new("Mixbar recording", tap, output, move |layout| Recorder::new(producer, layout, d, p))?;
        let sample_rate = session.layout.sample_rate;

        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: sample_rate.round() as u32,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut wav = hound::WavWriter::create(path, spec).with_context(|| format!("creating {}", path.display()))?;
        let stop = Arc::new(AtomicBool::new(false));
        let frames = Arc::new(AtomicU64::new(0));
        let (stop2, frames2) = (stop.clone(), frames.clone());
        let writer = std::thread::Builder::new().name("mixbar-recorder".into()).spawn(move || -> Result<()> {
            let mut pending = 0u64;
            loop {
                let stopping = stop2.load(Relaxed);
                while let Ok(sample) = consumer.pop() {
                    wav.write_sample(sample)?;
                    pending += 1;
                    if pending == 2 {
                        frames2.fetch_add(1, Relaxed);
                        pending = 0;
                    }
                }
                if stopping {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            wav.finalize()?;
            Ok(())
        })?;

        session.io.start()?;
        Ok(Recording {
            session: Some(session),
            writer: Some(writer),
            stop,
            frames,
            dropped,
            peak,
            level: 0.0,
            path: path.to_owned(),
            app,
            sample_rate,
        })
    }

    pub fn update_level(&mut self) {
        self.level = self.peak.take().max(self.level * 0.7);
    }

    pub fn info(&self) -> RecordingInfo {
        RecordingInfo {
            path: self.path.display().to_string(),
            app: self.app.clone(),
            seconds: self.frames.load(Relaxed) as f64 / self.sample_rate,
            sample_rate: self.sample_rate,
            dropped_frames: self.dropped.load(Relaxed),
            level: self.level,
        }
    }

    /// Stops capture, flushes everything to disk and returns the final stats.
    pub fn finish(mut self) -> Result<RecordingInfo> {
        self.shutdown()?;
        Ok(self.info())
    }

    fn shutdown(&mut self) -> Result<()> {
        drop(self.session.take()); // stops the IOProc before we drain the ring
        self.stop.store(true, Relaxed);
        if let Some(writer) = self.writer.take() {
            writer.join().map_err(|_| anyhow!("recorder thread panicked"))??;
        }
        Ok(())
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        if let Err(err) = self.shutdown() {
            log::error!("finishing recording {}: {err}", self.path.display());
        }
    }
}

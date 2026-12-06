//! Real-time audio handlers. Everything in here runs on HAL IO threads: no locks, no allocation,
//! no syscalls. Control flows in through atomics, levels flow out the same way.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use crate::sys::AudioBuffer;
use crate::tap::{IoHandler, TapLayout, samples, samples_mut, tap_buffer};

#[derive(Debug, Default)]
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    pub fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
    pub fn store(&self, v: f32) {
        self.0.store(v.to_bits(), Relaxed)
    }
}

/// Peak level since the last read. Non-negative f32s order the same as their bit patterns, so a
/// plain integer `fetch_max` is a lock-free float max.
#[derive(Debug, Default)]
pub struct PeakMeter(AtomicU32);

impl PeakMeter {
    #[inline]
    pub fn note(&self, peak: f32) {
        if peak > 0.0 {
            self.0.fetch_max(peak.to_bits(), Relaxed);
        }
    }
    pub fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Relaxed))
    }
}

/// Shared between the engine (writer) and a route's IOProc (reader).
#[derive(Debug)]
pub struct RouteControl {
    pub gain: AtomicF32,
    pub pan: AtomicF32,
    /// Output peak, after gain (what you hear).
    pub peak: PeakMeter,
    /// Input peak, before gain: whether the app itself is making sound, even when muted.
    pub source_peak: PeakMeter,
}

impl RouteControl {
    pub fn new(gain: f32, pan: f32) -> Arc<Self> {
        Arc::new(RouteControl {
            gain: AtomicF32::new(gain),
            pan: AtomicF32::new(pan),
            peak: PeakMeter::default(),
            source_peak: PeakMeter::default(),
        })
    }
}

/// Maps a volume percentage (0..=200, 100 = unchanged) to linear gain. Squared, so the slider
/// feels roughly even in loudness: 50% ≈ -12 dB, 200% = +12 dB.
pub fn volume_to_gain(percent: u16) -> f32 {
    let x = percent.min(crate::MAX_APP_VOLUME) as f32 / 100.0;
    x * x
}

/// Gentle limiter for boosted audio: transparent below 0.8, saturates smoothly towards 1.0.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let a = x.abs();
    if a <= KNEE {
        x
    } else {
        let y = KNEE + (1.0 - KNEE) * ((a - KNEE) / (1.0 - KNEE)).tanh();
        y.copysign(x)
    }
}

fn silence(output: &mut [AudioBuffer]) {
    for b in output.iter_mut() {
        unsafe { samples_mut(b) }.fill(0.0);
    }
}

#[derive(Clone, Copy)]
struct Target {
    ptr: *mut f32,
    len: usize,
    offset: usize,
    stride: usize,
}

/// Plays a tapped app back into the aggregate's output with the route's gain and pan.
pub struct Playback {
    control: Arc<RouteControl>,
    layout: TapLayout,
    gain: f32,
    pan: f32,
}

impl Playback {
    pub fn new(control: Arc<RouteControl>, layout: TapLayout) -> Self {
        let gain = control.gain.load();
        let pan = control.pan.load();
        Playback { control, layout, gain, pan }
    }
}

impl IoHandler for Playback {
    fn process(&mut self, input: &[AudioBuffer], output: &mut [AudioBuffer]) {
        silence(output);
        let target_gain = self.control.gain.load();
        let target_pan = self.control.pan.load().clamp(-1.0, 1.0);
        let Some(tap) = tap_buffer(input, &self.layout) else {
            self.gain = target_gain;
            self.pan = target_pan;
            return;
        };
        let src = unsafe { samples(tap) };
        let in_ch = tap.mNumberChannels.max(1) as usize;
        self.control.source_peak.note(src.iter().fold(0.0f32, |m, s| m.max(s.abs())));

        // Find the first two output channels across however the device lays out its buffers.
        let mut targets = [Target { ptr: std::ptr::null_mut(), len: 0, offset: 0, stride: 1 }; 2];
        let mut found = 0;
        let mut total_channels = 0usize;
        for b in output.iter_mut() {
            let nch = b.mNumberChannels.max(1) as usize;
            let data = unsafe { samples_mut(b) };
            for c in 0..nch {
                if found < 2 {
                    targets[found] = Target { ptr: data.as_mut_ptr(), len: data.len(), offset: c, stride: nch };
                    found += 1;
                }
            }
            total_channels += nch;
        }
        if found == 0 {
            return;
        }
        let mut frames = src.len() / in_ch;
        for t in &targets[..found] {
            frames = frames.min(t.len / t.stride);
        }
        if frames == 0 {
            return;
        }

        let (g0, p0) = (self.gain, self.pan);
        let inv = 1.0 / frames as f32;
        let limit = target_gain > 1.0 || g0 > 1.0;
        let mono = total_channels == 1;
        let mut peak = 0.0f32;
        for f in 0..frames {
            let t = (f + 1) as f32 * inv;
            let g = g0 + (target_gain - g0) * t;
            let p = p0 + (target_pan - p0) * t;
            let (mut l, mut r) = if in_ch >= 2 { (src[f * in_ch], src[f * in_ch + 1]) } else { (src[f], src[f]) };
            l *= g * (1.0 - p).min(1.0);
            r *= g * (1.0 + p).min(1.0);
            if limit {
                l = soft_clip(l);
                r = soft_clip(r);
            }
            peak = peak.max(l.abs()).max(r.abs());
            unsafe {
                if mono {
                    let t0 = targets[0];
                    *t0.ptr.add(f * t0.stride + t0.offset) = 0.5 * (l + r);
                } else {
                    let t0 = targets[0];
                    *t0.ptr.add(f * t0.stride + t0.offset) = l;
                    if found > 1 {
                        let t1 = targets[1];
                        *t1.ptr.add(f * t1.stride + t1.offset) = r;
                    }
                }
            }
        }
        self.gain = target_gain;
        self.pan = target_pan;
        self.control.peak.note(peak);
    }
}

/// Measures a tap without producing any output (used by auto-pause).
pub struct Meter {
    peak: Arc<PeakMeter>,
    layout: TapLayout,
}

impl Meter {
    pub fn new(peak: Arc<PeakMeter>, layout: TapLayout) -> Self {
        Meter { peak, layout }
    }
}

impl IoHandler for Meter {
    fn process(&mut self, input: &[AudioBuffer], output: &mut [AudioBuffer]) {
        silence(output);
        if let Some(tap) = tap_buffer(input, &self.layout) {
            let peak = unsafe { samples(tap) }.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            self.peak.note(peak);
        }
    }
}

/// Copies a tap into a lock-free ring buffer as interleaved stereo for a writer thread.
pub struct Recorder {
    producer: rtrb::Producer<f32>,
    layout: TapLayout,
    dropped: Arc<AtomicU64>,
    peak: Arc<PeakMeter>,
}

impl Recorder {
    pub fn new(producer: rtrb::Producer<f32>, layout: TapLayout, dropped: Arc<AtomicU64>, peak: Arc<PeakMeter>) -> Self {
        Recorder { producer, layout, dropped, peak }
    }
}

impl IoHandler for Recorder {
    fn process(&mut self, input: &[AudioBuffer], output: &mut [AudioBuffer]) {
        silence(output);
        let Some(tap) = tap_buffer(input, &self.layout) else { return };
        let src = unsafe { samples(tap) };
        let in_ch = tap.mNumberChannels.max(1) as usize;
        let frames = src.len() / in_ch;
        let mut peak = 0.0f32;
        for f in 0..frames {
            let (l, r) = if in_ch >= 2 { (src[f * in_ch], src[f * in_ch + 1]) } else { (src[f], src[f]) };
            peak = peak.max(l.abs()).max(r.abs());
            if self.producer.slots() < 2 {
                self.dropped.fetch_add((frames - f) as u64, Relaxed);
                break;
            }
            let _ = self.producer.push(l);
            let _ = self.producer.push(r);
        }
        self.peak.note(peak);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;

    fn buffer(data: &mut [f32], channels: u32) -> AudioBuffer {
        AudioBuffer {
            mNumberChannels: channels,
            mDataByteSize: (data.len() * 4) as u32,
            mData: data.as_mut_ptr() as *mut c_void,
        }
    }

    fn layout() -> TapLayout {
        TapLayout { tap_buffer: 0, tap_channels: 2, sample_rate: 48_000.0 }
    }

    #[test]
    fn gain_curve() {
        assert_eq!(volume_to_gain(100), 1.0);
        assert_eq!(volume_to_gain(0), 0.0);
        assert!((volume_to_gain(50) - 0.25).abs() < 1e-6);
        assert_eq!(volume_to_gain(200), 4.0);
        assert_eq!(volume_to_gain(999), 4.0);
    }

    #[test]
    fn soft_clip_is_transparent_then_bounded() {
        assert_eq!(soft_clip(0.5), 0.5);
        assert_eq!(soft_clip(-0.8), -0.8);
        assert!(soft_clip(10.0) <= 1.0 && soft_clip(10.0) > 0.99);
        assert!(soft_clip(-3.0) >= -1.0);
    }

    #[test]
    fn playback_applies_gain_to_interleaved_stereo() {
        let control = RouteControl::new(0.25, 0.0);
        let mut pb = Playback::new(control.clone(), layout());
        let mut input = vec![0.5f32, -0.5, 0.5, -0.5, 0.5, -0.5];
        let mut out = vec![9.0f32; 6];
        let inb = [buffer(&mut input, 2)];
        let mut outb = [buffer(&mut out, 2)];
        pb.process(&inb, &mut outb);
        assert_eq!(out, vec![0.125, -0.125, 0.125, -0.125, 0.125, -0.125]);
        assert!((control.peak.take() - 0.125).abs() < 1e-6);
        assert_eq!(control.peak.take(), 0.0);
    }

    #[test]
    fn playback_ramps_between_gains() {
        let control = RouteControl::new(1.0, 0.0);
        let mut pb = Playback::new(control.clone(), layout());
        control.gain.store(0.0);
        let mut input = vec![1.0f32; 8];
        let mut out = vec![0.0f32; 8];
        let inb = [buffer(&mut input, 2)];
        let mut outb = [buffer(&mut out, 2)];
        pb.process(&inb, &mut outb);
        // 4 frames ramping 1.0 -> 0.0: 0.75, 0.5, 0.25, 0.0
        assert_eq!(out, vec![0.75, 0.75, 0.5, 0.5, 0.25, 0.25, 0.0, 0.0]);
    }

    #[test]
    fn playback_pans_and_handles_non_interleaved_output() {
        let control = RouteControl::new(1.0, -1.0); // hard left
        let mut pb = Playback::new(control, layout());
        let mut input = vec![0.5f32, 0.5, 0.5, 0.5];
        let mut left = vec![0.0f32; 2];
        let mut right = vec![7.0f32; 2];
        let mut extra = vec![7.0f32; 2];
        let inb = [buffer(&mut input, 2)];
        let mut outb = [buffer(&mut left, 1), buffer(&mut right, 1), buffer(&mut extra, 1)];
        pb.process(&inb, &mut outb);
        assert_eq!(left, vec![0.5, 0.5]);
        assert_eq!(right, vec![0.0, 0.0]);
        assert_eq!(extra, vec![0.0, 0.0], "unused channels are silenced");
    }

    #[test]
    fn playback_downmixes_to_mono_device() {
        let control = RouteControl::new(1.0, 0.0);
        let mut pb = Playback::new(control, layout());
        let mut input = vec![1.0f32, 0.0, 0.0, 1.0];
        let mut out = vec![0.0f32; 2];
        let inb = [buffer(&mut input, 2)];
        let mut outb = [buffer(&mut out, 1)];
        pb.process(&inb, &mut outb);
        assert_eq!(out, vec![0.5, 0.5]);
    }

    #[test]
    fn playback_skips_device_input_streams() {
        let control = RouteControl::new(1.0, 0.0);
        let mut pb = Playback::new(control, TapLayout { tap_buffer: 1, tap_channels: 2, sample_rate: 48_000.0 });
        let mut mic = vec![0.9f32; 2];
        let mut tap = vec![0.1f32; 4];
        let mut out = vec![0.0f32; 4];
        let inb = [buffer(&mut mic, 1), buffer(&mut tap, 2)];
        let mut outb = [buffer(&mut out, 2)];
        pb.process(&inb, &mut outb);
        assert_eq!(out, vec![0.1; 4]);
    }

    #[test]
    fn recorder_writes_interleaved_stereo() {
        let (producer, mut consumer) = rtrb::RingBuffer::new(16);
        let dropped = Arc::new(AtomicU64::new(0));
        let peak = Arc::new(PeakMeter::default());
        let mut rec = Recorder::new(producer, layout(), dropped.clone(), peak.clone());
        let mut input = vec![0.1f32, 0.2, 0.3, 0.4];
        let inb = [buffer(&mut input, 2)];
        rec.process(&inb, &mut []);
        let got: Vec<f32> = std::iter::from_fn(|| consumer.pop().ok()).collect();
        assert_eq!(got, vec![0.1, 0.2, 0.3, 0.4]);
        assert_eq!(dropped.load(Relaxed), 0);
        assert!((peak.take() - 0.4).abs() < 1e-6);
    }
}

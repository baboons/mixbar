//! Auto-pause timing, modelled on Background Music's:
//!
//! * other audio becomes audible → pause the player once it has stayed audible for
//!   `pause_delay_ms` (1.5 s by default, so notification sounds don't pause the music);
//! * other audio goes silent → resume after 10% of the time it was audible, clamped to
//!   `[max_unpause_delay_ms / 10, max_unpause_delay_ms]`, so a short interruption only causes a
//!   short gap while a finished video call gets a few seconds of quiet first.

use std::time::{Duration, Instant};

use crate::settings::AutoPauseSettings;

/// Peak level above which another app counts as audible (-60 dBFS).
pub const AUDIBLE_THRESHOLD: f32 = 0.001;

/// Other audio only counts as stopped after this much continuous silence, so the gaps between
/// words in a call don't restart the pause delay (or resume the music mid-conversation).
pub const SILENCE_HOLD: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Pause,
    Resume,
}

#[derive(Debug)]
pub struct AutoPause {
    audible: bool,
    last_sound: Option<Instant>,
    went_audible: Instant,
    pause_at: Option<Instant>,
    resume_at: Option<Instant>,
    /// Mixbar paused the player and owes it a resume.
    pub paused_by_us: bool,
}

impl Default for AutoPause {
    fn default() -> Self {
        AutoPause { audible: false, last_sound: None, went_audible: Instant::now(), pause_at: None, resume_at: None, paused_by_us: false }
    }
}

impl AutoPause {
    pub fn is_audible(&self) -> bool {
        self.audible
    }

    /// Feed whether other audio was heard since the last call; returns what to do to the
    /// player, if anything.
    pub fn update(&mut self, now: Instant, sound: bool, cfg: &AutoPauseSettings) -> Option<Action> {
        if sound {
            self.last_sound = Some(now);
        }
        let audible = self.last_sound.is_some_and(|t| now.duration_since(t) < SILENCE_HOLD);
        if audible && !self.audible {
            self.audible = true;
            self.went_audible = now;
            self.resume_at = None;
            if !self.paused_by_us {
                self.pause_at = Some(now + Duration::from_millis(cfg.pause_delay_ms));
            }
        } else if !audible && self.audible {
            self.audible = false;
            self.pause_at = None;
            if self.paused_by_us {
                let max = Duration::from_millis(cfg.max_unpause_delay_ms);
                let delay = now.duration_since(self.went_audible).mul_f32(0.1).clamp(max / 10, max);
                self.resume_at = Some(now + delay);
            }
        }

        if let Some(at) = self.pause_at
            && now >= at && self.audible && !self.paused_by_us {
                self.pause_at = None;
                self.paused_by_us = true; // optimistic; cleared if the player turns out not to be playing
                return Some(Action::Pause);
            }
        if let Some(at) = self.resume_at
            && now >= at && !self.audible && self.paused_by_us {
                self.resume_at = None;
                self.paused_by_us = false;
                return Some(Action::Resume);
            }
        None
    }

    /// Forget everything (auto-pause disabled, or the player quit).
    pub fn reset(&mut self) {
        *self = AutoPause::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(pause: u64, max_unpause: u64) -> AutoPauseSettings {
        AutoPauseSettings { enabled: true, player: Some("com.spotify.client".into()), pause_delay_ms: pause, max_unpause_delay_ms: max_unpause }
    }

    #[test]
    fn pauses_immediately_and_resumes_after_min_delay() {
        let c = cfg(0, 3500);
        let t0 = Instant::now();
        let mut ap = AutoPause::default();
        assert_eq!(ap.update(t0, true, &c), Some(Action::Pause));
        assert!(ap.paused_by_us);
        // Audible for 1s (+ the silence hold) → ~150ms weighted, clamped up to 350ms minimum.
        let t1 = t0 + Duration::from_secs(1);
        assert_eq!(ap.update(t1, false, &c), None);
        assert_eq!(ap.update(t1 + Duration::from_millis(300), false, &c), None);
        assert_eq!(ap.update(t1 + Duration::from_millis(360), false, &c), Some(Action::Resume));
        assert!(!ap.paused_by_us);
    }

    #[test]
    fn long_audio_waits_the_max_delay() {
        let c = cfg(0, 3500);
        let t0 = Instant::now();
        let mut ap = AutoPause::default();
        ap.update(t0, true, &c);
        let t1 = t0 + Duration::from_secs(600);
        ap.update(t1, false, &c);
        assert_eq!(ap.update(t1 + Duration::from_millis(3400), false, &c), None);
        assert_eq!(ap.update(t1 + Duration::from_millis(3500), false, &c), Some(Action::Resume));
    }

    #[test]
    fn pause_delay_ignores_short_blips() {
        let c = cfg(500, 3500);
        let t0 = Instant::now();
        let mut ap = AutoPause::default();
        assert_eq!(ap.update(t0, true, &c), None);
        assert_eq!(ap.update(t0 + Duration::from_millis(200), false, &c), None);
        assert_eq!(ap.update(t0 + Duration::from_millis(700), false, &c), None);
        assert!(!ap.paused_by_us);
        assert_eq!(ap.update(t0 + Duration::from_millis(800), true, &c), None);
        assert_eq!(ap.update(t0 + Duration::from_millis(1300), true, &c), Some(Action::Pause));
    }

    #[test]
    fn speech_gaps_do_not_restart_the_pause_delay() {
        let c = cfg(1500, 3500);
        let t0 = Instant::now();
        let mut ap = AutoPause::default();
        // Talking: 300 ms of sound, 300 ms of silence, repeated, sampled every 150 ms.
        let mut paused_at = None;
        for step in 0..20u64 {
            let t = t0 + Duration::from_millis(step * 150);
            let sound = (step * 150) % 600 < 300;
            if ap.update(t, sound, &c) == Some(Action::Pause) {
                paused_at = Some(step * 150);
            }
        }
        assert_eq!(paused_at, Some(1500));
    }

    #[test]
    fn audio_returning_cancels_resume() {
        let c = cfg(0, 3500);
        let t0 = Instant::now();
        let mut ap = AutoPause::default();
        ap.update(t0, true, &c);
        ap.update(t0 + Duration::from_secs(10), false, &c); // resume scheduled in 1s
        assert_eq!(ap.update(t0 + Duration::from_millis(10_500), true, &c), None);
        assert_eq!(ap.update(t0 + Duration::from_secs(12), true, &c), None);
        assert!(ap.paused_by_us);
    }
}

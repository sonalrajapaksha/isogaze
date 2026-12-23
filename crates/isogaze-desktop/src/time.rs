//! Physical-time controller separating displayed time, requested time, index vs physical seek,
//! playback controls, and latest-seek superseding semantics (`docs/visualization/analysis.md`).

use std::sync::Arc;
use std::time::Duration;

use isogaze_core::vtk_series::TimeSeries;

/// How the user targets a timestep in the time bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeSeekMode {
    Physical,
    Index,
}

/// Interpolation policy shown in the time bar.
///
/// Phase 03 preview supports exact stored frame samples (`NearestSample`). Linear temporal
/// interpolation is declared explicitly as unsupported so the UI never fabricates values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeInterpolationMode {
    NearestSample,
    LinearUnsupported,
}

impl TimeInterpolationMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::NearestSample => "Nearest stored sample (exact)",
            Self::LinearUnsupported => "Linear interpolation (unsupported in Phase 03)",
        }
    }
}

/// Snapshot of physical-time state displayed in the bottom time bar and viewport HUD.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeDisplayState {
    pub has_series: bool,
    pub frame_count: usize,
    pub displayed_index: Option<usize>,
    pub displayed_time: Option<f64>,
    pub requested_index: Option<usize>,
    pub requested_time: Option<f64>,
    pub min_time: Option<f64>,
    pub max_time: Option<f64>,
    pub is_time_stale: bool,
}

/// Physical-time state machine bound to a loaded [`TimeSeries`].
#[derive(Debug)]
pub struct TimeController {
    series: Option<Arc<TimeSeries>>,
    displayed_index: usize,
    requested_index: usize,
    requested_physical_time: f64,
    pub seek_mode: TimeSeekMode,
    pub interpolation_mode: TimeInterpolationMode,
    pub playing: bool,
    pub looping: bool,
    pub step_interval_secs: f32,
    playback_accum_secs: f32,
    pending_request_id: u64,
    displayed_request_id: u64,
}

impl Default for TimeController {
    fn default() -> Self {
        Self {
            series: None,
            displayed_index: 0,
            requested_index: 0,
            requested_physical_time: 0.0,
            seek_mode: TimeSeekMode::Physical,
            interpolation_mode: TimeInterpolationMode::NearestSample,
            playing: false,
            looping: true,
            step_interval_secs: 0.75,
            playback_accum_secs: 0.0,
            pending_request_id: 0,
            displayed_request_id: 0,
        }
    }
}

impl TimeController {
    /// Clears temporal state when a static single-frame `.vtu` is loaded.
    pub fn clear_series(&mut self) {
        self.series = None;
        self.displayed_index = 0;
        self.requested_index = 0;
        self.requested_physical_time = 0.0;
        self.playing = false;
        self.playback_accum_secs = 0.0;
        self.pending_request_id = 0;
        self.displayed_request_id = 0;
    }

    /// Attaches a validated [`TimeSeries`] and displays frame 0 immediately.
    pub fn set_series(&mut self, series: Arc<TimeSeries>) {
        let initial_time = series.frames.first().map_or(0.0, |f| f.time);
        self.series = Some(series);
        self.displayed_index = 0;
        self.requested_index = 0;
        self.requested_physical_time = initial_time;
        self.playing = false;
        self.playback_accum_secs = 0.0;
        self.pending_request_id = 1;
        self.displayed_request_id = 1;
    }

    pub fn series(&self) -> Option<&Arc<TimeSeries>> {
        self.series.as_ref()
    }

    pub fn frame_count(&self) -> usize {
        self.series.as_ref().map_or(0, |s| s.frames.len())
    }

    pub fn times(&self) -> Vec<f64> {
        self.series.as_ref().map(|s| s.times()).unwrap_or_default()
    }

    /// Requests a seek to `physical_time`, resolving the nearest stored frame index.
    ///
    /// Returns `(frame_index, resolved_time, request_id)` when a series is loaded.
    pub fn request_physical_time(&mut self, physical_time: f64) -> Option<(usize, f64, u64)> {
        let series = self.series.as_ref()?;
        if series.frames.is_empty() || !physical_time.is_finite() {
            return None;
        }
        let idx = nearest_frame_index(&series.frames, physical_time);
        let resolved_time = series.frames[idx].time;
        self.requested_physical_time = physical_time;
        self.requested_index = idx;
        self.pending_request_id += 1;
        Some((idx, resolved_time, self.pending_request_id))
    }

    /// Requests a seek to a discrete frame `index`.
    pub fn request_index(&mut self, index: usize) -> Option<(usize, f64, u64)> {
        let series = self.series.as_ref()?;
        if series.frames.is_empty() {
            return None;
        }
        let clamped = index.min(series.frames.len() - 1);
        let resolved_time = series.frames[clamped].time;
        self.requested_index = clamped;
        self.requested_physical_time = resolved_time;
        self.pending_request_id += 1;
        Some((clamped, resolved_time, self.pending_request_id))
    }

    /// Steps relative to the currently requested frame (`-1` back, `+1` forward).
    pub fn step(&mut self, delta: isize) -> Option<(usize, f64, u64)> {
        let count = self.frame_count();
        if count == 0 {
            return None;
        }
        let current = self.requested_index as isize;
        let next = if self.looping {
            (current + delta).rem_euclid(count as isize) as usize
        } else {
            (current + delta).clamp(0, (count - 1) as isize) as usize
        };
        if next == self.requested_index && self.displayed_index == next {
            return None;
        }
        self.request_index(next)
    }

    /// Advances playback timer; returns a new seek request when the next frame is due.
    pub fn tick_playback(&mut self, dt: Duration) -> Option<(usize, f64, u64)> {
        if !self.playing || self.frame_count() <= 1 {
            return None;
        }
        self.playback_accum_secs += dt.as_secs_f32();
        let interval = self.step_interval_secs.max(0.05);
        if self.playback_accum_secs < interval {
            return None;
        }
        self.playback_accum_secs -= interval;
        let next = self.requested_index + 1;
        if next >= self.frame_count() {
            if self.looping {
                self.request_index(0)
            } else {
                self.playing = false;
                None
            }
        } else {
            self.request_index(next)
        }
    }

    /// Marks `request_id` as committed/displayed only if it matches the latest pending request.
    ///
    /// Stale frame completions return `false` and never overwrite a newer seek target.
    pub fn commit_frame(&mut self, frame_index: usize, request_id: u64) -> bool {
        if request_id != self.pending_request_id {
            return false;
        }
        let Some(series) = self.series.as_ref() else {
            return false;
        };
        if frame_index >= series.frames.len() {
            return false;
        }
        self.displayed_index = frame_index;
        self.displayed_request_id = request_id;
        true
    }

    pub fn display_state(&self) -> TimeDisplayState {
        let Some(series) = self.series.as_ref() else {
            return TimeDisplayState {
                has_series: false,
                frame_count: 0,
                displayed_index: None,
                displayed_time: None,
                requested_index: None,
                requested_time: None,
                min_time: None,
                max_time: None,
                is_time_stale: false,
            };
        };
        if series.frames.is_empty() {
            return TimeDisplayState {
                has_series: false,
                frame_count: 0,
                displayed_index: None,
                displayed_time: None,
                requested_index: None,
                requested_time: None,
                min_time: None,
                max_time: None,
                is_time_stale: false,
            };
        }
        let displayed_time = series
            .frames
            .get(self.displayed_index)
            .map(|frame| frame.time);
        TimeDisplayState {
            has_series: true,
            frame_count: series.frames.len(),
            displayed_index: Some(self.displayed_index),
            displayed_time,
            requested_index: Some(self.requested_index),
            requested_time: Some(self.requested_physical_time),
            min_time: series.frames.first().map(|f| f.time),
            max_time: series.frames.last().map(|f| f.time),
            is_time_stale: self.displayed_request_id != self.pending_request_id
                || self.displayed_index != self.requested_index,
        }
    }
}

fn nearest_frame_index(frames: &[isogaze_core::vtk_series::Frame], target: f64) -> usize {
    let mut best_idx = 0usize;
    let mut best_dist = (frames[0].time - target).abs();
    for (idx, frame) in frames.iter().enumerate().skip(1) {
        let dist = (frame.time - target).abs();
        if dist < best_dist {
            best_dist = dist;
            best_idx = idx;
        }
    }
    best_idx
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::synthetic::unit_cube_pressure;
    use isogaze_core::vtk_series::Frame;

    fn sample_series() -> Arc<TimeSeries> {
        let frames = vec![
            Frame {
                time: 0.0,
                dataset: unit_cube_pressure(1).unwrap().into(),
            },
            Frame {
                time: 0.5,
                dataset: unit_cube_pressure(2).unwrap().into(),
            },
            Frame {
                time: 2.0,
                dataset: unit_cube_pressure(3).unwrap().into(),
            },
        ];
        Arc::new(TimeSeries::new(frames).unwrap())
    }

    #[test]
    fn irregular_physical_seek_and_latest_commit_reject_stale_frames() {
        let mut ctrl = TimeController::default();
        ctrl.set_series(sample_series());

        let (idx1, t1, req1) = ctrl.request_physical_time(0.6).unwrap();
        assert_eq!(idx1, 1);
        assert_eq!(t1, 0.5);
        assert!(ctrl.display_state().is_time_stale);
        assert_eq!(ctrl.display_state().displayed_time, Some(0.0));
        assert_eq!(ctrl.display_state().requested_time, Some(0.6));

        // Rapid scrub supersedes req1 before it commits.
        let (idx2, t2, req2) = ctrl.request_physical_time(1.8).unwrap();
        assert_eq!(idx2, 2);
        assert_eq!(t2, 2.0);

        // Late completion of req1 must be rejected.
        assert!(!ctrl.commit_frame(idx1, req1));
        assert_eq!(ctrl.display_state().displayed_index, Some(0));

        // Latest request commits cleanly.
        assert!(ctrl.commit_frame(idx2, req2));
        let state = ctrl.display_state();
        assert!(!state.is_time_stale);
        assert_eq!(state.displayed_index, Some(2));
        assert_eq!(state.displayed_time, Some(2.0));
    }
}

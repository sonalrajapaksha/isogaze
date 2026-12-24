use super::{DesktopApp, picture_work::PictureState};
use eframe::egui;
use std::time::{Duration, Instant};

const REPORTED_HOLD: Duration = Duration::from_millis(50);

pub(super) struct HoldAudit {
    started: Instant,
    last_frame: Option<Instant>,
    longest: Duration,
    had_picture: bool,
    was_preparing: bool,
    last_failure: Option<String>,
}

impl HoldAudit {
    pub(super) fn new() -> Self {
        Self {
            started: Instant::now(),
            last_frame: None,
            longest: Duration::ZERO,
            had_picture: false,
            was_preparing: false,
            last_failure: None,
        }
    }

    fn note_frame(&mut self, now: Instant) -> Option<Duration> {
        let gap = now.duration_since(self.last_frame.replace(now)?);
        self.longest = self.longest.max(gap);
        (gap >= REPORTED_HOLD).then_some(gap)
    }
}

impl DesktopApp {
    pub(super) fn audit_holds(&mut self, ctx: &egui::Context) {
        let has_picture = self.render_snapshot.is_some();
        let state = self.picture_work.state();
        let is_preparing = matches!(state, Some(PictureState::Preparing { .. }));
        let failure = match state {
            Some(PictureState::Failed(reason)) => Some(reason),
            _ => None,
        };
        let Some(audit) = &mut self.hold_audit else {
            return;
        };
        let now = Instant::now();
        let at = now.duration_since(audit.started).as_millis();
        if let Some(gap) = audit.note_frame(now) {
            println!("[HOLD] at={at} ms gap={} ms", gap.as_millis());
        }
        if is_preparing != audit.was_preparing {
            audit.was_preparing = is_preparing;
            println!("[PICTURE] preparing={is_preparing}");
        }
        if has_picture != audit.had_picture {
            audit.had_picture = has_picture;
            println!(
                "[PICTURE] at={at} ms shown={has_picture} longest_gap={} ms",
                audit.longest.as_millis()
            );
        }
        if failure != audit.last_failure {
            if let Some(reason) = &failure {
                println!("[PICTURE] at={at} ms refused: {reason}");
            }
            audit.last_failure = failure;
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_long_gaps_between_frames_are_reported() {
        let mut audit = HoldAudit::new();
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        assert_eq!(audit.note_frame(start), None);
        assert_eq!(audit.note_frame(after(16)), None);
        assert_eq!(
            audit.note_frame(after(136)),
            Some(Duration::from_millis(120))
        );
        assert_eq!(audit.note_frame(after(150)), None);
        assert_eq!(audit.longest, Duration::from_millis(120));
    }
}

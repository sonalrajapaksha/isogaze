use std::time::{SystemTime, UNIX_EPOCH};

use crate::project_persistence::{ProjectHealth, SaveError};
use crate::review_text::{Tone, clean};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeAction {
    CheckAgain,
    Recover,
    OpenAutosave,
    DeleteAutosave,
    SaveAgain,
    ReplaceStored,
    OpenStored,
    CloseSaveProblem,
}

impl NoticeAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::CheckAgain => "Check again",
            Self::Recover => "Recover project",
            Self::OpenAutosave => "Open autosaved version",
            Self::DeleteAutosave => "Keep saved version and delete autosave",
            Self::SaveAgain => "Try to save again",
            Self::ReplaceStored => "Replace file with my version",
            Self::OpenStored => "Open the file on disk",
            Self::CloseSaveProblem => "Not now",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub tone: Tone,
    pub actions: Vec<NoticeAction>,
}

impl Notice {
    fn new(text: String, tone: Tone, actions: &[NoticeAction]) -> Self {
        Self {
            text,
            tone,
            actions: actions.to_vec(),
        }
    }
}

pub fn health_notices(health: &ProjectHealth) -> Vec<Notice> {
    let mut notices = Vec::new();
    if let Some(pid) = health.locked {
        let writer = pid.map_or_else(String::new, |pid| format!(" (process {pid})"));
        notices.push(Notice::new(
            format!(
                "[LOCKED] Another program{writer} is writing to this project. You can look at it, but saving and decisions wait until it finishes."
            ),
            Tone::Caution,
            &[NoticeAction::CheckAgain],
        ));
    }
    if !health.recoverable.is_empty() {
        notices.push(Notice::new(
            format!(
                "[NEEDS RECOVERY] {}.",
                clean(&health.recoverable.join(". "))
            ),
            Tone::Bad,
            &[NoticeAction::Recover],
        ));
    }
    if let Some(autosave) = &health.autosave {
        notices.push(Notice::new(
            format!(
                "[AUTOSAVE] Unsaved work from {} is available. The saved project does not contain it.",
                age(autosave.saved_at_ms)
            ),
            Tone::Info,
            &[NoticeAction::OpenAutosave, NoticeAction::DeleteAutosave],
        ));
    }
    for problem in &health.problems {
        notices.push(Notice::new(
            format!("[PROBLEM] {}", clean(problem)),
            Tone::Bad,
            &[NoticeAction::CheckAgain],
        ));
    }
    notices
}

pub fn save_notice(path: &str, error: &SaveError) -> Notice {
    let actions: &[NoticeAction] = match error {
        SaveError::Locked { .. } | SaveError::Other(_) => {
            &[NoticeAction::SaveAgain, NoticeAction::CloseSaveProblem]
        }
        SaveError::NeedsRecovery { .. } => &[NoticeAction::Recover, NoticeAction::CloseSaveProblem],
        SaveError::ChangedOnDisk => &[
            NoticeAction::ReplaceStored,
            NoticeAction::OpenStored,
            NoticeAction::CloseSaveProblem,
        ],
        SaveError::AlreadyExists => &[NoticeAction::ReplaceStored, NoticeAction::CloseSaveProblem],
    };
    let kept = if actions.contains(&NoticeAction::ReplaceStored) {
        ". If you replace the file, its current version is kept beside it with .prev.json at the end of its name"
    } else {
        ""
    };
    Notice::new(
        format!(
            "[NOT SAVED] {}: {}{kept}.",
            clean(path),
            clean(&error.to_string())
        ),
        Tone::Bad,
        actions,
    )
}

fn age(saved_at_ms: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |now| now.as_millis() as u64);
    let minutes = now.saturating_sub(saved_at_ms) / 60_000;
    match minutes {
        0 => "less than a minute ago".into(),
        1..=119 => format!("{minutes} minute(s) ago"),
        120..=2879 => format!("{} hours ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_problem_has_words_and_a_next_step() {
        let health = ProjectHealth {
            locked: Some(Some(42)),
            recoverable: vec!["The approval of proposal p-0001 was interrupted".into()],
            problems: vec!["the journal is unreadable".into()],
            ..Default::default()
        };
        let notices = health_notices(&health);
        assert!(notices[0].text.contains("process 42"));
        assert_eq!(notices[1].actions, [NoticeAction::Recover]);
        assert!(notices[1].text.contains("p-0001"));
        assert_eq!(notices.len(), 3);
        for error in [
            SaveError::Locked { pid: None },
            SaveError::NeedsRecovery {
                reason: "reason".into(),
            },
            SaveError::ChangedOnDisk,
            SaveError::AlreadyExists,
            SaveError::Other("disk full".into()),
        ] {
            let notice = save_notice("project.json", &error);
            assert!(notice.text.contains("othing was saved"), "{}", notice.text);
            assert!(notice.actions.len() > 1);
        }
        assert!(health_notices(&ProjectHealth::default()).is_empty());
    }

    #[test]
    fn an_age_is_readable() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        assert_eq!(age(now), "less than a minute ago");
        assert_eq!(age(now - 5 * 60_000), "5 minute(s) ago");
        assert_eq!(age(now - 3 * 3_600_000), "3 hours ago");
        assert_eq!(age(now - 72 * 3_600_000), "3 days ago");
    }
}

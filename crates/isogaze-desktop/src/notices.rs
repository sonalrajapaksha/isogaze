use std::time::{SystemTime, UNIX_EPOCH};

use std::path::{Path, PathBuf};

use crate::project_persistence::{ProjectHealth, SaveError};
use crate::review_text::{Tone, clean};
use crate::source_watch::SourceChange;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeAction {
    CheckAgain,
    FindSource,
    Recover,
    OpenAutosave,
    DeleteAutosave,
    SaveAgain,
    ReplaceStored,
    OpenStored,
    CloseSaveProblem,
    CloseNow,
    StayOpen,
}

impl NoticeAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::CheckAgain => "Check again",
            Self::FindSource => "Find file...",
            Self::Recover => "Recover project",
            Self::OpenAutosave => "Open autosaved version",
            Self::DeleteAutosave => "Keep saved version and delete autosave",
            Self::SaveAgain => "Try to save again",
            Self::ReplaceStored => "Replace file with my version",
            Self::OpenStored => "Open the file on disk",
            Self::CloseSaveProblem => "Not now",
            Self::CloseNow => "Close without waiting",
            Self::StayOpen => "Stay open",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub project: PathBuf,
    pub text: String,
    pub tone: Tone,
    pub actions: Vec<NoticeAction>,
}

impl Notice {
    fn new(project: &Path, text: String, tone: Tone, actions: &[NoticeAction]) -> Self {
        Self {
            project: project.to_path_buf(),
            text,
            tone,
            actions: actions.to_vec(),
        }
    }
}

pub(crate) fn opened_source_notice(change: &SourceChange) -> Notice {
    let (path, reason) = match change {
        SourceChange::Missing(path) => (path, "was moved or removed"),
        SourceChange::Changed(path) => (path, "changed on disk"),
    };
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    Notice::new(
        path,
        format!(
            "‘{}’ {reason}. The view still shows the data you opened.",
            clean(&name)
        ),
        Tone::Caution,
        &[],
    )
}

pub fn health_notices(health: &ProjectHealth, name: Option<&str>) -> Vec<Notice> {
    let project = health.path.as_path();
    let name = name.map_or_else(String::new, |name| format!("{}: ", clean(name)));
    let mut notices = Vec::new();
    if let Some(pid) = health.locked {
        let writer = pid.map_or_else(String::new, |pid| format!(" (process {pid})"));
        notices.push(Notice::new(
            project,
            format!(
                "[LOCKED] {name}Another program{writer} is writing to this project. You can look at it, but saving and decisions wait until it finishes."
            ),
            Tone::Caution,
            &[NoticeAction::CheckAgain],
        ));
    }
    if !health.recoverable.is_empty() {
        notices.push(Notice::new(
            project,
            format!(
                "[NEEDS RECOVERY] {name}{}.",
                clean(&health.recoverable.join(". "))
            ),
            Tone::Bad,
            &[NoticeAction::Recover],
        ));
    }
    if let Some(autosave) = &health.autosave {
        notices.push(Notice::new(
            project,
            format!(
                "[AUTOSAVE] {name}Unsaved work from {} is available. The saved project does not contain it.",
                age(autosave.saved_at_ms)
            ),
            Tone::Info,
            &[NoticeAction::OpenAutosave, NoticeAction::DeleteAutosave],
        ));
    }
    for problem in &health.problems {
        notices.push(Notice::new(
            project,
            format!("[PROBLEM] {name}{}", clean(problem)),
            Tone::Bad,
            &[NoticeAction::CheckAgain],
        ));
    }
    notices
}

pub fn closing_notice(jobs: &[String]) -> Notice {
    Notice::new(
        Path::new(""),
        format!(
            "[CLOSING] Isogaze closes when this is finished: {}. If you close without waiting, a save or an export can be lost, and an interrupted decision or recovery must be finished when you open the project again.",
            clean(&jobs.join(", "))
        ),
        Tone::Caution,
        &[NoticeAction::CloseNow, NoticeAction::StayOpen],
    )
}

pub fn unprotected_notice(project: &Path) -> Notice {
    Notice::new(
        project,
        "[NO AUTOSAVE] Your changes are not autosaved, because another program is writing to this project. Isogaze tries again every few seconds.".into(),
        Tone::Caution,
        &[],
    )
}

pub fn missing_source_notice(project: &Path, source: &Path) -> Notice {
    let name = source.file_name().map_or_else(
        || source.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    Notice::new(
        project,
        format!(
            "[MISSING SOURCE] Could not find '{}'. Choose its new location to keep working.",
            clean(&name)
        ),
        Tone::Bad,
        &[NoticeAction::FindSource, NoticeAction::CloseSaveProblem],
    )
}

pub fn changed_source_notice(project: &Path, source: &Path) -> Notice {
    let name = source.file_name().map_or_else(
        || source.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    Notice::new(
        project,
        format!(
            "[SOURCE CHANGED] '{}' changed on disk since this project was saved. Results may differ from the saved filters.",
            clean(&name)
        ),
        Tone::Caution,
        &[NoticeAction::CheckAgain, NoticeAction::CloseSaveProblem],
    )
}

pub fn multiblock_source_label(file_name: &str, block_name: Option<&str>) -> String {
    match block_name.map(str::trim).filter(|b| !b.is_empty()) {
        Some(block) => format!("{file_name} · {}", clean(block)),
        None => file_name.to_owned(),
    }
}

pub fn save_notice(project: &Path, error: &SaveError) -> Notice {
    let actions: &[NoticeAction] = match error {
        SaveError::Locked { .. } | SaveError::Other(_) => {
            &[NoticeAction::SaveAgain, NoticeAction::CloseSaveProblem]
        }
        SaveError::NeedsRecovery { .. } => &[NoticeAction::Recover, NoticeAction::CloseSaveProblem],
        SaveError::ChangedOnDisk { .. } => &[
            NoticeAction::ReplaceStored,
            NoticeAction::OpenStored,
            NoticeAction::CloseSaveProblem,
        ],
        SaveError::AlreadyExists { .. } => {
            &[NoticeAction::ReplaceStored, NoticeAction::CloseSaveProblem]
        }
    };
    let kept = if actions.contains(&NoticeAction::ReplaceStored) {
        ". If you replace the file, its current version is kept beside it with .prev.json at the end of its name"
    } else {
        ""
    };
    Notice::new(
        project,
        format!(
            "[NOT SAVED] {}: {}{kept}.",
            clean(&project.display().to_string()),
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
        let notices = health_notices(&health, Some("b.json"));
        assert!(
            notices
                .iter()
                .all(|notice| notice.text.contains("b.json: "))
        );
        assert!(notices[0].text.contains("process 42"));
        assert_eq!(notices[1].actions, [NoticeAction::Recover]);
        assert!(notices[1].text.contains("p-0001"));
        assert_eq!(notices.len(), 3);
        for error in [
            SaveError::Locked { pid: None },
            SaveError::NeedsRecovery {
                reason: "reason".into(),
            },
            SaveError::ChangedOnDisk {
                found: String::new(),
            },
            SaveError::AlreadyExists {
                found: String::new(),
                has_pipeline: true,
            },
            SaveError::Other("disk full".into()),
        ] {
            let notice = save_notice(Path::new("project.json"), &error);
            assert!(notice.text.contains("othing was saved"), "{}", notice.text);
            assert!(notice.actions.len() > 1);
        }
        assert!(health_notices(&ProjectHealth::default(), None).is_empty());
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

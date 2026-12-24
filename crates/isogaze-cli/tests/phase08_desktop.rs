#![cfg(unix)]

use isogaze_core::{
    journal::{JournalEntry, MAX_RETAINED_HISTORY, replay_journal, require_settled},
    project::PreviewProject,
    project_lock::{LockState, ProjectLock},
};
use isogaze_desktop::{
    jobs::{JobEvent, JobManager},
    project_persistence::{
        AutosaveRefusal, Draft, ProjectFile, SaveError, SaveRequest, SavedProject, inspect_health,
    },
    project_review::{ReviewedProject, review_project},
    session::Arrival,
};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

const WRITER_FOLDER: &str = "ISOGAZE_TEST_DESKTOP_WRITER";
const KILL_ATTEMPTS: usize = 60;
const CLI_SAVES: usize = 8;
const DESKTOP_SAVES: usize = 20;

struct Workspace {
    folder: tempfile::TempDir,
}

impl Workspace {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu"),
            folder.path().join("cube.vtu"),
        )
        .unwrap();
        let workspace = Self { folder };
        assert!(workspace.cli_save("first").status.success());
        workspace
    }

    fn manifest(&self) -> PathBuf {
        self.folder.path().join("project.json")
    }

    fn cli_save(&self, name: &str) -> Output {
        cli(&[
            "save-project",
            self.folder.path().join("cube.vtu").to_str().unwrap(),
            "--out",
            self.manifest().to_str().unwrap(),
            "--name",
            name,
        ])
    }

    fn stored(&self) -> PreviewProject {
        PreviewProject::from_json(&fs::read_to_string(self.manifest()).unwrap()).unwrap()
    }
}

fn cli(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .args(arguments)
        .output()
        .unwrap()
}

fn journaled_name(entry: &JournalEntry) -> String {
    PreviewProject::from_json(&entry.manifest_json)
        .unwrap()
        .name
}

fn draft(reviewed: &ReviewedProject, name: &str) -> Draft {
    let mut project = reviewed.loaded.project.clone();
    project.name = name.into();
    Draft {
        project,
        source: Some(reviewed.loaded.resolved_source_path.clone()),
    }
}

fn file(reviewed: &ReviewedProject) -> ProjectFile {
    ProjectFile {
        path: reviewed.path.clone(),
        digest: reviewed.digest.clone(),
    }
}

fn finished(jobs: &mut JobManager) -> JobEvent {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(arrival) = jobs.next_event() {
            let (Arrival::Current(event) | Arrival::Opening(event) | Arrival::Late(event)) =
                arrival;
            if !matches!(event, JobEvent::Stage { .. }) {
                return event;
            }
            continue;
        }
        assert!(Instant::now() < deadline, "the desktop job did not finish");
        std::thread::sleep(Duration::from_micros(200));
    }
}

fn desktop_save(
    jobs: &mut JobManager,
    draft: Draft,
    opened: ProjectFile,
) -> Result<SavedProject, SaveError> {
    jobs.submit_save_project(SaveRequest {
        path: opened.path.clone(),
        draft,
        opened: Some(opened),
        replace: None,
    })
    .unwrap();
    match finished(jobs) {
        JobEvent::ProjectSaved { result, .. } => *result,
        event => panic!("unexpected {event:?}"),
    }
}

#[test]
fn the_desktop_and_the_cli_never_overwrite_each_other_unseen() {
    let workspace = Workspace::new();
    let mut jobs = JobManager::new(16).unwrap();
    let mut from_desktop = Vec::new();
    let mut refused = 0;
    let from_cli = std::thread::scope(|scope| {
        let (desktop_committed, confirmed_desktop) = mpsc::channel();
        let (cli_committed, confirmed_cli) = mpsc::channel();
        let workspace = &workspace;
        let wait = Duration::from_secs(30);
        let cli_writer = scope.spawn(move || {
            confirmed_desktop.recv_timeout(wait).unwrap();
            let mut saved = Vec::new();
            let mut attempt = 0;
            while saved.len() < CLI_SAVES {
                attempt += 1;
                assert!(attempt < 500, "the CLI never got the project lock");
                let name = format!("cli-{attempt}");
                let output = workspace.cli_save(&name);
                if output.status.success() {
                    saved.push(name);
                    if saved.len() == 1 {
                        cli_committed.send(()).unwrap();
                        confirmed_desktop.recv_timeout(wait).unwrap();
                    }
                } else {
                    assert_eq!(output.status.code(), Some(6), "{output:?}");
                }
            }
            saved
        });
        let mut attempt = 0;
        while from_desktop.len() < DESKTOP_SAVES {
            attempt += 1;
            assert!(attempt < 5000, "the desktop never saved");
            let reviewed = review_project(&workspace.manifest()).unwrap();
            let name = format!("desktop-{attempt}");
            match desktop_save(&mut jobs, draft(&reviewed, &name), file(&reviewed)) {
                Ok(saved) => {
                    assert_eq!(saved.warning, None);
                    from_desktop.push((name, reviewed.digest));
                    if from_desktop.len() <= 2 {
                        desktop_committed.send(()).unwrap();
                    }
                    if from_desktop.len() == 1 {
                        confirmed_cli.recv_timeout(wait).unwrap();
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(SaveError::Locked { .. } | SaveError::ChangedOnDisk { .. }) => refused += 1,
                Err(error) => panic!("{error}"),
            }
        }
        cli_writer.join().unwrap()
    });
    println!(
        "{} desktop saves, {refused} refused, {} CLI saves",
        from_desktop.len(),
        from_cli.len()
    );
    let journal = replay_journal(&workspace.manifest()).unwrap();
    const { assert!(1 + CLI_SAVES + DESKTOP_SAVES <= MAX_RETAINED_HISTORY) };
    assert_eq!(
        journal.entries.len(),
        1 + from_desktop.len() + from_cli.len()
    );
    for (index, entry) in journal.entries.iter().enumerate() {
        assert_eq!(entry.sequence, index as u64 + 1);
    }
    let recorded = |name: &str| {
        journal
            .entries
            .iter()
            .find(|entry| journaled_name(entry) == name)
            .unwrap_or_else(|| panic!("{name} is not in the journal"))
    };
    let writers: Vec<_> = journal
        .entries
        .iter()
        .map(|entry| journaled_name(entry).starts_with("cli-"))
        .collect();
    let changes = writers.windows(2).filter(|pair| pair[0] != pair[1]).count();
    assert!(changes > 2, "the writers did not compete");
    for name in &from_cli {
        recorded(name);
    }
    for (name, opened) in &from_desktop {
        assert_eq!(&recorded(name).base_manifest_sha256, opened);
    }
    assert_eq!(
        workspace.stored().name,
        journaled_name(journal.entries.last().unwrap())
    );
    require_settled(&workspace.manifest()).unwrap();
}

#[test]
fn the_desktop_waits_for_another_writer_and_holds_no_lock_between_saves() {
    let workspace = Workspace::new();
    let mut jobs = JobManager::new(16).unwrap();
    let reviewed = review_project(&workspace.manifest()).unwrap();
    let opened = file(&reviewed);
    let lock = ProjectLock::try_acquire(&workspace.manifest()).unwrap();
    let pid = Some(std::process::id());
    assert_eq!(
        desktop_save(&mut jobs, draft(&reviewed, "mine"), opened.clone()).unwrap_err(),
        SaveError::Locked { pid }
    );
    jobs.submit_autosave(opened.clone(), draft(&reviewed, "mine"), None)
        .unwrap();
    assert!(matches!(
        finished(&mut jobs),
        JobEvent::Autosaved {
            result: Err(AutosaveRefusal::Locked { .. }),
            ..
        }
    ));
    drop(lock);
    jobs.submit_autosave(opened, draft(&reviewed, "mine"), None)
        .unwrap();
    assert!(matches!(
        finished(&mut jobs),
        JobEvent::Autosaved { result: Ok(_), .. }
    ));
    assert_eq!(
        ProjectLock::inspect(&workspace.manifest()).unwrap(),
        LockState::Available
    );
    let output = cli(&[
        "project",
        "checkpoint",
        workspace.manifest().to_str().unwrap(),
    ]);
    assert!(output.status.success(), "{output:?}");
    let waiting = inspect_health(&workspace.manifest()).autosave.unwrap();
    assert_eq!(waiting.draft.name, "mine");
}

#[test]
fn desktop_writer() {
    let Some(folder) = std::env::var_os(WRITER_FOLDER) else {
        return;
    };
    let manifest = Path::new(&folder).join("project.json");
    let mut confirmed = OpenOptions::new()
        .append(true)
        .create(true)
        .open(Path::new(&folder).join("confirmed"))
        .unwrap();
    let mut jobs = JobManager::new(16).unwrap();
    let reviewed = review_project(&manifest).unwrap();
    let mut opened = file(&reviewed);
    for number in 1..100_000 {
        let name = format!("save-{number}");
        opened = desktop_save(&mut jobs, draft(&reviewed, &name), opened)
            .unwrap()
            .file;
        confirmed.write_all(b"x").unwrap();
    }
}

#[test]
fn a_desktop_killed_during_a_save_loses_no_confirmed_save() {
    let mut between_file_and_journal = 0;
    let mut unconfirmed = 0;
    for attempt in 0..KILL_ATTEMPTS {
        let workspace = Workspace::new();
        let confirmed = workspace.folder.path().join("confirmed");
        let saves = || fs::metadata(&confirmed).map_or(0, |found| found.len());
        let mut desktop = Command::new(std::env::current_exe().unwrap())
            .args(["desktop_writer", "--exact"])
            .env(WRITER_FOLDER, workspace.folder.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while saves() < 2 {
            assert!(desktop.try_wait().unwrap().is_none());
            assert!(Instant::now() < deadline, "the desktop did not save");
            std::thread::sleep(Duration::from_micros(100));
        }
        std::thread::sleep(Duration::from_micros(attempt as u64 * 700));
        desktop.kill().unwrap();
        desktop.wait().unwrap();

        let number = |project: &PreviewProject| -> u64 {
            project.name.strip_prefix("save-").unwrap().parse().unwrap()
        };
        let manifest = workspace.manifest();
        let stored = number(&workspace.stored());
        let last = saves();
        assert!(
            stored == last || stored == last + 1,
            "{stored} after {last}"
        );
        let journal = replay_journal(&manifest).unwrap();
        let journaled = number(journal.latest_project.as_ref().unwrap());
        assert!(journaled == stored || journaled + 1 == stored);
        unconfirmed += usize::from(stored > last);
        between_file_and_journal += usize::from(stored > journaled);
        assert_eq!(
            ProjectLock::inspect(&manifest).unwrap(),
            LockState::Available
        );

        if !inspect_health(&manifest).recoverable.is_empty() {
            let output = cli(&["project", "recover", manifest.to_str().unwrap()]);
            assert!(output.status.success(), "{output:?}");
            assert_eq!(number(&workspace.stored()), stored);
        }
        let mut jobs = JobManager::new(16).unwrap();
        let reviewed = review_project(&manifest).unwrap();
        desktop_save(&mut jobs, draft(&reviewed, "after"), file(&reviewed)).unwrap();
        assert_eq!(workspace.stored().name, "after");
        require_settled(&manifest).unwrap();
        if attempt >= 9 && between_file_and_journal > 0 {
            break;
        }
    }
    println!("{unconfirmed} unconfirmed, {between_file_and_journal} between file and journal");
    assert!(
        between_file_and_journal > 0,
        "no kill landed between the project file and its journal record"
    );
}

use crate::{OverrideStore, PipelineDocument, ProposalStore, StageStore, stage_store::RECORD_FILE};
use isogaze_core::{
    journal::journal_path_for,
    project::{PreviewProject, SourceKind, sha256_file},
    project_lock::{LockState, ProjectLock, resolve_project_path},
    vtk_series::{SeriesError, catalog_vtu_series},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    length: u64,
    modified: Option<SystemTime>,
    identity: [i64; 3],
}

impl Stamp {
    fn of(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        Some(Self {
            length: metadata.len(),
            modified: metadata.modified().ok(),
            identity: identity(&metadata),
        })
    }
}

#[cfg(unix)]
fn identity(metadata: &fs::Metadata) -> [i64; 3] {
    use std::os::unix::fs::MetadataExt;
    [
        metadata.ino() as i64,
        metadata.ctime(),
        metadata.ctime_nsec(),
    ]
}

#[cfg(not(unix))]
fn identity(_metadata: &fs::Metadata) -> [i64; 3] {
    [0; 3]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectEvidence {
    project: PathBuf,
    held_by_another: bool,
    files: BTreeSet<PathBuf>,
    trees: Vec<PathBuf>,
    stamps: BTreeMap<PathBuf, Option<Stamp>>,
    digests: BTreeMap<PathBuf, Option<String>>,
}

impl ProjectEvidence {
    pub fn collect(
        project_path: &Path,
        project: &PreviewProject,
        overrides: Option<&OverrideStore>,
    ) -> Self {
        let store = StageStore::path_for(project_path);
        let mut read_whole: BTreeSet<_> = [project_path.to_path_buf(), store.join(RECORD_FILE)]
            .into_iter()
            .chain(input_paths(project_path, project))
            .collect();
        let mut trees = vec![store, ProposalStore::path_for(project_path)];
        let mut directories = Vec::new();
        if let Some(overrides) = overrides {
            let directory = overrides.directory().to_path_buf();
            read_whole.extend(files_below(&directory));
            directories.push(directory.clone());
            trees.push(directory);
        }
        let mut files = read_whole.clone();
        files.insert(journal_path_for(project_path));
        files.extend(directories);
        Self {
            held_by_another: is_held(project_path),
            stamps: stamps(&files, &trees),
            digests: read_whole
                .into_iter()
                .map(|path| {
                    let digest = sha256_file(&path).ok();
                    (path, digest)
                })
                .collect(),
            project: project_path.to_path_buf(),
            files,
            trees,
        }
    }

    pub fn of_unreadable(project_path: &Path) -> Self {
        let files = [project_path.to_path_buf()]
            .into_iter()
            .chain(source_paths(project_path))
            .collect();
        Self {
            held_by_another: is_held(project_path),
            stamps: stamps(&files, &[]),
            digests: BTreeMap::new(),
            project: project_path.to_path_buf(),
            files,
            trees: Vec::new(),
        }
    }

    pub fn project(&self) -> &Path {
        &self.project
    }

    pub fn has_changed(&self) -> bool {
        let held = is_held(&self.project);
        if self.held_by_another {
            !held
        } else {
            held || stamps(&self.files, &self.trees) != self.stamps
        }
    }

    pub(crate) fn doubt(&self) -> Option<String> {
        if self.held_by_another || is_held(&self.project) {
            return Some("another program is writing to this project".into());
        }
        let changed = self
            .digests
            .iter()
            .find(|(path, digest)| sha256_file(path).ok() != **digest)
            .map(|(path, _)| path.clone())
            .or_else(|| {
                let now = stamps(&self.files, &self.trees);
                now.iter()
                    .find(|(path, stamp)| self.stamps.get(*path) != Some(*stamp))
                    .map(|(path, _)| path.clone())
                    .or_else(|| {
                        self.stamps
                            .keys()
                            .find(|path| !now.contains_key(*path))
                            .cloned()
                    })
            })?;
        Some(format!(
            "{} changed while the results were checked",
            changed.display()
        ))
    }
}

fn is_held(project: &Path) -> bool {
    matches!(
        ProjectLock::inspect(project),
        Ok(LockState::HeldByOther { .. })
    )
}

fn source_paths(project_path: &Path) -> Vec<PathBuf> {
    let Some(project) = fs::read_to_string(project_path)
        .ok()
        .and_then(|stored| PreviewProject::from_json(&stored).ok())
    else {
        return Vec::new();
    };
    let source = resolve_project_path(project_path).with_file_name(&project.source_path);
    let mut paths = vec![source.clone()];
    if project.source_kind == SourceKind::Pvd {
        paths.extend(match catalog_vtu_series(&source) {
            Ok(catalog) => catalog
                .frames
                .into_iter()
                .map(|frame| frame.resolved_path)
                .collect(),
            Err(SeriesError::MissingFrameFile { path, .. }) => vec![path],
            Err(SeriesError::FrameRead { file, .. }) => vec![source.with_file_name(file)],
            Err(_) => Vec::new(),
        });
    }
    paths
}

fn input_paths(project_path: &Path, project: &PreviewProject) -> Vec<PathBuf> {
    let directory = project_path.parent().unwrap_or(Path::new("."));
    let named = PipelineDocument::of_project(project)
        .ok()
        .flatten()
        .map(|document| [directory.join(document.mesh), directory.join(document.case)])
        .into_iter()
        .flatten();
    let read = ProposalStore::new(project_path)
        .and_then(|proposals| proposals.input_paths())
        .unwrap_or_default();
    named.chain(read).collect()
}

fn stamps(files: &BTreeSet<PathBuf>, trees: &[PathBuf]) -> BTreeMap<PathBuf, Option<Stamp>> {
    files
        .iter()
        .cloned()
        .chain(trees.iter().flat_map(|tree| files_below(tree)))
        .map(|path| {
            let stamp = Stamp::of(&path);
            (path, stamp)
        })
        .collect()
}

fn files_below(directory: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut open = vec![directory.to_path_buf()];
    while let Some(directory) = open.pop() {
        for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => open.push(entry.path()),
                Ok(_) | Err(_) => files.push(entry.path()),
            }
        }
    }
    files
}

pub(crate) fn same_project(path: &Path, shown: &PreviewProject) -> io::Result<bool> {
    let stored = fs::read_to_string(path)?;
    Ok(PreviewProject::from_json(&stored)
        .is_ok_and(|stored| stored.to_json().ok() == shown.to_json().ok()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::workflow::{default_project_for_source, open_source};

    fn project() -> (tempfile::TempDir, PathBuf, PreviewProject) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let source =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        fs::copy(source, root.join("cube.vtu")).unwrap();
        let path = root.join("project.json");
        let source = open_source(root.join("cube.vtu")).unwrap();
        let mut project = default_project_for_source(&source, &path).unwrap();
        project
            .extensions
            .insert(
                "pipeline",
                r#"{"version":1,"mesh":"mesh.json","case":"case.json"}"#,
            )
            .unwrap();
        project.save_atomic(&path).unwrap();
        for name in ["mesh.json", "case.json"] {
            fs::write(root.join(name), "one").unwrap();
        }
        fs::create_dir_all(root.join("project.json.stages/solve")).unwrap();
        fs::write(root.join("project.json.stages/solve/solution"), "one").unwrap();
        (directory, path, project)
    }

    #[test]
    fn every_change_that_can_end_a_result_is_noticed() {
        let changes: [&dyn Fn(&Path); 7] = [
            &|root| fs::write(root.join("case.json"), "two").unwrap(),
            &|root| fs::write(root.join("mesh.json"), "two").unwrap(),
            &|root| fs::write(root.join("project.json"), "two").unwrap(),
            &|root| fs::write(root.join("project.json.stages/solve/solution"), "two").unwrap(),
            &|root| fs::write(root.join("project.json.stages/solve/added"), "").unwrap(),
            &|root| fs::remove_file(root.join("project.json.stages/solve/solution")).unwrap(),
            &|root| fs::remove_file(root.join("overrides/one.json")).unwrap(),
        ];
        for (index, change) in changes.into_iter().enumerate() {
            let (directory, path, project) = project();
            let overrides = directory.path().join("overrides");
            fs::create_dir(&overrides).unwrap();
            fs::write(overrides.join("one.json"), "one").unwrap();
            let store = OverrideStore::new(overrides, Vec::new());
            let evidence = ProjectEvidence::collect(&path, &project, Some(&store));
            assert!(!evidence.has_changed(), "{index}");
            assert_eq!(evidence.doubt(), None, "{index}");
            change(path.parent().unwrap());
            assert!(evidence.has_changed(), "{index}");
            assert!(evidence.doubt().is_some(), "{index}");
        }
    }

    #[test]
    fn a_run_is_noticed_when_it_starts_and_when_it_ends() {
        let (_directory, path, project) = project();
        let before = ProjectEvidence::collect(&path, &project, None);
        let lock = ProjectLock::try_acquire(&path).unwrap();
        assert!(before.has_changed());
        assert!(before.doubt().unwrap().contains("another program"));
        let during = ProjectEvidence::collect(&path, &project, None);
        fs::write(path.with_file_name("case.json"), "two").unwrap();
        assert!(!during.has_changed());
        assert!(during.doubt().is_some());
        drop(lock);
        assert!(during.has_changed());
    }

    #[test]
    fn a_project_file_that_no_longer_holds_the_shown_project_is_noticed() {
        let (_directory, path, mut project) = project();
        assert!(same_project(&path, &project).unwrap());
        project.name = "another".into();
        assert!(!same_project(&path, &project).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn overrides_that_others_may_now_write_are_noticed() {
        use std::os::unix::fs::PermissionsExt;
        let (directory, path, project) = project();
        let overrides = directory.path().join("overrides");
        fs::create_dir(&overrides).unwrap();
        let allow = |mode| {
            fs::set_permissions(&overrides, fs::Permissions::from_mode(mode)).unwrap();
        };
        allow(0o700);
        let store = OverrideStore::new(overrides.clone(), Vec::new());
        let evidence = ProjectEvidence::collect(&path, &project, Some(&store));
        assert!(!evidence.has_changed());
        allow(0o777);
        assert!(evidence.has_changed());
        assert!(evidence.doubt().is_some());
    }
}

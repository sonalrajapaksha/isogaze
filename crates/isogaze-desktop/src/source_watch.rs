use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use isogaze_core::{project_source::SourceSelection, workflow::OpenedSource};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SourceChange {
    Missing(PathBuf),
    Changed(PathBuf),
}

#[derive(Debug)]
pub struct SourceWatch {
    root: PathBuf,
    files: Vec<(PathBuf, Option<Stamp>)>,
    case: Option<SourceSelection>,
    case_paths: Vec<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
    #[cfg(not(unix))]
    created: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64),
}

impl Stamp {
    fn read(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        if !metadata.is_file() {
            return None;
        }
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(not(unix))]
            created: metadata.created().ok(),
            #[cfg(unix)]
            identity: (metadata.dev(), metadata.ino()),
        })
    }
}

impl SourceWatch {
    pub(crate) fn capture(path: &Path, source: Option<&OpenedSource>) -> Self {
        let mut files = vec![(path.to_path_buf(), Stamp::read(path))];
        let mut case = None;
        let mut case_paths = Vec::new();
        let paths = match source {
            Some(OpenedSource::Series { catalog, .. }) => catalog
                .frames
                .iter()
                .map(|frame| frame.resolved_path.clone())
                .collect(),
            Some(OpenedSource::Imported { selection, .. }) => {
                let paths = selection.dependency_paths(path).unwrap_or_default();
                if selection.is_openfoam() {
                    case = Some(selection.clone());
                    case_paths.clone_from(&paths);
                }
                paths
            }
            _ => Vec::new(),
        };
        files.extend(paths.into_iter().map(|path| {
            let stamp = Stamp::read(&path);
            (path, stamp)
        }));
        Self {
            root: path.to_path_buf(),
            files,
            case,
            case_paths,
        }
    }

    pub(crate) fn check(&self) -> Option<SourceChange> {
        for (path, baseline) in &self.files {
            let Some(current) = Stamp::read(path) else {
                return Some(SourceChange::Missing(path.clone()));
            };
            if baseline.as_ref() != Some(&current) {
                return Some(SourceChange::Changed(path.clone()));
            }
        }
        if let Some(case) = &self.case
            && !case
                .dependency_paths(&self.root)
                .is_ok_and(|paths| paths == self.case_paths)
        {
            return Some(SourceChange::Changed(self.root.clone()));
        }
        None
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::project_persistence::tests::Folder;

    #[test]
    fn a_new_hard_link_does_not_mark_the_source_changed() {
        let folder = Folder::new("source-watch-metadata");
        let source = folder.0.join("source.vtu");
        fs::write(&source, b"data").unwrap();
        let watch = SourceWatch::capture(&source, None);
        std::thread::sleep(std::time::Duration::from_millis(10));
        fs::hard_link(&source, folder.0.join("link.vtu")).unwrap();
        assert_eq!(watch.check(), None);
        fs::write(&source, b"updated").unwrap();
        assert_eq!(watch.check(), Some(SourceChange::Changed(source)));
    }
}

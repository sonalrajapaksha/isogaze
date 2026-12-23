use crate::{RefusedMesh, SolveError, publish_artifact, stage_store::read_json};
use isogaze_core::{
    graph::CancellationToken,
    project::{PreviewProject, sha256_bytes},
};
use isogaze_verify::{MeshFailure, MeshQualityOverride};
use serde::Deserialize;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const ENGINEER_CHARACTERS: usize = 200;
const REASON_CHARACTERS: usize = 2000;
const OVERRIDE_BYTES: u64 = 64 * 1024;
const SCOPE_EXTENSION: &str = "agent_scope";
const STATE_VARIABLE: &str = "ISOGAZE_STATE_DIR";

#[derive(Deserialize)]
struct WritableRoots {
    writable_roots: Vec<PathBuf>,
}

#[derive(Debug)]
pub struct OverrideStore {
    directory: PathBuf,
    agent_writable: Vec<PathBuf>,
}

impl OverrideStore {
    pub fn new(directory: PathBuf, agent_writable: Vec<PathBuf>) -> Self {
        Self {
            directory,
            agent_writable,
        }
    }

    pub(crate) fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn of_project(project: &PreviewProject, directory: &Path) -> Result<Self, String> {
        let agent_writable = project
            .extensions
            .get(SCOPE_EXTENSION)
            .map(|json| serde_json::from_str::<WritableRoots>(&json))
            .transpose()
            .map_err(|error| format!("agent_scope: {error}"))?
            .map(|scope| scope.writable_roots)
            .unwrap_or_default()
            .into_iter()
            .map(|root| directory.join(root))
            .collect();
        let state = env::var_os(STATE_VARIABLE)
            .map(PathBuf::from)
            .or_else(|| env::home_dir().map(|home| home.join(".isogaze")))
            .filter(|path| path.is_absolute())
            .ok_or_else(|| format!("set {STATE_VARIABLE} or HOME to an absolute directory"))?;
        Ok(Self::new(state.join("mesh-overrides"), agent_writable))
    }

    pub fn record(
        &self,
        refused: &RefusedMesh,
        engineer: &str,
        reason: &str,
    ) -> Result<MeshQualityOverride, SolveError> {
        let accepted = MeshQualityOverride {
            engineer: engineer_name(engineer).map_err(SolveError::InvalidCase)?,
            reason: engineer_reason(reason).map_err(SolveError::InvalidCase)?,
            recorded_at: utc_time(SystemTime::now()),
            mesh_sha256: refused.mesh_sha256.clone(),
            failures: refused.failures.clone(),
        };
        create_private_directory(&self.directory)?;
        self.require_trusted_directory()?;
        publish_artifact(
            &accepted,
            &self.file(&refused.mesh_sha256, &refused.failures)?,
            &CancellationToken::default(),
        )?;
        Ok(accepted)
    }

    pub fn find(
        &self,
        mesh_sha256: &str,
        failures: &[MeshFailure],
    ) -> Result<Option<MeshQualityOverride>, SolveError> {
        if let Some(accepted) = self.read(&self.file(mesh_sha256, failures)?)? {
            return if accepted.mesh_sha256 == mesh_sha256 && accepted.failures == failures {
                Ok(Some(accepted))
            } else {
                Err(SolveError::Failed(format!(
                    "the override in {} does not describe the mesh and failed values in its name",
                    self.file(mesh_sha256, failures)?.display()
                )))
            };
        }
        Ok(self
            .read(&self.directory.join(format!("{mesh_sha256}.json")))?
            .filter(|accepted| {
                accepted.mesh_sha256 == mesh_sha256 && accepted.failures == failures
            }))
    }

    fn read(&self, file: &Path) -> Result<Option<MeshQualityOverride>, SolveError> {
        let metadata = match fs::symlink_metadata(file) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        self.require_trusted_directory()?;
        if !metadata.is_file() || metadata.len() > OVERRIDE_BYTES || !is_private(&metadata) {
            return Err(untrusted(file));
        }
        read_json(file).map(Some)
    }

    fn file(&self, mesh_sha256: &str, failures: &[MeshFailure]) -> Result<PathBuf, SolveError> {
        let failures =
            serde_json::to_vec(failures).map_err(|error| SolveError::Failed(error.to_string()))?;
        Ok(self
            .directory
            .join(format!("{mesh_sha256}-{}.json", sha256_bytes(&failures))))
    }

    fn require_trusted_directory(&self) -> Result<(), SolveError> {
        let directory = self.directory.canonicalize()?;
        if !is_private(&fs::metadata(&directory)?) {
            return Err(untrusted(&directory));
        }
        for root in &self.agent_writable {
            if directory.starts_with(root.canonicalize()?) {
                return Err(SolveError::Failed(format!(
                    "the override directory {} is inside agent_scope.writable_roots, so its overrides are not trusted",
                    directory.display()
                )));
            }
        }
        Ok(())
    }
}

fn untrusted(path: &Path) -> SolveError {
    SolveError::Failed(format!(
        "{} must be a regular entry that belongs to you and that no one else can write",
        path.display()
    ))
}

pub(crate) fn engineer_name(text: &str) -> Result<String, String> {
    statement("engineer name", text, ENGINEER_CHARACTERS)
}

pub(crate) fn engineer_reason(text: &str) -> Result<String, String> {
    statement("reason", text, REASON_CHARACTERS)
}

pub(crate) fn alters_display(letter: char) -> bool {
    letter.is_control()
        || matches!(
            letter,
            '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
}

fn statement(name: &str, text: &str, limit: usize) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > limit || text.chars().any(alters_display) {
        return Err(format!(
            "the {name} needs 1 to {limit} characters on one line"
        ));
    }
    Ok(text.into())
}

fn create_private_directory(directory: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(directory)
}

#[cfg(unix)]
fn is_private(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    metadata.uid() == unsafe { libc::geteuid() } && metadata.mode() & 0o022 == 0
}

#[cfg(not(unix))]
fn is_private(_: &fs::Metadata) -> bool {
    false
}

pub(crate) fn utc_time(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let (mut year, mut days) = (1970, seconds / 86_400);
    let leap =
        |year: u64| year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400);
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let mut month = 1;
    for length in [
        31,
        28 + u64::from(leap(year)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
    ] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    let (hour, minute, second) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    format!(
        "{year:04}-{month:02}-{:02}T{hour:02}:{minute:02}:{second:02}Z",
        days + 1
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[cfg(unix)]
    fn refused(value: f64) -> RefusedMesh {
        RefusedMesh {
            mesh_sha256: "a".repeat(64),
            failures: vec![MeshFailure {
                quantity: "maximum_distortion".into(),
                unit: "1".into(),
                value: Some(value),
                limit: 0.75,
            }],
        }
    }

    #[test]
    fn times_are_written_as_utc_dates() {
        for (seconds, expected) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (1_735_689_599, "2024-12-31T23:59:59Z"),
            (1_772_323_200, "2026-03-01T00:00:00Z"),
        ] {
            assert_eq!(
                utc_time(UNIX_EPOCH + Duration::from_secs(seconds)),
                expected
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_override_covers_one_mesh_with_the_values_the_engineer_saw() {
        let root = tempfile::tempdir().unwrap();
        let store = OverrideStore::new(root.path().join("overrides"), Vec::new());
        let mesh = refused(0.9);
        assert_eq!(store.find(&mesh.mesh_sha256, &mesh.failures).unwrap(), None);
        for (engineer, reason) in [
            ("", "why"),
            ("name", " "),
            ("a\nb", "why"),
            ("name", "\u{1b}[2J"),
        ] {
            assert!(store.record(&mesh, engineer, reason).is_err());
        }
        let accepted = store
            .record(&mesh, "A. Engineer", "Far from the root")
            .unwrap();
        assert_eq!(accepted.failures, mesh.failures);
        assert_eq!(
            store.find(&mesh.mesh_sha256, &mesh.failures).unwrap(),
            Some(accepted)
        );
        assert_eq!(store.find(&"b".repeat(64), &mesh.failures).unwrap(), None);
        let other = refused(0.95).failures;
        assert_eq!(store.find(&mesh.mesh_sha256, &other).unwrap(), None);
        assert!(store.record(&mesh, "B. Engineer", "Again").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn new_failed_values_need_a_new_override_and_the_old_record_stays() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("overrides");
        let store = OverrideStore::new(directory.clone(), Vec::new());
        let (seen, changed) = (refused(0.9), refused(0.95));
        let first = store.record(&seen, "A. Engineer", "Reviewed").unwrap();

        assert_eq!(
            store.find(&changed.mesh_sha256, &changed.failures).unwrap(),
            None
        );
        let second = store
            .record(&changed, "B. Engineer", "Reviewed again")
            .unwrap();
        for (mesh, accepted) in [(&seen, first), (&changed, second)] {
            assert_eq!(
                store.find(&mesh.mesh_sha256, &mesh.failures).unwrap(),
                Some(accepted)
            );
        }
        assert_eq!(fs::read_dir(directory).unwrap().count(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn a_record_named_by_the_mesh_alone_covers_only_the_values_it_holds() {
        let root = tempfile::tempdir().unwrap();
        let store = OverrideStore::new(root.path().join("overrides"), Vec::new());
        let (seen, changed) = (refused(0.9), refused(0.95));
        let old = store.record(&seen, "A. Engineer", "Reviewed").unwrap();
        let named = store.file(&seen.mesh_sha256, &seen.failures).unwrap();
        let before = store.directory.join(format!("{}.json", seen.mesh_sha256));
        fs::rename(&named, &before).unwrap();
        let find = |mesh: &RefusedMesh| store.find(&mesh.mesh_sha256, &mesh.failures);
        assert_eq!(find(&seen).unwrap(), Some(old.clone()));
        assert_eq!(find(&changed).unwrap(), None);

        let new = store.record(&changed, "B. Engineer", "Again").unwrap();
        assert_eq!(find(&changed).unwrap(), Some(new));
        assert_eq!(find(&seen).unwrap(), Some(old));

        fs::copy(
            &before,
            store.file(&changed.mesh_sha256, &changed.failures).unwrap(),
        )
        .unwrap();
        assert!(find(&changed).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn overrides_that_an_agent_or_another_user_could_write_are_refused() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("overrides");
        let mesh = refused(0.9);
        let agent = OverrideStore::new(directory.clone(), vec![root.path().into()]);
        let message = agent
            .record(&mesh, "Agent", "Because")
            .unwrap_err()
            .to_string();
        assert!(message.contains("writable_roots"), "{message}");
        assert!(
            !agent
                .file(&mesh.mesh_sha256, &mesh.failures)
                .unwrap()
                .exists()
        );

        let trusted = OverrideStore::new(directory.clone(), Vec::new());
        trusted.record(&mesh, "A. Engineer", "Reviewed").unwrap();
        let find = |store: &OverrideStore| store.find(&mesh.mesh_sha256, &mesh.failures);
        assert!(find(&trusted).unwrap().is_some());
        assert!(find(&agent).is_err());

        let file = trusted.file(&mesh.mesh_sha256, &mesh.failures).unwrap();
        let mode = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(&file, 0o622);
        assert!(find(&trusted).is_err());
        mode(&file, 0o600);
        mode(&directory, 0o777);
        assert!(find(&trusted).is_err());
        mode(&directory, 0o700);
        let moved = root.path().join("moved.json");
        fs::rename(&file, &moved).unwrap();
        symlink(&moved, &file).unwrap();
        assert!(find(&trusted).is_err());
    }
}

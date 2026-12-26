use crate::{
    EngineDigest, GMSH_IMAGE, SolveError,
    engine_store::{directory, store},
};
use isogaze_core::{project::sha256_bytes, sidecar::read_regular};
use serde::Deserialize;
use std::{collections::BTreeMap, env, fs, path::PathBuf};

const CATALOG: &str = include_str!("../../../../engines/catalog.json");
const MAXIMUM_RECEIPT_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    sources: BTreeMap<String, [String; 2]>,
}

#[derive(Deserialize)]
struct Receipt {
    solver: String,
    platform: String,
    sources: BTreeMap<String, [String; 2]>,
    files: BTreeMap<String, String>,
    build_container: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PackageRelease {
    name: &'static str,
    solver: &'static str,
    folder: &'static str,
    title: &'static str,
}

pub(crate) const GEOMETRY: PackageRelease = PackageRelease {
    name: "geometry-0.12.0",
    solver: "geometry",
    folder: "lib",
    title: "geometry packages",
};

pub(crate) const ENVELOPE_MESHER: PackageRelease = PackageRelease {
    name: "ftetwild-8118f810",
    solver: "ftetwild",
    folder: "bin",
    title: "envelope mesher packages",
};

#[derive(Debug)]
pub(crate) struct EnginePackages {
    pub(crate) digest: EngineDigest,
    pub(crate) library: PathBuf,
    pub(crate) files: BTreeMap<String, String>,
}

impl EnginePackages {
    pub(crate) fn open(package: PackageRelease) -> Result<Self, SolveError> {
        Self::open_in(store().ok(), package)
    }

    pub(super) fn open_in(
        store: Option<PathBuf>,
        package: PackageRelease,
    ) -> Result<Self, SolveError> {
        let PackageRelease {
            name,
            solver,
            folder,
            title,
        } = package;
        let altered = |what: &str| altered(title, what);
        let mut catalog: BTreeMap<String, Release> =
            serde_json::from_str(CATALOG).expect("the engine catalog is valid");
        let release = if catalog.contains_key(name) {
            name.to_owned()
        } else {
            format!("{name}-{}", env::consts::ARCH)
        };
        let missing = || {
            SolveError::Unavailable(format!(
                "the {title} are not installed. Run `python3 tools/engine_store.py fetch {release}`, then `python3 tools/engine_store.py rebuild {release} --container {GMSH_IMAGE}`"
            ))
        };
        let pinned = catalog.remove(&release).ok_or_else(|| {
            SolveError::Unsupported(format!(
                "there are no pinned {title} for {}",
                env::consts::ARCH
            ))
        })?;
        let entries = store
            .and_then(|store| directory(&store, "entries").ok())
            .ok_or_else(missing)?;
        let mut newest = None;
        for entry in fs::read_dir(&entries)? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(digest) = EngineDigest::new(name) else {
                continue;
            };
            let root = directory(&entries, digest.as_str())?;
            let Some(content) = read_regular(&root.join("receipt.json"), MAXIMUM_RECEIPT_BYTES)?
            else {
                continue;
            };
            let Ok(receipt) = serde_json::from_slice::<Receipt>(&content) else {
                continue;
            };
            if receipt.solver != solver || receipt.sources != pinned.sources {
                continue;
            }
            if sha256_bytes(&content) != digest.as_str() {
                return Err(altered("receipt.json"));
            }
            if receipt.platform != format!("linux-{}", env::consts::ARCH)
                || receipt.build_container.as_deref() != Some(GMSH_IMAGE)
            {
                continue;
            }
            let installed = entry.metadata()?.modified()?;
            if newest
                .as_ref()
                .is_none_or(|(earlier, _)| installed > *earlier)
            {
                let files = receipt
                    .files
                    .into_iter()
                    .filter_map(|(name, digest)| {
                        let inside = name.strip_prefix(folder)?.strip_prefix('/')?;
                        Some((inside.to_owned(), digest))
                    })
                    .collect();
                newest = Some((
                    installed,
                    Self {
                        digest,
                        library: directory(&root, folder).map_err(|_| altered(folder))?,
                        files,
                    },
                ));
            }
        }
        newest.map(|(_, packages)| packages).ok_or_else(missing)
    }
}

fn altered(title: &str, what: &str) -> SolveError {
    SolveError::Unsupported(format!(
        "the {title} were changed after the installation ({what}). Move them out of the engine store and install them again"
    ))
}

use crate::{
    BoundarySelection, BoundarySelector, Docker, FacePlace, GMSH_IMAGE, GMSH_VERSION, SolveError,
    SolveLimits,
    cad::{BodyId, BodyKind, EdgeId, FaceId, GeometryDocument},
    docker::{ContainerJob, Staging, native_platform},
    gmsh::{
        GeometryFormat, INVALID_REQUEST_EXIT, REPORTED_GMSH_VERSION, REPORTED_OCC_VERSION,
        read_bounded,
    },
    mesh::require_region_names,
    publish_directory,
};
use isogaze_core::{graph::CancellationToken, project::sha256_bytes};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, fmt, fs, path::Path, time::Instant};

const PROGRAM: &str = include_str!("assembly.py");
const SCRIPT: &str = r#"
TIMEFORMAT="isogaze_compute_seconds %R"
time python3 -I /input/assembly.py
"#;
const REPORT_VERSION: u32 = 1;
const IDENTITY_M: f64 = 1e-6;
const DEFAULT_TOUCH_M: f64 = 1e-6;
const DEFAULT_REACH_M: f64 = 5e-4;
const MAX_RESULT_BYTES: u64 = 16 * 1024 * 1024;
const FLUID_FILE: &str = "fluid.step";

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContactSearch {
    pub touch_m: f64,
    pub reach_m: f64,
}

impl Default for ContactSearch {
    fn default() -> Self {
        Self {
            touch_m: DEFAULT_TOUCH_M,
            reach_m: DEFAULT_REACH_M,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContactKind {
    Touching,
    Gap,
    Overlap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContactModel {
    Bonded,
    Contact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContactState {
    Proposed,
    Accepted,
    Refused,
    OutOfDate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContactPair {
    pub first_face: FaceId,
    pub second_face: FaceId,
    pub area_m2: f64,
    pub area_is_exact: bool,
    pub distance_m: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContactProposal {
    pub first_body: BodyId,
    pub second_body: BodyId,
    pub kind: ContactKind,
    pub area_m2: f64,
    pub area_is_exact: bool,
    pub distance_m: f64,
    pub overlap_volume_m3: f64,
    pub proposed: ContactModel,
    pub state: ContactState,
    pub pairs: Vec<ContactPair>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContactReport {
    pub version: u32,
    pub source_sha256: String,
    pub search: ContactSearch,
    pub contacts: Vec<ContactProposal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FluidRequest {
    pub version: u32,
    pub openings: Vec<Opening>,
    #[serde(default = "default_wall")]
    pub wall: String,
}

fn default_wall() -> String {
    "wall".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    pub name: String,
    pub kind: OpeningKind,
    pub at: OpeningPlace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    Inlet,
    Outlet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OpeningPlace {
    RimFace(FaceId),
    Edges(Vec<EdgeId>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FluidVolume {
    pub version: u32,
    pub source_sha256: String,
    pub geometry: String,
    pub geometry_sha256: String,
    pub volume_m3: f64,
    pub openings: BTreeMap<String, OpeningKind>,
    pub boundaries: Vec<BoundarySelection>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Leak {
    pub place_m: [f64; 3],
    pub width_m: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FluidRefusal {
    Leak {
        openings: Vec<String>,
        leaks: Vec<Leak>,
        is_complete: bool,
    },
    Separate(Vec<Vec<String>>),
}

impl fmt::Display for FluidRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Leak {
                openings,
                leaks,
                is_complete,
            } => {
                write!(
                    formatter,
                    "the space behind {} is not closed",
                    openings.join(", ")
                )?;
                for (index, leak) in leaks.iter().enumerate() {
                    let [x, y, z] = leak.place_m;
                    formatter.write_str(if index == 0 { ". It leaks" } else { ", and" })?;
                    write!(
                        formatter,
                        " near x {x:.5}, y {y:.5}, z {z:.5} m through a passage at least {:.2e} m wide",
                        leak.width_m
                    )?;
                }
                if !is_complete {
                    formatter.write_str(". There may be more leaks")?;
                }
                formatter.write_str(". Close each leak, or choose it as an opening")
            }
            Self::Separate(volumes) => {
                formatter.write_str("the openings do not lead to one volume: ")?;
                for (index, names) in volumes.iter().enumerate() {
                    if index > 0 {
                        formatter.write_str(" and ")?;
                    }
                    write!(formatter, "{}", names.join(" with "))?;
                }
                formatter.write_str(". Ask for one volume at a time")
            }
        }
    }
}

#[derive(Serialize)]
struct Known<'a> {
    id: &'a str,
    body: &'a str,
    size: f64,
    centre_m: [f64; 3],
}

#[derive(Serialize)]
struct Job<'a> {
    gmsh_version: &'a str,
    occ_version: &'a str,
    identity_m: f64,
    bodies: Vec<Known<'a>>,
    faces: Vec<Known<'a>>,
    edges: Vec<Known<'a>>,
    #[serde(flatten)]
    task: Task<'a>,
}

#[derive(Serialize)]
#[serde(tag = "task", rename_all = "snake_case")]
enum Task<'a> {
    Contacts {
        touch_m: f64,
        reach_m: f64,
    },
    Fluid {
        wall_name: &'a str,
        openings: Vec<StagedOpening<'a>>,
    },
}

#[derive(Serialize)]
struct StagedOpening<'a> {
    name: &'a str,
    rim_face: Option<&'a FaceId>,
    edges: &'a [EdgeId],
}

#[derive(Deserialize)]
struct FoundContacts {
    contacts: Vec<FoundContact>,
}

#[derive(Deserialize)]
struct FoundContact {
    first_body: BodyId,
    second_body: BodyId,
    distance_m: f64,
    overlap_volume_m3: f64,
    overlap_area_m2: f64,
    pairs: Vec<ContactPair>,
}

#[derive(Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
enum FoundFluid {
    Closed {
        volume_m3: f64,
        regions: BTreeMap<String, Vec<FacePlace>>,
    },
    Leak {
        openings: Vec<String>,
        leaks: Vec<Leak>,
        is_complete: bool,
    },
    Separate {
        volumes: Vec<Vec<String>>,
    },
}

impl ContactSearch {
    fn validate(self) -> Result<(), SolveError> {
        if self.touch_m.is_finite()
            && self.reach_m.is_finite()
            && self.touch_m > 0.
            && self.reach_m >= self.touch_m
        {
            Ok(())
        } else {
            Err(SolveError::InvalidCase(
                "touch_m must be positive and reach_m at least as large".into(),
            ))
        }
    }
}

impl From<FoundContact> for ContactProposal {
    fn from(found: FoundContact) -> Self {
        let (kind, area_m2, area_is_exact, distance_m) = if found.overlap_volume_m3 > 0. {
            let distance_m = if found.overlap_area_m2 > 0. && found.overlap_area_m2.is_finite() {
                let depth = -found.overlap_volume_m3 / found.overlap_area_m2;
                if depth.is_finite() { depth } else { 0. }
            } else {
                0.
            };
            (
                ContactKind::Overlap,
                found.overlap_area_m2,
                false,
                distance_m,
            )
        } else {
            let area = found.pairs.iter().map(|pair| pair.area_m2).sum();
            let exact =
                !found.pairs.is_empty() && found.pairs.iter().all(|pair| pair.area_is_exact);
            if found.distance_m > 0. {
                (ContactKind::Gap, area, exact, found.distance_m)
            } else {
                (ContactKind::Touching, area, exact, 0.)
            }
        };
        Self {
            first_body: found.first_body,
            second_body: found.second_body,
            kind,
            area_m2,
            area_is_exact,
            distance_m,
            overlap_volume_m3: found.overlap_volume_m3,
            proposed: if kind == ContactKind::Touching && area_m2 > 0. {
                ContactModel::Bonded
            } else {
                ContactModel::Contact
            },
            state: ContactState::Proposed,
            pairs: found.pairs,
        }
    }
}

impl FluidRequest {
    pub fn read(path: &Path) -> Result<Self, SolveError> {
        serde_json::from_slice(&read_bounded(path, crate::gmsh::MAX_REQUEST_BYTES)?)
            .map_err(|error| SolveError::InvalidCase(format!("fluid request: {error}")))
    }

    fn validate(&self) -> Result<(), SolveError> {
        if self.version != REPORT_VERSION {
            return Err(SolveError::Unsupported(format!(
                "fluid request version {}",
                self.version
            )));
        }
        require_region_names(
            self.openings
                .iter()
                .map(|opening| opening.name.as_str())
                .chain([self.wall.as_str()]),
        )?;
        for kind in [OpeningKind::Inlet, OpeningKind::Outlet] {
            if !self.openings.iter().any(|opening| opening.kind == kind) {
                return Err(SolveError::InvalidCase(
                    "a fluid volume needs at least one inlet and one outlet".into(),
                ));
            }
        }
        Ok(())
    }
}

impl GeometryDocument {
    fn known_bodies(&self) -> Result<Vec<Known<'_>>, SolveError> {
        let mut open_shells = Vec::new();
        let mut invalid_solids = Vec::new();
        let mut known = Vec::with_capacity(self.bodies.len());
        for body in &self.bodies {
            match (body.kind, body.volume_m3) {
                (BodyKind::Solid, Some(size)) if size.is_finite() && size > 0. => {
                    known.push(Known {
                        id: &body.id.0,
                        body: &body.id.0,
                        size,
                        centre_m: body.centre_m,
                    });
                }
                (BodyKind::Solid, _) => invalid_solids.push(body.id.0.as_str()),
                (BodyKind::OpenShell, _) => open_shells.push(body.id.0.as_str()),
            }
        }
        if !open_shells.is_empty() {
            let detail = match open_shells.as_slice() {
                [only] => format!("{only} is an open shell, so it has no inside. Repair it first"),
                many => format!(
                    "{} of {} bodies are open shells ({}), so they have no inside. Repair them first",
                    many.len(),
                    self.bodies.len(),
                    many.join(", ")
                ),
            };
            return Err(SolveError::InvalidCase(detail));
        }
        if !invalid_solids.is_empty() {
            let detail = match invalid_solids.as_slice() {
                [only] => format!(
                    "{only} has no positive volume, so it cannot be used as a solid. Repair it first"
                ),
                many => format!(
                    "{} bodies have no positive volume ({}), so they cannot be used as solids. Repair them first",
                    many.len(),
                    many.join(", ")
                ),
            };
            return Err(SolveError::InvalidCase(detail));
        }
        Ok(known)
    }
}

impl Docker {
    pub fn find_contacts(
        &self,
        cad: &Path,
        geometry: &GeometryDocument,
        search: ContactSearch,
        staging_root: &Path,
        limits: SolveLimits,
        token: &CancellationToken,
    ) -> Result<ContactReport, SolveError> {
        search.validate()?;
        let task = Task::Contacts {
            touch_m: search.touch_m,
            reach_m: search.reach_m,
        };
        let (found, _): (FoundContacts, _) =
            self.assembly_task(cad, geometry, task, staging_root, limits, token)?;
        Ok(ContactReport {
            version: REPORT_VERSION,
            source_sha256: geometry.source.shape_sha256.clone(),
            search,
            contacts: found.contacts.into_iter().map(Into::into).collect(),
        })
    }

    #[expect(clippy::too_many_arguments)]
    pub fn extract_fluid(
        &self,
        cad: &Path,
        geometry: &GeometryDocument,
        request: &FluidRequest,
        destination: &Path,
        staging_root: &Path,
        limits: SolveLimits,
        token: &CancellationToken,
    ) -> Result<FluidVolume, SolveError> {
        request.validate()?;
        let openings = request
            .openings
            .iter()
            .map(|opening| {
                let (rim_face, edges): (_, &[EdgeId]) = match &opening.at {
                    OpeningPlace::RimFace(face) => (Some(face), &[]),
                    OpeningPlace::Edges(edges) => (None, edges),
                };
                let is_known = rim_face.is_none_or(|face| geometry.face(face).is_some())
                    && edges.iter().all(|edge| geometry.edge(edge).is_some())
                    && (rim_face.is_some() || !edges.is_empty());
                if !is_known {
                    return Err(SolveError::InvalidCase(format!(
                        "opening {} names no face or edge of this geometry",
                        opening.name
                    )));
                }
                Ok(StagedOpening {
                    name: &opening.name,
                    rim_face,
                    edges,
                })
            })
            .collect::<Result<_, _>>()?;
        let task = Task::Fluid {
            wall_name: &request.wall,
            openings,
        };
        let (found, step): (FoundFluid, _) =
            self.assembly_task(cad, geometry, task, staging_root, limits, token)?;
        let (volume_m3, regions) = match found {
            FoundFluid::Closed { volume_m3, regions } => (volume_m3, regions),
            FoundFluid::Leak {
                openings,
                leaks,
                is_complete,
            } => {
                return Err(SolveError::Fluid(FluidRefusal::Leak {
                    openings,
                    leaks,
                    is_complete,
                }));
            }
            FoundFluid::Separate { volumes } => {
                return Err(SolveError::Fluid(FluidRefusal::Separate(volumes)));
            }
        };
        let step =
            step.ok_or_else(|| SolveError::Failed("gmsh returned no fluid volume".into()))?;
        let volume = FluidVolume {
            version: REPORT_VERSION,
            source_sha256: geometry.source.shape_sha256.clone(),
            geometry: FLUID_FILE.into(),
            geometry_sha256: sha256_bytes(&step),
            volume_m3,
            openings: request
                .openings
                .iter()
                .map(|opening| (opening.name.clone(), opening.kind))
                .collect(),
            boundaries: regions
                .into_iter()
                .map(|(name, faces)| BoundarySelection {
                    name,
                    select: BoundarySelector::Faces { faces },
                })
                .collect(),
        };
        publish_directory(destination, |files| {
            fs::write(files.join(FLUID_FILE), &step)?;
            fs::write(
                files.join("fluid.json"),
                serde_json::to_vec_pretty(&volume)
                    .map_err(|error| SolveError::Failed(error.to_string()))?,
            )?;
            Ok(())
        })?;
        Ok(volume)
    }

    fn assembly_task<T: DeserializeOwned>(
        &self,
        cad: &Path,
        geometry: &GeometryDocument,
        task: Task<'_>,
        staging_root: &Path,
        limits: SolveLimits,
        token: &CancellationToken,
    ) -> Result<(T, Option<Vec<u8>>), SolveError> {
        let started = Instant::now();
        if GeometryFormat::of(cad)? != GeometryFormat::Step {
            return Err(SolveError::Unsupported("the CAD file must be STEP".into()));
        }
        let content = read_bounded(cad, GeometryFormat::Step.byte_limit())?;
        if sha256_bytes(&content) != geometry.source.shape_sha256 {
            return Err(SolveError::InvalidCase(
                "the geometry document describes another version of the CAD file, so read the file again".into(),
            ));
        }
        let job = Job {
            gmsh_version: REPORTED_GMSH_VERSION,
            occ_version: REPORTED_OCC_VERSION,
            identity_m: IDENTITY_M,
            bodies: geometry.known_bodies()?,
            faces: geometry
                .faces
                .iter()
                .map(|face| Known {
                    id: &face.id.0,
                    body: &face.body.0,
                    size: face.area_m2,
                    centre_m: face.centre_m,
                })
                .collect(),
            edges: geometry
                .edges
                .iter()
                .map(|edge| Known {
                    id: &edge.id.0,
                    body: &edge.body.0,
                    size: edge.length_m,
                    centre_m: edge.centre_m,
                })
                .collect(),
            task,
        };
        self.discover_gmsh(token)?;
        let staging = Staging::new(staging_root, "isogaze-mesh-")?;
        let input = staging.input();
        fs::write(input.join("geometry.step"), &content)?;
        fs::write(input.join("assembly.py"), PROGRAM)?;
        fs::write(
            input.join("job.json"),
            serde_json::to_vec(&job).map_err(|error| SolveError::Failed(error.to_string()))?,
        )?;
        let run = self.run_container(
            &ContainerJob {
                image: GMSH_IMAGE,
                version: GMSH_VERSION,
                platform: native_platform(),
                script: SCRIPT,
                staging: &staging,
                runtime: None,
                packages: None,
                started,
                limits,
            },
            token,
            |_| None::<()>,
            |()| {},
        )?;
        if run.exit_code == INVALID_REQUEST_EXIT {
            let reason = run
                .log
                .lines()
                .find_map(|line| line.strip_prefix("*ERROR "))
                .unwrap_or("the geometry kernel refused the request");
            return Err(SolveError::InvalidCase(reason.into()));
        }
        if run.exit_code != 0 {
            return Err(run.failure(limits));
        }
        let result = serde_json::from_slice(&read_bounded(
            &staging.work().join("result.json"),
            MAX_RESULT_BYTES,
        )?)
        .map_err(|error| SolveError::Failed(format!("assembly result: {error}")))?;
        let step = staging.work().join(FLUID_FILE);
        let step = step
            .is_file()
            .then(|| read_bounded(&step, GeometryFormat::Step.byte_limit()))
            .transpose()?;
        Ok((result, step))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cad::{
        Body, Bounds, GEOMETRY_DOCUMENT_VERSION, GeometrySource, LengthUnit, PartId, SourceFormat,
    };

    fn body_record(id: &str, kind: BodyKind, volume_m3: Option<f64>) -> Body {
        Body {
            id: BodyId(id.into()),
            part: PartId("part-1".into()),
            kind,
            volume_m3,
            area_m2: 1e-4,
            centre_m: [0.; 3],
            bounds: Bounds {
                minimum_m: [0.; 3],
                maximum_m: [0.01; 3],
            },
            tolerance_m: 1e-7,
        }
    }

    fn document_with(bodies: Vec<Body>) -> GeometryDocument {
        GeometryDocument {
            version: GEOMETRY_DOCUMENT_VERSION,
            source: GeometrySource {
                name: "assembly.step".into(),
                sha256: "0".repeat(64),
                shape_sha256: "0".repeat(64),
                format: SourceFormat::Step,
                unit: LengthUnit::Millimetre,
                metres_per_unit: 1e-3,
                unit_stated: true,
                schema: None,
                kernel: "occ".into(),
            },
            parts: Vec::new(),
            bodies,
            faces: Vec::new(),
            edges: Vec::new(),
            tolerances: Vec::new(),
            findings: Vec::new(),
            changes: Vec::new(),
            not_read: Vec::new(),
        }
    }

    #[test]
    fn overlap_with_zero_area_keeps_finite_distance() {
        let proposal = ContactProposal::from(FoundContact {
            first_body: BodyId("body-1".into()),
            second_body: BodyId("body-2".into()),
            distance_m: 0.,
            overlap_volume_m3: 1e-6,
            overlap_area_m2: 0.,
            pairs: Vec::new(),
        });
        assert_eq!(proposal.kind, ContactKind::Overlap);
        assert!(proposal.distance_m.is_finite());
        assert_eq!(proposal.distance_m, 0.);
        assert!(!proposal.area_is_exact);
    }

    #[test]
    fn empty_non_overlap_pairs_are_not_marked_exact() {
        let proposal = ContactProposal::from(FoundContact {
            first_body: BodyId("body-1".into()),
            second_body: BodyId("body-2".into()),
            distance_m: 0.,
            overlap_volume_m3: 0.,
            overlap_area_m2: 0.,
            pairs: Vec::new(),
        });
        assert_eq!(proposal.kind, ContactKind::Touching);
        assert!(!proposal.area_is_exact);
        assert_eq!(proposal.proposed, ContactModel::Contact);
    }

    #[test]
    fn known_bodies_lists_every_open_shell_and_invalid_solid() {
        let mixed = document_with(vec![
            body_record("body-1", BodyKind::OpenShell, None),
            body_record("body-2", BodyKind::Solid, Some(1e-6)),
            body_record("body-3", BodyKind::OpenShell, None),
        ]);
        let refusal = mixed
            .known_bodies()
            .err()
            .expect("invalid assembly must be refused")
            .to_string();
        assert!(
            refusal.contains("2 of 3 bodies are open shells"),
            "{refusal}"
        );
        assert!(refusal.contains("body-1, body-3"), "{refusal}");

        let degenerate = document_with(vec![body_record("body-1", BodyKind::Solid, Some(0.))]);
        let refusal = degenerate
            .known_bodies()
            .err()
            .expect("invalid assembly must be refused")
            .to_string();
        assert!(
            refusal.contains("body-1 has no positive volume"),
            "{refusal}"
        );
    }

    #[test]
    fn thin_contacts_and_independent_leaks() {
        let token = CancellationToken::default();
        let docker = match Docker::local().and_then(|docker| {
            docker.discover_gmsh(&token)?;
            Ok(docker)
        }) {
            Ok(docker) => docker,
            Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
                isogaze_test_support::skip(format!("assembly: {error}"));
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let folder = tempfile::tempdir().unwrap();
        let staging = Staging::new(folder.path(), "assembly-").unwrap();
        fs::write(staging.input().join("assembly.py"), PROGRAM).unwrap();
        fs::write(
            staging.input().join("assembly_test.py"),
            include_str!("assembly_test.py"),
        )
        .unwrap();
        let run = docker
            .run_container(
                &ContainerJob {
                    image: GMSH_IMAGE,
                    version: GMSH_VERSION,
                    platform: native_platform(),
                    script: "python3 -I /input/assembly_test.py",
                    staging: &staging,
                    runtime: None,
                    packages: None,
                    started: Instant::now(),
                    limits: SolveLimits::DEFAULT,
                },
                &token,
                |_| None::<()>,
                |()| {},
            )
            .unwrap();
        assert_eq!(run.exit_code, 0, "{}", run.log);
    }
}

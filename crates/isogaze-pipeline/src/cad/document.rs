use crate::{DISK_BYTES, SolveError, gmsh::read_bounded};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashSet},
    fmt,
    path::Path,
};

pub const GEOMETRY_DOCUMENT_VERSION: u32 = 1;

macro_rules! ids {
    ($($name:ident),+) => {$(
        #[derive(
            Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
            schemars::JsonSchema,
        )]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }
    )+};
}

ids!(PartId, BodyId, FaceId, EdgeId, ChangeId);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GeometryDocument {
    pub version: u32,
    pub source: GeometrySource,
    pub parts: Vec<Part>,
    pub bodies: Vec<Body>,
    pub faces: Vec<Face>,
    pub edges: Vec<Edge>,
    pub tolerances: Vec<DeclaredTolerance>,
    pub findings: Vec<Finding>,
    pub changes: Vec<Change>,
    pub not_read: Vec<NotRead>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GeometrySource {
    pub name: String,
    pub sha256: String,
    pub shape_sha256: String,
    pub format: SourceFormat,
    pub unit: LengthUnit,
    pub metres_per_unit: f64,
    #[serde(default)]
    pub unit_stated: bool,
    pub schema: Option<String>,
    pub kernel: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceFormat {
    Step,
    Build123d,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LengthUnit {
    Micrometre,
    Millimetre,
    Centimetre,
    Metre,
    Inch,
    Foot,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub id: PartId,
    pub parent: Option<PartId>,
    pub name: String,
    pub colour: Option<Colour>,
    pub placement: Placement,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(transparent)]
pub struct Colour(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub rotation: [[f64; 3]; 3],
    pub translation_m: [f64; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    pub minimum_m: [f64; 3],
    pub maximum_m: [f64; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Body {
    pub id: BodyId,
    pub part: PartId,
    pub kind: BodyKind,
    pub volume_m3: Option<f64>,
    pub area_m2: f64,
    pub centre_m: [f64; 3],
    pub bounds: Bounds,
    pub tolerance_m: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BodyKind {
    Solid,
    OpenShell,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Face {
    pub id: FaceId,
    pub body: BodyId,
    pub surface: Surface,
    pub area_m2: f64,
    pub centre_m: [f64; 3],
    pub normal: [f64; 3],
    pub bounds: Bounds,
    pub colour: Option<Colour>,
    pub neighbours: Vec<FaceId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Surface {
    Plane {},
    Cylinder {
        axis: [f64; 3],
        origin_m: [f64; 3],
        radius_m: f64,
        hollow: bool,
    },
    Cone {
        axis: [f64; 3],
        origin_m: [f64; 3],
        half_angle_rad: f64,
        hollow: bool,
    },
    Sphere {
        origin_m: [f64; 3],
        radius_m: f64,
        hollow: bool,
    },
    Torus {
        axis: [f64; 3],
        origin_m: [f64; 3],
        major_radius_m: f64,
        minor_radius_m: f64,
        hollow: bool,
    },
    Freeform {
        kernel_type: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub id: EdgeId,
    pub body: BodyId,
    pub curve: Curve,
    pub length_m: f64,
    pub ends_m: Option<[[f64; 3]; 2]>,
    pub centre_m: [f64; 3],
    pub join: EdgeJoin,
    pub faces: Vec<FaceId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Curve {
    Line {
        direction: [f64; 3],
    },
    Circle {
        axis: [f64; 3],
        origin_m: [f64; 3],
        radius_m: f64,
    },
    Freeform {
        kernel_type: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EdgeJoin {
    Convex,
    Concave,
    Smooth,
    Seam,
    Open,
    Crowded,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeclaredTolerance {
    pub kind: String,
    pub value_m: Option<f64>,
    pub lower_m: Option<f64>,
    pub upper_m: Option<f64>,
    pub faces: Vec<FaceId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub kind: FindingKind,
    pub message: String,
    pub size_m: Option<f64>,
    pub at_m: Option<[f64; 3]>,
    pub bodies: Vec<BodyId>,
    pub faces: Vec<FaceId>,
    pub edges: Vec<EdgeId>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    Gap,
    OpenShell,
    SliverFace,
    SmallEdge,
    SmallHole,
    SmallFillet,
    SmallDetail,
    ThinWall,
    DuplicateFace,
    SelfIntersection,
    InvalidShape,
    UnlikelySize,
    SizeMismatch,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub id: ChangeId,
    pub kind: ChangeKind,
    pub reason: String,
    pub size_m: f64,
    pub bodies: Vec<BodyId>,
    pub faces: Vec<FaceId>,
    pub edges: Vec<EdgeId>,
    pub state: ChangeState,
    pub effect: Option<ChangeEffect>,
    #[serde(default)]
    pub skipped: Option<String>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    CloseGap,
    RemoveSliverFace,
    RemoveSmallEdge,
    RemoveDuplicateFace,
    RemoveHole,
    RemoveFillet,
    RemoveDetail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChangeState {
    Proposed,
    Accepted,
    Refused,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeEffect {
    pub volume_before_m3: Option<f64>,
    pub volume_after_m3: Option<f64>,
    pub area_before_m2: f64,
    pub area_after_m2: f64,
    #[serde(default)]
    pub joined_faces: Vec<FaceId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotRead {
    pub entity: String,
    pub count: u64,
    pub meaning: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GeometryView {
    pub version: u32,
    pub source_sha256: String,
    pub deviation_m: f64,
    pub faces: Vec<FaceView>,
    pub edges: Vec<EdgeView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FaceView {
    pub face: FaceId,
    pub points_m: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EdgeView {
    pub edge: EdgeId,
    pub points_m: Vec<[f64; 3]>,
}

impl GeometryDocument {
    pub fn read(path: &Path) -> Result<Self, SolveError> {
        Self::parse(&read_bounded(path, DISK_BYTES)?)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, SolveError> {
        let document: Self = parse(bytes, "geometry document")?;
        document.validate()?;
        Ok(document)
    }

    pub fn part(&self, id: &PartId) -> Option<&Part> {
        self.parts.iter().find(|part| part.id == *id)
    }

    pub fn body(&self, id: &BodyId) -> Option<&Body> {
        self.bodies.iter().find(|body| body.id == *id)
    }

    pub fn face(&self, id: &FaceId) -> Option<&Face> {
        self.faces.iter().find(|face| face.id == *id)
    }

    pub fn edge(&self, id: &EdgeId) -> Option<&Edge> {
        self.edges.iter().find(|edge| edge.id == *id)
    }

    pub(crate) fn validate(&self) -> Result<(), SolveError> {
        if self.version != GEOMETRY_DOCUMENT_VERSION {
            return Err(SolveError::Unsupported(format!(
                "geometry document version {}",
                self.version
            )));
        }
        let parts = unique("part", self.parts.iter().map(|part| &part.id))?;
        let bodies = unique("body", self.bodies.iter().map(|body| &body.id))?;
        let faces = unique("face", self.faces.iter().map(|face| &face.id))?;
        let edges = unique("edge", self.edges.iter().map(|edge| &edge.id))?;
        unique("change", self.changes.iter().map(|change| &change.id))?;
        let mut earlier = HashSet::new();
        for part in &self.parts {
            if let Some(parent) = &part.parent
                && !earlier.contains(parent)
            {
                return Err(SolveError::InvalidCase(format!(
                    "part {} is listed before its parent {parent}",
                    part.id
                )));
            }
            earlier.insert(&part.id);
        }
        known("part", &parts, self.bodies.iter().map(|body| &body.part))?;
        known(
            "body",
            &bodies,
            self.faces
                .iter()
                .map(|face| &face.body)
                .chain(self.edges.iter().map(|edge| &edge.body))
                .chain(self.findings.iter().flat_map(|finding| &finding.bodies)),
        )?;
        known(
            "face",
            &faces,
            self.faces
                .iter()
                .flat_map(|face| &face.neighbours)
                .chain(self.edges.iter().flat_map(|edge| &edge.faces))
                .chain(self.tolerances.iter().flat_map(|item| &item.faces))
                .chain(self.findings.iter().flat_map(|finding| &finding.faces)),
        )?;
        known(
            "edge",
            &edges,
            self.findings.iter().flat_map(|finding| &finding.edges),
        )?;
        for change in &self.changes {
            if change.state == ChangeState::Accepted && change.effect.is_none() {
                return Err(SolveError::InvalidCase(format!(
                    "accepted change {} has no measured effect",
                    change.id
                )));
            }
            if change.state == ChangeState::Proposed {
                known("body", &bodies, change.bodies.iter())?;
                known("face", &faces, change.faces.iter())?;
                known("edge", &edges, change.edges.iter())?;
            }
        }
        Ok(())
    }
}

impl GeometryView {
    pub fn read(path: &Path) -> Result<Self, SolveError> {
        Self::parse(&read_bounded(path, DISK_BYTES)?)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, SolveError> {
        let view: Self = parse(bytes, "geometry view")?;
        if view.version != GEOMETRY_DOCUMENT_VERSION {
            return Err(SolveError::Unsupported(format!(
                "geometry view version {}",
                view.version
            )));
        }
        for face in &view.faces {
            if face
                .triangles
                .iter()
                .flatten()
                .any(|&point| point as usize >= face.points_m.len())
            {
                return Err(SolveError::InvalidCase(format!(
                    "the view of {} uses a point that it does not have",
                    face.face
                )));
            }
        }
        Ok(view)
    }
}

fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8], what: &str) -> Result<T, SolveError> {
    serde_json::from_slice(bytes)
        .map_err(|error| SolveError::InvalidCase(format!("{what}: {error}")))
}

fn unique<'a, T: Ord + fmt::Display + 'a>(
    what: &str,
    ids: impl Iterator<Item = &'a T>,
) -> Result<BTreeSet<&'a T>, SolveError> {
    let mut seen = BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(SolveError::InvalidCase(format!(
                "{what} {id} is listed twice"
            )));
        }
    }
    Ok(seen)
}

fn known<'a, T: Ord + fmt::Display + 'a>(
    what: &str,
    all: &BTreeSet<&T>,
    mut used: impl Iterator<Item = &'a T>,
) -> Result<(), SolveError> {
    match used.find(|id| !all.contains(id)) {
        Some(id) => Err(SolveError::InvalidCase(format!(
            "the geometry document refers to {what} {id}, which it does not list"
        ))),
        None => Ok(()),
    }
}

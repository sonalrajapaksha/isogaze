use super::RegionKind;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum CaseError {
    #[error("the case document is not valid JSON: {0}")]
    Malformed(String),
    #[error("case document exceeds {limit} bytes")]
    TooLarge { limit: u64 },
    #[error("unsupported case version {found}")]
    UnsupportedVersion { found: String },
    #[error("unknown field {field}")]
    UnknownField { field: String },
    #[error("duplicate field {field}")]
    DuplicateField { field: String },
    #[error("missing field {field}")]
    MissingField { field: String },
    #[error("{field} uses an unsupported unit, use {expected}")]
    WrongUnit { field: String, expected: String },
    #[error("{field} must be {expected}")]
    WrongType {
        field: String,
        expected: &'static str,
    },
    #[error("{field} is {value}, outside the supported range {range}")]
    OutOfRange {
        field: String,
        value: f64,
        range: String,
    },
    #[error("{field} has unsupported value {value:?}, expected one of {expected}")]
    UnsupportedValue {
        field: String,
        value: String,
        expected: String,
    },
    #[error(
        "{field} has invalid region name {name:?}, use an ASCII letter followed by at most 63 letters, digits, underscores or hyphens"
    )]
    InvalidRegionName { field: String, name: String },
    #[error("region {region} is assigned or defined more than once, ignoring letter case")]
    DuplicateRegion { region: String },
    #[error("region {region} does not exist in the mesh")]
    UnknownRegion { region: String },
    #[error("region {region} is a {found} region, but the case uses it as a {expected} region")]
    RegionKindMismatch {
        region: String,
        expected: RegionKind,
        found: RegionKind,
    },
    #[error("boundary region {region} has no condition")]
    MissingCondition { region: String },
    #[error("volume region {region} has no material")]
    MissingMaterial { region: String },
    #[error("{field} needs exactly one {condition} condition, found {found}")]
    ConditionCount {
        field: &'static str,
        condition: &'static str,
        found: usize,
    },
    #[error("{field} refers to {name}, which the case does not define")]
    UnknownName { field: String, name: String },
    #[error("two {kind} are named {name}, ignoring letter case")]
    DuplicateName { kind: &'static str, name: String },
    #[error("material {material} needs {property} for the analysis {analysis}")]
    MissingProperty {
        material: String,
        property: &'static str,
        analysis: &'static str,
    },
    #[error(
        "the line {line} does not run along nodes of the mesh. Change its place or the divisions of the block"
    )]
    MeshLine { line: String },
    #[error(
        "{condition} on the line {region} has no area to act on. Use a boundary face, or give a total force"
    )]
    NoArea {
        condition: &'static str,
        region: String,
    },
    #[error(
        "the mesh has no point at {point_m:?} m, the nearest one is at {nearest_m:?} m. Place a mesh point there or ask for a value on a region"
    )]
    NoMeshPoint {
        point_m: [f64; 3],
        nearest_m: [f64; 3],
    },
    #[error("{0} is not supported")]
    UnsupportedAnalysis(String),
    #[error("{step} cannot run: {detail}")]
    InvalidStep { step: String, detail: String },
    #[error("the constraints allow rigid body motion: {detail}")]
    UnderConstrained { detail: String },
    #[error("region {region} cannot carry its condition: {detail}")]
    UnsuitableRegion { region: String, detail: String },
    #[error("{field} does not describe this case: {detail}")]
    InconsistentReference { field: &'static str, detail: String },
    #[error("invalid mesh file {file}: {detail}")]
    InvalidMesh { file: String, detail: String },
    #[error("{0}")]
    MeshArgument(&'static str),
    #[error("reading the mesh was cancelled")]
    Cancelled,
}

use std::path::PathBuf;

use schemars::{JsonSchema, Schema, schema_for};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Association {
    #[default]
    Point,
    Cell,
}

impl From<Association> for isogaze_core::Association {
    fn from(value: Association) -> Self {
        match value {
            Association::Point => Self::Point,
            Association::Cell => Self::Cell,
        }
    }
}

macro_rules! record {
    ($name:ident { $($(#[$attribute:meta])* $field:ident: $type:ty),* $(,)? }) => {
        #[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            $($(#[$attribute])* pub $field: $type),*
        }
    };
}

record!(InspectArgs { path: PathBuf, format: Option<String> });
record!(ValidateArgs {
    path: PathBuf, format: Option<String>, block: Option<String>,
    object_kind: Option<String>, time: Option<f64>,
    #[serde(default)] point_arrays: Vec<String>,
    #[serde(default)] cell_arrays: Vec<String>,
});
record!(FieldArgs {
    path: PathBuf, field: String,
    #[serde(default)] association: Association,
    tile_values: Option<usize>,
});
record!(SliceArgs {
    path: PathBuf,
    #[serde(default)]
    field: String,
    normal: [f64; 3],
    offset: f64
});
record!(ContourArgs {
    path: PathBuf,
    field: String,
    isovalue: f64
});
record!(ThresholdArgs {
    path: PathBuf,
    field: String,
    minimum: f64,
    maximum: f64
});
record!(ProbeArgs {
    path: PathBuf,
    point: [f64; 3]
});
record!(SourceArgs { path: PathBuf });
record!(FilterStep {
    operation: isogaze_core::graph::Operation,
    input: Option<usize>
});
record!(ChainArgs {
    path: PathBuf,
    steps: Vec<FilterStep>
});
record!(HistoryArgs {
    path: PathBuf,
    field: String,
    point: [f64; 3]
});
record!(ProjectArgs {});
record!(VerifyArgs { path: PathBuf });
record!(ExportArgs {
    destination: PathBuf,
    format: ExportFormat,
    #[serde(skip_serializing_if = "Option::is_none")]
    slice_node: Option<u64>
});
record!(SolveArgs {
    path: PathBuf,
    mesh: Option<PathBuf>,
    wall_time_s: Option<u64>,
    destination: PathBuf
});
record!(MeshArgs {
    path: PathBuf,
    destination: PathBuf,
    export: Option<PathBuf>,
    #[serde(default)] walls: Vec<String>,
    wall_time_s: Option<u64>,
});
record!(CaseArgs {
    path: PathBuf,
    mesh: Option<PathBuf>,
    destination: PathBuf
});
record!(JobArgs { job_id: u64 });
record!(ProposalSubmitArgs {
    changes: Vec<isogaze_pipeline::ChangeRequest>,
    rationale: String,
});
pub mod modelling;
mod pictures;

record!(PartStartArgs {
    draft: String,
    request: String,
    setup: Option<isogaze_pipeline::draft::Setup>,
});
record!(PartEditArgs {
    draft: String,
    change: Box<isogaze_pipeline::draft::Change>,
});
record!(PartReadArgs { draft: String });
record!(PartLookArgs {
    draft: String,
    iteration: Option<usize>,
    #[serde(default)] show: Show,
    #[serde(default)] views: Vec<View>,
});
record!(PartFinishArgs {
    draft: String,
    iteration: usize,
    rationale: String,
});

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Show {
    #[default]
    Shape,
    Stress,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    Front,
    Back,
    Side,
    OtherSide,
    Top,
    Bottom,
    Corner,
    LowCorner,
}

record!(ProductProposeArgs {
    draft: isogaze_pipeline::ProductDraft
});
record!(RegionReadArgs {
    #[serde(default)]
    first_face: usize
});
record!(RegionProposeArgs {
    regions: std::collections::BTreeMap<String, Vec<isogaze_pipeline::FaceId>>,
    reason: String,
});
record!(ContactProposeArgs {
    search: Option<isogaze_pipeline::ContactSearch>,
    #[serde(default)]
    choices: Vec<isogaze_pipeline::ContactChoice>,
    wall_time_s: Option<u64>,
});
record!(ContactDraftArgs {
    friction_coefficient: Option<f64>,
    wall_time_s: Option<u64>,
});
record!(FluidArgs {
    request: isogaze_pipeline::FluidRequest,
    destination: PathBuf,
    wall_time_s: Option<u64>,
});
record!(ProposalStatusArgs {
    proposal_id: Option<isogaze_pipeline::ProposalId>
});
record!(ModelImportArgs {
    format: isogaze_pipeline::model_import::ImportFormat,
    text: String,
    units: Option<isogaze_pipeline::model_import::UnitSystem>
});
record!(HandCalcArgs {
    request: isogaze_verify::hand_calc::HandCalcRequest
});

impl SliceArgs {
    pub fn plane(&self) -> isogaze_core::operators::Plane {
        isogaze_core::operators::Plane {
            normal: self.normal,
            offset: self.offset,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    SliceCsv,
    HistoryCsv,
    FigureSvg,
    FigurePng,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub enum ErrorCode {
    InvalidInput,
    PermissionDenied,
    Unsupported,
    BudgetRefused,
    Cancelled,
    SourceChanged,
    ToolFailed,
}

record!(ToolError {
    code: ErrorCode,
    message: String,
    next_action: String
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cost {
    Instant,
    Bounded,
    Long,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SideEffects {
    StartsProcess,
    None,
    WritesOutputs,
    ChangesDesign,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Exact,
    Preview,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ToolResult<T = Value> {
    pub request_id: u64,
    pub project_revision: u64,
    pub source_generations: Vec<u64>,
    pub complete: bool,
    pub quality: Quality,
    pub provenance: Vec<String>,
    pub warnings: Vec<String>,
    pub data: T,
    #[serde(skip)]
    pub picture: Option<Vec<u8>>,
}

record!(JobHandle { job_id: u64 });

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct PartResult {
    #[serde(flatten)]
    pub entries: std::collections::BTreeMap<String, Value>,
}

fn about(name: &str) -> &'static str {
    match name {
        "part_start" => {
            "Start a draft of a CAD part from a request in words. Answers with the requirements, the load case and a guide to the modelling tools"
        }
        "part_edit" => {
            "Build a draft change. A solve checks mesh accuracy at 5% by default. Read job_status for all judged values, their margins and the mesh comparison."
        }
        "part_look" => "Show a picture of the part, or of its stress, from the sides you choose",
        "part_read" => "Read the draft: the current source, every iteration and the budget left",
        "part_finish" => {
            "Propose an iteration that meets every requirement and has a checked mesh effect or a recorded engineer waiver."
        }
        _ => "",
    }
}

mod results;
pub use results::*;

pub struct ToolDefinition {
    pub name: &'static str,
    pub version: u32,
    pub cost: Cost,
    pub side_effects: SideEffects,
    pub permission: &'static str,
    pub input_schema: Schema,
    pub output_schema: Schema,
}

macro_rules! tools {
    ($($variant:ident: $args:ident, $name:literal, $cost:ident, $effects:ident, $output:ty;)*) => {
        #[derive(Debug)]
        pub enum ToolArgs { $($variant($args)),* }

        impl ToolArgs {
            pub fn parse(name: &str, value: Value) -> Result<Self, ToolError> {
                let parsed = match name {
                    $($name => serde_json::from_value(value).map(Self::$variant),)*
                    _ => return Err(ToolError {
                        code: ErrorCode::Unsupported,
                        message: format!("Unknown tool {name}"),
                        next_action: "Choose a tool from the catalog".into(),
                    }),
                };
                let args = parsed.map_err(|error| ToolError::new(ErrorCode::InvalidInput,error.to_string()))?;
                match &args {
                    Self::Slice(args) if args.normal.iter().all(|value| *value==0.0) => {
                        Err(ToolError::new(ErrorCode::InvalidInput,"Slice normal must be nonzero"))
                    }
                    Self::Threshold(args) if args.minimum > args.maximum => {
                        Err(ToolError::new(ErrorCode::InvalidInput,"Threshold minimum must not exceed maximum"))
                    }
                    Self::Stats(args) if args.tile_values == Some(0) => {
                        Err(ToolError::new(ErrorCode::InvalidInput,"tile_values must be positive"))
                    }
                    _ => Ok(args),
                }
            }

            pub fn name(&self) -> &'static str {
                match self { $(Self::$variant(_) => $name),* }
            }

            pub fn cost(&self) -> Cost {
                match self { $(Self::$variant(_) => Cost::$cost),* }
            }
        }

        pub fn definitions() -> Vec<ToolDefinition> {
            vec![$(ToolDefinition {
                name: $name, version: 1, cost: Cost::$cost, side_effects: SideEffects::$effects,
                permission: $name, input_schema: schema_for!($args), output_schema: schema_for!(ToolResult<$output>),
            }),*]
        }
    };
}

tools! {
    Inspect: InspectArgs, "catalog_inspect", Instant, None, CatalogResult;
    Validate: ValidateArgs, "dataset_validate", Bounded, None, ValidationResult;
    Stats: FieldArgs, "field_stats", Long, None, JobHandle;
    Slice: SliceArgs, "operator_slice", Bounded, None, SliceResult;
    Contour: ContourArgs, "operator_contour", Bounded, None, ContourResult;
    Threshold: ThresholdArgs, "operator_threshold", Bounded, None, ThresholdResult;
    Probe: ProbeArgs, "operator_probe", Bounded, None, ProbeResult;
    Surface: SourceArgs, "operator_surface", Bounded, None, SurfaceResult;
    Chain: ChainArgs, "operator_chain", Bounded, None, ChainResult;
    History: HistoryArgs, "series_history", Long, None, JobHandle;
    Project: ProjectArgs, "project_read", Instant, None, ProjectResult;
    Verify: VerifyArgs, "verify_run", Bounded, WritesOutputs, isogaze_verify::VerificationReport;
    VerifyReport: ProjectArgs, "verify_report", Bounded, None, isogaze_verify::VerificationReport;
    Export: ExportArgs, "export_result", Long, WritesOutputs, JobHandle;
    Mesh: MeshArgs, "mesh_generate", Long, StartsProcess, JobHandle;
    Case: CaseArgs, "case_write", Long, WritesOutputs, JobHandle;
    Solve: SolveArgs, "solve_run", Long, StartsProcess, JobHandle;
    ProposalSubmit: ProposalSubmitArgs, "proposal_submit", Bounded, ChangesDesign, isogaze_pipeline::Proposal;
    ProposalStatus: ProposalStatusArgs, "proposal_status", Bounded, None, ProposalStatusResult;
    Capabilities: ProjectArgs, "capability_list", Instant, None, CapabilityListResult;
    ModelImport: ModelImportArgs, "model_import", Instant, None, serde_json::Value;
    HandCalc: HandCalcArgs, "hand_calculate", Instant, None, isogaze_verify::hand_calc::HandCalcResult;
    ProductRead: ProjectArgs, "product_read", Bounded, None, ProductResult;
    PartStart: PartStartArgs, "part_start", Bounded, WritesOutputs, PartResult;
    PartEdit: PartEditArgs, "part_edit", Long, StartsProcess, JobHandle;
    PartLook: PartLookArgs, "part_look", Bounded, None, PartResult;
    PartRead: PartReadArgs, "part_read", Bounded, None, PartResult;
    PartFinish: PartFinishArgs, "part_finish", Bounded, ChangesDesign, isogaze_pipeline::Proposal;
    ProductPropose: ProductProposeArgs, "product_propose", Bounded, WritesOutputs, isogaze_pipeline::ProductEntry;
    RegionRead: RegionReadArgs, "region_read", Bounded, None, RegionReadResult;
    RegionPropose: RegionProposeArgs, "region_propose", Bounded, WritesOutputs, isogaze_pipeline::ProductEntry;
    ContactRead: ProjectArgs, "contact_read", Bounded, None, ContactReadResult;
    ContactPropose: ContactProposeArgs, "contact_propose", Long, StartsProcess, JobHandle;
    ContactDraft: ContactDraftArgs, "contact_draft", Long, StartsProcess, JobHandle;
    Fluid: FluidArgs, "fluid_extract", Long, StartsProcess, JobHandle;
    Status: JobArgs, "job_status", Instant, None, JobResult<CompletedData>;
    Cancel: JobArgs, "job_cancel", Instant, None, JobResult<CompletedData>;
}

mod errors;
mod operations;
mod pipeline;
mod product;
mod proposals;
mod regions;
pub use regions::{ContactProposeResult, ContactReadResult, FaceSummary, RegionReadResult};
mod service;
mod verification;

pub use service::Agent;

mod mcp;
pub use mcp::serve;

mod scope;
pub use scope::{AgentScope, ApprovalRules, ComputeBudget};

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
record!(HistoryArgs {
    path: PathBuf,
    field: String,
    point: [f64; 3]
});
record!(ProjectArgs {});
record!(ExportArgs {
    destination: PathBuf,
    format: ExportFormat
});
record!(JobArgs { job_id: u64 });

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
    None,
    WritesOutputs,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Exact,
    Preview,
}

record!(ToolResult {
    request_id: u64,
    project_revision: u64,
    source_generations: Vec<u64>,
    complete: bool,
    quality: Quality,
    provenance: Vec<String>,
    warnings: Vec<String>,
    data: Value,
});

record!(JobHandle { job_id: u64 });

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
    ($($variant:ident: $args:ident, $name:literal, $cost:ident, $effects:ident, $output:ident;)*) => {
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
                parsed.map_err(|error| ToolError {
                    code: ErrorCode::InvalidInput,
                    message: error.to_string(),
                    next_action: "Check the tool input schema".into(),
                })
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
                permission: $name, input_schema: schema_for!($args), output_schema: schema_for!($output),
            }),*]
        }
    };
}

tools! {
    Inspect: InspectArgs, "catalog.inspect", Instant, None, ToolResult;
    Validate: ValidateArgs, "dataset.validate", Bounded, None, ToolResult;
    Stats: FieldArgs, "field.stats", Long, None, ToolResult;
    Slice: SliceArgs, "operator.slice", Bounded, None, ToolResult;
    Contour: ContourArgs, "operator.contour", Bounded, None, ToolResult;
    Threshold: ThresholdArgs, "operator.threshold", Bounded, None, ToolResult;
    Probe: ProbeArgs, "operator.probe", Bounded, None, ToolResult;
    Surface: SourceArgs, "operator.surface", Bounded, None, ToolResult;
    History: HistoryArgs, "series.history", Long, None, ToolResult;
    Project: ProjectArgs, "project.read", Instant, None, ToolResult;
    Export: ExportArgs, "export.result", Long, WritesOutputs, ToolResult;
    Status: JobArgs, "job.status", Instant, None, ToolResult;
    Cancel: JobArgs, "job.cancel", Instant, None, ToolResult;
}

mod errors;
mod operations;
mod service;

pub use service::Agent;

mod mcp;
pub use mcp::serve;

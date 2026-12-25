use super::*;

record!(CatalogField {
    name: String,
    association: Association,
    dtype: String,
    components: usize,
    expected_tuples: usize,
});

record!(VtuResult {
    point_count: usize,
    cell_count: usize,
    fields: Vec<CatalogField>,
});

record!(FrameSummary {
    frame_index: usize,
    time: f64,
    file: String,
});

record!(PvdResult {
    source_kind: String,
    frame_count: usize,
    point_count: usize,
    cell_count: usize,
    frames: Vec<FrameSummary>,
    fields: Vec<CatalogField>,
});

record!(BlockSummary { indices: Vec<usize>, name: Option<String>, file: String });

record!(MultiblockResult {
    source_kind: String,
    block_count: usize,
    manifest_bytes_read: u64,
    truncated: bool,
    blocks: Vec<BlockSummary>,
});

record!(ArraysSummary { point: Vec<String>, cell: Vec<String> });

record!(AdapterResult {
    source_kind: String,
    backend: String,
    version: String,
    times: Vec<f64>,
    default_block: Option<String>,
    blocks: Vec<String>,
    available_arrays: ArraysSummary,
});

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(untagged)]
pub enum CatalogResult {
    Vtu(VtuResult),
    Pvd(PvdResult),
    Multiblock(MultiblockResult),
    Adapter(AdapterResult),
}

record!(FieldSummary {
    name: String,
    association: Association,
    dtype: String,
    components: usize,
    tuples: usize,
});

record!(ValidationResult {
    status: String,
    file: PathBuf,
    schema_version: u32,
    source_generation: u64,
    point_count: usize,
    cell_count: usize,
    bounds: Option<[[f64;2];3]>,
    fields: Vec<FieldSummary>,
});

record!(Approximation {
    parts_per_edge: u32,
    largest_place_error: f64,
    largest_value_error: Option<f64>,
});

record!(SliceResult {
    field: String,
    polygon_count: usize,
    point_count: usize,
    area: f64,
    value_range: Option<(f64,f64)>,
    area_weighted_mean: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approximation: Option<Approximation>,
});

record!(ContourResult {
    field: String,
    isovalue: f64,
    polygon_count: usize,
    area: f64,
    centroid: Option<[f64;3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approximation: Option<Approximation>,
});

record!(ThresholdResult {
    field: String,
    selected_count: usize,
    selected_cell_indices: Vec<usize>,
    skipped_non_finite: usize,
});

record!(ProbedField {
    name: String,
    association: Association,
    dtype: String,
    components: usize,
    interpolated: bool,
    values: Vec<Option<f64>>,
});

record!(ProbeResult {
    cell_index: usize,
    point: [f64;3],
    fields: Vec<ProbedField>,
});

record!(SurfaceResult {
    boundary_faces: usize,
    area: f64,
});

record!(StepResult {
    step: usize,
    filter: String,
    point_count: Option<usize>,
    cell_count: Option<usize>,
    result: serde_json::Value,
});

record!(ChainResult { steps: Vec<StepResult> });

record!(ProjectResult {
    schema_version: u32,
    name: String,
    source_path: String,
    source_kind: String,
    source_sha256: String,
    selected_frame_index: usize,
    selected_time: Option<f64>,
    display_field: String,
    display_association: Association,
    quality: Quality,
    slice: ProjectSlice,
    contour: ProjectContour,
    threshold: ProjectThreshold,
    probe_point: [f64;3],
    history_field: String,
    source_fingerprint_matches: bool,
    observed_source_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    verification_verdict: Option<isogaze_verify::Verdict>,
    #[serde(skip_serializing_if = "Option::is_none")]
    latest_solve_verification_verdict: Option<isogaze_verify::Verdict>,
});

record!(ProjectSlice {
    field: String,
    normal: [f64; 3],
    offset: f64
});
record!(ProjectContour {
    field: String,
    isovalue: f64
});
record!(ProjectThreshold {
    field: String,
    minimum: f64,
    maximum: f64
});

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Running,
    CancelRequested,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(untagged)]
pub enum JobProgress {
    Solve(isogaze_pipeline::Progress),
    Mesh(isogaze_pipeline::MeshProgress),
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct JobResult<T = Value> {
    pub job_id: u64,
    pub state: JobState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<JobProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<ToolResult<T>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ToolError>,
}

record!(StatsResources {
    memory: u64,
    staging: u64,
    shared: u64
});
record!(GpuSummary {
    name: String,
    unified: bool,
    recommended_max_working_set: u64,
    current_allocated: u64,
});

record!(StatsResult {
    status:String,
    file:PathBuf,
    field:String,
    association:Association,
    components:usize,
    count:u64,
    min:Option<f64>,
    max:Option<f64>,
    sum:Option<f64>,
    mean:Option<f64>,
    non_finite:u64,
    file_bytes:u64,
    bytes_read:Option<u64>,
    tile_kind:String,
    tile_bytes:Option<u64>,
    reserved:Option<StatsResources>,
    gpu_before:Option<GpuSummary>,
    gpu_during:Option<GpuSummary>,
});

record!(HistorySample {
    time: f64,
    source_generation: u64,
    pressure: Option<f64>,
    value: Option<f64>,
});

record!(HistoryResult {
    field:String,
    association:Association,
    dtype:String,
    point:[f64;3],
    sample_mean:Option<f64>,
    time_weighted_mean:Option<f64>,
    trapezoidal_integral:Option<f64>,
    samples:Vec<HistorySample>,
});

record!(ArtifactProvenance {
    software_version:String,
    schema_version:u32,
    source_path:String,
    source_sha256:String,
    revision:u64,
    graph_signature:u64,
    field:String,
    association:Association,
    dtype:String,
    precision:String,
    backend:String,
    requested_quality:Quality,
    effective_quality:Quality,
    resolution:Option<[u32;2]>,
    dpi:Option<u32>,
    sample_count:usize,
});

record!(Artifact {
    path: PathBuf,
    format: String,
    bytes: u64,
    sha256: String,
    provenance: ArtifactProvenance,
});

record!(ExportResult {
    status:String,
    project:PathBuf,
    revision:u64,
    graph_signature:u64,
    quality:Quality,
    artifacts:Vec<Artifact>,
    #[serde(skip_serializing_if = "Option::is_none")]
    verification_verdict: Option<isogaze_verify::Verdict>,
});

record!(MeshResult {
    status: String,
    destination: Option<PathBuf>,
    export: Option<PathBuf>,
    solver: isogaze_pipeline::Solver,
    version: String,
    image: String,
    element: isogaze_pipeline::Element,
    points: usize,
    cells: usize,
    regions: Vec<isogaze_pipeline::RegionSummary>,
    unassigned_faces: usize,
    quality: serde_json::Map<String, Value>,
    mesher_wall_ms: u64,
    connector_wall_ms: u64,
});

record!(CaseResult {
    status: String,
    destination: PathBuf,
    solver: isogaze_pipeline::Solver,
    solver_version: String,
    mesh_sha256: Option<String>,
    standing: isogaze_pipeline::ResultStanding,
});

record!(ProposalView {
    proposal: isogaze_pipeline::Proposal,
    #[serde(skip_serializing_if = "Option::is_none")]
    changed_since_submission: Option<isogaze_pipeline::Staleness>,
});

record!(ProposalStatusResult {
    proposals: Vec<ProposalView>,
    older_proposals_omitted: usize,
    unreadable_records: usize,
    design_parameters: Vec<isogaze_pipeline::DesignParameter>,
    design_parameters_omitted: usize,
});

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(untagged)]
pub enum CompletedData {
    Stats(Box<StatsResult>),
    History(HistoryResult),
    Export(ExportResult),
    Solve(Box<isogaze_pipeline::SolveSummary>),
    Mesh(Box<MeshResult>),
    Case(CaseResult),
    Contacts(crate::ContactProposeResult),
    ContactDraft(Box<isogaze_pipeline::ContactDraft>),
    Fluid(Box<isogaze_pipeline::FluidView>),
}

record!(CapabilityListResult {
    capabilities: Vec<isogaze_pipeline::CapabilityStanding>,
});
record!(ClaimStateResult {
    claim: String,
    status: isogaze_pipeline::ClaimState,
});
record!(ProductResult {
    entries: Vec<isogaze_pipeline::ProductEntry>,
    claims: Vec<ClaimStateResult>,
});

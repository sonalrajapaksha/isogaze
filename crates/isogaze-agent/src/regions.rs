use crate::{
    ContactDraftArgs, ContactProposeArgs, ErrorCode, FluidArgs, RegionProposeArgs, RegionReadArgs,
    ToolError, proposals::value,
};
use isogaze_core::{
    admission::ProductBudgets, graph::CancellationToken, resources::Lease, resources::Resources,
};
use isogaze_pipeline::{
    ContactState, ContactView, Docker, FaceId, ProductStore, ProjectRegions, RegionView,
    SolveLimits, Surface, contact_states,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

const FACES_PER_CALL: usize = 64;
const SHOWN_PAIRS: usize = 8;

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FaceSummary {
    pub id: FaceId,
    pub surface: Surface,
    pub area_m2: f64,
    pub centre_m: [f64; 3],
    pub normal: [f64; 3],
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RegionReadResult {
    pub regions: Vec<RegionView>,
    pub shape_sha256: String,
    pub faces: Vec<FaceSummary>,
    pub first_face: usize,
    pub all_faces: usize,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ContactReadResult {
    pub contacts: Vec<ContactView>,
    pub undecided: usize,
    pub face_pairs_omitted: usize,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ContactProposeResult {
    pub proposed: Vec<String>,
    pub contacts: ContactReadResult,
}

fn store_of(project: &Path) -> ProductStore {
    ProductStore::new(project)
}

pub(crate) fn read(project: &Path, args: &RegionReadArgs) -> Result<Value, ToolError> {
    let found = ProjectRegions::of_project(project).map_err(ToolError::solve)?;
    value(&RegionReadResult {
        regions: found.views(),
        shape_sha256: found.geometry.source.shape_sha256.clone(),
        faces: found
            .geometry
            .faces
            .iter()
            .skip(args.first_face)
            .take(FACES_PER_CALL)
            .map(|face| FaceSummary {
                id: face.id.clone(),
                surface: face.surface.clone(),
                area_m2: face.area_m2,
                centre_m: face.centre_m,
                normal: face.normal,
            })
            .collect(),
        first_face: args.first_face,
        all_faces: found.geometry.faces.len(),
    })
}

pub(crate) fn propose(
    project: &Path,
    args: RegionProposeArgs,
    client: &str,
) -> Result<Value, ToolError> {
    let update = store_of(project)
        .propose_regions(args.regions, &args.reason, &format!("agent {client}"))
        .map_err(ToolError::product)?;
    value(&update.entry)
}

pub(crate) fn contacts(project: &Path) -> Result<Value, ToolError> {
    value(&contacts_of(project)?)
}

fn contacts_of(project: &Path) -> Result<ContactReadResult, ToolError> {
    let mut contacts = contact_states(project).map_err(ToolError::solve)?;
    let mut omitted = 0;
    for view in &mut contacts {
        omitted += view.contact.pairs.len().saturating_sub(SHOWN_PAIRS);
        view.contact.pairs.truncate(SHOWN_PAIRS);
    }
    Ok(ContactReadResult {
        undecided: contacts
            .iter()
            .filter(|view| view.state == ContactState::Proposed)
            .count(),
        contacts,
        face_pairs_omitted: omitted,
    })
}

fn reserve(
    budget: &ProductBudgets,
    limits: SolveLimits,
    purpose: &'static str,
) -> Result<Lease, ToolError> {
    budget
        .reserve(
            Resources {
                memory: limits.memory_bytes.get(),
                disk: limits.disk_bytes.get(),
                shared: 0,
            },
            purpose,
        )
        .map_err(ToolError::admission)
}

pub(crate) fn propose_contacts(
    project: &Path,
    args: ContactProposeArgs,
    client: &str,
    limits: SolveLimits,
    budget: &ProductBudgets,
    token: &CancellationToken,
) -> Result<Value, ToolError> {
    let _lease = reserve(budget, limits, "contact search")?;
    let proposed = Docker::local()
        .and_then(|docker| {
            docker.propose_contacts(
                project,
                args.search.unwrap_or_default(),
                &args.choices,
                &format!("agent {client}"),
                limits,
                token,
            )
        })
        .map_err(ToolError::solve)?;
    value(&ContactProposeResult {
        proposed: proposed.into_iter().map(|update| update.entry.id).collect(),
        contacts: contacts_of(project)?,
    })
}

pub(crate) fn draft_contacts(
    project: &Path,
    args: &ContactDraftArgs,
    limits: SolveLimits,
    budget: &ProductBudgets,
    token: &CancellationToken,
) -> Result<Value, ToolError> {
    let _lease = reserve(budget, limits, "contact draft")?;
    let draft = Docker::local()
        .and_then(|docker| docker.draft_contacts(project, args.friction_coefficient, token))
        .map_err(ToolError::solve)?;
    value(&draft)
}

pub(crate) fn fluid(
    project: &Path,
    args: &FluidArgs,
    limits: SolveLimits,
    budget: &ProductBudgets,
    token: &CancellationToken,
) -> Result<Value, ToolError> {
    if args.request.openings.is_empty() {
        return Err(ToolError::new(
            ErrorCode::InvalidInput,
            "Choose at least one opening",
        ));
    }
    let _lease = reserve(budget, limits, "fluid volume")?;
    let view = Docker::local()
        .and_then(|docker| {
            docker.fluid_view(project, &args.request, &args.destination, limits, token)
        })
        .map_err(ToolError::solve)?;
    value(&view)
}

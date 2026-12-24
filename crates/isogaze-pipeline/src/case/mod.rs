mod document;
mod error;
pub mod general;
mod reader;
mod templates;

pub use document::{
    CaseDocument, EquationSolver, ExternalCase, FlowBoundary, FlowCase, FlowCondition,
    FlowReference, FlowSolver, Fluid, InletProfile, MeshRegion, Problem, RegionKind, RegionName,
    SolidBoundary, SolidCase, SolidCondition, SolidMaterial, SolidReference, SolidSolver,
};
pub(crate) use document::{MINIMUM_FORCE_N, document_version, read_document};
pub use error::CaseError;
pub use general::{ConvertedCase, GeneralCase};
pub use templates::Template;

use super::{
    ChangeRequest, DesignDocument, DesignInputs, DesignParameter, DocumentRevision, ParameterValue,
    ProjectRevision, Proposal, ProposalError, ProposedChange, Staleness, parameter::Editor,
};
use crate::{
    CaseDocument, MeshRequest, Pipeline, PipelineDocument, SolveError,
    case::read_document,
    draft::PartDocument,
    gmsh::{GeometryFormat, MAX_REQUEST_BYTES, read_bounded, resolve_geometry},
    parent_directory,
    pipeline::resolve,
};
use isogaze_core::project::{PreviewProject, sha256_bytes};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

const MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const MAX_CHANGES: usize = 32;
const STAGED_MESH: &str = "mesh.json";
const STAGED_CASE: &str = "case.json";

struct LoadedDocument {
    document: DesignDocument,
    path: PathBuf,
    content: Vec<u8>,
}

pub(super) struct Design {
    directory: PathBuf,
    pipeline: PipelineDocument,
    geometry: PathBuf,
    project: ProjectRevision,
    documents: [LoadedDocument; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rewrite {
    pub document: DesignDocument,
    pub path: String,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Replacement {
    pub document: DesignDocument,
    pub text: String,
}

impl Design {
    pub(super) fn read(manifest: &Path) -> Result<Self, ProposalError> {
        let directory = parent_directory(manifest).canonicalize()?;
        let raw = String::from_utf8(read_bounded(manifest, MANIFEST_BYTES)?)
            .map_err(|_| ProposalError::Invalid("the project manifest is not UTF-8".into()))?;
        let project = PreviewProject::from_json(&raw)?;
        let pipeline = PipelineDocument::of_project(&project)?.ok_or(ProposalError::NoPipeline)?;
        let mesh = resolve(&pipeline.mesh, &directory)?;
        let case = resolve(&pipeline.case, &directory)?;
        let mesh_content = read_bounded(&mesh, MAX_REQUEST_BYTES)?;
        let request: MeshRequest = serde_json::from_slice(&mesh_content)
            .map_err(|error| SolveError::InvalidMesh(error.to_string()))?;
        let geometry = resolve_geometry(&request.geometry, parent_directory(&mesh))?;
        let limit = GeometryFormat::of(&request.geometry)?.byte_limit();
        let canonical = serde_json::to_vec(&pipeline)
            .map_err(|error| ProposalError::Invalid(error.to_string()))?;
        Ok(Self {
            project: ProjectRevision {
                name: project.name,
                manifest: manifest
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                pipeline_sha256: sha256_bytes(&canonical),
            },
            documents: [
                LoadedDocument {
                    document: DesignDocument::Geometry,
                    content: read_bounded(&geometry, limit)?,
                    path: geometry,
                },
                LoadedDocument {
                    document: DesignDocument::Mesh,
                    content: mesh_content,
                    path: mesh,
                },
                LoadedDocument {
                    document: DesignDocument::Case,
                    content: read_document(&case)?,
                    path: case,
                },
            ],
            geometry: request.geometry,
            pipeline,
            directory,
        })
    }

    pub(super) fn project(&self) -> &ProjectRevision {
        &self.project
    }

    pub(super) fn paths(&self) -> Vec<PathBuf> {
        self.documents
            .iter()
            .map(|input| input.path.clone())
            .collect()
    }

    pub(super) fn revisions(&self) -> Vec<DocumentRevision> {
        self.documents
            .iter()
            .map(|input| DocumentRevision {
                document: input.document,
                path: self.relative(&input.path),
                sha256: sha256_bytes(&input.content),
            })
            .collect()
    }

    pub(super) fn staleness(&self, proposal: &Proposal) -> Staleness {
        let current = self.revisions();
        Staleness {
            project: self.project != proposal.project || proposal.inputs.len() != current.len(),
            documents: current
                .iter()
                .filter(|revision| !proposal.inputs.contains(revision))
                .map(|revision| revision.document)
                .collect(),
        }
    }

    pub(super) fn parameters(&self) -> Result<Vec<DesignParameter>, ProposalError> {
        let mut parameters = Vec::new();
        for input in &self.documents {
            if self.has_parameters(input.document) {
                parameters.extend(self.editor(input.document)?.parameters()?);
            }
        }
        Ok(parameters)
    }

    pub(super) fn inputs(&self) -> Result<DesignInputs, ProposalError> {
        let mut values = Vec::new();
        for input in &self.documents {
            if self.has_parameters(input.document) {
                values.extend(self.editor(input.document)?.values()?);
            }
        }
        Ok(DesignInputs {
            values,
            documents: self.revisions(),
        })
    }

    pub(super) fn change(
        &self,
        requests: &[ChangeRequest],
    ) -> Result<(Vec<ProposedChange>, Vec<Rewrite>), ProposalError> {
        if requests.is_empty() || requests.len() > MAX_CHANGES {
            return Err(ProposalError::Invalid(format!(
                "a proposal needs 1 to {MAX_CHANGES} changes"
            )));
        }
        for (index, request) in requests.iter().enumerate() {
            if requests[..index]
                .iter()
                .any(|other| overlaps(other, request))
            {
                return Err(ProposalError::Invalid(format!(
                    "{} {} is changed twice",
                    request.document, request.parameter
                )));
            }
        }
        self.validate(&[])?;
        let mut changes = Vec::new();
        let mut rewrites = Vec::new();
        for input in &self.documents {
            let mut requests = requests
                .iter()
                .filter(|request| request.document == input.document)
                .peekable();
            if requests.peek().is_none() {
                continue;
            }
            let mut editor = self.editor(input.document)?;
            for request in requests {
                changes.push(editor.change(request)?);
            }
            rewrites.push(Rewrite {
                document: input.document,
                path: self.relative(&input.path),
                before: self.text(input.document)?,
                after: editor.text()?,
            });
        }
        self.validate(&rewrites)?;
        Ok((changes, rewrites))
    }

    pub(super) fn texts(&self) -> Result<[String; 3], ProposalError> {
        Ok([
            self.text(DesignDocument::Geometry)?,
            self.text(DesignDocument::Mesh)?,
            self.text(DesignDocument::Case)?,
        ])
    }

    pub(super) fn replace(
        &self,
        replacements: &[Replacement],
    ) -> Result<(Vec<ProposedChange>, Vec<Rewrite>), ProposalError> {
        let mut changes = Vec::new();
        let mut rewrites = Vec::new();
        for input in &self.documents {
            let Some(new) = replacements
                .iter()
                .find(|replacement| replacement.document == input.document)
            else {
                continue;
            };
            let before = self.text(input.document)?;
            if before == new.text {
                continue;
            }
            if input.document == DesignDocument::Geometry {
                let old = PartDocument::parse(before.as_bytes())?;
                changes.extend(old.changes_to(&PartDocument::parse(new.text.as_bytes())?));
            } else {
                changes.push(ProposedChange {
                    document: input.document,
                    parameter: "document".into(),
                    label: format!("whole {} document", input.document),
                    unit: None,
                    old: ParameterValue::Text(before.clone()),
                    new: ParameterValue::Text(new.text.clone()),
                });
            }
            rewrites.push(Rewrite {
                document: input.document,
                path: self.relative(&input.path),
                before,
                after: new.text.clone(),
            });
        }
        if changes.is_empty() {
            return Err(ProposalError::Invalid(
                "the draft does not change the design".into(),
            ));
        }
        self.validate(&rewrites)?;
        Ok((changes, rewrites))
    }

    fn has_parameters(&self, document: DesignDocument) -> bool {
        document != DesignDocument::Geometry
            || matches!(
                GeometryFormat::of(&self.geometry),
                Ok(GeometryFormat::GmshGeo)
            )
    }

    fn editor(&self, document: DesignDocument) -> Result<Editor, ProposalError> {
        if !self.has_parameters(document) {
            return Err(ProposalError::Invalid(
                "a STEP file has no named parameters, so only a .geo geometry can be changed by a proposal"
                    .into(),
            ));
        }
        Editor::open(document, &self.text(document)?)
    }

    fn content(&self, document: DesignDocument) -> &[u8] {
        self.documents
            .iter()
            .find(|input| input.document == document)
            .map_or(&[], |input| &input.content)
    }

    fn text(&self, document: DesignDocument) -> Result<String, ProposalError> {
        String::from_utf8(self.content(document).to_vec())
            .map_err(|_| ProposalError::Invalid(format!("the {document} document is not UTF-8")))
    }

    fn validate(&self, rewrites: &[Rewrite]) -> Result<(), ProposalError> {
        let staged = tempfile::tempdir()?;
        let write = |document: DesignDocument, name: &Path| {
            let target = staged.path().join(name);
            fs::create_dir_all(parent_directory(&target))?;
            fs::write(
                target,
                rewrites
                    .iter()
                    .find(|rewrite| rewrite.document == document)
                    .map_or(self.content(document), |rewrite| rewrite.after.as_bytes()),
            )
        };
        write(DesignDocument::Geometry, &self.geometry)?;
        write(DesignDocument::Mesh, Path::new(STAGED_MESH))?;
        write(DesignDocument::Case, Path::new(STAGED_CASE))?;
        let pipeline = Pipeline::new(
            &PipelineDocument {
                mesh: STAGED_MESH.into(),
                case: STAGED_CASE.into(),
                ..self.pipeline.clone()
            },
            staged.path(),
        )?;
        let job = pipeline.mesh_job()?;
        let regions = || job.regions().map_err(SolveError::from);
        match pipeline.case() {
            CaseDocument::External(case) => {
                case.check_regions(&regions()?).map_err(SolveError::from)?;
            }
            CaseDocument::General(case) => {
                case.check_regions(&regions()?).map_err(SolveError::from)?;
            }
            CaseDocument::Structured(_) => {}
        }
        Ok(())
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.directory)
            .unwrap_or(path)
            .components()
            .map(|component| component.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    }
}

fn overlaps(a: &ChangeRequest, b: &ChangeRequest) -> bool {
    let contains = |outer: &str, inner: &str| {
        inner
            .strip_prefix(outer)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    a.document == b.document
        && (contains(&a.parameter, &b.parameter) || contains(&b.parameter, &a.parameter))
}

use crate::{
    CaseDocument, Evidence, InteriorPressureDrop, Progress, SolveError, Solver, publish_artifact,
};
use isogaze_core::{Dataset, graph::CancellationToken};
use isogaze_verify::{EquilibriumResidual, ResultIdentity, Verdict, VerificationReport};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Debug, Serialize, Deserialize)]
pub struct Provenance {
    pub solver: Solver,
    pub version: String,
    pub image: String,
    pub platform: String,
    pub host_os: String,
    pub container_memory_limit_bytes: u64,
    pub staging_limit_bytes: u64,
    pub wall_time_limit_ms: u64,
    pub case: CaseDocument,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub supporting_sha256: BTreeMap<String, String>,
    pub exit_code: i32,
    pub solver_wall_ms: u64,
    pub connector_wall_ms: u64,
    pub docker_client_peak_bytes: Option<u64>,
    pub container_peak_bytes: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Solution {
    pub provenance: Provenance,
    pub progress: Vec<Progress>,
    pub log: String,
    pub evidence: Evidence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interior_pressure_drop: Option<InteriorPressureDrop>,
    #[serde(with = "dataset")]
    pub dataset: Dataset,
    pub(crate) identity: ResultIdentity,
    pub(crate) equilibrium_residual: Option<EquilibriumResidual>,
}

#[derive(Debug)]
pub struct SolveResult {
    pub solution: Solution,
    pub verification_report: VerificationReport,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SolveSummary {
    pub status: String,
    pub destination: Option<PathBuf>,
    pub solver: Solver,
    pub version: String,
    pub image: String,
    pub points: usize,
    pub cells: usize,
    pub progress_events: usize,
    pub evidence: Evidence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interior_pressure_drop: Option<InteriorPressureDrop>,
    pub solver_wall_ms: u64,
    pub connector_wall_ms: u64,
    pub verification_verdict: Verdict,
    pub verification_report: VerificationReport,
}

impl SolveResult {
    pub fn summary(&self, destination: Option<PathBuf>) -> SolveSummary {
        let Solution {
            provenance,
            progress,
            evidence,
            interior_pressure_drop,
            dataset,
            ..
        } = &self.solution;
        SolveSummary {
            status: "solved".into(),
            destination,
            solver: provenance.solver,
            version: provenance.version.clone(),
            image: provenance.image.clone(),
            points: dataset.points.len(),
            cells: dataset.cells.types.len(),
            progress_events: progress.len(),
            evidence: evidence.clone(),
            interior_pressure_drop: interior_pressure_drop.clone(),
            solver_wall_ms: provenance.solver_wall_ms,
            connector_wall_ms: provenance.connector_wall_ms,
            verification_verdict: self.verification_report.verdict,
            verification_report: self.verification_report.clone(),
        }
    }

    pub fn publish(&self, destination: &Path, token: &CancellationToken) -> Result<(), SolveError> {
        #[derive(Serialize)]
        struct SolveArtifact<'a> {
            schema_version: u32,
            provenance: &'a Provenance,
            progress: &'a [Progress],
            log: &'a str,
            evidence: &'a Evidence,
            #[serde(skip_serializing_if = "Option::is_none")]
            interior_pressure_drop: Option<&'a InteriorPressureDrop>,
            #[serde(with = "dataset")]
            dataset: &'a Dataset,
            verification_verdict: Verdict,
            verification_report: &'a VerificationReport,
        }

        publish_artifact(
            &SolveArtifact {
                schema_version: 1,
                provenance: &self.solution.provenance,
                progress: &self.solution.progress,
                log: &self.solution.log,
                evidence: &self.solution.evidence,
                interior_pressure_drop: self.solution.interior_pressure_drop.as_ref(),
                dataset: &self.solution.dataset,
                verification_verdict: self.verification_report.verdict,
                verification_report: &self.verification_report,
            },
            destination,
            token,
        )
    }
}

mod dataset {
    use isogaze_core::{Association, CellBlock, Dataset, NumericBuffer};
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
    use std::borrow::{Borrow, Cow};

    #[derive(Serialize, Deserialize)]
    struct StoredDataset<'a> {
        schema_version: u32,
        source_generation: u64,
        points: Cow<'a, [[f64; 3]]>,
        cells: Cells<'a>,
        fields: Vec<Field<'a>>,
    }

    #[derive(Serialize, Deserialize)]
    struct Cells<'a> {
        types: Cow<'a, [u8]>,
        offsets: Cow<'a, [u64]>,
        connectivity: Cow<'a, [u64]>,
    }

    #[derive(Serialize, Deserialize)]
    struct Field<'a> {
        name: Cow<'a, str>,
        association: Location,
        components: usize,
        values: Vec<Option<f64>>,
    }

    #[derive(Clone, Copy, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Location {
        Point,
        Cell,
    }

    pub(super) fn serialize<S: Serializer>(
        dataset: &impl Borrow<Dataset>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let dataset = dataset.borrow();
        StoredDataset {
            schema_version: dataset.schema_version,
            source_generation: dataset.source_generation,
            points: Cow::Borrowed(&dataset.points),
            cells: Cells {
                types: Cow::Borrowed(&dataset.cells.types),
                offsets: Cow::Borrowed(&dataset.cells.offsets),
                connectivity: Cow::Borrowed(&dataset.cells.connectivity),
            },
            fields: dataset
                .fields
                .iter()
                .map(|field| Field {
                    name: Cow::Borrowed(&field.name),
                    association: match field.association {
                        Association::Point => Location::Point,
                        Association::Cell => Location::Cell,
                    },
                    components: field.components,
                    values: (0..field.values.len())
                        .map(|index| field.values.value_f64(index))
                        .collect(),
                })
                .collect(),
        }
        .serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Dataset, D::Error> {
        let stored = StoredDataset::deserialize(deserializer)?;
        Dataset::from_schema(
            stored.schema_version,
            stored.source_generation,
            stored.points.into_owned(),
            CellBlock {
                types: stored.cells.types.into(),
                offsets: stored.cells.offsets.into(),
                connectivity: stored.cells.connectivity.into(),
            },
            stored
                .fields
                .into_iter()
                .map(|field| isogaze_core::Field {
                    name: field.name.into_owned(),
                    association: match field.association {
                        Location::Point => Association::Point,
                        Location::Cell => Association::Cell,
                    },
                    components: field.components,
                    values: NumericBuffer::F64(
                        field
                            .values
                            .into_iter()
                            .map(|value| value.unwrap_or(f64::NAN))
                            .collect(),
                    ),
                })
                .collect(),
        )
        .map_err(D::Error::custom)
    }
}

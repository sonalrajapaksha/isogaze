use isogaze_core::project::{sha256_bytes, sha256_file};
use isogaze_verify::{
    CfdBounds, CfdConvergence, CfdMeshLimits, CfdThresholds, FeaBounds, FeaConvergence,
    FeaMeshLimits, FeaThresholds, ForceBalanceTolerance, MassBalanceTolerance, ReferenceTolerance,
    ResultIdentity, SolverProvenance, VerificationInputs, VerificationReport, VerificationRequest,
    VerificationThresholds, analysis::expected_values,
};
use std::{collections::BTreeMap, path::Path};

use crate::{
    AdmittedCase, Evidence, PreparedCase, Solution, SolveError, SolveResult, calculix,
    flow::{FlowMesh, FlowSetup, InletVelocity, PatchRole},
    flow_accuracy,
    geometry::{dot, polygon_area_and_centre},
    openfoam,
    prepared::Setup,
    solid::Elements,
};

pub(crate) const WEDGE_ANGLE_DEG: f64 = 5.;
pub(crate) const FLOW_MESH_LIMITS: CfdMeshLimits = CfdMeshLimits {
    minimum_volume_m3: 0.0,
    maximum_non_orthogonality_deg: 70.0,
    maximum_skewness: 4.0,
    maximum_aspect_ratio: 250.0,
};
const HEXAHEDRAL_MESH_LIMITS: FeaMeshLimits = FeaMeshLimits {
    minimum_scaled_jacobian: 0.2,
    maximum_aspect_ratio: 20.0,
    maximum_distortion: 0.5,
};
pub(crate) const TETRAHEDRAL_MESH_LIMITS: FeaMeshLimits = FeaMeshLimits {
    maximum_distortion: 0.75,
    ..HEXAHEDRAL_MESH_LIMITS
};

pub(crate) fn declared_volume_flow(flow: &FlowSetup) -> f64 {
    let inlet = flow.inlet();
    let PatchRole::Inlet { velocity, .. } = &inlet.role else {
        unreachable!("the inlet patch has an inlet role")
    };
    match &flow.mesh {
        FlowMesh::Wedge { radius_m, .. } => {
            let mean = match velocity {
                InletVelocity::Uniform(value) => value[0],
                InletVelocity::PerFace(values) => {
                    let n = values.len() as f64;
                    values
                        .iter()
                        .enumerate()
                        .map(|(i, v)| (2. * i as f64 + 1.) * v[0])
                        .sum::<f64>()
                        / (n * n)
                }
            };
            0.5 * radius_m.powi(2) * WEDGE_ANGLE_DEG.to_radians().sin() * mean
        }
        FlowMesh::External(mesh) => {
            let faces = mesh
                .patches
                .iter()
                .find(|patch| patch.name.as_str() == inlet.name)
                .map(|patch| patch.faces.clone())
                .unwrap_or_default();
            faces
                .enumerate()
                .map(|(index, face)| {
                    let velocity = match velocity {
                        InletVelocity::Uniform(velocity) => *velocity,
                        InletVelocity::PerFace(velocities) => velocities[index],
                    };
                    let (area, _) = polygon_area_and_centre(&mesh.face_points(face));
                    -dot(velocity, area)
                })
                .sum()
        }
    }
}

pub(crate) fn thresholds(case: &PreparedCase) -> VerificationThresholds {
    let reference = ReferenceTolerance {
        absolute: 0.,
        relative: case
            .document()
            .reference_relative_tolerance()
            .unwrap_or_default(),
    };
    match &case.setup {
        Setup::Flow(flow) => VerificationThresholds::SimpleFoamLaminarDuct(CfdThresholds {
            convergence: CfdConvergence {
                initial_residual_max: ["p", "Ux", "Uy", "Uz"]
                    .into_iter()
                    .map(|equation| (equation.into(), 1e-5))
                    .collect(),
                monitor_relative_span_max: [("outlet_volume_flow".into(), 1e-3)].into(),
                monitor_window: 3,
            },
            mesh: FLOW_MESH_LIMITS,
            conservation: MassBalanceTolerance {
                declared_inflow_kg_s: flow.density_kg_m3 * declared_volume_flow(flow),
                relative: 1e-5,
            },
            bounds: CfdBounds {
                absolute_pressure_max_pa: None,
                temperature_max_k: None,
                velocity_max_m_s: flow.maximum_speed_m_s,
            },
            reference,
        }),
        Setup::General(_) => unreachable!("a connector of a version 3 case holds its own limits"),
        Setup::Solid(solid) => VerificationThresholds::CalculixLinearCantilever(FeaThresholds {
            convergence: FeaConvergence {
                residual_to_load_max: 1e-5,
            },
            mesh: element_limits(&solid.elements),
            conservation: ForceBalanceTolerance { relative: 1.01e-4 },
            bounds: FeaBounds {
                maximum_displacement_ratio: 0.01,
            },
            reference,
        }),
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ResultSources {
    primary_sha256: String,
    supporting_sha256: BTreeMap<String, String>,
}

impl ResultSources {
    pub(crate) fn single(primary_sha256: String) -> Self {
        Self {
            primary_sha256,
            supporting_sha256: BTreeMap::new(),
        }
    }

    pub(crate) fn with_previous_velocity(
        mut self,
        work: &Path,
        iterations: u32,
    ) -> Result<Self, SolveError> {
        let previous = work
            .join(iterations.saturating_sub(1).to_string())
            .join("U");
        if previous.is_file() {
            self.supporting_sha256
                .insert("previous-U".into(), sha256_file(previous)?);
        }
        Ok(self)
    }

    pub(crate) fn calculix(work: &Path) -> Result<Self, SolveError> {
        Ok(Self {
            primary_sha256: sha256_file(work.join("beam.frd"))?,
            supporting_sha256: [("beam.dat".into(), sha256_file(work.join("beam.dat"))?)].into(),
        })
    }

    pub(crate) fn calculix_thermal(work: &Path, coupled: bool) -> Result<Self, SolveError> {
        let mut sources = Self::calculix(work)?;
        if coupled {
            for name in ["heat.frd", "heat.dat", "temperature.inc"] {
                sources
                    .supporting_sha256
                    .insert(name.into(), sha256_file(work.join(name))?);
            }
        }
        Ok(sources)
    }

    pub(crate) fn supporting_sha256(&self) -> &BTreeMap<String, String> {
        &self.supporting_sha256
    }

    pub(crate) fn identity(self, source_generation: u64) -> ResultIdentity {
        let id = if self.supporting_sha256.is_empty() {
            self.primary_sha256.clone()
        } else {
            let files: String = self
                .supporting_sha256
                .iter()
                .map(|(name, digest)| format!("{name} {digest}\n"))
                .collect();
            sha256_bytes(format!("{}\n{files}", self.primary_sha256).as_bytes())
        };
        ResultIdentity {
            id,
            source_sha256: self.primary_sha256,
            source_generation,
            supporting_sha256: self.supporting_sha256,
        }
    }
}

pub(crate) fn element_limits(elements: &Elements) -> FeaMeshLimits {
    match elements {
        Elements::Hexahedra(_) | Elements::QuadraticHexahedra(_) => HEXAHEDRAL_MESH_LIMITS,
        Elements::QuadraticTetrahedra(_) => TETRAHEDRAL_MESH_LIMITS,
    }
}

impl Solution {
    pub fn verify(self, case: &AdmittedCase) -> Result<SolveResult, SolveError> {
        let verification_report = self.report(case)?;
        Ok(SolveResult {
            solution: self,
            verification_report,
        })
    }

    pub(crate) fn report(&self, admitted: &AdmittedCase) -> Result<VerificationReport, SolveError> {
        self.report_with_mesh_study(admitted, None)
    }

    pub(crate) fn report_with_mesh_study(
        &self,
        admitted: &AdmittedCase,
        studied_output: Option<&str>,
    ) -> Result<VerificationReport, SolveError> {
        let case = admitted.case();
        if self.provenance.mesh_sha256 != case.mesh_sha256
            || self.provenance.case.solver_settings()? != case.document.solver_settings()?
        {
            return Err(SolveError::InvalidCase(
                "the solution belongs to another case or mesh".into(),
            ));
        }
        if let Setup::General(connector) = &case.setup {
            let Evidence::General(evidence) = &self.evidence else {
                return Err(SolveError::InvalidCase(
                    "the solution has no evidence of a version 3 case".into(),
                ));
            };
            let mut checks = connector.checks(self, evidence)?;
            if self.provenance.solver == crate::Solver::OpenFoam
                && let Some(warning) = connector.inlet_pressure_warning(studied_output)?
            {
                checks.push(warning);
            }
            if let crate::CaseDocument::General(general) = &case.document {
                checks.push(crate::materials::check_material_plausibility(general));
            }
            let mut report = VerificationReport::of_analysis(
                evidence.capability,
                self.identity.clone(),
                solver_provenance(case, &self.provenance.version)?,
                checks,
                connector.limitations(),
            )?;
            report.capability = Some(case.capability_used_by(self));
            return Ok(match admitted.mesh_quality_override() {
                Some(accepted) => report.with_mesh_quality_override(accepted.clone())?,
                None => report,
            });
        }
        let inputs = match &case.setup {
            Setup::General(_) => unreachable!("handled above"),
            Setup::Flow(setup) => {
                setup.require_own_result(&self.dataset)?;
                VerificationInputs::SimpleFoamLaminarDuct(openfoam::verification_inputs(
                    setup,
                    &self.dataset,
                    &self.log,
                    &self.progress,
                    &self.evidence,
                    flow_accuracy::inputs(setup, declared_volume_flow(setup)),
                ))
            }
            Setup::Solid(setup) => {
                VerificationInputs::CalculixLinearCantilever(calculix::verification_inputs(
                    setup,
                    &self.dataset,
                    &self.log,
                    &self.evidence,
                    self.equilibrium_residual,
                )?)
            }
        };
        let report = VerificationReport {
            capability: Some(case.capability_used_by(self)),
            ..report(
                case,
                &self.provenance.version,
                thresholds(case),
                inputs,
                self.identity.clone(),
            )?
        };
        let report = match (&case.document, &self.evidence) {
            (crate::CaseDocument::General(general), Evidence::Pipe { outputs, .. }) => report
                .with_checks([
                    expected_values(&general.expected_values(outputs))?,
                    crate::materials::check_material_plausibility(general),
                ])?,
            _ => report,
        };
        match admitted.mesh_quality_override() {
            Some(accepted) => report.with_mesh_quality_override(accepted.clone()),
            None => Ok(report),
        }
        .map_err(|error| SolveError::Failed(error.to_string()))
    }
}

fn solver_provenance(case: &PreparedCase, version: &str) -> Result<SolverProvenance, SolveError> {
    let case_bytes = serde_json::to_vec(case.document())
        .map_err(|error| SolveError::Failed(error.to_string()))?;
    Ok(SolverProvenance {
        case_id: sha256_bytes(&case_bytes),
        solver_version: version.into(),
    })
}

pub(crate) fn limits(case: &PreparedCase) -> Result<Vec<u8>, SolveError> {
    match &case.setup {
        Setup::General(connector) => serde_json::to_vec(&connector.limits()),
        _ => serde_json::to_vec(&thresholds(case)),
    }
    .map_err(|error| SolveError::Failed(error.to_string()))
}

pub(crate) fn report(
    case: &PreparedCase,
    version: &str,
    thresholds: VerificationThresholds,
    inputs: VerificationInputs,
    result: ResultIdentity,
) -> Result<VerificationReport, SolveError> {
    VerificationRequest {
        result,
        provenance: solver_provenance(case, version)?,
        inputs,
        thresholds,
    }
    .run()
    .map_err(|error| SolveError::Failed(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Case, CaseDocument, Physics, Template, test_meshes};
    use isogaze_verify::{
        CheckOutcome, FeaMeshQuality, Verdict, cfd_conservation, fea_mesh_quality,
    };

    fn verdict(elements: &Elements, maximum_distortion: f64) -> Verdict {
        let corpus = include_str!("../../../fixtures/phase-06/verification.jsonl");
        let mut inputs = corpus
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .filter_map(|case| serde_json::from_value(case["inputs"].clone()).ok())
            .find_map(|inputs| match inputs {
                VerificationInputs::CalculixLinearCantilever(inputs) => Some(inputs),
                VerificationInputs::SimpleFoamLaminarDuct(_) => None,
            })
            .unwrap();
        inputs.mesh = Some(FeaMeshQuality {
            minimum_scaled_jacobian: 0.9,
            maximum_aspect_ratio: 2.,
            maximum_distortion,
        });
        fea_mesh_quality(
            &VerificationInputs::CalculixLinearCantilever(inputs),
            &element_limits(elements),
        )
        .verdict
    }

    #[test]
    fn calculix_identity_covers_the_printed_forces() {
        let work = tempfile::tempdir().unwrap();
        let identity = |frd: &str, dat: &str| {
            std::fs::write(work.path().join("beam.frd"), frd).unwrap();
            std::fs::write(work.path().join("beam.dat"), dat).unwrap();
            ResultSources::calculix(work.path()).unwrap().identity(1)
        };
        let original = identity("fields", "forces");
        assert_eq!(identity("fields", "forces"), original);

        let changed = identity("fields", "other forces");
        assert_ne!(changed.id, original.id);
        assert_ne!(changed.supporting_sha256, original.supporting_sha256);
        assert_eq!(changed.source_sha256, original.source_sha256);
        assert_ne!(identity("other fields", "forces").id, original.id);

        std::fs::remove_file(work.path().join("beam.dat")).unwrap();
        assert!(ResultSources::calculix(work.path()).is_err());
    }

    #[test]
    fn distortion_limit_depends_on_the_element_shape() {
        let tetrahedra = Elements::QuadraticTetrahedra(Vec::new());
        assert_eq!(verdict(&tetrahedra, 0.75), Verdict::Pass);
        assert_eq!(verdict(&tetrahedra, 0.7501), Verdict::Fail);

        let hexahedra = Elements::Hexahedra(Vec::new());
        assert_eq!(verdict(&hexahedra, 0.5), Verdict::Pass);
        assert_eq!(verdict(&hexahedra, 0.5001), Verdict::Fail);
    }

    fn flow_cases(speed_m_s: f64) -> [PreparedCase; 2] {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase06");
        let mut case = Case::read(&fixtures.join("pipe.json")).unwrap();
        let Physics::Pipe {
            inlet_mean_velocity_m_s,
            ..
        } = &mut case.physics
        else {
            unreachable!()
        };
        *inlet_mean_velocity_m_s = speed_m_s;
        let root = tempfile::tempdir().unwrap();
        let mesh = test_meshes::template_pipe_mesh(root.path());
        let mut document: serde_json::Value =
            serde_json::from_str(Template::LaminarPipe.document()).unwrap();
        for boundary in document["boundaries"].as_array_mut().unwrap() {
            if boundary["condition"] == "velocity_inlet" {
                boundary["mean_velocity_m_s"] = speed_m_s.into();
            }
        }
        let document = CaseDocument::parse(document.to_string().as_bytes()).unwrap();
        [
            PreparedCase::structured(case).unwrap(),
            PreparedCase::new(document, Some(&mesh), &Default::default()).unwrap(),
        ]
    }

    #[test]
    fn report_version_follows_the_selected_engine() {
        let [case, _] = flow_cases(0.001);
        let version = crate::Solver::Elmer.version();
        assert_ne!(case.solver().version(), version);
        assert_eq!(
            super::solver_provenance(&case, version)
                .unwrap()
                .solver_version,
            version
        );
    }

    fn mass_balance(case: &PreparedCase, inlet: f64, outlet: f64) -> CheckOutcome {
        let corpus = include_str!("../../../fixtures/phase-06/verification.jsonl");
        let first: serde_json::Value =
            serde_json::from_str(corpus.lines().next().unwrap()).unwrap();
        let VerificationInputs::SimpleFoamLaminarDuct(mut inputs) =
            serde_json::from_value(first["inputs"].clone()).unwrap()
        else {
            unreachable!()
        };
        inputs.patch_fluxes[0].outward_mass_flow_kg_s = Some(inlet);
        inputs.patch_fluxes[1].outward_mass_flow_kg_s = Some(outlet);
        let VerificationThresholds::SimpleFoamLaminarDuct(limits) = thresholds(case) else {
            unreachable!()
        };
        cfd_conservation(
            &VerificationInputs::SimpleFoamLaminarDuct(inputs),
            &limits.conservation,
        )
    }

    #[test]
    fn a_still_result_fails_the_mass_balance_at_every_speed() {
        for speed in [1e-9, 1e-6, 1e-3, 0.01] {
            for case in flow_cases(speed) {
                let still = mass_balance(&case, 0., 0.);
                assert_eq!(still.verdict, Verdict::Fail, "still result at {speed} m/s");
            }
        }
    }

    #[test]
    fn mass_flow_limits_follow_the_declared_inflow() {
        for speed in [1e-9, 0.002, 0.01] {
            for case in flow_cases(speed) {
                let VerificationThresholds::SimpleFoamLaminarDuct(limits) = thresholds(&case)
                else {
                    unreachable!()
                };
                let inflow = limits.conservation.declared_inflow_kg_s;
                let balanced = mass_balance(&case, -inflow, inflow);
                assert_eq!(balanced.verdict, Verdict::Pass);
                let allowed = balanced
                    .evidence
                    .iter()
                    .find(|evidence| evidence.quantity == "allowed_mass_flow_error")
                    .and_then(|evidence| evidence.value)
                    .unwrap();
                assert!((allowed / inflow - 1e-5).abs() < 1e-15);
                for (inlet, outlet) in [
                    (-inflow, inflow * (1. - 1.1e-5)),
                    (-inflow / 2., inflow / 2.),
                    (-inflow * 2., inflow * 2.),
                ] {
                    assert_eq!(mass_balance(&case, inlet, outlet).verdict, Verdict::Fail);
                }
            }
        }
        let [wedge, _] = flow_cases(0.002);
        let VerificationThresholds::SimpleFoamLaminarDuct(limits) = thresholds(&wedge) else {
            unreachable!()
        };
        let inflow = limits.conservation.declared_inflow_kg_s;
        assert!((inflow / 2.1789e-6 - 1.).abs() < 1e-4, "{inflow}");
        assert!(limits.conservation.relative * inflow <= 1e-12 + 1e-5 * inflow);
    }
}

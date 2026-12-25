use super::result_size::StoredFields;
use super::{
    SolidModel, deck,
    frequency::{mass_check, require_quadratic},
    modes, results,
};
use crate::solid_analysis::conditions::{self, Parameters};
use crate::{
    CaseError, GeneralCase, MeshQuality, Solution, SolveError, Solver,
    connector::{Connector, ConnectorResult},
    general::{Analysis, PsdPoint, Quantity, Step, StressComponent, VectorComponent},
    general_evidence::{AnalysisEvidence, GeneralEvidence, RandomVibrationEvidence},
    geometry::*,
    solid_mesh::SolidMesh,
    verification::ResultSources,
};
use isogaze_verify::{
    Conditions, MeshFailure, ReportCheck,
    analysis::{
        dynamics::{
            PsdSample, SpectralMoments, damping_source_check, modal_random_moments,
            modes_cover_range_check, psd_positive_check, small_amplitude_check,
        },
        expected_values, finite_element_mesh, solver_finished,
    },
};
use std::{fmt::Write, path::Path};

const MODE_RANGE_RATIO: f64 = 1.5;
const AMPLITUDE_TO_SIZE: f64 = 0.1;

#[derive(Debug)]
pub(crate) struct RandomVibration {
    model: SolidModel,
    modes: u32,
    from_hz: f64,
    to_hz: f64,
    damping_ratio: f64,
    damping_source: Option<String>,
    direction: Vector,
    psd_points: Vec<PsdPoint>,
}

impl RandomVibration {
    pub(crate) fn new(case: &GeneralCase, mesh: SolidMesh) -> Result<Self, SolveError> {
        let model = SolidModel::new(case, mesh);
        let [first, second] = case.steps() else {
            unreachable!("random vibration has two steps");
        };
        let Analysis::Frequency {
            modes,
            rigid_body_modes,
            ..
        } = first.analysis
        else {
            unreachable!("random vibration starts with frequency");
        };
        let Analysis::RandomVibration {
            from_hz,
            to_hz,
            damping_ratio,
            ref damping_source,
            direction,
            ref psd_points,
        } = second.analysis
        else {
            unreachable!("random vibration ends with random_vibration");
        };
        if rigid_body_modes > 0 {
            return Err(CaseError::UnsupportedAnalysis(
                "random vibration on a free body is not supported".into(),
            )
            .into());
        }
        require_quadratic(&model.mesh.elements)?;
        model.require_held_bodies(first)?;
        model.require_places()?;
        let dir = unit(direction).ok_or_else(|| {
            CaseError::UnsupportedAnalysis("random vibration direction must be nonzero".into())
        })?;
        Ok(Self {
            model,
            modes,
            from_hz,
            to_hz,
            damping_ratio,
            damping_source: damping_source.clone(),
            direction: dir,
            psd_points: psd_points.clone(),
        })
    }

    fn supported_step(&self) -> &Step {
        &self.model.case.steps()[0]
    }
}

pub(crate) fn modal_participation_along(participation: &[Vector], direction: Vector) -> Vec<f64> {
    participation.iter().map(|&p| dot(p, direction)).collect()
}

#[expect(clippy::too_many_arguments)]
pub(crate) fn compute_random_fields(
    frequencies_hz: &[f64],
    gamma: &[f64],
    mode_disps: &[Vec<Vector>],
    mode_stresses: &[Vec<[f64; 6]>],
    damping_ratio: f64,
    from_hz: f64,
    to_hz: f64,
    psd: &[PsdSample],
) -> (Vec<Vector>, Vec<[f64; 6]>, Vec<SpectralMoments>) {
    let n_points = mode_disps[0].len();
    let mut rms_disp = vec![[0.0; 3]; n_points];
    let mut rms_stress = vec![[0.0; 6]; n_points];
    let mut vm_moments = Vec::with_capacity(n_points);

    for node in 0..n_points {
        for axis in 0..3 {
            let weights: Vec<f64> = gamma
                .iter()
                .zip(mode_disps)
                .map(|(&g, u)| g * u[node][axis])
                .collect();
            let mom =
                modal_random_moments(frequencies_hz, &weights, damping_ratio, from_hz, to_hz, psd);
            rms_disp[node][axis] = mom.rms();
        }
        let mut comp_moments = [SpectralMoments {
            m0: 0.0,
            m1: 0.0,
            m2: 0.0,
            m4: 0.0,
        }; 6];
        for comp in 0..6 {
            let weights: Vec<f64> = gamma
                .iter()
                .zip(mode_stresses)
                .map(|(&g, s)| g * s[node][comp])
                .collect();
            let mom =
                modal_random_moments(frequencies_hz, &weights, damping_ratio, from_hz, to_hz, psd);
            rms_stress[node][comp] = mom.rms();
            comp_moments[comp] = mom;
        }
        let sxx = comp_moments[0];
        let syy = comp_moments[1];
        let szz = comp_moments[2];
        let sxy = comp_moments[3];
        let syz = comp_moments[4];
        let szx = comp_moments[5];
        let vm_m0 = sxx.m0 + syy.m0 + szz.m0 + 3.0 * (sxy.m0 + syz.m0 + szx.m0);
        let vm_m1 = sxx.m1 + syy.m1 + szz.m1 + 3.0 * (sxy.m1 + syz.m1 + szx.m1);
        let vm_m2 = sxx.m2 + syy.m2 + szz.m2 + 3.0 * (sxy.m2 + syz.m2 + szx.m2);
        let vm_m4 = sxx.m4 + syy.m4 + szz.m4 + 3.0 * (sxy.m4 + syz.m4 + szx.m4);
        vm_moments.push(SpectralMoments {
            m0: vm_m0,
            m1: vm_m1,
            m2: vm_m2,
            m4: vm_m4,
        });
    }
    (rms_disp, rms_stress, vm_moments)
}

impl Connector for RandomVibration {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        let supports = self.model.supports(self.supported_step());
        let mut text = deck::model(&self.model, deck::MaterialCards { density: true });
        deck::node_sets(&mut text, &self.model, &supports);
        deck::fixed(&mut text, &supports);
        let solver = deck::equation_solver(&self.model);
        writeln!(
            text,
            "*STEP\n*FREQUENCY{solver}\n{}\n*NODE FILE\nU\n*EL FILE\nS\n*END STEP",
            self.modes
        )
        .unwrap();
        deck::save(&text, directory)
    }

    fn require_storable_result(&self, _solver: Solver, limit: u64) -> Result<(), SolveError> {
        self.model.require_storable_result(
            StoredFields {
                mode_shapes: self.modes,
                values_per_point: 15,
                ..Default::default()
            },
            limit,
        )
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        results::require_finished(log, "random vibration modal step")?;
        let model = &self.model;
        let modes = self.modes as usize;
        let points = model.mesh.points.len();
        let blocks = modes::Blocks::read(work)?;
        let shapes = blocks.vectors(points)?;
        let stresses = blocks.stresses(points)?;
        if shapes.len() < modes || stresses.len() < modes {
            return Err(SolveError::Failed(
                "CalculiX did not output all modal displacements and stresses".into(),
            ));
        }
        let table = modes::ModeTable::read(work, modes)?.with_more_digits(&shapes[..modes])?;
        let participation = modes::ModeTable::read_participation(work, modes)?;
        let gamma = modal_participation_along(&participation, self.direction);
        let mode_disps: Vec<Vec<Vector>> =
            shapes[..modes].iter().map(|s| s.movement.clone()).collect();
        let psd: Vec<PsdSample> = self
            .psd_points
            .iter()
            .map(|p| PsdSample {
                frequency_hz: p.frequency_hz,
                value: p.value_m2_s4_hz,
            })
            .collect();
        let (rms_disp, rms_stress, vm_moments) = compute_random_fields(
            &table.frequencies_hz,
            &gamma,
            &mode_disps,
            &stresses[..modes],
            self.damping_ratio,
            self.from_hz,
            self.to_hz,
            &psd,
        );
        let outputs = model.outputs(|output| match &output.quantity {
            Quantity::RmsDisplacement {
                place,
                component,
                sigma,
            } => {
                let mult = f64::from(sigma.unwrap_or(1));
                model.at(place, |node| {
                    let v = rms_disp[node];
                    mult * match component {
                        VectorComponent::X => v[0],
                        VectorComponent::Y => v[1],
                        VectorComponent::Z => v[2],
                        VectorComponent::Magnitude => norm(v),
                    }
                })
            }
            Quantity::RmsStress {
                place,
                component,
                sigma,
            } => {
                let mult = f64::from(sigma.unwrap_or(1));
                model.at(place, |node| {
                    let s = rms_stress[node];
                    mult * match component {
                        StressComponent::Xx => s[0],
                        StressComponent::Yy => s[1],
                        StressComponent::Zz => s[2],
                        StressComponent::Xy => s[3],
                        StressComponent::Yz => s[4],
                        StressComponent::Zx => s[5],
                        StressComponent::VonMises => vm_moments[node].rms(),
                    }
                })
            }
            other => unreachable!("random vibration has no output {other:?}"),
        })?;
        let peak_rms_displacement_m = rms_disp.iter().map(|&u| norm(u)).fold(0.0, f64::max);
        let peak_rms_stress_pa = vm_moments.iter().map(|m| m.rms()).fold(0.0, f64::max);
        let min_psd = self
            .psd_points
            .iter()
            .map(|p| p.value_m2_s4_hz)
            .fold(f64::INFINITY, f64::min);
        let max_psd = self
            .psd_points
            .iter()
            .map(|p| p.value_m2_s4_hz)
            .fold(0.0, f64::max);
        let sigma3_stress: Vec<[f64; 1]> = vm_moments.iter().map(|m| [m.sigma(3)]).collect();
        let sigma2_stress: Vec<[f64; 1]> = vm_moments.iter().map(|m| [m.sigma(2)]).collect();
        let sigma1_stress: Vec<[f64; 1]> = vm_moments.iter().map(|m| [m.sigma(1)]).collect();
        let fields = vec![
            results::point_field("rms_displacement_m", &rms_disp),
            results::point_field("rms_stress_pa", &rms_stress),
            results::point_field("von_mises_1sigma_pa", &sigma1_stress),
            results::point_field("von_mises_2sigma_pa", &sigma2_stress),
            results::point_field("von_mises_3sigma_pa", &sigma3_stress),
        ];
        let evidence = RandomVibrationEvidence {
            frequencies_hz: table.frequencies_hz,
            effective_mass_kg: table.effective_mass_kg,
            moving_mass_kg: table.moving_mass_kg,
            peak_rms_displacement_m,
            peak_3sigma_displacement_m: 3.0 * peak_rms_displacement_m,
            peak_rms_stress_pa,
            peak_3sigma_stress_pa: 3.0 * peak_rms_stress_pa,
            min_psd,
            max_psd,
        };
        Ok(ConnectorResult {
            dataset: results::dataset(model, generation, fields)?.into(),
            evidence: GeneralEvidence {
                capability: model.case.capability(),
                outputs,
                details: AnalysisEvidence::RandomVibration(evidence),
            },
            sources: ResultSources::calculix(work)?,
        })
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::RandomVibration(found) = &evidence.details else {
            return Err(results::foreign_evidence());
        };
        let model = &self.model;
        Ok(vec![
            solver_finished(
                results::finished(&solution.log),
                "CalculiX did not finish the modal step for random vibration.",
            )?,
            finite_element_mesh(model.quality(), &model.mesh_limits())?,
            mass_check(
                model,
                self.supported_step(),
                &found.effective_mass_kg,
                found.moving_mass_kg,
            )?,
            modes_cover_range_check(
                "random.modes-cover-range",
                found.frequencies_hz.last().copied().unwrap_or(f64::NAN),
                self.to_hz,
                MODE_RANGE_RATIO,
            )?,
            damping_source_check(
                "random.damping-source",
                self.damping_ratio,
                self.damping_source.as_deref(),
            )?,
            psd_positive_check(found.min_psd, found.max_psd)?,
            small_amplitude_check(
                "random.small-amplitude",
                found.peak_3sigma_displacement_m,
                model.extent_m(),
                AMPLITUDE_TO_SIZE,
            )?,
            expected_values(&model.case.expected_values(&evidence.outputs))?,
        ])
    }

    fn conditions(&self) -> Conditions {
        conditions::known(&self.model)
    }

    fn reached(&self, evidence: &GeneralEvidence) -> Parameters {
        conditions::reached(&self.model, evidence)
    }

    fn limits(&self) -> serde_json::Value {
        serde_json::json!({
            "highest_mode_to_range": MODE_RANGE_RATIO,
            "amplitude_to_size": AMPLITUDE_TO_SIZE,
        })
    }

    fn limitations(&self) -> Vec<String> {
        vec![
            "Random vibration assumes stationary Gaussian base excitation and uniform modal damping."
                .into(),
        ]
    }

    fn mesh_quality(&self) -> Option<MeshQuality> {
        self.model.mesh_quality()
    }

    fn mesh_failures(&self) -> Vec<MeshFailure> {
        self.model.mesh_failures()
    }
}

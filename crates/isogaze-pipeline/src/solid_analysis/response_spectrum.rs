use super::result_size::StoredFields;
use super::{
    SolidModel, deck,
    frequency::{mass_check, require_quadratic},
    modes,
    random_vibration::modal_participation_along,
    results,
};
use crate::solid_analysis::conditions::{self, Parameters};
use crate::{
    CaseError, GeneralCase, MeshQuality, Solution, SolveError, Solver,
    connector::{Connector, ConnectorResult},
    general::{
        Analysis, Quantity, SpectrumCombination, SpectrumPoint, Step, StressComponent,
        VectorComponent,
    },
    general_evidence::{AnalysisEvidence, GeneralEvidence, ResponseSpectrumEvidence},
    geometry::*,
    solid_mesh::SolidMesh,
    verification::ResultSources,
};
use isogaze_verify::{
    Conditions, MeshFailure, ReportCheck,
    analysis::{
        dynamics::{
            SpectrumSample, damping_source_check, effective_mass_fraction_check,
            modal_spectrum_response, modes_cover_range_check, small_amplitude_check,
        },
        expected_values, finite_element_mesh, solver_finished,
    },
};
use std::{fmt::Write, path::Path};

const MODE_RANGE_RATIO: f64 = 1.0;
const MIN_EFFECTIVE_MASS_FRACTION: f64 = 0.85;
const AMPLITUDE_TO_SIZE: f64 = 0.1;

#[derive(Debug)]
pub(crate) struct ResponseSpectrum {
    model: SolidModel,
    modes: u32,
    combination: SpectrumCombination,
    damping_ratio: f64,
    damping_source: Option<String>,
    direction: Vector,
    spectrum_points: Vec<SpectrumPoint>,
}

impl ResponseSpectrum {
    pub(crate) fn new(case: &GeneralCase, mesh: SolidMesh) -> Result<Self, SolveError> {
        let model = SolidModel::new(case, mesh);
        let [first, second] = case.steps() else {
            unreachable!("response spectrum has two steps");
        };
        let Analysis::Frequency {
            modes,
            rigid_body_modes,
            ..
        } = first.analysis
        else {
            unreachable!("response spectrum starts with frequency");
        };
        let Analysis::ResponseSpectrum {
            combination,
            damping_ratio,
            ref damping_source,
            direction,
            ref spectrum_points,
        } = second.analysis
        else {
            unreachable!("response spectrum ends with response_spectrum");
        };
        if rigid_body_modes > 0 {
            return Err(CaseError::UnsupportedAnalysis(
                "response spectrum on a free body is not supported".into(),
            )
            .into());
        }
        require_quadratic(&model.mesh.elements)?;
        model.require_held_bodies(first)?;
        model.require_places()?;
        let dir = unit(direction).ok_or_else(|| {
            CaseError::UnsupportedAnalysis("response spectrum direction must be nonzero".into())
        })?;
        Ok(Self {
            model,
            modes,
            combination,
            damping_ratio,
            damping_source: damping_source.clone(),
            direction: dir,
            spectrum_points: spectrum_points.clone(),
        })
    }

    fn supported_step(&self) -> &Step {
        &self.model.case.steps()[0]
    }
}

impl Connector for ResponseSpectrum {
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
                values_per_point: 12,
                ..Default::default()
            },
            limit,
        )
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        results::require_finished(log, "response spectrum modal step")?;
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
        let use_cqc = self.combination == SpectrumCombination::Cqc;
        let spectrum: Vec<SpectrumSample> = self
            .spectrum_points
            .iter()
            .map(|p| SpectrumSample {
                frequency_hz: p.frequency_hz,
                acceleration_m_s2: p.acceleration_m_s2,
            })
            .collect();

        let mut disp = vec![[0.0; 3]; points];
        let mut stress = vec![[0.0; 6]; points];
        for node in 0..points {
            for (axis, component) in disp[node].iter_mut().enumerate() {
                let weights: Vec<f64> = gamma
                    .iter()
                    .zip(&shapes[..modes])
                    .map(|(&g, s)| g * s.movement[node][axis])
                    .collect();
                *component = modal_spectrum_response(
                    &table.frequencies_hz,
                    &weights,
                    self.damping_ratio,
                    &spectrum,
                    use_cqc,
                );
            }
            for comp in 0..6 {
                let weights: Vec<f64> = gamma
                    .iter()
                    .zip(&stresses[..modes])
                    .map(|(&g, s)| g * s[node][comp])
                    .collect();
                stress[node][comp] = modal_spectrum_response(
                    &table.frequencies_hz,
                    &weights,
                    self.damping_ratio,
                    &spectrum,
                    use_cqc,
                );
            }
        }

        let outputs = model.outputs(|output| match &output.quantity {
            Quantity::SpectrumDisplacement { place, component } => model.at(place, |node| {
                let v = disp[node];
                match component {
                    VectorComponent::X => v[0],
                    VectorComponent::Y => v[1],
                    VectorComponent::Z => v[2],
                    VectorComponent::Magnitude => norm(v),
                }
            }),
            Quantity::SpectrumStress { place, component } => model.at(place, |node| {
                let s = stress[node];
                match component {
                    StressComponent::Xx => s[0],
                    StressComponent::Yy => s[1],
                    StressComponent::Zz => s[2],
                    StressComponent::Xy => s[3],
                    StressComponent::Yz => s[4],
                    StressComponent::Zx => s[5],
                    StressComponent::VonMises => results::von_mises(s),
                }
            }),
            other => unreachable!("response spectrum has no output {other:?}"),
        })?;

        let captured_mass: f64 = gamma.iter().map(|g| g * g).sum();
        let total_dir_mass: f64 = (0..3)
            .map(|a| self.direction[a] * self.direction[a] * table.moving_mass_kg[a])
            .sum();
        let captured_mass_fraction = if total_dir_mass > 0.0 {
            captured_mass / total_dir_mass
        } else {
            0.0
        };
        let peak_displacement_m = disp.iter().map(|&u| norm(u)).fold(0.0, f64::max);
        let peak_stress_pa = stress
            .iter()
            .map(|&s| results::von_mises(s))
            .fold(0.0, f64::max);
        let fields = vec![
            results::point_field("spectrum_displacement_m", &disp),
            results::point_field("spectrum_stress_pa", &stress),
        ];
        let evidence = ResponseSpectrumEvidence {
            frequencies_hz: table.frequencies_hz,
            effective_mass_kg: table.effective_mass_kg,
            moving_mass_kg: table.moving_mass_kg,
            captured_mass_fraction,
            peak_displacement_m,
            peak_stress_pa,
        };
        Ok(ConnectorResult {
            dataset: results::dataset(model, generation, fields)?.into(),
            evidence: GeneralEvidence {
                capability: model.case.capability(),
                outputs,
                details: AnalysisEvidence::ResponseSpectrum(evidence),
            },
            sources: ResultSources::calculix(work)?,
        })
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::ResponseSpectrum(found) = &evidence.details else {
            return Err(results::foreign_evidence());
        };
        let model = &self.model;
        let max_spec_hz = self
            .spectrum_points
            .last()
            .map(|p| p.frequency_hz)
            .unwrap_or(1.0);
        Ok(vec![
            solver_finished(
                results::finished(&solution.log),
                "CalculiX did not finish the modal step for response spectrum.",
            )?,
            finite_element_mesh(model.quality(), &model.mesh_limits())?,
            mass_check(
                model,
                self.supported_step(),
                &found.effective_mass_kg,
                found.moving_mass_kg,
            )?,
            modes_cover_range_check(
                "spectrum.modes-cover-range",
                found.frequencies_hz.last().copied().unwrap_or(f64::NAN),
                max_spec_hz,
                MODE_RANGE_RATIO,
            )?,
            damping_source_check(
                "spectrum.damping-source",
                self.damping_ratio,
                self.damping_source.as_deref(),
            )?,
            effective_mass_fraction_check(
                "spectrum.effective-mass-fraction",
                found.captured_mass_fraction,
                MIN_EFFECTIVE_MASS_FRACTION,
            )?,
            small_amplitude_check(
                "spectrum.small-amplitude",
                found.peak_displacement_m,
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
            "min_effective_mass_fraction": MIN_EFFECTIVE_MASS_FRACTION,
            "amplitude_to_size": AMPLITUDE_TO_SIZE,
        })
    }

    fn limitations(&self) -> Vec<String> {
        vec![
            "Response spectrum gives an unsigned peak envelope via SRSS or CQC and discards phase between components."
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

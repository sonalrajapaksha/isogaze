use super::{SolidModel, deck, modes, results};
use crate::solid_analysis::conditions::{self, Parameters};
use crate::{
    CaseError, GeneralCase, MeshQuality, Solution, SolveError,
    connector::{Connector, ConnectorResult},
    general::{Analysis, Quantity, Step},
    general_evidence::{AnalysisEvidence, FrequencyEvidence, GeneralEvidence},
    geometry::*,
    solid::Elements,
    solid_mesh::SolidMesh,
    verification::ResultSources,
};
use isogaze_verify::{
    Conditions, MeshFailure, ReportCheck,
    analysis::{
        expected_values, finite_element_mesh,
        frequency::{FrequencyLimits, ModalMass, effective_mass, enough_modes, rigid_body_modes},
        mode_resolution, solver_finished,
    },
};
use std::{fmt::Write, path::Path};

const LIMITS: FrequencyLimits = FrequencyLimits {
    rigid_to_elastic_frequency: 1e-5,
    mass_relative: 1e-3,
    density_kg_m3: [10., 23_000.],
    midside_deviation: 0.3,
};

#[derive(Debug)]
pub(crate) struct Frequency {
    model: SolidModel,
    modes: u32,
    covers_up_to_hz: Option<f64>,
    rigid_body_modes: u32,
}

impl Frequency {
    pub(crate) fn new(case: &GeneralCase, mesh: SolidMesh) -> Result<Self, SolveError> {
        let model = SolidModel::new(case, mesh);
        let step = &case.steps()[0];
        let Analysis::Frequency {
            modes,
            covers_up_to_hz,
            rigid_body_modes,
        } = step.analysis
        else {
            unreachable!("a case of natural frequencies starts with a frequency step");
        };
        require_quadratic(&model.mesh.elements)?;
        if rigid_body_modes == 0 {
            model.require_held_bodies(step)?;
        }
        Ok(Self {
            model,
            modes,
            covers_up_to_hz,
            rigid_body_modes,
        })
    }

    fn step(&self) -> &Step {
        &self.model.case.steps()[0]
    }
}

pub(crate) fn require_quadratic(elements: &Elements) -> Result<(), CaseError> {
    match elements {
        Elements::QuadraticHexahedra(_) | Elements::QuadraticTetrahedra(_) => Ok(()),
        Elements::Hexahedra(_) => Err(CaseError::UnsupportedAnalysis(
            "this step on elements without middle nodes is too stiff in bending. Use quadratic elements. The step with linear elements".into(),
        )),
    }
}

pub(crate) fn mass_check(
    model: &SolidModel,
    step: &Step,
    effective_mass_kg: &[Vector],
    moving_mass_kg: Vector,
) -> Result<ReportCheck, SolveError> {
    let captured: Vector = std::array::from_fn(|axis| {
        effective_mass_kg.iter().map(|mass| mass[axis]).sum::<f64>() / moving_mass_kg[axis]
    });
    let masses = model.element_masses();
    let held = model.held_axes(step);
    let beside_supports_kg = model
        .mesh
        .elements
        .iter()
        .zip(&masses)
        .filter(|(element, _)| element.iter().any(|node| held.contains_key(node)))
        .map(|(_, mass)| mass)
        .sum();
    let densities: Vec<_> = model
        .bodies
        .iter()
        .filter_map(|body| body.material.density_kg_m3)
        .collect();
    Ok(effective_mass(
        ModalMass {
            solver_kg: moving_mass_kg,
            mesh_kg: masses.iter().sum(),
            beside_supports_kg,
            captured_fraction: captured,
        },
        &densities,
        &LIMITS,
    )?)
}

impl Connector for Frequency {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        let supports = self.model.supports(self.step());
        let mut text = deck::model(&self.model, deck::MaterialCards { density: true });
        deck::node_sets(&mut text, &self.model, &supports);
        deck::fixed(&mut text, &supports);
        writeln!(
            text,
            "*STEP\n*FREQUENCY{}\n{}\n*NODE FILE\nU\n*END STEP",
            deck::equation_solver(&self.model),
            self.modes
        )
        .unwrap();
        deck::save(&text, directory)
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        results::require_finished(log, "frequency step")?;
        let model = &self.model;
        let modes = self.modes as usize;
        let shapes = modes::Blocks::read(work)?.vectors(model.mesh.points.len())?;
        if shapes.len() != modes {
            return Err(SolveError::Failed(format!(
                "CalculiX gave {} mode shapes and {modes} were requested",
                shapes.len()
            )));
        }
        let table = modes::ModeTable::read(work, modes)?.with_more_digits(&shapes)?;
        let shapes: Vec<_> = shapes.iter().map(modes::ModeShape::scaled_to_one).collect();
        let outputs = model.outputs(|output| match output.quantity {
            Quantity::NaturalFrequency { mode } => Ok(table.frequencies_hz[mode as usize - 1]),
            ref other => unreachable!("a parsed frequency case has no output {other:?}"),
        })?;
        let evidence = FrequencyEvidence {
            midside_deviation: shapes
                .iter()
                .map(|shape| modes::midside_deviation(&model.mesh.elements, shape))
                .collect(),
            moving_mass_kg: table.moving_mass_kg,
            effective_mass_kg: table.effective_mass_kg,
            frequencies_hz: table.frequencies_hz,
        };
        let fields = modes::shape_fields(&shapes);
        Ok(ConnectorResult {
            dataset: results::dataset(model, generation, fields)?.into(),
            evidence: GeneralEvidence {
                capability: model.case.capability(),
                outputs,
                details: AnalysisEvidence::Frequency(evidence),
            },
            sources: ResultSources::calculix(work)?,
        })
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::Frequency(found) = &evidence.details else {
            return Err(results::foreign_evidence());
        };
        let model = &self.model;
        Ok(vec![
            solver_finished(
                results::finished(&solution.log),
                "CalculiX did not finish the frequency step.",
            )?,
            finite_element_mesh(model.quality(), &model.mesh_limits())?,
            rigid_body_modes(
                &found.frequencies_hz,
                model.wave_crossing_hz(),
                self.rigid_body_modes,
                &LIMITS,
            )?,
            mass_check(
                model,
                self.step(),
                &found.effective_mass_kg,
                found.moving_mass_kg,
            )?,
            enough_modes(
                found.frequencies_hz.last().copied().unwrap_or(f64::NAN),
                self.covers_up_to_hz,
            )?,
            mode_resolution(
                "frequency.mesh-resolution",
                &found.midside_deviation,
                LIMITS.midside_deviation,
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
        serde_json::json!(LIMITS)
    }

    fn limitations(&self) -> Vec<String> {
        vec!["The frequencies are those of an undamped structure without preload. A mode shape has no size, so each shape is scaled to a largest movement of 1.".into()]
    }

    fn mesh_quality(&self) -> Option<MeshQuality> {
        self.model.mesh_quality()
    }

    fn mesh_failures(&self) -> Vec<MeshFailure> {
        self.model.mesh_failures()
    }
}

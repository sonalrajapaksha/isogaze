use super::result_size::StoredFields;
use super::{SolidModel, deck, element_weights::element_weights, modes, results};
use crate::solid_analysis::conditions::{self, Parameters};
use crate::{
    CaseError, GeneralCase, MeshQuality, Solution, SolveError, Solver,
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
    mass_scaling_time_s: Option<f64>,
    covers_up_to_hz: Option<f64>,
    rigid_body_modes: u32,
}

impl Frequency {
    pub(crate) fn new(case: &GeneralCase, mesh: SolidMesh) -> Result<Self, SolveError> {
        let model = SolidModel::new(case, mesh);
        let step = &case.steps()[0];
        let Analysis::Frequency {
            modes,
            mass_scaling_time_s,
            covers_up_to_hz,
            rigid_body_modes,
            ..
        } = step.analysis
        else {
            unreachable!("a case of natural frequencies starts with a frequency step");
        };
        if mass_scaling_time_s.is_some() && case.steps().len() != 1 {
            return Err(SolveError::InvalidCase(
                "Selective mass scaling applies only to a standalone modal step".into(),
            ));
        }
        require_quadratic(&model.mesh.elements)?;
        if rigid_body_modes == 0 {
            model.require_held_bodies(step)?;
        }
        Ok(Self {
            model,
            modes,
            mass_scaling_time_s,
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
    let densities: Vec<_> = model
        .bodies
        .iter()
        .filter_map(|body| body.material.density_kg_m3)
        .collect();
    Ok(effective_mass(
        ModalMass {
            solver_kg: moving_mass_kg,
            expected_kg: free_mass_kg(model, step),
            mesh_kg: model.element_masses().iter().sum(),
            captured_fraction: captured,
        },
        &densities,
        &LIMITS,
    )?)
}

fn free_mass_kg(model: &SolidModel, step: &Step) -> Vector {
    let held = model.held_axes(step);
    let cells: Vec<_> = model.mesh.elements.iter().collect();
    let mut total = [0.; 3];
    for body in &model.bodies {
        let density = body.material.density_kg_m3.unwrap_or(f64::NAN);
        for &element in &body.elements {
            let nodes = cells[element];
            let points: Vec<_> = nodes.iter().map(|&node| model.mesh.points[node]).collect();
            for (axis, mass) in total.iter_mut().enumerate() {
                let free: Vec<_> = nodes
                    .iter()
                    .map(|node| held.get(node).is_none_or(|axes| !axes[axis]))
                    .collect();
                let moving: f64 = element_weights(&points, Some(&free))
                    .into_iter()
                    .zip(&free)
                    .filter_map(|(weight, &is_free)| is_free.then_some(weight))
                    .sum();
                *mass += density * moving;
            }
        }
    }
    total
}

impl Frequency {
    fn fields(
        &self,
        generation: u64,
        table: modes::ModeTable,
        shapes: Vec<Vec<Vector>>,
        sources: ResultSources,
    ) -> Result<ConnectorResult, SolveError> {
        let model = &self.model;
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
            sources,
        })
    }
}

impl Connector for Frequency {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        let supports = self.model.supports(self.step());
        let mut text = deck::model(&self.model, deck::MaterialCards { density: true });
        deck::node_sets(&mut text, &self.model, &supports);
        deck::fixed(&mut text, &supports);
        let control = self
            .mass_scaling_time_s
            .map(|t| format!(",,,{t:.12e}"))
            .unwrap_or_default();
        writeln!(
            text,
            "*STEP\n*FREQUENCY{}\n{}{control}\n*NODE FILE\nU\n*END STEP",
            deck::equation_solver(&self.model),
            self.modes
        )
        .unwrap();
        deck::save(&text, directory)
    }

    fn require_storable_result(&self, _solver: Solver, limit: u64) -> Result<(), SolveError> {
        self.model.require_storable_result(
            StoredFields {
                mode_shapes: self.modes,
                ..Default::default()
            },
            limit,
        )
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
        self.fields(generation, table, shapes, ResultSources::calculix(work)?)
    }

    fn write_aster(&self, directory: &Path) -> Result<&'static str, SolveError> {
        super::aster::write(&self.model, directory)
    }

    fn read_aster(
        &self,
        work: &Path,
        log: &str,
        generation: u64,
    ) -> Result<ConnectorResult, SolveError> {
        let (fields, sources) =
            super::aster::read::<(Vec<f64>, Vec<Vector>, Vector, Vec<Vec<Vector>>)>(work, log)?;
        let (frequencies_hz, effective_mass_kg, moving_mass_kg, mut shapes) = fields;
        let count = self.modes as usize;
        if frequencies_hz.len() != count || effective_mass_kg.len() != count {
            return Err(SolveError::Failed("Code_Aster returned an incomplete set of modes. Request fewer modes or refine the mesh.".into()));
        }
        super::aster::normalize(&mut shapes, self.model.mesh.points.len(), count)?;
        self.fields(
            generation,
            modes::ModeTable {
                frequencies_hz,
                effective_mass_kg,
                moving_mass_kg,
            },
            shapes,
            sources,
        )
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
        let mut checks = vec![
            solver_finished(
                if solution.provenance.solver == Solver::CodeAster {
                    solution.log.contains("ARRET NORMAL")
                } else {
                    results::finished(&solution.log)
                },
                "The solver did not finish the frequency step.",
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
        ];
        if let Some(&first_hz) = found.frequencies_hz.first()
            && let Some(hand_check) =
                super::hand_estimate::cantilever_frequency_check(model, self.step(), first_hz)?
        {
            checks.push(hand_check);
        }
        Ok(checks)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CaseDocument, built_mesh::BuiltMesh};
    use serde_json::json;

    fn beam(divisions: [u32; 2], conditions: serde_json::Value) -> SolidModel {
        let mesh: BuiltMesh = serde_json::from_value(json!({"version": 1, "block": {
            "origin_m": [0.0, 0.0, 0.0], "size_m": [1.0, 0.12, 0.12], "divisions": divisions,
            "layers": [{"name": "body", "divisions": 2}], "element": "hexahedron20",
            "faces": {"x_min": "root"},
            "lines": [
                {"name": "mid_height", "along": "y", "at": [0.0, 0.5]},
                {"name": "mid_width", "along": "z", "at": [0.0, 0.5]}
            ]
        }}))
        .unwrap();
        let case = json!({
            "version": 3, "intent": "Compare the moving mass.",
            "materials": [{"name": "steel", "density_kg_m3": 7850.0,
                "elastic": {"young_modulus_pa": 2e11, "poisson_ratio": 0.3}}],
            "bodies": [{"name": "beam", "regions": ["body"], "material": "steel"}],
            "steps": [{"name": "modes", "analysis": "frequency", "modes": 6,
                "conditions": conditions}],
            "outputs": [{"name": "first", "quantity": "natural_frequency", "mode": 1,
                "relative_accuracy": 0.02}]
        });
        let CaseDocument::General(case) = CaseDocument::parse(case.to_string().as_bytes()).unwrap()
        else {
            panic!("a version 3 case is a general case");
        };
        SolidModel::new(&case, mesh.solid(String::new()).unwrap())
    }

    fn on_lines() -> serde_json::Value {
        json!([
            {"region": "root", "condition": "fixed", "axes": ["x"]},
            {"region": "mid_height", "condition": "fixed", "axes": ["z"]},
            {"region": "mid_width", "condition": "fixed", "axes": ["y"]}
        ])
    }

    #[test]
    fn the_free_mass_is_the_one_that_calculix_prints() {
        let clamped = json!([{"region": "root", "condition": "fixed", "axes": ["x", "y", "z"]}]);
        for (divisions, conditions, printed_kg) in [
            ([12, 2], on_lines(), [110.9467, 114.7844, 114.7844]),
            ([12, 2], clamped, [110.9467, 110.9467, 110.9467]),
            ([3, 2], on_lines(), [104.6667, 120.0178, 120.0178]),
        ] {
            let model = beam(divisions, conditions);
            let found = free_mass_kg(&model, &model.case.steps()[0]);
            for (found, printed) in found.into_iter().zip(printed_kg) {
                assert!((found - printed).abs() < 1e-3, "{found} {printed}");
            }
        }
    }

    #[test]
    fn a_beam_on_lines_passes_and_a_wrong_density_in_the_solver_does_not() {
        let model = beam([3, 2], on_lines());
        let verdict = |factor: f64| {
            let printed = [104.6667, 120.0178, 120.0178].map(|mass| mass * factor);
            mass_check(&model, &model.case.steps()[0], &[printed], printed)
                .unwrap()
                .outcome
                .verdict
        };
        use isogaze_verify::Verdict::{Fail, Pass};
        assert_eq!(verdict(1.), Pass);
        for factor in [0.9, 1.1, 1e-3, 1e3] {
            assert_eq!(verdict(factor), Fail, "{factor}");
        }
    }
}

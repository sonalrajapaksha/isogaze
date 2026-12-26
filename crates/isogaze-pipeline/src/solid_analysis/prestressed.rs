use super::result_size::StoredFields;
use super::{
    SolidModel, deck,
    frequency::{mass_check, require_quadratic},
    modes, results,
};
use crate::solid_analysis::conditions::{self, Parameters};
use crate::{
    GeneralCase, MeshQuality, Solution, SolveError, Solver,
    connector::{Connector, ConnectorResult},
    general::{Analysis, ConditionKind, CyclicSymmetry, Quantity, Step, Target},
    general_evidence::{AnalysisEvidence, GeneralEvidence, PrestressedModesEvidence},
    geometry::*,
    solid_mesh::SolidMesh,
    verification::ResultSources,
};
use isogaze_verify::{
    Conditions, MeshFailure, ReportCheck,
    analysis::{
        dynamics::{critical_speed_margin_check, prestressed_equilibrium_check},
        expected_values, finite_element_mesh,
        frequency::{FrequencyLimits, enough_modes, rigid_body_modes},
        mode_resolution, solver_finished,
    },
};
use std::{f64::consts::TAU, fmt::Write, path::Path};

const FREQ_LIMITS: FrequencyLimits = FrequencyLimits {
    rigid_to_elastic_frequency: 1e-5,
    mass_relative: 1e-3,
    density_kg_m3: [10., 23_000.],
    midside_deviation: 0.3,
};
const PRELOAD_BALANCE_TOL: f64 = 1e-3;
const CRITICAL_SPEED_MARGIN: f64 = 0.15;

#[derive(Debug)]
pub(crate) struct PrestressedModes {
    model: SolidModel,
    modes: u32,
    covers_up_to_hz: Option<f64>,
    rigid_body_modes: u32,
    operating_speed_rad_s: Option<f64>,
    cyclic_symmetry: Option<CyclicSymmetry>,
    has_preload: bool,
}

impl PrestressedModes {
    pub(crate) fn new(case: &GeneralCase, mesh: SolidMesh) -> Result<Self, SolveError> {
        let model = SolidModel::new(case, mesh);
        let freq_step = case.steps().last().expect("prestressed case has steps");
        let has_preload = case.steps().len() == 2;
        let Analysis::Frequency {
            modes,
            covers_up_to_hz,
            rigid_body_modes,
            operating_speed_rad_s,
            cyclic_symmetry,
            mass_scaling_time_s,
        } = freq_step.analysis
        else {
            unreachable!("prestressed modes ends with a frequency step");
        };
        if mass_scaling_time_s.is_some() {
            return Err(SolveError::InvalidCase(
                "Selective mass scaling is unavailable for preloaded or cyclic modes".into(),
            ));
        }
        require_quadratic(&model.mesh.elements)?;
        let support_step = &case.steps()[0];
        if rigid_body_modes == 0 {
            model.require_held_bodies(support_step)?;
        }
        if let Some(cyclic) = cyclic_symmetry {
            let start = model.mesh.surface_by_str("start_angle")?;
            let end = model.mesh.surface_by_str("end_angle")?;
            let side = |surface: &crate::solid_mesh::SolidSurface| {
                surface
                    .measure
                    .nodes
                    .iter()
                    .map(|&node| model.mesh.points[node])
                    .collect::<Vec<_>>()
            };
            if !matching_sector_faces(&side(start), &side(end), cyclic) {
                return Err(SolveError::InvalidCase(
                    "Cyclic faces must coincide after one sector rotation about the specified axis"
                        .into(),
                ));
            }
        }
        Ok(Self {
            model,
            modes,
            covers_up_to_hz,
            rigid_body_modes,
            operating_speed_rad_s,
            cyclic_symmetry,
            has_preload,
        })
    }

    fn support_step(&self) -> &Step {
        &self.model.case.steps()[0]
    }

    fn has_paired_cyclic_modes(&self) -> bool {
        self.cyclic_symmetry
            .is_some_and(|cyc| cyc.nodal_diameter > 0 && 2 * cyc.nodal_diameter < cyc.sectors)
    }

    fn frequency_roots(&self) -> u32 {
        if self.has_paired_cyclic_modes() {
            2 * self.modes
        } else {
            self.modes
        }
    }

    fn has_centrifugal_preload(&self) -> bool {
        self.has_preload
            && self.model.case.steps()[0]
                .conditions
                .iter()
                .any(|c| matches!(c.kind, ConditionKind::Centrifugal { .. }))
    }

    fn write_centrifugal(&self, text: &mut String, step: &Step) {
        let mut any = false;
        for condition in &step.conditions {
            if let ConditionKind::Centrifugal {
                origin_m,
                axis,
                rad_s,
            } = condition.kind
            {
                let Some(dir) = unit(axis) else { continue };
                let omega2 = rad_s * rad_s;
                if let Target::Body(name) = &condition.target
                    && let Some(index) = self
                        .model
                        .case
                        .bodies()
                        .iter()
                        .position(|b| b.name == *name)
                {
                    if !any {
                        text.push_str("*DLOAD\n");
                        any = true;
                    }
                    writeln!(
                        text,
                        "SECTION{index},CENTRIF,{omega2:.10e},{:.10e},{:.10e},{:.10e},{:.10e},{:.10e},{:.10e}",
                        origin_m[0], origin_m[1], origin_m[2], dir[0], dir[1], dir[2]
                    )
                    .unwrap();
                }
            }
        }
    }
}

impl Connector for PrestressedModes {
    fn write(&self, directory: &Path) -> Result<&'static str, SolveError> {
        let mut supports = self.model.supports(self.support_step());
        if self.cyclic_symmetry.is_some() {
            let slave = self.model.mesh.surface_by_str("start_angle")?;
            for support in &mut supports {
                support
                    .nodes
                    .retain(|node| !slave.measure.nodes.contains(node));
            }
            supports.retain(|support| !support.nodes.is_empty());
        }
        let mut text = deck::model(&self.model, deck::MaterialCards { density: true });
        deck::node_sets(&mut text, &self.model, &supports);
        if let Some(cyc) = self.cyclic_symmetry {
            let start = self.model.mesh.surface_by_str("start_angle")?;
            let end = self.model.mesh.surface_by_str("end_angle")?;
            crate::calculix::write_set(
                &mut text,
                "*NSET,NSET=CYC_SLAVE",
                &start.measure.nodes.iter().copied().collect::<Vec<_>>(),
            );
            crate::calculix::write_set(
                &mut text,
                "*NSET,NSET=CYC_MASTER",
                &end.measure.nodes.iter().copied().collect::<Vec<_>>(),
            );
            text.push_str(
                "*SURFACE,NAME=SURF_SLAVE,TYPE=NODE\nCYC_SLAVE\n*SURFACE,NAME=SURF_MASTER,TYPE=NODE\nCYC_MASTER\n",
            );
            text.push_str(
                "*TIE,NAME=CYC_TIE,POSITION TOLERANCE=1e-3,CYCLIC SYMMETRY\nSURF_SLAVE,SURF_MASTER\n",
            );
            let dir = unit(cyc.axis).unwrap_or([0.0, 0.0, 1.0]);
            let p2 = add(cyc.origin_m, dir);
            writeln!(
                text,
                "*CYCLIC SYMMETRY MODEL,N={},TIE=CYC_TIE\n{:.10e},{:.10e},{:.10e},{:.10e},{:.10e},{:.10e}",
                cyc.sectors,
                cyc.origin_m[0],
                cyc.origin_m[1],
                cyc.origin_m[2],
                p2[0],
                p2[1],
                p2[2]
            )
            .unwrap();
        }
        deck::fixed(&mut text, &supports);
        let solver = deck::equation_solver(&self.model);
        if self.has_preload {
            let preload = &self.model.case.steps()[0];
            writeln!(text, "*STEP,NLGEOM\n*STATIC{solver}").unwrap();
            deck::displacements(&mut text, &self.model, preload);
            deck::loads(&mut text, &self.model, preload);
            self.write_centrifugal(&mut text, preload);
            text.push_str("*NODE FILE\nU,RF\n*END STEP\n");
        }
        let step_header = if self.has_preload {
            "*STEP,PERTURBATION"
        } else {
            "*STEP"
        };
        let roots = self.frequency_roots();
        writeln!(text, "{step_header}\n*FREQUENCY{solver}\n{roots}").unwrap();
        if let Some(cyc) = self.cyclic_symmetry {
            writeln!(
                text,
                "*SELECT CYCLIC SYMMETRY MODES,NMIN={},NMAX={}",
                cyc.nodal_diameter, cyc.nodal_diameter
            )
            .unwrap();
        }
        text.push_str("*NODE FILE\nU\n*END STEP\n");
        deck::save(&text, directory)
    }

    fn require_storable_result(&self, _solver: Solver, limit: u64) -> Result<(), SolveError> {
        self.model.require_storable_result(
            StoredFields {
                mode_shapes: self.frequency_roots(),
                movements: u32::from(self.has_preload),
                ..Default::default()
            },
            limit,
        )
    }

    fn read(&self, work: &Path, log: &str, generation: u64) -> Result<ConnectorResult, SolveError> {
        results::require_finished(log, "prestressed modes step")?;
        let model = &self.model;
        let modes = self.modes as usize;
        let points = model.mesh.points.len();
        let blocks = modes::Blocks::read(work)?;
        let mut all_vectors = blocks.vectors(points)?;
        let (preload_net_force_n, preload_force_scale_n) = if self.has_preload {
            if all_vectors.is_empty() {
                return Err(SolveError::Failed(
                    "CalculiX did not write the preload displacement block".into(),
                ));
            }
            all_vectors.remove(0);
            let forc_block = blocks.nth("FORC", 0).map_err(|_| {
                SolveError::Failed("CalculiX did not write the preload reaction force block".into())
            })?;
            let forces = results::vectors(forc_block, "FORC", points)?;
            if self.has_centrifugal_preload() || self.cyclic_symmetry.is_some() {
                (0.0, 0.0)
            } else {
                let preload = &model.case.steps()[0];
                let applied = model.applied_loads(preload);
                let held = model.held_axes(preload);
                let reaction = |node: usize| -> Vector {
                    let load = applied.get(&node).copied().unwrap_or_default();
                    let axes = held.get(&node).copied().unwrap_or_default();
                    std::array::from_fn(|axis| {
                        if axes[axis] {
                            forces[node][axis] - load[axis]
                        } else {
                            0.
                        }
                    })
                };
                let net_r = held
                    .keys()
                    .fold([0.; 3], |sum, &node| add(sum, reaction(node)));
                let net_a = applied.values().fold([0.; 3], |sum, &f| add(sum, f));
                let scale = held
                    .keys()
                    .map(|&n| norm(reaction(n)))
                    .sum::<f64>()
                    .max(applied.values().map(|&f| norm(f)).sum::<f64>());
                (norm(add(net_r, net_a)), scale)
            }
        } else {
            (0.0, 0.0)
        };
        let shapes_raw = select_mode_shapes(all_vectors, modes, self.has_paired_cyclic_modes())?;
        let table = if self.cyclic_symmetry.is_some() {
            modes::ModeTable::cyclic_shapes(&shapes_raw)?
        } else {
            modes::ModeTable::read(work, modes)?.with_more_digits(&shapes_raw)?
        };
        let shapes: Vec<_> = shapes_raw
            .iter()
            .map(modes::ModeShape::scaled_to_one)
            .collect();
        let outputs = model.outputs(|output| match output.quantity {
            Quantity::NaturalFrequency { mode } | Quantity::CriticalSpeed { mode } => {
                Ok(table.frequencies_hz[mode as usize - 1])
            }
            ref other => unreachable!("prestressed modes has no output {other:?}"),
        })?;
        let evidence = PrestressedModesEvidence {
            frequencies_hz: table.frequencies_hz,
            effective_mass_kg: table.effective_mass_kg,
            moving_mass_kg: table.moving_mass_kg,
            midside_deviation: shapes
                .iter()
                .map(|shape| modes::midside_deviation(&model.mesh.elements, shape))
                .collect(),
            preload_net_force_n,
            preload_force_scale_n,
            operating_speed_hz: self.operating_speed_rad_s.map(|w| w / TAU),
            is_cyclic_symmetry: self.cyclic_symmetry.is_some(),
        };
        let fields = modes::shape_fields(&shapes);
        Ok(ConnectorResult {
            dataset: results::dataset(model, generation, fields)?.into(),
            evidence: GeneralEvidence {
                capability: model.case.capability(),
                outputs,
                details: AnalysisEvidence::PrestressedModes(evidence),
            },
            sources: ResultSources::calculix(work)?,
        })
    }

    fn checks(
        &self,
        solution: &Solution,
        evidence: &GeneralEvidence,
    ) -> Result<Vec<ReportCheck>, SolveError> {
        let AnalysisEvidence::PrestressedModes(found) = &evidence.details else {
            return Err(results::foreign_evidence());
        };
        let model = &self.model;
        let mass = if found.is_cyclic_symmetry {
            ReportCheck::new(
                "frequency.effective-mass",
                1,
                "Effective mass check is not applicable to single-sector cyclic symmetry.",
                (),
                isogaze_verify::CheckOutcome {
                    verdict: isogaze_verify::Verdict::NotApplicable,
                    reason: "Cyclic symmetry models a single sector.".into(),
                    evidence: Vec::new(),
                },
            )?
        } else {
            mass_check(
                model,
                self.support_step(),
                &found.effective_mass_kg,
                found.moving_mass_kg,
            )?
        };
        let preload_equilibrium = if !self.has_preload {
            ReportCheck::new(
                "prestressed.preload-equilibrium",
                1,
                "Verify force balance of the preload static step before modal extraction.",
                PRELOAD_BALANCE_TOL,
                isogaze_verify::CheckOutcome {
                    verdict: isogaze_verify::Verdict::NotApplicable,
                    reason: "This case has no static preload step.".into(),
                    evidence: Vec::new(),
                },
            )?
        } else if self.has_centrifugal_preload() {
            ReportCheck::new(
                "prestressed.preload-equilibrium",
                1,
                "Verify force balance of the preload static step before modal extraction.",
                PRELOAD_BALANCE_TOL,
                isogaze_verify::CheckOutcome {
                    verdict: isogaze_verify::Verdict::NotApplicable,
                    reason: "Centrifugal body-load reaction balance is not computed from nodal surface loads.".into(),
                    evidence: Vec::new(),
                },
            )?
        } else if self.cyclic_symmetry.is_some() {
            ReportCheck::new(
                "prestressed.preload-equilibrium",
                1,
                "Verify force balance of the preload static step before modal extraction.",
                PRELOAD_BALANCE_TOL,
                isogaze_verify::CheckOutcome {
                    verdict: isogaze_verify::Verdict::NotApplicable,
                    reason: "Single-sector cyclic symmetry reactions are coupled across sector boundaries.".into(),
                    evidence: Vec::new(),
                },
            )?
        } else {
            prestressed_equilibrium_check(
                found.preload_net_force_n,
                found.preload_force_scale_n,
                PRELOAD_BALANCE_TOL,
            )?
        };
        Ok(vec![
            solver_finished(
                results::finished(&solution.log),
                "CalculiX did not finish the prestressed frequency step.",
            )?,
            finite_element_mesh(model.quality(), &model.mesh_limits())?,
            rigid_body_modes(
                &found.frequencies_hz,
                model.wave_crossing_hz(),
                self.rigid_body_modes,
                &FREQ_LIMITS,
            )?,
            mass,
            enough_modes(
                found.frequencies_hz.last().copied().unwrap_or(f64::NAN),
                self.covers_up_to_hz,
            )?,
            mode_resolution(
                "frequency.mesh-resolution",
                &found.midside_deviation,
                FREQ_LIMITS.midside_deviation,
            )?,
            preload_equilibrium,
            critical_speed_margin_check(
                found.operating_speed_hz,
                &found.frequencies_hz,
                CRITICAL_SPEED_MARGIN,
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
            "preload_balance_tolerance": PRELOAD_BALANCE_TOL,
            "critical_speed_margin": CRITICAL_SPEED_MARGIN,
        })
    }

    fn limitations(&self) -> Vec<String> {
        vec![
            "Prestressed modes linearise geometric stiffness about the static preload state and omit gyroscopic Coriolis coupling."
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

fn select_mode_shapes(
    vectors: Vec<modes::ModeShape>,
    modes: usize,
    paired: bool,
) -> Result<Vec<modes::ModeShape>, SolveError> {
    if !paired {
        let shapes: Vec<_> = vectors.into_iter().take(modes).collect();
        if shapes.len() != modes {
            return Err(SolveError::Failed(format!(
                "CalculiX gave {} mode shapes and {modes} were requested",
                shapes.len()
            )));
        }
        return Ok(shapes);
    }
    let expected = 2 * modes;
    if vectors.len() < expected {
        return Err(SolveError::Failed(format!(
            "CalculiX gave {} cyclic mode shapes and {expected} were requested",
            vectors.len()
        )));
    }
    let mut iter = vectors.into_iter();
    let mut shapes = Vec::with_capacity(modes);
    for _ in 0..modes {
        let first = iter.next().expect("checked length");
        let second = iter.next().expect("checked length");
        let scale = first
            .printed_value
            .abs()
            .max(second.printed_value.abs())
            .max(1.0);
        if !first.printed_value.is_finite()
            || !second.printed_value.is_finite()
            || (first.printed_value - second.printed_value).abs() > 1e-3 * scale
        {
            return Err(SolveError::Failed(
                "CalculiX cyclic symmetry mode shapes did not form matching cosine/sine pairs"
                    .into(),
            ));
        }
        shapes.push(first);
    }
    Ok(shapes)
}

fn matching_sector_faces(start: &[Vector], end: &[Vector], cyclic: CyclicSymmetry) -> bool {
    let Some(axis) = unit(cyclic.axis) else {
        return false;
    };
    if start.is_empty() || start.len() != end.len() || cyclic.sectors < 2 {
        return false;
    }
    let angle = std::f64::consts::TAU / f64::from(cyclic.sectors);
    let (sin, cos) = angle.sin_cos();
    let size = start
        .iter()
        .map(|&point| norm(subtract(point, cyclic.origin_m)))
        .fold(0.0, f64::max);
    let tolerance = size * 1e-9;
    let mut remaining = end.to_vec();
    for &point in start {
        let r = subtract(point, cyclic.origin_m);
        let rotated = add(
            cyclic.origin_m,
            add(
                scale(r, cos),
                add(
                    scale(cross(axis, r), sin),
                    scale(axis, dot(axis, r) * (1.0 - cos)),
                ),
            ),
        );
        let Some(index) = remaining
            .iter()
            .position(|&p| norm(subtract(rotated, p)) <= tolerance)
        else {
            return false;
        };
        remaining.swap_remove(index);
    }
    true
}

#[cfg(test)]
mod sector_tests {
    use super::*;

    #[test]
    fn quarter_disc_faces_close_on_the_full_disc_about_an_offset_axis() {
        let sector = CyclicSymmetry {
            axis: [0., 0., 2.],
            origin_m: [1., 2., 0.],
            sectors: 4,
            nodal_diameter: 0,
        };
        let start = [[1.1, 2., 0.], [1.2, 2., 0.], [1.2, 2., 0.01]];
        let end = [[1., 2.2, 0.01], [1., 2.2, 0.], [1., 2.1, 0.]];
        assert!(matching_sector_faces(&start, &end, sector));
        assert!(!matching_sector_faces(
            &start,
            &end,
            CyclicSymmetry {
                sectors: 8,
                ..sector
            }
        ));
        assert!(!matching_sector_faces(
            &start,
            &end,
            CyclicSymmetry {
                origin_m: [0.; 3],
                ..sector
            }
        ));
    }

    #[test]
    fn paired_cyclic_modes_deduplicate_cosine_sine_pairs() {
        let shape = |hz: f64| modes::ModeShape {
            printed_value: hz,
            movement: vec![[1.0, 0.0, 0.0]],
        };
        let paired = select_mode_shapes(
            vec![shape(100.0), shape(100.0), shape(250.0), shape(250.0)],
            2,
            true,
        )
        .unwrap();
        let frequencies: Vec<f64> = paired.iter().map(|s| s.printed_value).collect();
        assert_eq!(frequencies, vec![100.0, 250.0]);
        assert!(select_mode_shapes(vec![shape(100.0), shape(250.0)], 1, true).is_err());
        assert!(select_mode_shapes(vec![shape(100.0), shape(100.0)], 2, true).is_err());
        let unpaired = select_mode_shapes(vec![shape(100.0), shape(250.0)], 2, false).unwrap();
        assert_eq!(
            unpaired.iter().map(|s| s.printed_value).collect::<Vec<_>>(),
            vec![100.0, 250.0]
        );
    }
}

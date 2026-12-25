use super::SolidPatch;
use crate::{
    GeneralCase, SolveError,
    general::{Analysis, ConditionKind, DisplacementTheory, Section, Target},
};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndBlock {
    pub length_m: f64,
    pub width_m: f64,
    pub depth_m: f64,
    pub divisions: usize,
}

impl EndBlock {
    pub fn attachment_deck(&self, case: &GeneralCase) -> Result<String, SolveError> {
        let invalid = || {
            SolveError::InvalidCase("Specify a rectangular beam followed by an elastic solid with matching section, one fixed root and an axial surface force on the tip.".into())
        };
        let [line, block] = case.bodies() else {
            return Err(invalid());
        };
        let Some(Section::Beam { size_m, direction }) = line.section else {
            return Err(invalid());
        };
        let [step] = case.steps() else {
            return Err(invalid());
        };
        if !matches!(
            step.analysis,
            Analysis::Static {
                displacement: DisplacementTheory::Small,
                increments: None,
                dynamic_start_s: None,
            }
        ) || block.section.is_some()
            || size_m != [self.depth_m, self.width_m]
            || direction != [0., 0., 1.]
            || !(1..=120).contains(&self.divisions)
            || [self.length_m, self.width_m, self.depth_m]
                .iter()
                .any(|&v| !v.is_finite() || v <= 0.)
        {
            return Err(invalid());
        }
        if line.regions.len() != 1
            || block.regions.len() != 1
            || !matches!(
                case.interactions(),
                [crate::general::Interaction::Bonded { .. }]
            )
        {
            return Err(invalid());
        }
        let mut held = false;
        let mut load = None;
        for condition in &step.conditions {
            let Target::Region(name) = &condition.target else {
                return Err(invalid());
            };
            match (name.as_str(), condition.kind) {
                (
                    "root",
                    ConditionKind::Fixed {
                        axes: [true, true, true],
                    },
                ) => held = true,
                (
                    "tip",
                    ConditionKind::SurfaceForce {
                        force_n: [x, 0., 0.],
                    },
                ) if x != 0. => load = Some(x),
                (_, ConditionKind::Free) => (),
                _ => return Err(invalid()),
            }
        }
        if !held {
            return Err(invalid());
        }
        let force = load.ok_or_else(invalid)?;
        let n = self.divisions;
        let mut input = String::from("*NODE\n");
        for i in 0..=n {
            writeln!(
                input,
                "{},{:.12e},0.,0.",
                i + 1,
                self.length_m * i as f64 / n as f64
            )
            .unwrap()
        }
        let mut points = Vec::new();
        for i in 0..=n {
            for [y, z] in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
                let p = [
                    self.length_m * (1. + i as f64 / n as f64),
                    y * self.width_m / 2.,
                    z * self.depth_m / 2.,
                ];
                writeln!(
                    input,
                    "{},{:.12e},{:.12e},{:.12e}",
                    n + 2 + points.len(),
                    p[0],
                    p[1],
                    p[2]
                )
                .unwrap();
                points.push(p)
            }
        }
        writeln!(
            input,
            "*NSET,NSET=ALLN,GENERATE\n1,{},1",
            n + 1 + points.len()
        )
        .unwrap();
        input.push_str("*ELEMENT,TYPE=B31,ELSET=LINE\n");
        for i in 1..=n {
            writeln!(input, "{i},{i},{}", i + 1).unwrap()
        }
        input.push_str("*ELEMENT,TYPE=C3D8,ELSET=BLOCK\n");
        for i in 0..n {
            let start = n + 2 + 4 * i;
            writeln!(
                input,
                "{},{},{},{},{},{},{},{},{}",
                n + i + 1,
                start,
                start + 1,
                start + 2,
                start + 3,
                start + 4,
                start + 5,
                start + 6,
                start + 7
            )
            .unwrap();
        }
        for (name, body) in [("A", line), ("B", block)] {
            let mat = case.material_of(body);
            let elastic = mat.elastic.ok_or_else(invalid)?;
            if mat.plastic.is_some() || elastic.poisson_ratio != 0. {
                return Err(invalid());
            }
            writeln!(
                input,
                "*MATERIAL,NAME={name}\n*ELASTIC\n{:.12e},0.",
                elastic.young_modulus_pa
            )
            .unwrap()
        }
        writeln!(input,"*BEAM SECTION,ELSET=LINE,MATERIAL=A,SECTION=RECT\n{},{}\n0.,0.,1.\n*SOLID SECTION,ELSET=BLOCK,MATERIAL=B",self.depth_m,self.width_m).unwrap();
        let patch = SolidPatch {
            reference_m: [self.length_m, 0., 0.],
            nodes_m: [points[0], points[1], points[2]],
        };
        input.push_str(&patch.equations(n, [n + 1, n + 2, n + 3])?);
        let other = SolidPatch {
            nodes_m: [points[3], points[0], points[1]],
            ..patch
        };
        let extra = other.equations(n, [n + 4, n + 1, n + 2])?;
        for line in extra.lines().take(9) {
            writeln!(input, "{line}").unwrap()
        }
        writeln!(input, "*BOUNDARY\n1,1,6\n*STEP\n*STATIC\n*CLOAD").unwrap();
        for node in n + 2 + 4 * n..n + 6 + 4 * n {
            writeln!(input, "{node},1,{:.10e}", force / 4.).unwrap()
        }
        input.push_str("*NODE PRINT,NSET=ALLN\nU,RF\n*EL PRINT,ELSET=BLOCK\nS\n*END STEP\n");
        Ok(input)
    }
}

#[derive(Debug, serde::Serialize)]
pub struct JointSolution {
    pub end_motion_m: f64,
    pub cut_force_n: f64,
    pub slave_sum_n: f64,
    pub mean_axial_stress_pa: f64,
    pub support_force_n: f64,
}

impl EndBlock {
    fn recover(&self, text: &str) -> Result<JointSolution, SolveError> {
        let mut displacement = Vec::new();
        let mut support = None;
        let mut endpoint = None;
        let mut stress = Vec::new();
        let mut cut = Vec::new();
        let mut header = "";
        let n = self.divisions;
        let invalid = || {
            SolveError::Failed("The mixed model did not return a complete end displacement and cut force. Check the connection and the selected output set.".into())
        };
        for row in text.lines() {
            let mut words = row.split_ascii_whitespace();
            let Some(word) = words.next() else { continue };
            if matches!(word, "displacements" | "forces" | "stresses") {
                header = word;
                continue;
            }
            let Ok(id) = word.parse::<usize>() else {
                header = "";
                continue;
            };
            if header == "stresses" {
                words.next();
            }
            let value = words
                .next()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|x| x.is_finite())
                .ok_or_else(invalid)?;
            match header {
                "displacements" if (n + 2 + 4 * n..n + 6 + 4 * n).contains(&id) => {
                    displacement.push(value)
                }
                "forces" if id == 1 => support = Some(value),
                "forces" if id == n + 1 => endpoint = Some(value),
                "forces" if (n + 2..n + 6).contains(&id) => cut.push(value),
                "stresses" if id == n + 1 => stress.push(value),
                _ => (),
            }
        }
        if displacement.len() != 4 || stress.len() != 8 || cut.len() != 4 {
            return Err(invalid());
        }
        Ok(JointSolution {
            end_motion_m: displacement.iter().sum::<f64>() / 4.,
            cut_force_n: endpoint.ok_or_else(invalid)?,
            slave_sum_n: -cut.iter().sum::<f64>(),
            mean_axial_stress_pa: stress.iter().sum::<f64>() / 8.,
            support_force_n: support.ok_or_else(invalid)?,
        })
    }
}

impl crate::Docker {
    pub fn solve_attachment(
        &self,
        block: &EndBlock,
        case: &GeneralCase,
        root: &std::path::Path,
        limits: crate::SolveLimits,
        token: &isogaze_core::graph::CancellationToken,
    ) -> Result<JointSolution, SolveError> {
        let deck = block.attachment_deck(case)?;
        block.recover(&self.run_section_job(deck, root, limits, token)?)
    }
}

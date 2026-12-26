use crate::{SolveError, geometry::*};

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct PathPoint {
    pub shortening_m: f64,
    pub reaction_n: f64,
}

#[derive(Debug, serde::Serialize)]
pub struct Collapse {
    pub peak: PathPoint,
    pub bracket_n: [f64; 2],
}

pub fn imperfect_nodes(
    nodes: &[Vector],
    mode: &[Vector],
    amplitude_m: f64,
) -> Result<Vec<Vector>, SolveError> {
    let invalid = || {
        SolveError::InvalidCase("Select a finite non-rigid buckling shape on this mesh and specify its signed peak amplitude in metres.".into())
    };
    if nodes.len() != mode.len()
        || nodes.len() < 2
        || !amplitude_m.is_finite()
        || amplitude_m == 0.
        || nodes.iter().chain(mode).flatten().any(|x| !x.is_finite())
    {
        return Err(invalid());
    }
    let largest = mode.iter().copied().map(norm).fold(0., f64::max);
    if largest == 0. || !largest.is_finite() || mode.iter().all(|&v| v == mode[0]) {
        return Err(invalid());
    }
    nodes
        .iter()
        .zip(mode)
        .map(|(&p, &v)| {
            let shifted = add(p, scale(v, amplitude_m / largest));
            if shifted.iter().all(|x| x.is_finite()) {
                Ok(shifted)
            } else {
                Err(invalid())
            }
        })
        .collect()
}

pub fn collapse_peak(path: &[PathPoint]) -> Result<Collapse, SolveError> {
    if path.len() < 4
        || path.iter().any(|p| {
            !p.shortening_m.is_finite()
                || !p.reaction_n.is_finite()
                || p.shortening_m < 0.
                || p.reaction_n < 0.
        })
        || path
            .windows(2)
            .any(|p| p[1].shortening_m <= p[0].shortening_m)
        || path[0].reaction_n != 0.
    {
        return Err(SolveError::InvalidCase("Start with the unloaded shape and record increasing shortening and positive compressive reactions in newtons.".into()));
    }
    let index=path.windows(3).position(|p|p[1].reaction_n>p[0].reaction_n && p[2].reaction_n<p[1].reaction_n).ok_or_else(||SolveError::Unsupported("A linear eigenvalue alone cannot establish thin-shell collapse. Apply a measured imperfection and continue displacement control beyond the first load peak.".into()))?+1;
    let peak = path[index];
    let bracket_n = [path[index - 1].reaction_n, path[index + 1].reaction_n];
    Ok(Collapse { peak, bracket_n })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_sign_and_unbracketed_load() {
        let shape = imperfect_nodes(
            &[[0.; 3], [1., 0., 0.], [2., 0., 0.]],
            &[[0.; 3], [0., 2., 0.], [0.; 3]],
            -0.001,
        )
        .unwrap();
        assert_eq!(shape[1], [1., -0.001, 0.]);
        let path = [0., 10., 19., 20., 18., 22.].map(|r| PathPoint {
            shortening_m: 0.,
            reaction_n: r,
        });
        let mut history = path;
        for (i, step) in history.iter_mut().enumerate() {
            step.shortening_m = i as f64 * 0.0001
        }
        assert!(collapse_peak(&history[..4]).is_err());
        assert_eq!(collapse_peak(&history).unwrap().peak.reaction_n, 20.);
        assert!(collapse_peak(&path).is_err());
    }
}

#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TwoBarArch {
    pub half_span_m: f64,
    pub rise_m: f64,
    pub imperfection_m: f64,
    pub increments: usize,
}

impl TwoBarArch {
    pub fn path(
        &self,
        case: &crate::GeneralCase,
        engine: &crate::Docker,
        limits: crate::SolveLimits,
        token: &isogaze_core::graph::CancellationToken,
    ) -> Result<Vec<PathPoint>, SolveError> {
        use crate::general::{Analysis, ConditionKind, DisplacementTheory, Section, Target};
        let invalid = || {
            SolveError::InvalidCase("Use two equal truss members with both feet fixed and a downward displacement at the crown. Specify a nonzero symmetric imperfection smaller than the rise and 8 to 500 increments.".into())
        };
        let [body] = case.bodies() else {
            return Err(invalid());
        };
        let Some(Section::Truss { area_m2 }) = body.section else {
            return Err(invalid());
        };
        let [step] = case.steps() else {
            return Err(invalid());
        };
        if !matches!(
            step.analysis,
            Analysis::Static {
                displacement: DisplacementTheory::Large,
                dynamic_start_s: None,
                ..
            }
        ) || !(8..=500).contains(&self.increments)
            || !self.half_span_m.is_finite()
            || !self.rise_m.is_finite()
            || self.half_span_m <= 0.
            || self.rise_m <= self.imperfection_m.abs()
            || self.rise_m > 0.25 * self.half_span_m
        {
            return Err(invalid());
        }
        let mut fixed = false;
        let mut travel = None;
        for condition in &step.conditions {
            let Target::Region(region) = &condition.target else {
                return Err(invalid());
            };
            match (region.as_str(), condition.kind) {
                (
                    "feet",
                    ConditionKind::Fixed {
                        axes: [true, true, true],
                    },
                ) => fixed = true,
                (
                    "crown",
                    ConditionKind::Displacement {
                        displacement_m: [Some(0.), Some(0.), Some(d)],
                    },
                ) if d < 0. => travel = Some(-d),
                _ => return Err(invalid()),
            }
        }
        let shortening = travel.ok_or_else(invalid)?;
        let elastic = case.material_of(body).elastic.ok_or_else(invalid)?;
        if !fixed || case.has_plastic_material() || shortening > self.rise_m + self.imperfection_m {
            return Err(invalid());
        }
        let height = imperfect_nodes(
            &[
                [-self.half_span_m, 0., 0.],
                [0., 0., self.rise_m],
                [self.half_span_m, 0., 0.],
            ],
            &[[0.; 3], [0., 0., 1.], [0.; 3]],
            self.imperfection_m,
        )?[1][2];
        let increment = 1. / self.increments as f64;
        let deck = format!(
            "*NODE\n1,{},0.,0.\n2,0.,0.,{height}\n3,{},0.,0.\n*NSET,NSET=TIP\n2\n*ELEMENT,TYPE=T3D2,ELSET=BAR\n1,1,2\n2,2,3\n*MATERIAL,NAME=MAT\n*ELASTIC\n{},{}\n*SOLID SECTION,ELSET=BAR,MATERIAL=MAT\n{area_m2}\n*BOUNDARY\n1,1,3\n3,1,3\n2,1,2\n*STEP,NLGEOM,INC={}\n*STATIC,DIRECT\n{increment:.12e},1.\n*BOUNDARY\n2,3,3,-{shortening:.12e}\n*NODE PRINT,NSET=TIP,FREQUENCY=1\nU,RF\n*END STEP\n",
            -self.half_span_m,
            self.half_span_m,
            elastic.young_modulus_pa,
            elastic.poisson_ratio,
            self.increments + 3
        );
        let report = engine.run_section_job(deck, &std::env::temp_dir(), limits, token)?;
        let mut path = vec![PathPoint {
            shortening_m: 0.,
            reaction_n: 0.,
        }];
        let mut current = None;
        let mut section = "";
        for row in report.lines() {
            let mut words = row.split_ascii_whitespace();
            let Some(first) = words.next() else { continue };
            if matches!(first, "displacements" | "forces") {
                section = first;
                continue;
            }
            if first != "2" {
                continue;
            }
            let value = words
                .nth(2)
                .and_then(|x| x.parse::<f64>().ok())
                .filter(|x| x.is_finite())
                .ok_or_else(invalid)?;
            match section {
                "displacements" => current = Some(-value),
                "forces" => path.push(PathPoint {
                    shortening_m: current.take().ok_or_else(invalid)?,
                    reaction_n: -value,
                }),
                _ => return Err(invalid()),
            }
        }
        if path.len() != self.increments + 1 {
            return Err(SolveError::Failed("The nonlinear run stopped before the requested number of increments. Inspect the last equilibrated shape.".into()));
        }
        collapse_peak(&path)?;
        Ok(path)
    }
}

mod joint;
pub use joint::{EndBlock, JointSolution};
mod solid_patch;
pub use solid_patch::{SolidPatchCheck, solid_patch_check};
mod connection;
pub use connection::SolidPatch;
mod collapse;
pub use collapse::{Collapse, PathPoint, TwoBarArch, collapse_peak, imperfect_nodes};
mod transfer;
pub use transfer::{CondensedPart, CutTransfer, CutTriangle, transfer_cut};
mod laminate;
use crate::{
    GeneralCase, ReducedMesh, SolveError,
    calculix::write_set,
    general::{Analysis, ConditionKind, DisplacementTheory, Section, Target},
    geometry::*,
};
pub use laminate::{LaminateResponse, Ply, PlyPoint, laminate_response};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

type Point = [f64; 3];
type Regions = BTreeMap<String, Vec<usize>>;

impl ReducedMesh {
    pub(crate) fn nodes(&self) -> &[Point] {
        match self {
            Self::Sheet { points_m, .. }
            | Self::Shell { points_m, .. }
            | Self::Beam { points_m, .. } => points_m,
        }
    }

    pub fn require_solver(&self) -> Result<(), SolveError> {
        let nodes = self.nodes();
        let invalid = || {
            SolveError::InvalidMesh("Use a nonempty reduced mesh with finite coordinates, positive dimensions and distinct, connected nodes per cell.".into())
        };
        if nodes.is_empty()
            || nodes.len() > crate::mesh_budget::ENTRIES as usize
            || nodes.iter().flatten().any(|x| !x.is_finite())
        {
            return Err(invalid());
        }
        let cells = match self {
            Self::Sheet { triangles, .. } => triangles.len(),
            Self::Shell { quads, .. } => quads.len(),
            Self::Beam { segments, .. } => segments.len(),
        };
        if cells > crate::mesh_budget::ENTRIES as usize / 8 {
            return Err(invalid());
        }
        let mut used = vec![false; nodes.len()];
        let mut visit = |cell: &[usize]| {
            for (i, &id) in cell.iter().enumerate() {
                if id >= nodes.len() || cell[..i].contains(&id) {
                    return Err(invalid());
                }
                used[id] = true;
            }
            let edge = subtract(nodes[cell[1]], nodes[cell[0]]);
            if unit(edge).is_none() {
                return Err(invalid());
            }
            for pair in cell[1..].windows(2) {
                if unit(cross(
                    subtract(nodes[pair[0]], nodes[cell[0]]),
                    subtract(nodes[pair[1]], nodes[cell[0]]),
                ))
                .is_none()
                {
                    return Err(invalid());
                }
            }
            Ok(())
        };
        let positive = |v: f64| v.is_finite() && v > 0.;
        let valid = match self {
            Self::Sheet {
                triangles,
                thickness_m,
                ..
            } => {
                for cell in triangles {
                    visit(cell)?
                }
                positive(*thickness_m)
            }
            Self::Shell {
                quads, thickness_m, ..
            } => {
                for cell in quads {
                    visit(cell)?
                }
                positive(*thickness_m)
            }
            Self::Beam {
                segments,
                section_m,
                ..
            } => {
                for cell in segments {
                    visit(cell)?
                }
                section_m.iter().copied().all(positive)
            }
        };
        if !valid || used.contains(&false) {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn static_deck(&self, case: &GeneralCase, regions: &Regions) -> Result<String, SolveError> {
        self.weighted_deck(case, regions, None)
    }

    pub(crate) fn weighted_deck(
        &self,
        case: &GeneralCase,
        regions: &Regions,
        distribution: Option<&[f64]>,
    ) -> Result<String, SolveError> {
        self.require_solver()?;
        let ([body], [step]) = (case.bodies(), case.steps()) else {
            return Err(SolveError::Unsupported(
                "Use one body and one step for a reduced mesh.".into(),
            ));
        };
        let material = case.material_of(body);
        if !matches!(
            step.analysis,
            Analysis::Static {
                displacement: DisplacementTheory::Small,
                increments: None,
                dynamic_start_s: None,
            }
        ) || material.plastic.is_some()
            || !case.interactions().is_empty()
        {
            return Err(SolveError::Unsupported(
                "Use a single small-displacement elastic static step.".into(),
            ));
        }
        let elastic = material
            .elastic
            .ok_or_else(|| SolveError::InvalidCase("Supply elastic properties.".into()))?;
        let nodes = self.nodes();
        let layered = !body.plies.is_empty();
        if layered && !matches!(self, Self::Shell { .. }) {
            return Err(SolveError::Unsupported(
                "Select a quadrilateral surface for the ply stack.".into(),
            ));
        }
        let mut deck = String::from("*NODE,NSET=ALLN\n");
        for (i, [x, y, z]) in nodes.iter().enumerate() {
            writeln!(deck, "{},{x:.10e},{y:.10e},{z:.10e}", i + 1).unwrap()
        }
        let mut quadratic = Vec::new();
        let mut mids = BTreeMap::new();
        if let Self::Shell { quads, .. } = self
            && layered
        {
            for &[a, b, c, d] in quads {
                let mut expanded = vec![a, b, c, d];
                for [i, j] in [[a, b], [b, c], [c, d], [d, a]] {
                    let next = nodes.len() + mids.len();
                    let id = *mids.entry((i.min(j), i.max(j))).or_insert_with(|| {
                        let id = next;
                        let [x, y, z] = midpoint(nodes[i], nodes[j]);
                        writeln!(deck, "{},{x:.10e},{y:.10e},{z:.10e}", id + 1).unwrap();
                        id
                    });
                    expanded.push(id);
                }
                quadratic.push(expanded)
            }
        }

        let mut elements = |kind: &str, cells: &[&[usize]]| {
            writeln!(deck, "*ELEMENT,TYPE={kind},ELSET=PART").unwrap();
            for (i, cell) in cells.iter().enumerate() {
                write!(deck, "{}", i + 1).unwrap();
                for id in *cell {
                    write!(deck, ",{}", id + 1).unwrap()
                }
                deck.push('\n');
            }
        };
        let header = "ELSET=PART,MATERIAL=MAT";
        let rotational = matches!(
            body.section,
            Some(Section::Shell { .. } | Section::Beam { .. })
        );
        let section = match body.section {
            Some(Section::Shell {
                thickness_m,
                offset,
            }) if layered => laminate::composite_section(&body.plies, thickness_m, offset)?,
            Some(Section::Shell {
                thickness_m,
                offset,
            }) => format!("*SHELL SECTION,{header},OFFSET={offset}\n{thickness_m:.10e}"),
            Some(Section::Membrane { thickness_m }) => {
                format!("*MEMBRANE SECTION,{header}\n{thickness_m:.10e}")
            }
            Some(Section::Beam {
                size_m: [a, b],
                direction: [x, y, z],
            }) => format!(
                "*BEAM SECTION,{header},SECTION=RECT\n{a:.10e},{b:.10e}\n{x:.10e},{y:.10e},{z:.10e}"
            ),
            Some(Section::Truss { area_m2 }) => format!("*SOLID SECTION,{header}\n{area_m2:.10e}"),
            None => {
                return Err(SolveError::InvalidCase(
                    "Choose a section for the reduced body.".into(),
                ));
            }
        };
        let mismatch = || {
            SolveError::InvalidCase("Match the section type and dimensions to the CAD reduction and choose a beam direction transverse to its line.".into())
        };
        match (self, body.section) {
            (
                Self::Beam {
                    segments,
                    section_m,
                    ..
                },
                Some(Section::Beam { size_m, direction }),
            ) if *section_m == size_m => {
                for &[i, j] in segments {
                    if norm(cross(
                        unit(subtract(nodes[j], nodes[i])).ok_or_else(mismatch)?,
                        unit(direction).ok_or_else(mismatch)?,
                    )) < 1e-8
                    {
                        return Err(mismatch());
                    }
                }
                elements(
                    "B31",
                    &segments.iter().map(|x| x.as_slice()).collect::<Vec<_>>(),
                )
            }
            (Self::Beam { segments, .. }, Some(Section::Truss { .. })) => elements(
                "T3D2",
                &segments.iter().map(|x| x.as_slice()).collect::<Vec<_>>(),
            ),
            (
                Self::Sheet {
                    triangles,
                    thickness_m,
                    ..
                },
                Some(Section::Shell { thickness_m: t, .. } | Section::Membrane { thickness_m: t }),
            ) if (t - *thickness_m).abs() <= 1e-9 * t => elements(
                if rotational { "S3" } else { "M3D3" },
                &triangles.iter().map(|x| x.as_slice()).collect::<Vec<_>>(),
            ),
            (
                Self::Shell {
                    quads, thickness_m, ..
                },
                Some(Section::Shell { thickness_m: t, .. } | Section::Membrane { thickness_m: t }),
            ) if (t - *thickness_m).abs() <= 1e-9 * t => elements(
                if layered {
                    "S8R"
                } else if rotational {
                    "S4"
                } else {
                    "M3D4"
                },
                &if layered {
                    quadratic.iter().map(|x| x.as_slice()).collect::<Vec<_>>()
                } else {
                    quads.iter().map(|x| x.as_slice()).collect::<Vec<_>>()
                },
            ),
            _ => return Err(mismatch()),
        }
        writeln!(
            deck,
            "*MATERIAL,NAME=MAT\n*ELASTIC\n{:.10e},{:.10e}\n{section}",
            elastic.young_modulus_pa, elastic.poisson_ratio
        )
        .unwrap();
        let mut boundary = String::new();
        let mut loads = String::new();
        for (i, condition) in step.conditions.iter().enumerate() {
            let Target::Region(name) = &condition.target else {
                return Err(SolveError::Unsupported(
                    "Select a face, edge or point for each load or support.".into(),
                ));
            };
            let ids = regions
                .get(name.as_str())
                .ok_or_else(|| SolveError::InvalidMesh(format!("Select mesh nodes for {name}.")))?;
            if ids.is_empty()
                || ids.iter().any(|&id| id >= nodes.len())
                || ids.iter().collect::<BTreeSet<_>>().len() != ids.len()
            {
                return Err(SolveError::InvalidMesh(format!(
                    "Use distinct existing nodes for {name}."
                )));
            }
            let mut selected = ids.clone();
            let first_mid = selected.len();
            if layered
                && (distribution.is_none()
                    || (matches!(condition.kind, ConditionKind::SurfaceForce { .. })
                        && distribution.is_some_and(|w| w.len() > ids.len()))
                    || matches!(
                        condition.kind,
                        ConditionKind::Fixed { .. } | ConditionKind::Displacement { .. }
                    ))
            {
                let corners = ids.iter().copied().collect::<BTreeSet<_>>();
                selected.extend(mids.iter().filter_map(|(&(a, b), &mid)| {
                    (corners.contains(&a) && corners.contains(&b)).then_some(mid)
                }));
            }
            selected[first_mid..].sort_unstable();
            let corner_count = ids.len();
            let ids = &selected;
            write_set(&mut deck, &format!("*NSET,NSET=R{i}"), ids);
            match condition.kind {
                ConditionKind::Fixed { axes } => {
                    for (axis, fixed) in axes.into_iter().enumerate() {
                        if fixed {
                            writeln!(boundary, "R{i},{0},{0}", axis + 1).unwrap()
                        }
                    }
                    if rotational && axes == [true; 3] {
                        writeln!(boundary, "R{i},4,6").unwrap()
                    }
                }
                ConditionKind::Moment { vector_n_m } if rotational => {
                    for (axis, moment) in vector_n_m.into_iter().enumerate() {
                        if moment != 0. {
                            writeln!(
                                loads,
                                "R{i},{},{:.10e}",
                                axis + 4,
                                moment / ids.len() as f64
                            )
                            .unwrap()
                        }
                    }
                }
                ConditionKind::Displacement { displacement_m } => {
                    for (axis, value) in displacement_m.into_iter().enumerate() {
                        if let Some(value) = value {
                            writeln!(boundary, "R{i},{0},{0},{value:.10e}", axis + 1).unwrap()
                        }
                    }
                }
                ConditionKind::SurfaceForce { force_n } => {
                    for (axis, f) in force_n.into_iter().enumerate() {
                        if f != 0. {
                            if layered && distribution.is_none() && ids.len() > corner_count {
                                let corners =
                                    ids[..corner_count].iter().copied().collect::<BTreeSet<_>>();
                                let mut edge_weights = BTreeMap::<usize, f64>::new();
                                let mut total_length = 0.;
                                for (&(a, b), &mid) in &mids {
                                    if corners.contains(&a) && corners.contains(&b) {
                                        let length = norm(subtract(nodes[b], nodes[a]));
                                        *edge_weights.entry(a).or_default() += length / 6.;
                                        *edge_weights.entry(b).or_default() += length / 6.;
                                        *edge_weights.entry(mid).or_default() += 4. * length / 6.;
                                        total_length += length;
                                    }
                                }
                                for &id in ids {
                                    let weight =
                                        edge_weights.get(&id).copied().unwrap_or(0.) / total_length;
                                    if weight > 0. {
                                        writeln!(
                                            loads,
                                            "{},{},{:.10e}",
                                            id + 1,
                                            axis + 1,
                                            f * weight
                                        )
                                        .unwrap()
                                    }
                                }
                            } else if let Some(weights) = distribution {
                                if ids.len() != weights.len()
                                    || weights.iter().any(|&v| !v.is_finite() || v < 0.)
                                    || (weights.iter().sum::<f64>() - 1.).abs() > 1e-9
                                {
                                    return Err(SolveError::InvalidCase(
                                        "Use a normalized nonnegative load distribution.".into(),
                                    ));
                                }
                                for (&id, &weight) in ids.iter().zip(weights) {
                                    if weight > 0. {
                                        writeln!(
                                            loads,
                                            "{},{},{:.10e}",
                                            id + 1,
                                            axis + 1,
                                            f * weight
                                        )
                                        .unwrap()
                                    }
                                }
                            } else {
                                writeln!(loads, "R{i},{},{:.10e}", axis + 1, f / ids.len() as f64)
                                    .unwrap()
                            }
                        }
                    }
                }
                ConditionKind::Free => (),
                _ => {
                    return Err(SolveError::Unsupported(
                        "Use fixed axes, free regions and total nodal forces on this mesh.".into(),
                    ));
                }
            }
        }
        if boundary.is_empty() || loads.is_empty() {
            return Err(SolveError::InvalidCase(
                "Select a support and apply a force.".into(),
            ));
        }
        writeln!(deck,"*BOUNDARY\n{boundary}*STEP\n*STATIC\n*CLOAD\n{loads}*NODE PRINT,NSET=ALLN\nU,RF\n*EL PRINT,ELSET=PART\nS\n*END STEP").unwrap();
        Ok(deck)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expanded_integration_points_stay_with_their_parent() {
        let dat = " displacements (vx,vy,vz) for set ALLN
 1 0 0 0
 2 0 0 -1e-3
 forces (fx,fy,fz) for set ALLN
 1 0 0 10
 2 0 0 -10
 stresses (elem, integ.pnt.,sxx,syy,szz,sxy,sxz,syz)
 1 1 -20 0 0 0 0 0
 1 5 20 0 0 0 0 0";
        let result = SectionSolution::read(dat, 2, 1).unwrap();
        assert_eq!(result.integration_stress_pa[&(0, 5)][0], 20.);
        assert!(SectionSolution::read(dat, 2, 2).is_err());
    }

    #[test]
    fn reduced_section_decks() {
        let mesh = ReducedMesh::Shell {
            points_m: vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
            quads: vec![[0, 1, 2, 3]],
            thickness_m: 0.01,
        };
        let regions = BTreeMap::from([("root".into(), vec![0, 3]), ("tip".into(), vec![1, 2])]);
        let input=br#"{
          "version":3,"intent":"Check the reduced shell",
          "materials":[{"name":"steel","elastic":{"young_modulus_pa":210000000000,"poisson_ratio":0.3}}],
          "bodies":[{"name":"plate","regions":["skin"],"material":"steel","section":{"kind":"shell","thickness_m":0.01,"offset":0.25}}],
          "steps":[{"name":"load","analysis":"static","displacement":"small","conditions":[
              {"region":"root","condition":"fixed","axes":["x","y","z"]},
              {"region":"tip","condition":"surface_force","force_n":[0,0,-100]}]}],
          "outputs":[{"name":"tip_motion","quantity":"displacement","region":"tip","statistic":"mean","component":"z","relative_accuracy":0.02}]
        }"#;
        let case = GeneralCase::parse(input).unwrap();
        let deck = mesh.static_deck(&case, &regions).unwrap();
        assert!(deck.contains("TYPE=S4,ELSET=PART\n1,1,2,3,4"));
        assert!(deck.contains("OFFSET=0.25"));
        assert!(deck.contains("R0,4,6"));
        assert!(deck.contains("R1,3,-5.0000000000e1"));
        if std::env::var_os("ISOGAZE_TEST_SECTIONS").is_some() {
            let root = tempfile::tempdir().unwrap();
            let result = crate::Docker::local()
                .unwrap()
                .solve_reduced(
                    &mesh,
                    &case,
                    &regions,
                    root.path(),
                    crate::SolveLimits::default(),
                    &Default::default(),
                )
                .unwrap();
            assert!(result.translations_m[1][2] < 0.);
        }
        let wrong = String::from_utf8(input.to_vec())
            .unwrap()
            .replace("0.01", "0.02");
        let wrong = GeneralCase::parse(wrong.as_bytes()).unwrap();
        assert!(mesh.static_deck(&wrong, &regions).is_err());
    }

    #[test]
    fn layered_edge_loads_use_simpson_weights_and_partial_distributions_include_midsides() {
        let input = br#"{
          "version":3,"intent":"Check layered S8R edge weighting",
          "materials":[{"name":"steel","elastic":{"young_modulus_pa":210000000000,"poisson_ratio":0.0}}],
          "bodies":[{"name":"plate","regions":["skin"],"material":"steel",
            "section":{"kind":"shell","thickness_m":0.01,"offset":0.0},
            "plies":[{
              "thickness_m":0.01,"angle_deg":0,"e1_pa":100000000000,"e2_pa":10000000000,
              "g12_pa":5000000000,"nu12":0,"xt_pa":1000000000,"xc_pa":500000000,
              "yt_pa":50000000,"yc_pa":100000000,"shear_pa":60000000,"interaction":-0.5
            }]}],
          "steps":[{"name":"load","analysis":"static","displacement":"small","conditions":[
              {"region":"root","condition":"fixed","axes":["x","y","z"]},
              {"region":"tip","condition":"surface_force","force_n":[240,0,0]}]}],
          "outputs":[{"name":"tip_motion","quantity":"displacement","region":"tip","statistic":"mean","component":"x","relative_accuracy":0.02}]
        }"#;
        let case = GeneralCase::parse(input).unwrap();
        let mesh = ReducedMesh::Shell {
            points_m: vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [1., 1., 0.],
                [0., 1., 0.],
                [1., 4., 0.],
                [0., 4., 0.],
            ],
            quads: vec![[0, 1, 2, 3], [3, 2, 4, 5]],
            thickness_m: 0.01,
        };
        let regions = BTreeMap::from([
            ("root".into(), vec![0, 3, 5]),
            ("tip".into(), vec![1, 2, 4]),
        ]);
        let deck = mesh.static_deck(&case, &regions).unwrap();
        let cloads: BTreeMap<usize, f64> = deck
            .split("*CLOAD\n")
            .nth(1)
            .unwrap()
            .lines()
            .take_while(|line| !line.starts_with('*'))
            .map(|line| {
                let mut cols = line.split(',');
                let node = cols.next().unwrap().parse::<usize>().unwrap();
                let _dof = cols.next().unwrap();
                let val = cols.next().unwrap().parse::<f64>().unwrap();
                (node, val)
            })
            .collect();
        assert_eq!(cloads.len(), 5);
        assert!((cloads[&2] - 10.).abs() < 1e-9);
        assert!((cloads[&3] - 40.).abs() < 1e-9);
        assert!((cloads[&5] - 30.).abs() < 1e-9);
        assert!((cloads[&8] - 40.).abs() < 1e-9);
        assert!((cloads[&11] - 120.).abs() < 1e-9);

        let partial = BTreeMap::from([("root".into(), vec![0, 3, 5]), ("tip".into(), vec![1, 2])]);
        let weighted = mesh
            .weighted_deck(&case, &partial, Some(&[0.2, 0.2, 0.6]))
            .unwrap();
        let partial_cloads: BTreeMap<usize, f64> = weighted
            .split("*CLOAD\n")
            .nth(1)
            .unwrap()
            .lines()
            .take_while(|line| !line.starts_with('*'))
            .map(|line| {
                let mut cols = line.split(',');
                let node = cols.next().unwrap().parse::<usize>().unwrap();
                let _dof = cols.next().unwrap();
                let val = cols.next().unwrap().parse::<f64>().unwrap();
                (node, val)
            })
            .collect();
        assert_eq!(partial_cloads.len(), 3);
        assert!((partial_cloads[&2] - 48.).abs() < 1e-9);
        assert!((partial_cloads[&3] - 48.).abs() < 1e-9);
        assert!((partial_cloads[&8] - 144.).abs() < 1e-9);
    }
}

#[derive(Debug)]
pub struct SectionSolution {
    pub translations_m: Vec<[f64; 3]>,
    pub forces_n: Vec<[f64; 3]>,
    pub integration_stress_pa: BTreeMap<(usize, usize), [f64; 6]>,
}

impl SectionSolution {
    fn read(data: &str, count: usize, cells: usize) -> Result<Self, SolveError> {
        let bad = || {
            SolveError::Failed("CalculiX returned incomplete reduced nodal or integration point data. Inspect the supports and the expanded section.".into())
        };
        let mut translations_m = vec![[f64::NAN; 3]; count];
        let mut forces_n = translations_m.clone();
        let mut integration_stress_pa = BTreeMap::new();
        let mut block = "";
        for line in data.lines() {
            let mut words = line.split_ascii_whitespace();
            let Some(first) = words.next() else { continue };
            if matches!(first, "displacements" | "forces" | "stresses") {
                block = first;
                continue;
            }
            let Ok(id) = first.parse::<usize>() else {
                block = "";
                continue;
            };
            let index = id.checked_sub(1).ok_or_else(bad)?;
            let mut next = || {
                words
                    .next()
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|x| x.is_finite())
                    .ok_or_else(bad)
            };
            match block {
                "displacements" | "forces" => {
                    let values = if block == "forces" {
                        &mut forces_n
                    } else {
                        &mut translations_m
                    };
                    let entry = values.get_mut(index).ok_or_else(bad)?;
                    if entry[0].is_finite() {
                        return Err(bad());
                    }
                    *entry = [next()?, next()?, next()?];
                }
                "stresses" => {
                    let point = words
                        .next()
                        .and_then(|s| s.parse::<usize>().ok())
                        .ok_or_else(bad)?;
                    let mut tensor = [0.; 6];
                    for component in &mut tensor {
                        *component = words
                            .next()
                            .and_then(|s| s.parse::<f64>().ok())
                            .filter(|x| x.is_finite())
                            .ok_or_else(bad)?;
                    }
                    if index >= cells
                        || point == 0
                        || integration_stress_pa
                            .insert((index, point), tensor)
                            .is_some()
                    {
                        return Err(bad());
                    }
                }
                _ => (),
            }
        }
        if translations_m
            .iter()
            .chain(&forces_n)
            .flatten()
            .any(|x| !x.is_finite())
            || (0..cells).any(|i| {
                integration_stress_pa
                    .range((i, 0)..=(i, usize::MAX))
                    .next()
                    .is_none()
            })
        {
            return Err(bad());
        }
        Ok(Self {
            translations_m,
            forces_n,
            integration_stress_pa,
        })
    }
}

impl crate::Docker {
    pub fn solve_reduced(
        &self,
        mesh: &ReducedMesh,
        case: &GeneralCase,
        regions: &Regions,
        root: &std::path::Path,
        limits: crate::SolveLimits,
        token: &isogaze_core::graph::CancellationToken,
    ) -> Result<SectionSolution, SolveError> {
        let deck = mesh.static_deck(case, regions)?;
        self.solve_section_input(mesh, deck, root, limits, token)
    }

    pub(crate) fn solve_section_input(
        &self,
        mesh: &ReducedMesh,
        deck: String,
        root: &std::path::Path,
        limits: crate::SolveLimits,
        token: &isogaze_core::graph::CancellationToken,
    ) -> Result<SectionSolution, SolveError> {
        let count = deck
            .lines()
            .skip(1)
            .take_while(|line| !line.starts_with('*'))
            .count();
        let data = self.run_section_job(deck, root, limits, token)?;
        let cells = match mesh {
            ReducedMesh::Shell { quads, .. } => quads.len(),
            ReducedMesh::Sheet { triangles, .. } => triangles.len(),
            ReducedMesh::Beam { segments, .. } => segments.len(),
        };
        SectionSolution::read(&data, count, cells)
    }

    pub(crate) fn run_section_job(
        &self,
        deck: String,
        root: &std::path::Path,
        limits: crate::SolveLimits,
        token: &isogaze_core::graph::CancellationToken,
    ) -> Result<String, SolveError> {
        use crate::{
            Solver, calculix,
            docker::{ContainerJob, Staging, platform},
            gmsh::read_bounded,
        };
        let started = std::time::Instant::now();
        limits.validate_host(root)?;

        let solver = Solver::Calculix;
        self.discover(solver, token)?;
        let staging = Staging::new(root, "isogaze-solve-")?;
        std::fs::write(staging.input().join("beam.inp"), deck)?;
        let run = self.run_container(
            &ContainerJob {
                image: solver.image(),
                version: solver.version(),
                platform: platform(solver),
                script: calculix::SCRIPT,
                staging: &staging,
                runtime: None,
                packages: None,
                started,
                limits,
            },
            token,
            |_| None::<()>,
            |()| {},
        )?;
        if run.exit_code != 0 {
            return Err(run.failure(limits));
        }
        if !run.log.contains("Job finished") || run.log.contains("*ERROR") {
            return Err(SolveError::Failed("CalculiX could not finish the reduced solve. Check the section, supports and material.".into()));
        }
        let bytes = read_bounded(
            &staging.work().join("beam.dat"),
            limits.disk_bytes.get().min(128 * 1024 * 1024),
        )?;
        let data = std::str::from_utf8(&bytes)
            .map_err(|_| SolveError::Failed("Invalid CalculiX text output.".into()))?;
        Ok(data.to_owned())
    }
}

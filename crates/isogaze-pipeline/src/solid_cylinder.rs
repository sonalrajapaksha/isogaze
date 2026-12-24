use crate::{
    CaseError, RegionName,
    built_mesh::{HEXAHEDRON_LATTICE, HexahedronOrder, Layer},
    faces::SurfaceMeasure,
    geometry::Vector,
    solid::Elements,
    solid_mesh::{SolidMesh, SolidSurface, side_nodes},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    f64::consts::{FRAC_1_SQRT_2, FRAC_PI_4},
};

const CORE_HALF_WIDTH: f64 = 0.45;
const CORE_BULGE: f64 = 0.14;

fn centred(step: usize, steps: usize) -> f64 {
    let step = u32::try_from(step).expect("a bounded number of steps");
    let steps = u32::try_from(steps).expect("a bounded number of steps");
    (2. * f64::from(step) - f64::from(steps)) / f64::from(steps)
}

fn core_position(u: f64, v: f64) -> [f64; 2] {
    [
        CORE_HALF_WIDTH * u * (1. + CORE_BULGE * (1. - v * v)),
        CORE_HALF_WIDTH * v * (1. + CORE_BULGE * (1. - u * u)),
    ]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolidCylinder {
    pub radius_m: f64,
    pub length_m: f64,
    pub core_divisions: u32,
    pub rim_divisions: u32,
    pub layers: Vec<Layer>,
    pub element: HexahedronOrder,
    pub faces: BTreeMap<CylinderFace, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CylinderFace {
    Side,
    Bottom,
    Top,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Core,
    Rim { quarter_turns: usize },
}

impl Part {
    const ALL: [Self; 5] = [
        Self::Core,
        Self::Rim { quarter_turns: 0 },
        Self::Rim { quarter_turns: 1 },
        Self::Rim { quarter_turns: 2 },
        Self::Rim { quarter_turns: 3 },
    ];

    fn position(self, [i, outward]: [usize; 2], [j, width]: [usize; 2]) -> [f64; 2] {
        let across = centred(j, width);
        match self {
            Self::Core => core_position(centred(i, outward), across),
            Self::Rim { quarter_turns } => {
                let [cosine, sine] = if across.abs() == 1. {
                    [FRAC_1_SQRT_2, across * FRAC_1_SQRT_2]
                } else {
                    let angle = FRAC_PI_4 * across;
                    [angle.cos(), angle.sin()]
                };
                let start = core_position(1., across);
                let a = i as f64 / outward as f64;
                let point = [
                    start[0] + a * (cosine - start[0]),
                    start[1] + a * (sine - start[1]),
                ];
                (0..quarter_turns).fold(point, |[x, y], _| [-y, x])
            }
        }
    }
}

impl SolidCylinder {
    pub(crate) fn node_bound(&self) -> u64 {
        let axial = self
            .layers
            .iter()
            .fold(0, |sum: u64, layer| sum + u64::from(layer.divisions));
        let core = u64::from(self.core_divisions);
        let section = core.saturating_mul(core).saturating_add(
            core.saturating_mul(4)
                .saturating_mul(self.rim_divisions.into()),
        );
        section.saturating_mul(axial).saturating_mul(8)
    }

    pub(crate) fn has_divisions(&self) -> bool {
        self.core_divisions > 0
            && self.rim_divisions > 0
            && !self.layers.is_empty()
            && self.layers.iter().all(|layer| layer.divisions > 0)
    }

    pub(crate) fn solid(&self, sha256: String) -> Result<SolidMesh, CaseError> {
        let is_quadratic = self.element == HexahedronOrder::Hexahedron20;
        let layer_of: Vec<usize> = self
            .layers
            .iter()
            .enumerate()
            .flat_map(|(index, layer)| std::iter::repeat_n(index, layer.divisions as usize))
            .collect();
        let steps_z = 2 * layer_of.len();
        let mut volumes: Vec<(RegionName, Vec<usize>)> = self
            .layers
            .iter()
            .map(|layer| Ok((RegionName::new("layers", &layer.name)?, Vec::new())))
            .collect::<Result<_, CaseError>>()?;
        let mut sides: BTreeMap<CylinderFace, Vec<(usize, usize)>> =
            self.faces.keys().map(|&face| (face, Vec::new())).collect();
        let mut points: Vec<Vector> = Vec::new();
        let mut numbers: HashMap<[u64; 3], usize> = HashMap::new();
        let mut cells: Vec<[usize; 20]> = Vec::new();

        for part in Part::ALL {
            let across = 2 * self.core_divisions as usize;
            let outward = match part {
                Part::Core => across,
                Part::Rim { .. } => 2 * self.rim_divisions as usize,
            };
            for i in (0..outward).step_by(2) {
                for j in (0..across).step_by(2) {
                    for k in (0..steps_z).step_by(2) {
                        let element = cells.len();
                        let mut cell = [0; 20];
                        let used = if is_quadratic { 20 } else { 8 };
                        for (node, [a, b, c]) in
                            HEXAHEDRON_LATTICE.into_iter().enumerate().take(used)
                        {
                            let [x, y] = part.position([i + a, outward], [j + b, across]);
                            let point = [
                                self.radius_m * x + 0.,
                                self.radius_m * y + 0.,
                                self.length_m * ((k + c) as f64 / steps_z as f64),
                            ];
                            cell[node] =
                                *numbers.entry(point.map(f64::to_bits)).or_insert_with(|| {
                                    points.push(point);
                                    points.len() - 1
                                });
                        }
                        cells.push(cell);
                        volumes[layer_of[k / 2]].1.push(element);
                        let mut on = |face, side| {
                            if let Some(members) = sides.get_mut(&face) {
                                members.push((element, side));
                            }
                        };
                        if part != Part::Core && i + 2 == outward {
                            on(CylinderFace::Side, 3);
                        }
                        if k == 0 {
                            on(CylinderFace::Bottom, 0);
                        }
                        if k + 2 == steps_z {
                            on(CylinderFace::Top, 1);
                        }
                    }
                }
            }
        }

        let elements = if is_quadratic {
            Elements::QuadraticHexahedra(cells)
        } else {
            Elements::Hexahedra(
                cells
                    .into_iter()
                    .map(|cell| std::array::from_fn(|node| cell[node]))
                    .collect(),
            )
        };
        let surfaces = sides
            .into_iter()
            .map(|(face, sides)| {
                let faces: Vec<_> = sides
                    .iter()
                    .map(|&(element, side)| side_nodes(&elements, element, side))
                    .collect();
                Ok(SolidSurface {
                    name: RegionName::new("faces", &self.faces[&face])?,
                    measure: SurfaceMeasure::of(&points, &faces),
                    sides,
                })
            })
            .collect::<Result<_, CaseError>>()?;
        Ok(SolidMesh {
            points,
            elements,
            volumes,
            surfaces,
            sha256,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{dot, norm, subtract};
    use std::f64::consts::PI;

    fn bar(core_divisions: u32, element: HexahedronOrder) -> SolidMesh {
        SolidCylinder {
            radius_m: 0.025,
            length_m: 0.1,
            core_divisions,
            rim_divisions: 2,
            layers: vec![Layer {
                name: "bar".into(),
                divisions: 1,
            }],
            element,
            faces: BTreeMap::new(),
        }
        .solid(String::new())
        .unwrap()
    }

    #[test]
    fn neighbouring_elements_share_their_nodes_for_every_division() {
        for divisions in 1..=20 {
            let mesh = bar(divisions, HexahedronOrder::Hexahedron8);
            let core = divisions as usize;
            let section = (core + 1) * (core + 1) + 2 * 4 * core;
            assert_eq!(mesh.points.len(), 2 * section, "{divisions}");
        }
    }

    #[test]
    fn no_corner_of_the_section_opens_beyond_130_degrees() {
        for divisions in 2..=12 {
            let mesh = bar(divisions, HexahedronOrder::Hexahedron20);
            let largest = mesh
                .elements
                .iter()
                .flat_map(|cell| {
                    (0..4)
                        .map(move |corner| [corner, (corner + 1) % 4, (corner + 3) % 4])
                        .map(move |corners| corners.map(|corner| cell[corner]))
                })
                .map(|[corner, next, before]| {
                    let from = |node: usize| subtract(mesh.points[node], mesh.points[corner]);
                    let [one, other] = [from(next), from(before)];
                    (dot(one, other) / (norm(one) * norm(other)))
                        .acos()
                        .to_degrees()
                })
                .fold(0., f64::max);
            assert!((90. ..130.).contains(&largest), "{divisions} {largest}");
        }
    }

    #[test]
    fn a_cylinder_is_closed_and_has_the_right_area_and_volume() {
        for element in [HexahedronOrder::Hexahedron8, HexahedronOrder::Hexahedron20] {
            let mesh = SolidCylinder {
                radius_m: 0.02,
                length_m: 0.1,
                core_divisions: 4,
                rim_divisions: 2,
                layers: vec![Layer {
                    name: "bar".into(),
                    divisions: 5,
                }],
                element,
                faces: [
                    (CylinderFace::Side, "side".into()),
                    (CylinderFace::Bottom, "bottom".into()),
                    (CylinderFace::Top, "top".into()),
                ]
                .into(),
            }
            .solid(String::new())
            .unwrap();
            let nodes_of_section = 25 + 2 * 16;
            if element == HexahedronOrder::Hexahedron8 {
                assert_eq!(mesh.points.len(), 6 * nodes_of_section);
            }
            let tolerance = match element {
                HexahedronOrder::Hexahedron8 => 0.03,
                HexahedronOrder::Hexahedron20 => 1e-3,
            };
            let near = |found: f64, exact: f64| {
                assert!((found / exact - 1.).abs() < tolerance, "{found} {exact}");
            };
            let area = |name: &str| {
                let surface = mesh.surfaces.iter().find(|s| s.name.as_str() == name);
                surface.unwrap().measure.area
            };
            near(area("side"), 2. * PI * 0.02 * 0.1);
            near(area("top"), PI * 0.02 * 0.02);
            near(area("bottom"), area("top"));
            let total: f64 = mesh.element_volumes().iter().sum();
            near(total, PI * 0.02 * 0.02 * 0.1);
            assert!(mesh.element_volumes().iter().all(|&volume| volume > 0.));
            let leak = mesh
                .surfaces
                .iter()
                .map(|surface| surface.measure.outward_area)
                .fold([0.; 3], crate::geometry::add);
            assert!(crate::geometry::norm(leak) < 1e-12);
        }
    }
}

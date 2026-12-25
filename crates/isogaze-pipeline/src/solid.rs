use crate::{
    Case, CaseError, EquationSolver, Physics, SolidCase, SolidCondition, beam_accuracy,
    geometry::*, tetmesh::TetMesh,
};
use isogaze_verify::{BeamAccuracyInputs, ReferenceBeam};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(crate) const TRANSVERSE_TOLERANCE: f64 = 1e-3;
const INDEPENDENCE: f64 = 1e-6;
const RIGID_MOTIONS: usize = 6;
const TETRAHEDRON_FACES: [&[usize]; 4] = [&[0, 1, 2], &[0, 1, 3], &[1, 2, 3], &[0, 2, 3]];
const HEXAHEDRON_FACES: [&[usize]; 6] = [
    &[0, 1, 2, 3],
    &[4, 5, 6, 7],
    &[0, 1, 5, 4],
    &[1, 2, 6, 5],
    &[2, 3, 7, 6],
    &[3, 0, 4, 7],
];

#[derive(Debug, Clone)]
pub(crate) enum Elements {
    Hexahedra(Vec<[usize; 8]>),
    QuadraticHexahedra(Vec<[usize; 20]>),
    QuadraticTetrahedra(Vec<[usize; 10]>),
}

impl Elements {
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Hexahedra(cells) => cells.len(),
            Self::QuadraticHexahedra(cells) => cells.len(),
            Self::QuadraticTetrahedra(cells) => cells.len(),
        }
    }

    pub(crate) fn iter(&self) -> Box<dyn Iterator<Item = &[usize]> + '_> {
        match self {
            Self::Hexahedra(cells) => Box::new(cells.iter().map(|cell| cell.as_slice())),
            Self::QuadraticHexahedra(cells) => Box::new(cells.iter().map(|cell| cell.as_slice())),
            Self::QuadraticTetrahedra(cells) => Box::new(cells.iter().map(|cell| cell.as_slice())),
        }
    }

    fn corner_faces(&self) -> &'static [&'static [usize]] {
        match self {
            Self::Hexahedra(_) | Self::QuadraticHexahedra(_) => &HEXAHEDRON_FACES,
            Self::QuadraticTetrahedra(_) => &TETRAHEDRON_FACES,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Section {
    pub(crate) young_modulus_pa: f64,
    pub(crate) poisson_ratio: f64,
    pub(crate) elements: Vec<usize>,
}

#[derive(Debug, Clone)]
pub(crate) struct Support {
    pub(crate) name: String,
    pub(crate) nodes: Vec<usize>,
    pub(crate) axes: [bool; 3],
}

#[derive(Debug, Clone)]
pub(crate) struct SolidSetup {
    pub(crate) points: Vec<Vector>,
    pub(crate) elements: Elements,
    pub(crate) sections: Vec<Section>,
    pub(crate) supports: Vec<Support>,
    pub(crate) load_name: String,
    pub(crate) loads: BTreeMap<usize, Vector>,
    pub(crate) probe: BTreeMap<usize, f64>,
    pub(crate) probe_direction: Vector,
    pub(crate) axis: Vector,
    pub(crate) length_m: f64,
    pub(crate) equation_solver: Option<EquationSolver>,
    pub(crate) expected_displacement_m: Option<f64>,
    pub(crate) reference_beam: Option<ReferenceBeam>,
    pub(crate) accuracy: Option<BeamAccuracyInputs>,
}

const STRUCTURED_FACE_NODES: usize = 9;

pub(crate) fn cantilever_deflection(
    force: f64,
    length: f64,
    modulus: f64,
    width: f64,
    height: f64,
) -> f64 {
    force * length.powi(3) / (3. * modulus * (width * height.powi(3) / 12.))
}

impl SolidSetup {
    pub(crate) fn structured(case: &Case) -> Option<Self> {
        let Physics::Cantilever {
            length_m,
            width_m,
            height_m,
            young_modulus_pa,
            poisson_ratio,
            tip_force_n,
            axial_elements,
        } = case.physics
        else {
            return None;
        };
        let mut points = Vec::new();
        for i in 0..=axial_elements {
            for j in 0..=2 {
                for k in 0..=2 {
                    points.push([
                        length_m * f64::from(i) / f64::from(axial_elements),
                        width_m * (f64::from(j) - 1.0) / 2.0,
                        height_m * (f64::from(k) - 1.0) / 2.0,
                    ]);
                }
            }
        }
        let mut cells = Vec::new();
        for i in 0..axial_elements as usize {
            for j in 0..2 {
                for k in 0..2 {
                    let a = i * 9 + j * 3 + k;
                    cells.push([a, a + 9, a + 12, a + 3, a + 1, a + 10, a + 13, a + 4]);
                }
            }
        }
        let tip = points.len() - STRUCTURED_FACE_NODES;
        let loads = [1., 2., 1., 2., 4., 2., 1., 2., 1.]
            .into_iter()
            .enumerate()
            .map(|(offset, weight)| (tip + offset, [0., 0., -tip_force_n * weight / 16.]))
            .collect();
        Some(Self {
            sections: vec![Section {
                young_modulus_pa,
                poisson_ratio,
                elements: (0..cells.len()).collect(),
            }],
            supports: vec![Support {
                name: "ROOT".into(),
                nodes: (0..STRUCTURED_FACE_NODES).collect(),
                axes: [true; 3],
            }],
            load_name: "TIP".into(),
            loads,
            probe: [(tip + STRUCTURED_FACE_NODES / 2, 1.)].into(),
            probe_direction: [0., 0., 1.],
            axis: [1., 0., 0.],
            length_m,
            equation_solver: None,
            expected_displacement_m: Some(-cantilever_deflection(
                tip_force_n,
                length_m,
                young_modulus_pa,
                width_m,
                height_m,
            )),
            reference_beam: Some(ReferenceBeam {
                length_m,
                width_m,
                height_m,
                poisson_ratio,
            }),
            accuracy: None,
            points,
            elements: Elements::Hexahedra(cells),
        })
    }

    pub(crate) fn external(case: &SolidCase, mesh: TetMesh) -> Result<Self, CaseError> {
        let surface = |region: &crate::RegionName| {
            mesh.surface(region)
                .ok_or_else(|| CaseError::UnknownRegion {
                    region: region.to_string(),
                })
        };
        let mut supports = Vec::new();
        let mut loaded = None;
        for boundary in &case.boundaries {
            match boundary.condition {
                SolidCondition::Fixed { axes } => supports.push(Support {
                    name: boundary.region.to_string(),
                    nodes: surface(&boundary.region)?.nodes().into_iter().collect(),
                    axes,
                }),
                SolidCondition::SurfaceForce { force_n } => {
                    loaded = Some((&boundary.region, force_n));
                }
                SolidCondition::TractionFree => {}
            }
        }
        let (load_region, force_n) = loaded.expect("a validated solid case has one load");
        let tip_surface = surface(load_region)?;
        let tip = mesh.share(tip_surface);
        let direction = unit(force_n).expect("a validated force is nonzero");
        let elements = Elements::QuadraticTetrahedra(mesh.elements.clone());
        require_supported_bodies(&mesh.points, &elements, &supports)?;

        let sections = case
            .materials
            .iter()
            .map(|material| Section {
                young_modulus_pa: material.young_modulus_pa,
                poisson_ratio: material.poisson_ratio,
                elements: mesh
                    .volumes
                    .iter()
                    .filter(|(name, _)| material.regions.contains(name))
                    .flat_map(|(_, elements)| elements.iter().copied())
                    .collect(),
            })
            .collect();
        let root = centroid(
            supports
                .iter()
                .flat_map(|support| &support.nodes)
                .map(|&node| mesh.points[node]),
        )
        .expect("a validated solid case has supports");
        let mut axis = unit(subtract(tip.centroid, root)).unwrap_or([1., 0., 0.]);
        let mut length_m = extent(&mesh.points);

        let mut expected_displacement_m = None;
        if let Some(reference) = case.reference {
            let inconsistent = |field, detail| CaseError::InconsistentReference { field, detail };
            let root_region = case
                .boundaries
                .iter()
                .find(|b| matches!(b.condition, SolidCondition::Fixed { .. }))
                .expect("a validated reference case has one support");
            let root = mesh.share(surface(&root_region.region)?);
            let span = subtract(tip.centroid, root.centroid);
            let measured_length = norm(span);
            if (measured_length / reference.length_m - 1.).abs() > COORDINATE_ROUNDING {
                return Err(inconsistent(
                    "reference.length_m",
                    format!("the fixed and loaded faces are {measured_length:.4e} m apart"),
                ));
            }
            axis = scale(span, 1. / measured_length);
            if dot(axis, direction).abs() > TRANSVERSE_TOLERANCE {
                return Err(inconsistent(
                    "reference.formula",
                    "the tip force must be perpendicular to the beam axis".into(),
                ));
            }
            let mut inertia = 0.;
            let mut axial_spread = 0.;
            mesh.integrate(tip_surface, |position, area| {
                let offset = subtract(position, tip.centroid);
                inertia += area * dot(offset, direction).powi(2);
                axial_spread += area * dot(offset, axis).powi(2);
            });
            let expected_inertia = reference.width_m * reference.height_m.powi(3) / 12.;
            let expected_area = reference.width_m * reference.height_m;
            if (tip.area / expected_area - 1.).abs() > 2. * COORDINATE_ROUNDING
                || (inertia / expected_inertia - 1.).abs() > 4. * COORDINATE_ROUNDING
                || axial_spread > TRANSVERSE_TOLERANCE * inertia
            {
                return Err(inconsistent(
                    "reference.height_m",
                    format!(
                        "the loaded face has area {:.4e} m² and second moment {inertia:.4e} m⁴ along the force, and the reference section has {expected_area:.4e} m² and {expected_inertia:.4e} m⁴",
                        tip.area
                    ),
                ));
            }
            length_m = reference.length_m;
            expected_displacement_m = Some(cantilever_deflection(
                norm(force_n),
                reference.length_m,
                case.materials[0].young_modulus_pa,
                reference.width_m,
                reference.height_m,
            ));
        }
        let loads = tip
            .node_share
            .iter()
            .map(|(&node, &share)| (node, scale(force_n, share)))
            .collect();
        Ok(Self {
            accuracy: beam_accuracy::inputs(case, &mesh),
            points: mesh.points,
            elements,
            sections,
            supports,
            load_name: load_region.to_string(),
            loads,
            probe: tip.node_share,
            probe_direction: direction,
            axis,
            length_m,
            equation_solver: Some(case.solver.equation_solver),
            expected_displacement_m,
            reference_beam: case.reference.map(|reference| ReferenceBeam {
                length_m: reference.length_m,
                width_m: reference.width_m,
                height_m: reference.height_m,
                poisson_ratio: case.materials[0].poisson_ratio,
            }),
        })
    }

    pub(crate) fn constrained_nodes(&self) -> BTreeMap<usize, [bool; 3]> {
        let mut nodes = BTreeMap::new();
        for support in &self.supports {
            for &node in &support.nodes {
                let held = nodes.entry(node).or_insert([false; 3]);
                *held = std::array::from_fn(|axis| held[axis] || support.axes[axis]);
            }
        }
        nodes
    }

    pub(crate) fn rigid_body_modes_constrained(&self) -> bool {
        require_supported_bodies(&self.points, &self.elements, &self.supports).is_ok()
    }
}

pub(crate) fn extent(points: &[Vector]) -> f64 {
    (0..3)
        .map(|axis| {
            let (low, high) = points
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), point| {
                    (low.min(point[axis]), high.max(point[axis]))
                });
            high - low
        })
        .fold(0., f64::max)
}

struct Body {
    nodes: BTreeSet<usize>,
    centre: Vector,
    size: f64,
    held: Vec<[f64; RIGID_MOTIONS]>,
}

impl Body {
    fn new(nodes: BTreeSet<usize>, points: &[Vector]) -> Self {
        let members: Vec<Vector> = nodes.iter().map(|&node| points[node]).collect();
        Self {
            nodes,
            centre: centroid(members.iter().copied()).expect("a body has nodes"),
            size: extent(&members).max(f64::MIN_POSITIVE),
            held: Vec::new(),
        }
    }

    fn is_supported(&self) -> bool {
        self.held.len() == RIGID_MOTIONS
    }

    fn hold(&mut self, point: Vector, axes: [bool; 3]) {
        let [x, y, z] = scale(subtract(point, self.centre), 1. / self.size);
        let motions = [
            [1., 0., 0., 0., z, -y],
            [0., 1., 0., -z, 0., x],
            [0., 0., 1., y, -x, 0.],
        ];
        for (motion, _) in motions.into_iter().zip(axes).filter(|(_, on)| *on) {
            if self.is_supported() {
                return;
            }
            let mut rest = motion;
            for known in &self.held {
                let shared: f64 = rest.iter().zip(known).map(|(a, b)| a * b).sum();
                rest.iter_mut()
                    .zip(known)
                    .for_each(|(value, other)| *value -= shared * other);
            }
            let length = rest.iter().map(|value| value * value).sum::<f64>().sqrt();
            if length > INDEPENDENCE {
                self.held.push(rest.map(|value| value / length));
            }
        }
    }
}

pub(crate) fn supports_hold(
    nodes: BTreeSet<usize>,
    points: &[Vector],
    supports: &[Support],
) -> bool {
    let mut body = Body::new(nodes, points);
    for support in supports {
        for &node in &support.nodes {
            if body.nodes.contains(&node) {
                body.hold(points[node], support.axes);
            }
        }
    }
    body.is_supported()
}

pub(crate) fn require_supported_bodies(
    points: &[Vector],
    elements: &Elements,
    supports: &[Support],
) -> Result<(), CaseError> {
    let mut bodies: Vec<Body> = bodies_joined_by_faces(elements)
        .into_iter()
        .map(|nodes| Body::new(nodes, points))
        .collect();
    let mut bodies_at = vec![Vec::new(); points.len()];
    for (body, Body { nodes, .. }) in bodies.iter().enumerate() {
        for &node in nodes {
            bodies_at[node].push(body);
        }
    }
    for support in supports {
        for &node in &support.nodes {
            for &body in &bodies_at[node] {
                bodies[body].hold(points[node], support.axes);
            }
        }
    }

    let mut supported: Vec<usize> = (0..bodies.len())
        .filter(|&body| bodies[body].is_supported())
        .collect();
    let mut is_carried = vec![false; points.len()];
    while let Some(body) = supported.pop() {
        for node in std::mem::take(&mut bodies[body].nodes) {
            if std::mem::replace(&mut is_carried[node], true) {
                continue;
            }
            for &other in &bodies_at[node] {
                if !bodies[other].is_supported() {
                    bodies[other].hold(points[node], [true; 3]);
                    if bodies[other].is_supported() {
                        supported.push(other);
                    }
                }
            }
        }
    }

    match bodies.iter().find(|body| !body.is_supported()) {
        None => Ok(()),
        Some(loose) => Err(CaseError::UnderConstrained {
            detail: format!(
                "the fixed regions and the supported bodies hold {} of {RIGID_MOTIONS} rigid motions of one of the {} bodies in the mesh. Elements form one body only where they share a face, so join the bodies over a face or fix each of them",
                loose.held.len(),
                bodies.len()
            ),
        }),
    }
}

pub(crate) fn bodies_joined_by_faces(elements: &Elements) -> Vec<BTreeSet<usize>> {
    fn find(parent: &mut [usize], mut element: usize) -> usize {
        while parent[element] != element {
            parent[element] = parent[parent[element]];
            element = parent[element];
        }
        element
    }
    let mut parent: Vec<usize> = (0..elements.len()).collect();
    let mut open = HashMap::new();
    for (element, nodes) in elements.iter().enumerate() {
        for face in elements.corner_faces() {
            let mut key: Vec<usize> = face.iter().map(|&corner| nodes[corner]).collect();
            key.sort_unstable();
            if let Some(other) = open.insert(key, element) {
                let [a, b] = [element, other].map(|element| find(&mut parent, element));
                parent[a] = b;
            }
        }
    }
    let mut bodies = BTreeMap::<usize, BTreeSet<usize>>::new();
    for (element, nodes) in elements.iter().enumerate() {
        bodies
            .entry(find(&mut parent, element))
            .or_default()
            .extend(nodes);
    }
    bodies.into_values().collect()
}

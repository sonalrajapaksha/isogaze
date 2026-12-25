use crate::{
    CaseError, MeshRegion, RegionKind, RegionName,
    geometry::*,
    mesh_budget::{MeshBudget, invalid},
};
use isogaze_core::{graph::CancellationToken, project::sha256_bytes};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
};

pub(crate) const EDGES: [[usize; 2]; 6] = [[0, 1], [1, 2], [0, 2], [0, 3], [1, 3], [2, 3]];
const FACES: [[usize; 6]; 4] = [
    [0, 1, 2, 4, 5, 6],
    [0, 3, 1, 7, 8, 4],
    [1, 3, 2, 8, 9, 5],
    [2, 3, 0, 9, 7, 6],
];
pub(crate) const MID_NODE_OFFSET: f64 = 0.25;
pub(crate) const QUADRATURE: [([f64; 3], f64); 7] = [
    ([1. / 3., 1. / 3., 1. / 3.], 0.225),
    (
        [
            0.059_715_871_789_77,
            0.470_142_064_105_115,
            0.470_142_064_105_115,
        ],
        0.132_394_152_788_506,
    ),
    (
        [
            0.470_142_064_105_115,
            0.059_715_871_789_77,
            0.470_142_064_105_115,
        ],
        0.132_394_152_788_506,
    ),
    (
        [
            0.470_142_064_105_115,
            0.470_142_064_105_115,
            0.059_715_871_789_77,
        ],
        0.132_394_152_788_506,
    ),
    (
        [
            0.797_426_985_353_087,
            0.101_286_507_323_456,
            0.101_286_507_323_456,
        ],
        0.125_939_180_544_827,
    ),
    (
        [
            0.101_286_507_323_456,
            0.797_426_985_353_087,
            0.101_286_507_323_456,
        ],
        0.125_939_180_544_827,
    ),
    (
        [
            0.101_286_507_323_456,
            0.101_286_507_323_456,
            0.797_426_985_353_087,
        ],
        0.125_939_180_544_827,
    ),
];

#[derive(Debug, Clone)]
pub(crate) struct Surface {
    pub(crate) name: RegionName,
    pub(crate) faces: Vec<[usize; 6]>,
    pub(crate) sides: Vec<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub(crate) struct TetMesh {
    pub(crate) points: Vec<Vector>,
    pub(crate) elements: Vec<[usize; 10]>,
    pub(crate) volumes: Vec<(RegionName, Vec<usize>)>,
    pub(crate) surfaces: Vec<Surface>,
    pub(crate) sha256: String,
}

pub(crate) struct SurfaceShare {
    pub(crate) area: f64,
    pub(crate) centroid: Vector,
    pub(crate) node_share: BTreeMap<usize, f64>,
}

#[derive(Default)]
struct RawMesh {
    nodes: BTreeMap<u64, Vector>,
    elements: BTreeMap<u64, [u64; 10]>,
    node_sets: Vec<(RegionName, Vec<u64>)>,
    element_sets: Vec<(RegionName, Vec<u64>)>,
    surfaces: Vec<(RegionName, Vec<(u64, usize)>)>,
}

enum Block {
    Start,
    Nodes(Option<RegionName>),
    Elements(Option<RegionName>, Vec<u64>),
    NodeSet(RegionName, bool),
    ElementSet(RegionName, bool),
    Surface(RegionName),
}

impl TetMesh {
    pub(crate) fn read(path: &Path, token: &CancellationToken) -> Result<Self, CaseError> {
        let label = path
            .file_name()
            .map_or_else(|| "mesh".into(), |name| name.to_string_lossy().into_owned());
        let mut budget = MeshBudget::new(token);
        let text = budget.read_text(path, &label)?;
        let sha256 = sha256_bytes(text.as_bytes());
        RawMesh::parse(&text, &label, &mut budget)?.resolve(&label, sha256, &budget)
    }

    pub(crate) fn regions(&self) -> Vec<MeshRegion> {
        let region = |name: &RegionName, kind| MeshRegion {
            name: name.clone(),
            kind,
        };
        self.surfaces
            .iter()
            .map(|surface| region(&surface.name, RegionKind::Boundary))
            .chain(
                self.volumes
                    .iter()
                    .map(|(name, _)| region(name, RegionKind::Volume)),
            )
            .collect()
    }

    pub(crate) fn surface(&self, name: &RegionName) -> Option<&Surface> {
        self.surfaces.iter().find(|surface| surface.name == *name)
    }

    pub(crate) fn volume(&self) -> f64 {
        self.elements
            .iter()
            .map(|element| {
                let [a, b, c, d] = [0, 1, 2, 3].map(|corner| self.points[element[corner]]);
                dot(cross(subtract(b, a), subtract(c, a)), subtract(d, a)).abs() / 6.
            })
            .sum()
    }

    pub(crate) fn longest_edge(&self) -> f64 {
        self.elements
            .iter()
            .flat_map(|element| {
                [[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]]
                    .map(|[a, b]| norm(subtract(self.points[element[a]], self.points[element[b]])))
            })
            .fold(0., f64::max)
    }

    pub(crate) fn exterior_area(&self) -> f64 {
        let mut uses = BTreeMap::<[usize; 3], usize>::new();
        for element in &self.elements {
            for corners in [[0, 1, 2], [0, 1, 3], [1, 2, 3], [0, 2, 3]] {
                let mut face = corners.map(|corner| element[corner]);
                face.sort_unstable();
                *uses.entry(face).or_default() += 1;
            }
        }
        uses.into_iter()
            .filter(|(_, count)| *count == 1)
            .map(|(face, _)| {
                let [a, b, c] = face.map(|node| self.points[node]);
                norm(cross(subtract(b, a), subtract(c, a))) / 2.
            })
            .sum()
    }

    pub(crate) fn integrate(&self, surface: &Surface, mut visit: impl FnMut(Vector, f64)) {
        for face in &surface.faces {
            self.integrate_face(face, |_, position, area| visit(position, area));
        }
    }

    pub(crate) fn share(&self, surface: &Surface) -> SurfaceShare {
        let mut area = 0.;
        let mut moment = [0.; 3];
        let mut node_share = BTreeMap::new();
        for face in &surface.faces {
            self.integrate_face(face, |shape, position, weight| {
                area += weight;
                moment = add(moment, scale(position, weight));
                for (&node, value) in face.iter().zip(shape) {
                    *node_share.entry(node).or_insert(0.) += value * weight;
                }
            });
        }
        for share in node_share.values_mut() {
            *share /= area;
        }
        SurfaceShare {
            area,
            centroid: scale(moment, 1. / area),
            node_share,
        }
    }

    fn integrate_face(&self, face: &[usize; 6], mut visit: impl FnMut([f64; 6], Vector, f64)) {
        let corners = face.map(|node| self.points[node]);
        for ([a, b, c], weight) in QUADRATURE {
            let shape = [
                a * (2. * a - 1.),
                b * (2. * b - 1.),
                c * (2. * c - 1.),
                4. * a * b,
                4. * b * c,
                4. * c * a,
            ];
            let along_b = [1. - 4. * a, 4. * b - 1., 0., 4. * (a - b), 4. * c, -4. * c];
            let along_c = [1. - 4. * a, 0., 4. * c - 1., -4. * b, 4. * b, 4. * (a - c)];
            let combine = |factors: [f64; 6]| {
                corners
                    .iter()
                    .zip(factors)
                    .fold([0.; 3], |sum, (&point, factor)| {
                        add(sum, scale(point, factor))
                    })
            };
            let area = 0.5 * norm(cross(combine(along_b), combine(along_c)));
            visit(shape, combine(shape), area * weight);
        }
    }
}

impl Surface {
    pub(crate) fn nodes(&self) -> BTreeSet<usize> {
        self.faces.iter().flatten().copied().collect()
    }
}

impl RawMesh {
    fn parse(text: &str, label: &str, budget: &mut MeshBudget) -> Result<Self, CaseError> {
        let mut mesh = Self::default();
        let mut block = Block::Start;
        for (index, line) in text.lines().enumerate() {
            budget.require_active()?;
            let line = line.trim();
            if line.is_empty() || line.starts_with("**") {
                continue;
            }
            let at = |detail: String| invalid(label, format!("line {}: {detail}", index + 1));
            if let Some(keyword) = line.strip_prefix('*') {
                finish_elements(&block).map_err(at)?;
                block = mesh.open(keyword, label, &at)?;
                continue;
            }
            mesh.data(&mut block, line, budget).map_err(at)?;
        }
        finish_elements(&block).map_err(|detail| invalid(label, detail))?;
        Ok(mesh)
    }

    fn open(
        &mut self,
        keyword: &str,
        label: &str,
        at: &impl Fn(String) -> CaseError,
    ) -> Result<Block, CaseError> {
        let mut parts = keyword.split(',').map(str::trim);
        let card = parts.next().unwrap_or_default().to_ascii_uppercase();
        let mut parameters = BTreeMap::new();
        for part in parts {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            let key = key.trim().to_ascii_uppercase();
            if parameters.insert(key.clone(), value.trim()).is_some() {
                return Err(at(format!("*{card} repeats {key}")));
            }
        }
        let mut name = |key: &str| {
            parameters
                .remove(key)
                .map(|value| RegionName::new(label, value))
                .transpose()
        };
        let missing = |key: &str| at(format!("*{card} needs {key}"));
        let block = match card.as_str() {
            "NODE" => Block::Nodes(name("NSET")?),
            "ELEMENT" => {
                let set = name("ELSET")?;
                match parameters.remove("TYPE") {
                    Some(kind) if kind.eq_ignore_ascii_case("C3D10") => {
                        Block::Elements(set, Vec::new())
                    }
                    kind => {
                        return Err(at(format!(
                            "element type {:?} is not C3D10",
                            kind.unwrap_or_default()
                        )));
                    }
                }
            }
            "NSET" => {
                let set = name("NSET")?.ok_or_else(|| missing("NSET"))?;
                Block::NodeSet(set, parameters.remove("GENERATE").is_some())
            }
            "ELSET" => {
                let set = name("ELSET")?.ok_or_else(|| missing("ELSET"))?;
                Block::ElementSet(set, parameters.remove("GENERATE").is_some())
            }
            "SURFACE" => {
                let surface = name("NAME")?.ok_or_else(|| missing("NAME"))?;
                if let Some(kind) = parameters.remove("TYPE")
                    && !kind.eq_ignore_ascii_case("ELEMENT")
                {
                    return Err(at("only element surfaces are supported".into()));
                }
                Block::Surface(surface)
            }
            _ => return Err(at(format!("*{card} is not a mesh card"))),
        };
        if let Some(key) = parameters.keys().next() {
            return Err(at(format!("*{card} does not accept {key}")));
        }
        match &block {
            Block::NodeSet(name, _) => group(&mut self.node_sets, name),
            Block::ElementSet(name, _) | Block::Elements(Some(name), _) => {
                group(&mut self.element_sets, name)
            }
            Block::Surface(name) => {
                if self.surfaces.iter().any(|(other, _)| other == name) {
                    return Err(CaseError::DuplicateRegion {
                        region: name.to_string(),
                    });
                }
                self.surfaces.push((name.clone(), Vec::new()));
            }
            _ => {}
        }
        Ok(block)
    }

    fn data(
        &mut self,
        block: &mut Block,
        line: &str,
        budget: &mut MeshBudget,
    ) -> Result<(), String> {
        let values = line
            .strip_suffix(',')
            .unwrap_or(line)
            .split(',')
            .map(str::trim)
            .collect::<Vec<_>>();
        budget.charge(values.len() as u64)?;
        let integer = |text: &str| {
            text.parse::<u64>()
                .ok()
                .filter(|&number| number > 0)
                .ok_or_else(|| format!("expected a positive integer, found {text:?}"))
        };
        match block {
            Block::Start => return Err("data before the first card".into()),
            Block::Nodes(set) => {
                let [id, coordinates @ ..] = values.as_slice() else {
                    unreachable!()
                };
                let id = integer(id)?;
                let point = coordinates
                    .iter()
                    .map(|text| text.parse::<f64>().ok().filter(|value| value.is_finite()))
                    .collect::<Option<Vec<_>>>()
                    .and_then(|point| Vector::try_from(point).ok())
                    .ok_or("a node needs three finite coordinates")?;
                if self.nodes.insert(id, point).is_some() {
                    return Err(format!("node {id} is defined twice"));
                }
                if let Some(set) = set {
                    group(&mut self.node_sets, set);
                    members(&mut self.node_sets, set).push(id);
                }
            }
            Block::Elements(set, pending) => {
                for value in values {
                    pending.push(integer(value)?);
                }
                while pending.len() >= 11 {
                    let id = pending[0];
                    let nodes = std::array::from_fn(|index| pending[index + 1]);
                    pending.drain(..11);
                    if self.elements.insert(id, nodes).is_some() {
                        return Err(format!("element {id} is defined twice"));
                    }
                    if let Some(set) = set {
                        members(&mut self.element_sets, set).push(id);
                    }
                }
            }
            Block::NodeSet(set, generate) => {
                let ids = set_members(&values, *generate, budget, integer, |id| {
                    self.nodes.contains_key(&id)
                })?;
                members(&mut self.node_sets, set).extend(ids);
            }
            Block::ElementSet(set, generate) => {
                let ids = set_members(&values, *generate, budget, integer, |id| {
                    self.elements.contains_key(&id)
                })?;
                members(&mut self.element_sets, set).extend(ids);
            }
            Block::Surface(name) => {
                let [element, face] = values.as_slice() else {
                    return Err("a surface line needs an element number and a face".into());
                };
                let face = ["S1", "S2", "S3", "S4"]
                    .iter()
                    .position(|label| label.eq_ignore_ascii_case(face))
                    .ok_or_else(|| format!("unknown tetrahedron face {face:?}"))?;
                let element = integer(element)?;
                members(&mut self.surfaces, name).push((element, face));
            }
        }
        Ok(())
    }

    fn resolve(
        self,
        label: &str,
        sha256: String,
        budget: &MeshBudget,
    ) -> Result<TetMesh, CaseError> {
        if self.elements.is_empty() {
            return Err(invalid(label, "the mesh has no C3D10 elements"));
        }
        let used: BTreeSet<u64> = self.elements.values().flatten().copied().collect();
        let mut points = Vec::with_capacity(used.len());
        let mut node_index = HashMap::with_capacity(used.len());
        for id in used {
            let point = self
                .nodes
                .get(&id)
                .ok_or_else(|| invalid(label, format!("node {id} is not defined")))?;
            node_index.insert(id, points.len());
            points.push(*point);
        }
        let mut element_index = HashMap::with_capacity(self.elements.len());
        let mut elements = Vec::with_capacity(self.elements.len());
        let mut face_uses = HashMap::<[usize; 3], u8>::with_capacity(self.elements.len() * 2);
        let mut corners = HashMap::with_capacity(self.elements.len());
        for (id, nodes) in &self.elements {
            budget.require_active()?;
            let nodes = nodes.map(|node| node_index[&node]);
            check_element(&points, &nodes)
                .map_err(|detail| invalid(label, format!("element {id} {detail}")))?;
            if let Some(other) = corners.insert(corner_key(&nodes), id) {
                return Err(invalid(
                    label,
                    format!("element {id} repeats element {other}"),
                ));
            }
            for (number, face) in FACES.into_iter().enumerate() {
                let uses = face_uses.entry(face_key(&nodes, face)).or_default();
                *uses += 1;
                if *uses > 2 {
                    return Err(invalid(
                        label,
                        format!(
                            "face S{} of element {id} is used by more than two elements",
                            number + 1
                        ),
                    ));
                }
            }
            element_index.insert(*id, elements.len());
            elements.push(nodes);
        }

        let mut assigned = vec![None; elements.len()];
        let mut volumes = Vec::new();
        for (name, ids) in &self.element_sets {
            let mut members = Vec::with_capacity(ids.len());
            for id in ids {
                budget.require_active()?;
                let index = element_index[id];
                if let Some(other) = assigned[index].replace(name) {
                    return Err(invalid(
                        label,
                        format!("element {id} is in volume regions {other} and {name}"),
                    ));
                }
                members.push(index);
            }
            if members.is_empty() {
                return Err(invalid(label, format!("volume region {name} is empty")));
            }
            volumes.push((name.clone(), members));
        }
        if let Some((id, _)) = self
            .elements
            .iter()
            .zip(&assigned)
            .find(|(_, set)| set.is_none())
        {
            return Err(invalid(
                label,
                format!("element {} is in no volume region", id.0),
            ));
        }

        let mut claimed = HashSet::new();
        let mut surfaces = Vec::new();
        for (name, members) in &self.surfaces {
            let mut faces = Vec::with_capacity(members.len());
            let mut sides = Vec::with_capacity(members.len());
            for (id, face) in members {
                budget.require_active()?;
                let index = *element_index.get(id).ok_or_else(|| {
                    invalid(label, format!("surface {name} uses unknown element {id}"))
                })?;
                let key = face_key(&elements[index], FACES[*face]);
                if face_uses[&key] != 1 {
                    return Err(invalid(
                        label,
                        format!(
                            "surface {name} uses interior face S{} of element {id}",
                            face + 1
                        ),
                    ));
                }
                if !claimed.insert(key) {
                    return Err(invalid(
                        label,
                        format!(
                            "face S{} of element {id} is in two boundary regions or listed twice",
                            face + 1
                        ),
                    ));
                }
                faces.push(FACES[*face].map(|local| elements[index][local]));
                sides.push((index, *face));
            }
            if faces.is_empty() {
                return Err(invalid(label, format!("boundary region {name} is empty")));
            }
            let surface = Surface {
                name: name.clone(),
                faces,
                sides,
            };
            if let Some((_, ids)) = self.node_sets.iter().find(|(set, _)| set == name) {
                let nodes = ids
                    .iter()
                    .map(|id| node_index.get(id).copied())
                    .collect::<Option<BTreeSet<_>>>();
                if nodes.as_ref() != Some(&surface.nodes()) {
                    return Err(invalid(
                        label,
                        format!("node set {name} does not match the nodes of surface {name}"),
                    ));
                }
            }
            surfaces.push(surface);
        }
        Ok(TetMesh {
            points,
            elements,
            volumes,
            surfaces,
            sha256,
        })
    }
}

fn group<T>(groups: &mut Vec<(RegionName, Vec<T>)>, name: &RegionName) {
    if !groups.iter().any(|(other, _)| other == name) {
        groups.push((name.clone(), Vec::new()));
    }
}

fn members<'a, T>(groups: &'a mut [(RegionName, Vec<T>)], name: &RegionName) -> &'a mut Vec<T> {
    &mut groups
        .iter_mut()
        .find(|(other, _)| other == name)
        .expect("opening a card creates its group")
        .1
}

fn finish_elements(block: &Block) -> Result<(), String> {
    match block {
        Block::Elements(_, pending) if !pending.is_empty() => {
            Err("a C3D10 element needs a number and ten nodes".into())
        }
        _ => Ok(()),
    }
}

fn set_members(
    values: &[&str],
    generate: bool,
    budget: &mut MeshBudget,
    integer: impl Fn(&str) -> Result<u64, String>,
    exists: impl Fn(u64) -> bool,
) -> Result<Vec<u64>, String> {
    let numbers = values
        .iter()
        .map(|text| integer(text))
        .collect::<Result<Vec<_>, _>>()?;
    let checked = |id: u64| {
        if exists(id) {
            Ok(id)
        } else {
            Err(format!("set member {id} is not defined"))
        }
    };
    if !generate {
        return numbers.into_iter().map(checked).collect();
    }
    let (first, last, step) = match *numbers.as_slice() {
        [first, last] => (first, last, 1),
        [first, last, step] => (first, last, step),
        _ => {
            return Err("GENERATE needs a first number, a last number and an optional step".into());
        }
    };
    let step = usize::try_from(step).map_err(|_| "GENERATE step is too large")?;
    if first > last {
        return Ok(Vec::new());
    }
    budget.charge((last - first) / step as u64 + 1)?;
    (first..=last)
        .step_by(step)
        .take_while(|_| !budget.is_cancelled())
        .map(checked)
        .collect()
}

fn corner_key(nodes: &[usize; 10]) -> [usize; 4] {
    let mut key = [nodes[0], nodes[1], nodes[2], nodes[3]];
    key.sort_unstable();
    key
}

fn face_key(nodes: &[usize; 10], face: [usize; 6]) -> [usize; 3] {
    let mut key = [nodes[face[0]], nodes[face[1]], nodes[face[2]]];
    key.sort_unstable();
    key
}

fn check_element(points: &[Vector], nodes: &[usize; 10]) -> Result<(), String> {
    let point = nodes.map(|node| points[node]);
    let from_first = |corner: usize| subtract(point[corner], point[0]);
    if dot(cross(from_first(1), from_first(2)), from_first(3)) <= 0. {
        return Err("has a nonpositive volume".into());
    }
    for (index, [a, b]) in EDGES.into_iter().enumerate() {
        let offset = norm(subtract(point[index + 4], midpoint(point[a], point[b])));
        if offset > MID_NODE_OFFSET * norm(subtract(point[b], point[a])) {
            return Err(format!(
                "has node {} away from the middle of its edge, so its nodes are not in CalculiX order",
                index + 5
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_meshes;

    #[test]
    fn cancellation_stops_every_step_of_reading() {
        let root = tempfile::tempdir().unwrap();
        let path = test_meshes::template_beam_mesh(root.path());
        let text = std::fs::read_to_string(&path).unwrap();
        let active = CancellationToken::default();
        let token = CancellationToken::default();
        token.cancel();
        let raw = RawMesh::parse(&text, "mesh", &mut MeshBudget::new(&active)).unwrap();
        let resolved = raw.resolve("mesh", String::new(), &MeshBudget::new(&token));
        assert!(matches!(resolved, Err(CaseError::Cancelled)));
        let parsed = RawMesh::parse(&text, "mesh", &mut MeshBudget::new(&token));
        assert!(matches!(parsed, Err(CaseError::Cancelled)));
        assert!(matches!(
            TetMesh::read(&path, &token),
            Err(CaseError::Cancelled)
        ));
    }
}

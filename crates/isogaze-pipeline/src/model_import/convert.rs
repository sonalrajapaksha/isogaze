use super::{Card, ImportFormat, inspect};
use crate::{
    CaseDocument, RegionName, SolveError,
    faces::SurfaceMeasure,
    solid::Elements,
    solid_mesh::{SolidMesh, SolidSurface, side_nodes},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum UnitSystem {
    Si,
    #[serde(rename = "mm-n-s")]
    MmNS,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    format: ImportFormat,
    source: String,
    units: UnitSystem,
}

pub(crate) fn read(path: &Path) -> Result<SolidMesh, SolveError> {
    let bytes = crate::case::read_document(path)?;
    let source: Source = serde_json::from_slice(&bytes)
        .map_err(|error| SolveError::InvalidCase(error.to_string()))?;
    let deck = inspect(source.format, &source.source, Some(source.units))
        .map_err(|error| SolveError::InvalidCase(error.to_string()))?;
    if !deck.can_solve() {
        return Err(SolveError::InvalidCase(deck.refusals.join(". ")));
    }
    let (_, mut mesh) = match source.format {
        ImportFormat::AbaqusInp => convert(&deck.cards, source.units),
        ImportFormat::AnsysCdb => archive_case(&deck.cards, &deck.geometry, source.units),
    }
    .map_err(SolveError::InvalidCase)?;
    mesh.sha256 = isogaze_core::project::sha256_bytes(&bytes);
    Ok(mesh)
}

fn float(s: &str) -> Result<f64, String> {
    s.trim()
        .replace(['d', 'D'], "E")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("Expected a finite number, got {s}"))
}

fn id(s: &str) -> Result<u64, String> {
    s.trim()
        .parse::<u64>()
        .ok()
        .filter(|&n| n > 0 && n <= i32::MAX as u64)
        .ok_or_else(|| format!("Expected a positive integer label, got {s}"))
}

fn fields(row: &str) -> Vec<&str> {
    row.trim_end_matches(',')
        .split(',')
        .map(str::trim)
        .collect()
}

fn one(card: &Card) -> Result<&str, String> {
    let [value] = card.records.as_slice() else {
        return Err(format!("{} expects exactly one data record", card.keyword));
    };
    Ok(value)
}

fn options(card: &Card, allowed: &[&str]) -> Result<BTreeMap<String, String>, String> {
    let mut options = BTreeMap::new();
    for field in card.header.split(',').skip(1) {
        let (key, value) = field.trim().split_once('=').unwrap_or((field.trim(), ""));
        let key = key.trim().to_ascii_uppercase();
        let value = value.trim().to_ascii_uppercase();
        if !allowed.contains(&key.as_str())
            || value.len() > 80
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || options.insert(key.clone(), value).is_some()
        {
            return Err(format!(
                "Line {}: unsupported or duplicate option {field} on {}",
                card.line, card.keyword
            ));
        }
    }
    Ok(options)
}

pub(super) fn labels(card: &Card, generate: bool) -> Result<BTreeSet<u64>, String> {
    let mut result = BTreeSet::new();
    for row in &card.records {
        let values = fields(row)
            .into_iter()
            .map(id)
            .collect::<Result<Vec<_>, _>>()?;
        if generate {
            let (start, end, step) = match values[..] {
                [a, b] => (a, b, 1),
                [a, b, c] => (a, b, c),
                _ => return Err("GENERATE requires start, end and optional stride".into()),
            };
            if end < start || (end - start) % step != 0 || (end - start) / step >= 500_000 {
                return Err("Invalid or oversized generated set".into());
            }
            result.extend((start..=end).step_by(step as usize));
        } else {
            result.extend(values);
        }
        if result.len() > 500_000 {
            return Err("Oversized set".into());
        }
    }
    Ok(result)
}

#[derive(Default)]
struct Model {
    nodes: BTreeMap<u64, [f64; 3]>,
    cells: BTreeMap<u64, Vec<u64>>,
    kind: String,
    sets: BTreeMap<String, BTreeSet<u64>>,
    element_sets: BTreeMap<String, BTreeSet<u64>>,
    held: BTreeMap<u64, [bool; 3]>,
    material: String,
    section: Option<(String, String)>,
    elastic: Option<(f64, f64)>,
    density: Option<f64>,
    frequency: Option<u64>,
    scaling: Option<f64>,
    step: bool,
    ended: bool,
    static_step: bool,
    force: Option<(String, usize, f64)>,
    pressure: Option<(String, usize, f64)>,
    named_sides: BTreeMap<String, (String, usize)>,
}

impl Model {
    fn read(&mut self, card: &Card) -> Result<(), String> {
        if self.ended {
            return Err("Unexpected keyword after END STEP".into());
        }
        let no_data = || {
            if card.records.is_empty() {
                Ok(())
            } else {
                Err(format!("Unexpected records after {}", card.keyword))
            }
        };
        let required = |map: &BTreeMap<String, String>, key: &str| {
            map.get(key)
                .filter(|s| !s.is_empty())
                .cloned()
                .ok_or_else(|| format!("Missing {key}"))
        };
        match card.keyword.as_str() {
            "*HEADING" => {
                options(card, &[])?;
            }
            "*NODE" if !self.step => {
                let params = options(card, &["NSET"])?;
                for row in &card.records {
                    let data = fields(row);
                    let [n, x, y, z] = data[..] else {
                        return Err("Expected node label and three Cartesian coordinates".into());
                    };
                    let n = id(n)?;
                    if self
                        .nodes
                        .insert(n, [float(x)?, float(y)?, float(z)?])
                        .is_some()
                    {
                        return Err("Repeated node label".into());
                    }
                    if let Some(name) = params.get("NSET") {
                        self.sets.entry(name.clone()).or_default().insert(n);
                    }
                }
            }
            "*ELEMENT" if !self.step => {
                let params = options(card, &["TYPE", "ELSET"])?;
                let kind = required(&params, "TYPE")?;
                let count = match kind.as_str() {
                    "C3D20R" => 20,
                    "C3D10" => 10,
                    _ => {
                        return Err(format!(
                            "{kind} cannot be substituted without changing interpolation or integration"
                        ));
                    }
                };
                if !self.kind.is_empty() && self.kind != kind {
                    return Err("Mixed element formulations require separate bodies".into());
                }
                self.kind = kind;
                let mut record = Vec::new();
                for row in &card.records {
                    for field in fields(row) {
                        record.push(id(field)?);
                    }
                    if record.len() < count + 1 && row.ends_with(',') {
                        continue;
                    }
                    if record.len() != count + 1 {
                        return Err(format!("{} requires {count} nodes", self.kind));
                    }
                    let element = record[0];
                    if self.cells.insert(element, record[1..].to_vec()).is_some() {
                        return Err("Repeated element label".into());
                    }
                    if let Some(name) = params.get("ELSET") {
                        self.element_sets
                            .entry(name.clone())
                            .or_default()
                            .insert(element);
                    }
                    record.clear();
                }
                if !record.is_empty() {
                    return Err("Incomplete element continuation".into());
                }
            }
            "*NSET" | "*ELSET" if !self.step => {
                let key = &card.keyword[1..];
                let params = options(card, &[key, "GENERATE"])?;
                let name = required(&params, key)?;
                let values = labels(card, params.contains_key("GENERATE"))?;
                let sets = if key == "NSET" {
                    &mut self.sets
                } else {
                    &mut self.element_sets
                };
                sets.entry(name).or_default().extend(values);
            }
            "*MATERIAL" if self.material.is_empty() && !self.step => {
                no_data()?;
                self.material = required(&options(card, &["NAME"])?, "NAME")?;
            }
            "*ELASTIC" if !self.material.is_empty() && self.elastic.is_none() && !self.step => {
                let params = options(card, &["TYPE"])?;
                if params
                    .get("TYPE")
                    .is_some_and(|t| t != "ISOTROPIC" && t != "ISO")
                {
                    return Err("Anisotropic stiffness requires the original local axes".into());
                }
                let row = fields(one(card)?);
                let [e, nu] = row[..] else {
                    return Err("Require one isotropic elastic pair".into());
                };
                self.elastic = Some((float(e)?, float(nu)?));
            }
            "*DENSITY" if self.density.is_none() && !self.material.is_empty() && !self.step => {
                options(card, &[])?;
                self.density = Some(float(one(card)?.trim_end_matches(','))?);
            }
            "*SOLID SECTION" if self.section.is_none() && !self.step => {
                no_data()?;
                let params = options(card, &["MATERIAL", "ELSET"])?;
                self.section = Some((required(&params, "MATERIAL")?, required(&params, "ELSET")?));
            }
            "*BOUNDARY" if !self.step || self.static_step => {
                options(card, &[])?;
                for row in &card.records {
                    let cols = fields(row);
                    if !(2..=4).contains(&cols.len()) || (cols.len() == 4 && float(cols[3])? != 0.)
                    {
                        return Err("Only fixed translations can be converted".into());
                    }
                    let start = id(cols[1])?;
                    let end = if cols.len() > 2 { id(cols[2])? } else { start };
                    if start > end || end > 3 {
                        return Err("Unsupported constrained degree of freedom".into());
                    }
                    let name = cols[0].to_ascii_uppercase();
                    let members = self
                        .sets
                        .get(&name)
                        .ok_or("A fixed support needs a node set over complete faces")?;
                    for &node in members {
                        self.held.entry(node).or_default()[start as usize - 1..end as usize]
                            .fill(true);
                    }
                }
            }
            "*STEP" if !self.step => {
                options(card, &[])?;
                no_data()?;
                self.step = true;
            }
            "*FREQUENCY" if self.step && self.frequency.is_none() && !self.static_step => {
                options(card, &[])?;
                let row = fields(one(card)?);
                self.frequency = Some(id(row[0])?);
                if let [_, "", "", target] = row[..] {
                    self.scaling = Some(float(target)?);
                } else if row.len() != 1 {
                    return Err(
                        "Frequency bands and shift controls require explicit translation".into(),
                    );
                }
            }
            "*STATIC" if self.step && !self.static_step && self.frequency.is_none() => {
                options(card, &[])?;
                no_data()?;
                self.static_step = true;
            }
            "*SURFACE" if !self.step => {
                let params = options(card, &["NAME", "TYPE"])?;
                if params.get("TYPE").is_some_and(|v| v != "ELEMENT") {
                    return Err("A node surface does not identify element pressure faces".into());
                }
                let row = fields(one(card)?);
                let [set, side] = row[..] else {
                    return Err("Supply one element set and face per pressure surface".into());
                };
                let side = id(side.strip_prefix('S').ok_or("Expected S1 through S6")?)?;
                let name = required(&params, "NAME")?;
                if side > 6
                    || self
                        .named_sides
                        .insert(name, (set.to_ascii_uppercase(), side as usize - 1))
                        .is_some()
                {
                    return Err("Repeated surface or invalid side".into());
                }
            }
            "*DSLOAD" if self.static_step && self.force.is_none() && self.pressure.is_none() => {
                options(card, &[])?;
                let row = fields(one(card)?);
                let [target, "P", value] = row[..] else {
                    return Err(
                        "Only uniform pressure on a named element surface can be translated".into(),
                    );
                };
                let (set, side) = self
                    .named_sides
                    .get(&target.to_ascii_uppercase())
                    .ok_or("Unknown pressure surface")?;
                self.pressure = Some((set.clone(), *side, float(value)?));
            }
            "*DLOAD" if self.static_step && self.force.is_none() && self.pressure.is_none() => {
                options(card, &[])?;
                let row = fields(one(card)?);
                let [set, side, magnitude] = row[..] else {
                    return Err("Need element set, pressure side P1–P6 and pressure".into());
                };
                let side = side.strip_prefix('P').ok_or(
                    "Only constant normal pressure on explicit element faces is supported",
                )?;
                let side = id(side)?;
                if side > 6 {
                    return Err("Unknown pressure side".into());
                }
                self.pressure = Some((
                    set.to_ascii_uppercase(),
                    side as usize - 1,
                    float(magnitude)?,
                ));
            }
            "*CLOAD" if self.static_step && self.force.is_none() && self.pressure.is_none() => {
                options(card, &[])?;
                let row = fields(one(card)?);
                let [target, axis, magnitude] = row[..] else {
                    return Err("Expected one nodal load".into());
                };
                let axis = id(axis)?;
                if axis > 3 {
                    return Err("Moments are not point forces".into());
                }
                self.force = Some((
                    target.to_ascii_uppercase(),
                    axis as usize - 1,
                    float(magnitude)?,
                ));
            }
            "*NODE FILE" if self.step => {
                options(card, &[])?;
                if !one(card)?.eq_ignore_ascii_case("U") {
                    return Err("Only displacement fields are available for this request".into());
                }
            }
            "*END STEP" if self.step => {
                options(card, &[])?;
                no_data()?;
                self.ended = true;
            }
            _ => {
                return Err(format!(
                    "Unmapped or out-of-order {} changes the model or solution controls",
                    card.keyword
                ));
            }
        }
        Ok(())
    }
}

pub(crate) fn convert(cards: &[Card], units: UnitSystem) -> Result<(Value, SolidMesh), String> {
    let mut model = Model::default();
    for card in cards {
        model
            .read(card)
            .map_err(|e| format!("Line {} {}: {e}", card.line, card.keyword))?;
    }
    model.native(units)
}

impl Model {
    fn native(self, units: UnitSystem) -> Result<(Value, SolidMesh), String> {
        if !self.ended || self.cells.is_empty() || self.nodes.is_empty() || self.held.is_empty() {
            return Err("Supply nodes, solid connectivity, supports and a complete step".into());
        }
        let (material, set) = self.section.ok_or("A solid section is required")?;
        if material != self.material
            || self
                .element_sets
                .get(&set)
                .is_none_or(|members| !members.iter().copied().eq(self.cells.keys().copied()))
        {
            return Err("The section must assign the declared material to every element".into());
        }
        if self
            .sets
            .values()
            .flatten()
            .any(|n| !self.nodes.contains_key(n))
            || self
                .element_sets
                .values()
                .flatten()
                .any(|e| !self.cells.contains_key(e))
        {
            return Err("Set refers to an absent entity".into());
        }
        let (length, stress, density) = match units {
            UnitSystem::Si => (1., 1., 1.),
            UnitSystem::MmNS => (1e-3, 1e6, 1e12),
        };
        let (young, nu) = self.elastic.ok_or("Specify isotropic elastic data")?;
        let mut mat = json!({"name":"imported","elastic":{"young_modulus_pa":young*stress,"poisson_ratio":nu}});
        if let Some(rho) = self.density {
            mat["density_kg_m3"] = json!(rho * density);
        }
        let index: BTreeMap<_, _> = self
            .nodes
            .keys()
            .enumerate()
            .map(|(i, &label)| (label, i))
            .collect();
        let points = self
            .nodes
            .values()
            .map(|p| p.map(|v| v * length))
            .collect::<Vec<_>>();
        let mut cells = Vec::new();
        let mut used = BTreeSet::new();
        for nodes in self.cells.values() {
            let cell = nodes
                .iter()
                .map(|n| {
                    index
                        .get(n)
                        .copied()
                        .ok_or_else(|| format!("Missing node {n}"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            if cell.iter().collect::<BTreeSet<_>>().len() != cell.len() {
                return Err("Collapsed element connectivity is unsupported".into());
            }
            used.extend(cell.iter().copied());
            cells.push(cell);
        }
        if used.len() != points.len() {
            return Err("Unattached nodes require an explicit connection".into());
        }
        let elements = match self.kind.as_str() {
            "C3D20R" => Elements::QuadraticHexahedra(
                cells
                    .into_iter()
                    .map(|v| v.try_into().expect("checked connectivity"))
                    .collect(),
            ),
            "C3D10" => Elements::QuadraticTetrahedra(
                cells
                    .into_iter()
                    .map(|v| v.try_into().expect("checked connectivity"))
                    .collect(),
            ),
            _ => return Err("Unknown element formulation".into()),
        };
        let mut mesh = SolidMesh {
            points,
            elements,
            volumes: vec![(
                RegionName::new("regions", "solid").map_err(|e| e.to_string())?,
                (0..self.cells.len()).collect(),
            )],
            surfaces: vec![],
            sha256: String::new(),
        };
        let mut incidence = BTreeMap::new();
        for element in 0..self.cells.len() {
            for side in 0..mesh.sides_per_element() {
                let mut key = side_nodes(&mesh.elements, element, side);
                key.sort_unstable();
                let entry = incidence.entry(key).or_insert((0, element, side));
                entry.0 += 1;
                if entry.0 > 2 {
                    return Err("Non-manifold element interface".into());
                }
            }
        }
        let boundary: Vec<_> = incidence
            .into_values()
            .filter_map(|(count, element, side)| (count == 1).then_some((element, side)))
            .collect();
        let mut conditions = Vec::new();
        let mut covered = BTreeSet::new();
        for axis in 0..3 {
            let nodes = self
                .held
                .iter()
                .filter(|(_, axes)| axes[axis])
                .map(|(n, _)| index[n])
                .collect::<BTreeSet<_>>();
            if nodes.is_empty() {
                continue;
            }
            let name = format!("fixed_{axis}");
            let surface = surface(&mesh, &boundary, &nodes, &name)?;
            covered.extend(surface.sides.iter().copied());
            let axis_name = ["x", "y", "z"][axis];
            conditions.push(json!({"region":name,"condition":"fixed","axes":[axis_name]}));
            mesh.surfaces.push(surface);
        }
        let mut step;
        let mut outputs = Vec::new();
        if let Some(count) = self.frequency {
            if self.density.is_none()
                || count > 128
                || self.scaling.is_some_and(|t| t <= 0. || t > 1.0)
            {
                return Err("Frequency needs density, 1–128 modes and a positive mass scaling time if present".into());
            }
            step = json!({"name":"modes","analysis":"frequency","modes":count});
            if let Some(time) = self.scaling {
                step["mass_scaling_time_s"] = json!(time);
            }
            for mode in 1..=count {
                outputs.push(json!({"name":format!("frequency_{mode}"),"step":"modes","quantity":"natural_frequency","relative_accuracy":0.01,"mode":mode}));
            }
        } else if let Some((name, side, value)) = self.pressure {
            let selected = self
                .element_sets
                .get(&name)
                .ok_or("Unknown pressure element set")?;
            if side >= mesh.sides_per_element() || selected.is_empty() {
                return Err("The loaded side is absent from this element formulation".into());
            }
            let faces = self
                .cells
                .keys()
                .enumerate()
                .filter(|(_, label)| selected.contains(label))
                .map(|(i, _)| (i, side))
                .collect::<Vec<_>>();
            let exterior = boundary.iter().copied().collect::<BTreeSet<_>>();
            if faces.iter().any(|pair| !exterior.contains(pair)) {
                return Err(
                    "Pressure on an internal interface cannot be exported as an exterior load"
                        .into(),
                );
            }
            covered.extend(faces.iter().copied());
            mesh.surfaces.push(make_surface(&mesh, faces, "loaded")?);
            conditions
                .push(json!({"region":"loaded","condition":"pressure","pressure_pa":value*stress}));
            step = json!({"name":"load","analysis":"static","displacement":"small"});
            outputs.push(json!({"name":"movement","step":"load","quantity":"displacement","relative_accuracy":0.01,"region":"loaded","component":"magnitude","statistic":"maximum"}));
        } else {
            let (set, axis, force) = self
                .force
                .ok_or("Static analysis requires an applied nodal load")?;
            let ids = self
                .sets
                .get(&set)
                .ok_or("Surface force requires a complete named node set")?;
            let nodes = ids.iter().map(|n| index[n]).collect::<BTreeSet<_>>();
            let tip = surface(&mesh, &boundary, &nodes, "loaded")?;
            if tip
                .measure
                .node_share
                .values()
                .any(|&weight| (weight * nodes.len() as f64 - 1.).abs() > 1e-8)
            {
                return Err("Equal point loads do not match the integrated traction weights. Keep the original nodal forces.".into());
            }
            let mut total = [0.; 3];
            total[axis] = force * nodes.len() as f64;
            covered.extend(tip.sides.iter().copied());
            mesh.surfaces.push(tip);
            conditions.push(json!({"region":"loaded","condition":"surface_force","force_n":total}));
            step = json!({"name":"load","analysis":"static","displacement":"small"});
            outputs.push(json!({"name":"movement","step":"load","quantity":"displacement","relative_accuracy":0.01,"region":"loaded","component":(["x","y","z"][axis]),"statistic":"mean"}));
        }
        let remaining = boundary
            .into_iter()
            .filter(|side| !covered.contains(side))
            .collect::<Vec<_>>();
        if !remaining.is_empty() {
            mesh.surfaces
                .push(make_surface(&mesh, remaining, "unloaded")?);
            conditions.push(json!({"region":"unloaded","condition":"free"}));
        }
        step["conditions"] = json!(conditions);
        let document = json!({"version":3,"intent":"Solve the imported structural model with its original support degrees of freedom.","materials":[mat],"bodies":[{"name":"part","regions":["solid"],"material":"imported"}],"steps":[step],"outputs":outputs});
        CaseDocument::parse(&serde_json::to_vec(&document).map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
        Ok((document, mesh))
    }
}

fn surface(
    mesh: &SolidMesh,
    boundary: &[(usize, usize)],
    nodes: &BTreeSet<usize>,
    name: &str,
) -> Result<SolidSurface, String> {
    let sides = boundary
        .iter()
        .copied()
        .filter(|&(element, side)| {
            side_nodes(&mesh.elements, element, side)
                .iter()
                .all(|i| nodes.contains(i))
        })
        .collect::<Vec<_>>();
    let surface = make_surface(mesh, sides, name)?;
    if &surface.measure.nodes != nodes {
        return Err(format!(
            "The {name} set is not a union of complete exterior faces"
        ));
    }
    Ok(surface)
}

fn make_surface(
    mesh: &SolidMesh,
    sides: Vec<(usize, usize)>,
    name: &str,
) -> Result<SolidSurface, String> {
    let faces = sides
        .iter()
        .map(|&(element, side)| side_nodes(&mesh.elements, element, side))
        .collect::<Vec<_>>();
    if faces.is_empty() {
        return Err(format!("No matching exterior faces for {name}"));
    }
    Ok(SolidSurface {
        name: RegionName::new("regions", name).map_err(|e| e.to_string())?,
        sides,
        measure: SurfaceMeasure::of(&mesh.points, &faces),
    })
}

pub(super) fn archive_case(
    cards: &[Card],
    geometry: &super::Geometry,
    units: UnitSystem,
) -> Result<(Value, SolidMesh), String> {
    let mut model = Model {
        kind: "C3D10".into(),
        material: "MAT".into(),
        ..Model::default()
    };
    let mut material_id = None;
    let mut modal = false;
    let mut saw_elements = false;
    for card in cards {
        let cols = fields(&card.header);
        let reason = |text: &str| format!("Line {} {}: {text}", card.line, card.keyword);
        if model.ended && !matches!(card.keyword.as_str(), "FINISH" | "/COM") {
            return Err(reason(
                "A second step or postprocessing instruction needs review",
            ));
        }
        match card.keyword.as_str() {
            "/PREP7" | "/SOLU" | "/COM" | "/TITLE" | "FINISH" | "CMBLOCK" => {}
            "ET" if cols.len() == 3 && matches!(cols[2], "187" | "SOLID187") => {}
            "NBLOCK" if !model.step && model.nodes.is_empty() => {
                for node in &geometry.nodes {
                    if model.nodes.insert(node.id, node.coords).is_some() {
                        return Err(reason("Duplicate node label"));
                    }
                }
            }
            "EBLOCK" if !model.step && !saw_elements => {
                saw_elements = true;
                for element in &geometry.elements {
                    if !matches!(element.element_type.as_str(), "187" | "SOLID187")
                        || element.nodes.len() != 10
                    {
                        return Err(reason(
                            "Require a ten-node SOLID187 with standard connectivity",
                        ));
                    }
                    if model
                        .cells
                        .insert(element.id, element.nodes.clone())
                        .is_some()
                    {
                        return Err(reason("Duplicate element label"));
                    }
                    let material = *geometry
                        .material_by_element
                        .get(&element.id)
                        .ok_or_else(|| reason("Missing element material"))?;
                    if material_id.replace(material).is_some_and(|m| m != material) {
                        return Err(reason("Mixed solid materials"));
                    }
                }
            }
            "MP" if cols.len() == 4 && matches!(cols[1], "EX" | "NUXY" | "PRXY" | "DENS") => {}
            "ANTYPE" if !model.step && cols.len() == 2 && matches!(cols[1], "2" | "MODAL") => {
                modal = true;
                model.step = true;
            }
            "MODOPT"
                if modal && cols.len() == 3 && cols[1] == "LANB" && model.frequency.is_none() =>
            {
                model.frequency = Some(id(cols[2])?);
            }
            "D" if (3..=4).contains(&cols.len()) => {
                if cols.len() == 4 && float(cols[3])? != 0. {
                    return Err(reason("Only zero support values are available"));
                }
                let axes = match cols[2] {
                    "UX" => [true, false, false],
                    "UY" => [false, true, false],
                    "UZ" => [false, false, true],
                    "ALL" => [true; 3],
                    _ => return Err(reason("Only translational supports are available")),
                };
                let nodes = if let Ok(node) = id(cols[1]) {
                    vec![node]
                } else {
                    geometry
                        .components
                        .get(&format!("NODE:{}", cols[1]))
                        .ok_or_else(|| reason("No component for support"))?
                        .iter()
                        .map(|&node| {
                            u64::try_from(node)
                                .map_err(|_| reason("Compressed component needs expansion"))
                        })
                        .collect::<Result<Vec<_>, _>>()?
                };
                for node in nodes {
                    if !model.nodes.contains_key(&node) {
                        return Err(reason("Unknown support node"));
                    }
                    let held = model.held.entry(node).or_default();
                    for axis in 0..3 {
                        held[axis] |= axes[axis];
                    }
                }
            }
            "SOLVE" if modal && model.frequency.is_some() && cols.len() == 1 => model.ended = true,
            _ => {
                return Err(reason(
                    "No verified equivalent for this command or its options",
                ));
            }
        }
    }
    let material = material_id.ok_or("No solid elements with assigned properties")?;
    let props = geometry
        .material_properties
        .get(&material.to_string())
        .ok_or("Missing material properties")?;
    let e = *props.get("EX").ok_or("Missing isotropic stiffness")?;
    let nu = *props
        .get("PRXY")
        .or_else(|| props.get("NUXY"))
        .ok_or("Missing Poisson ratio")?;
    model.elastic = Some((e, nu));
    model.density = props.get("DENS").copied();
    model
        .element_sets
        .insert("SOLID".into(), model.cells.keys().copied().collect());
    model.section = Some(("MAT".into(), "SOLID".into()));
    model.native(units)
}

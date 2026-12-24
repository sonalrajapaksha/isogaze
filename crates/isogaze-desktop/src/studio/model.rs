use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use isogaze_core::project::sha256_bytes;
use isogaze_pipeline::{
    Body, Change, ChangeId, ChangeKind, ChangeState, Curve, Edge, EdgeId, Face, FaceId, Finding,
    GeometryDocument, GeometryView, LengthUnit, Part, PartId, SourceFormat, Surface,
};
use thiserror::Error;

pub const DOCUMENT_FILE: &str = "geometry.json";
pub const VIEW_FILE: &str = "view.json";

#[derive(Debug, Error)]
pub enum OpenError {
    #[error("{} is not a shape Isogaze can open. Choose a STEP file or a geometry.json file.", .0.display())]
    UnknownFormat(PathBuf),
    #[error("{} is a STEP file. Reading STEP needs the geometry service, which this build does not have yet.", .0.display())]
    NeedsGeometryService(PathBuf),
    #[error("Could not read {}: {message}", path.display())]
    Unreadable { path: PathBuf, message: String },
    #[error("The picture in {} belongs to another shape. Read the shape again.", .0.display())]
    OtherSource(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Picked {
    Part(PartId),
    Face(FaceId),
    Edge(EdgeId),
}

#[derive(Debug, Clone, PartialEq)]
pub struct NamedRegion {
    pub name: String,
    pub faces: Vec<Face>,
}

#[derive(Debug, Clone)]
pub struct CadModel {
    pub path: PathBuf,
    pub key: String,
    pub document: GeometryDocument,
    pub view: GeometryView,
    pub regions: Vec<NamedRegion>,
    pub decisions: BTreeMap<ChangeId, ChangeState>,
    pub hidden: BTreeSet<PartId>,
    face_index: HashMap<FaceId, usize>,
    edge_index: HashMap<EdgeId, usize>,
    body_part: HashMap<String, PartId>,
}

impl CadModel {
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase);
        match extension.as_deref() {
            Some("json") => Self::read(path),
            Some("step" | "stp") => Err(OpenError::NeedsGeometryService(path.to_path_buf())),
            _ => Err(OpenError::UnknownFormat(path.to_path_buf())),
        }
    }

    fn read(path: &Path) -> Result<Self, OpenError> {
        let unreadable = |path: &Path, error: &dyn std::fmt::Display| OpenError::Unreadable {
            path: path.to_path_buf(),
            message: error.to_string(),
        };
        let document = GeometryDocument::read(path).map_err(|error| unreadable(path, &error))?;
        let view_path = path.with_file_name(VIEW_FILE);
        let view =
            GeometryView::read(&view_path).map_err(|error| unreadable(&view_path, &error))?;
        Self::new(path.to_path_buf(), document, view)
    }

    pub fn new(
        path: PathBuf,
        document: GeometryDocument,
        view: GeometryView,
    ) -> Result<Self, OpenError> {
        if document.source.sha256 != view.source_sha256 {
            return Err(OpenError::OtherSource(path));
        }
        let unreadable = |error: serde_json::Error| OpenError::Unreadable {
            path: path.clone(),
            message: error.to_string(),
        };
        let mut content = serde_json::to_vec(&document).map_err(unreadable)?;
        content.extend(serde_json::to_vec(&view).map_err(unreadable)?);
        Ok(Self {
            key: sha256_bytes(&content),
            face_index: index(document.faces.iter().map(|face| &face.id)),
            edge_index: index(document.edges.iter().map(|edge| &edge.id)),
            body_part: document
                .bodies
                .iter()
                .map(|body| (body.id.0.clone(), body.part.clone()))
                .collect(),
            regions: Vec::new(),
            decisions: BTreeMap::new(),
            hidden: BTreeSet::new(),
            path,
            document,
            view,
        })
    }

    pub fn face(&self, id: &FaceId) -> Option<&Face> {
        self.document.faces.get(*self.face_index.get(id)?)
    }

    pub fn edge(&self, id: &EdgeId) -> Option<&Edge> {
        self.document.edges.get(*self.edge_index.get(id)?)
    }

    pub fn part_of_body(&self, body: &str) -> Option<&Part> {
        self.document.part(self.body_part.get(body)?)
    }

    pub fn part_of(&self, picked: &Picked) -> Option<&Part> {
        match picked {
            Picked::Part(id) => self.document.part(id),
            Picked::Face(id) => self.part_of_body(&self.face(id)?.body.0),
            Picked::Edge(id) => self.part_of_body(&self.edge(id)?.body.0),
        }
    }

    pub fn is_shown(&self, part: &PartId) -> bool {
        let mut next = Some(part);
        while let Some(id) = next {
            if self.hidden.contains(id) {
                return false;
            }
            next = self.document.part(id).and_then(|part| part.parent.as_ref());
        }
        true
    }

    pub fn body_is_shown(&self, body: &str) -> bool {
        self.body_part
            .get(body)
            .is_none_or(|part| self.is_shown(part))
    }

    pub fn face_colour(&self, face: &Face) -> [u8; 3] {
        const UNPAINTED: [u8; 3] = [150, 160, 172];
        if let Some(colour) = face.colour.as_ref().and_then(|colour| rgb(&colour.0)) {
            return colour;
        }
        let mut part = self.part_of_body(&face.body.0);
        while let Some(current) = part {
            if let Some(colour) = current.colour.as_ref().and_then(|colour| rgb(&colour.0)) {
                return colour;
            }
            part = current
                .parent
                .as_ref()
                .and_then(|parent| self.document.part(parent));
        }
        UNPAINTED
    }

    pub fn part_colour(&self, part: &Part) -> Option<[u8; 3]> {
        part.colour.as_ref().and_then(|colour| rgb(&colour.0))
    }

    pub fn bounds(&self) -> Option<([f64; 3], [f64; 3])> {
        self.view
            .faces
            .iter()
            .flat_map(|face| &face.points_m)
            .chain(self.view.edges.iter().flat_map(|edge| &edge.points_m))
            .fold(None, |bounds, point| {
                let (low, high) = bounds.unwrap_or((*point, *point));
                Some((
                    std::array::from_fn(|axis| low[axis].min(point[axis])),
                    std::array::from_fn(|axis| high[axis].max(point[axis])),
                ))
            })
    }

    pub fn volume_m3(&self) -> Option<f64> {
        self.document.bodies.iter().map(|body| body.volume_m3).sum()
    }

    pub fn area_m2(&self) -> f64 {
        self.document.bodies.iter().map(|body| body.area_m2).sum()
    }

    pub fn units(&self) -> Units {
        Units {
            symbol: match self.document.source.unit {
                LengthUnit::Micrometre => "µm",
                LengthUnit::Millimetre => "mm",
                LengthUnit::Centimetre => "cm",
                LengthUnit::Metre => "m",
                LengthUnit::Inch => "in",
                LengthUnit::Foot => "ft",
                LengthUnit::Other => "units",
            },
            metres: self.document.source.metres_per_unit,
        }
    }

    pub fn name_region(&mut self, name: &str, faces: &[FaceId]) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Give the region a name.".into());
        }
        if faces.is_empty() {
            return Err("Pick at least one face first.".into());
        }
        let faces = faces
            .iter()
            .map(|id| {
                self.face(id)
                    .cloned()
                    .ok_or_else(|| format!("{id} is not in this shape."))
            })
            .collect::<Result<Vec<_>, _>>()?;
        match self.regions.iter_mut().find(|region| region.name == name) {
            Some(region) => region.faces = faces,
            None => self.regions.push(NamedRegion {
                name: name.to_owned(),
                faces,
            }),
        }
        Ok(())
    }

    pub fn state_of(&self, change: &Change) -> ChangeState {
        self.decisions
            .get(&change.id)
            .copied()
            .unwrap_or(change.state)
    }

    pub fn decide(&mut self, id: &ChangeId, state: ChangeState) {
        if self
            .document
            .changes
            .iter()
            .any(|change| change.id == *id && change.state == ChangeState::Proposed)
        {
            self.decisions.insert(id.clone(), state);
        }
    }

    pub fn decide_kind(&mut self, kind: ChangeKind, state: ChangeState) {
        let ids: Vec<_> = self
            .document
            .changes
            .iter()
            .filter(|change| change.kind == kind)
            .map(|change| change.id.clone())
            .collect();
        for id in ids {
            self.decide(&id, state);
        }
    }

    pub fn findings_of(&self, picked: &Picked) -> impl Iterator<Item = &Finding> {
        self.document
            .findings
            .iter()
            .filter(move |finding| match picked {
                Picked::Part(_) => false,
                Picked::Face(id) => finding.faces.contains(id),
                Picked::Edge(id) => finding.edges.contains(id),
            })
    }

    pub fn is_parametric(&self) -> bool {
        self.document.source.format == SourceFormat::Build123d
    }

    pub fn bodies_of<'a>(&'a self, part: &'a PartId) -> impl Iterator<Item = &'a Body> {
        self.document
            .bodies
            .iter()
            .filter(move |body| body.part == *part)
    }

    pub fn face_title(&self, face: &Face) -> String {
        let units = self.units();
        match &face.surface {
            Surface::Plane {} => format!("Flat face {}", face.id),
            Surface::Cylinder {
                radius_m, hollow, ..
            } => format!(
                "{} Ø{} {}",
                if *hollow { "Hole" } else { "Round face" },
                units.length(2. * radius_m),
                face.id
            ),
            Surface::Cone { .. } => format!("Cone {}", face.id),
            Surface::Sphere { .. } => format!("Sphere {}", face.id),
            Surface::Torus { .. } => format!("Torus {}", face.id),
            Surface::Freeform { .. } => format!("Free-form face {}", face.id),
        }
    }

    pub fn edge_title(&self, edge: &Edge) -> String {
        let units = self.units();
        match &edge.curve {
            Curve::Line { .. } => format!("Straight edge {}", edge.id),
            Curve::Circle { radius_m, .. } => {
                format!("Round edge Ø{} {}", units.length(2. * radius_m), edge.id)
            }
            Curve::Freeform { .. } => format!("Free-form edge {}", edge.id),
        }
    }

    pub fn title(&self, picked: &Picked) -> Option<String> {
        match picked {
            Picked::Part(id) => self.document.part(id).map(|part| part.name.clone()),
            Picked::Face(id) => self.face(id).map(|face| self.face_title(face)),
            Picked::Edge(id) => self.edge(id).map(|edge| self.edge_title(edge)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Units {
    pub symbol: &'static str,
    pub metres: f64,
}

impl Units {
    pub fn length(self, metres: f64) -> String {
        format!("{} {}", number(metres / self.metres), self.symbol)
    }

    pub fn area(self, square_metres: f64) -> String {
        format!(
            "{} {}²",
            number(square_metres / self.metres.powi(2)),
            self.symbol
        )
    }

    pub fn volume(self, cubic_metres: f64) -> String {
        format!(
            "{} {}³",
            number(cubic_metres / self.metres.powi(3)),
            self.symbol
        )
    }

    pub fn point(self, point: [f64; 3]) -> String {
        let [x, y, z] = point.map(|value| number(value / self.metres));
        format!("{x}, {y}, {z} {}", self.symbol)
    }
}

pub fn number(value: f64) -> String {
    if value == 0. {
        return "0".into();
    }
    let digits = (4 - value.abs().log10().floor() as i32).clamp(0, 9) as usize;
    if value.abs() >= 1e7 || value.abs() < 1e-5 {
        return format!("{value:.4e}");
    }
    let text = format!("{value:.digits$}");
    if text.contains('.') {
        let short = text.trim_end_matches('0').trim_end_matches('.');
        return if short == "-0" { "0" } else { short }.to_owned();
    }
    text
}

fn rgb(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    if digits.len() < 6 || !digits.is_ascii() {
        return None;
    }
    let channel = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

fn index<'a, T: Clone + Eq + std::hash::Hash + 'a>(
    ids: impl Iterator<Item = &'a T>,
) -> HashMap<T, usize> {
    ids.enumerate().map(|(at, id)| (id.clone(), at)).collect()
}

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use isogaze_core::project::sha256_bytes;
use isogaze_core::sidecar::{keep_copy, replace_regular};
use isogaze_pipeline::{
    Body, Change, ChangeId, ChangeKind, ChangeState, Curve, Edge, EdgeId, Face, FaceId, Finding,
    GeometryDocument, GeometryJob, GeometryLimits, GeometryResult, GeometryView, LengthUnit, Part,
    PartId, Region, RegionDocument, RegionMatch, RegionOutcome, SolveError, SourceFormat, Surface,
};
use thiserror::Error;

pub const DOCUMENT_FILE: &str = "geometry.json";
pub const VIEW_FILE: &str = "view.json";
pub const NAMES_FILE: &str = "names.json";

#[derive(serde::Deserialize)]
struct DraftNames {
    regions: BTreeMap<String, Vec<FaceId>>,
}

#[derive(Debug, Error)]
pub enum OpenError {
    #[error("{} is not a shape Isogaze can open. Choose a STEP file or a geometry.json file.", .0.display())]
    UnknownFormat(PathBuf),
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

#[derive(Debug, Clone)]
pub struct UnmatchedRegions {
    record: RegionDocument,
    pub report: Vec<RegionMatch>,
    pub assigned: BTreeMap<String, Vec<FaceId>>,
}

#[derive(Debug, Clone)]
pub struct CadModel {
    pub path: PathBuf,
    pub key: String,
    pub document: GeometryDocument,
    pub view: GeometryView,
    regions: Option<RegionDocument>,
    pub unmatched: Option<UnmatchedRegions>,
    pub draft_regions: Vec<Region>,
    pub repaired: Option<Vec<u8>>,
    pub reviewed_path: PathBuf,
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
        let mut model = Self::new(path.to_path_buf(), document, view)?;
        if let Ok(bytes) = std::fs::read(path.with_file_name(NAMES_FILE)) {
            let names: DraftNames =
                serde_json::from_slice(&bytes).map_err(|error| unreadable(path, &error))?;
            model.name_draft_regions(names.regions);
        }
        model.with_saved_regions()
    }

    pub fn name_draft_regions(&mut self, regions: BTreeMap<String, Vec<FaceId>>) {
        self.draft_regions = regions
            .into_iter()
            .map(|(name, faces)| Region { name, faces })
            .collect();
    }

    pub fn from_step(path: PathBuf, result: GeometryResult) -> Result<Self, OpenError> {
        Self::new(path, result.document, result.view)?.with_saved_regions()
    }

    pub fn repaired(path: PathBuf, result: GeometryResult) -> Result<Self, OpenError> {
        let mut model = Self::new(path, result.document, result.view)?;
        model.repaired = Some(result.shape);
        Ok(model)
    }

    pub fn can_be_repaired(&self) -> bool {
        super::service::is_step(&self.path)
    }

    fn region_file(&self) -> PathBuf {
        self.path.with_extension("regions.json")
    }

    fn with_saved_regions(mut self) -> Result<Self, OpenError> {
        let path = self.region_file();
        if path.exists() {
            let record = RegionDocument::read(&path).map_err(|error| OpenError::Unreadable {
                path,
                message: error.to_string(),
            })?;
            self.take_regions(record);
        }
        Ok(self)
    }

    pub fn take_regions(&mut self, record: RegionDocument) {
        let report = record.match_with(&self.document, &BTreeMap::new());
        let matches = report.regions.clone();
        let carried = report.accepted().and_then(|regions| {
            RegionDocument::record(self.document.clone(), BTreeMap::new(), regions)
        });
        match carried {
            Ok(mut carried) => {
                carried.assignments = record.assignments;
                self.regions = Some(carried);
                self.unmatched = None;
            }
            Err(_) => {
                self.regions = None;
                self.unmatched = Some(UnmatchedRegions {
                    record,
                    report: matches,
                    assigned: BTreeMap::new(),
                });
            }
        }
    }

    pub fn current_regions(&self) -> Option<RegionDocument> {
        self.regions
            .clone()
            .or_else(|| Some(self.unmatched.as_ref()?.record.clone()))
    }

    pub fn regions(&self) -> &[Region] {
        self.regions
            .as_ref()
            .map_or(&self.draft_regions, |record| &record.regions)
    }

    pub fn region_faces(&self, name: &str) -> Vec<FaceId> {
        if let Some(region) = self.regions().iter().find(|region| region.name == name) {
            return region.faces.clone();
        }
        let Some(unmatched) = &self.unmatched else {
            return Vec::new();
        };
        if let Some(faces) = unmatched.assigned.get(name) {
            return faces.clone();
        }
        unmatched
            .report
            .iter()
            .find(|region| region.name == name)
            .map(|region| match &region.outcome {
                RegionOutcome::Kept { faces } | RegionOutcome::Split { faces } => faces.clone(),
                RegionOutcome::Ambiguous { candidates, .. } => candidates.clone(),
                RegionOutcome::Lost { .. } => Vec::new(),
            })
            .unwrap_or_default()
    }

    fn write_regions(shape: &Path, record: &RegionDocument) -> Result<(), String> {
        let path = shape.with_extension("regions.json");
        serde_json::to_vec(record)
            .map_err(std::io::Error::from)
            .and_then(|bytes| replace_regular(&path, &bytes))
            .map_err(|error| format!("Could not save {}: {error}", path.display()))
    }

    fn commit_regions(&mut self, record: RegionDocument) -> Result<(), String> {
        if self.repaired.is_none() {
            Self::write_regions(&self.path, &record)?;
        }
        self.regions = Some(record);
        self.unmatched = None;
        Ok(())
    }

    fn set_regions(&mut self, regions: Vec<Region>) -> Result<(), String> {
        let mut record = RegionDocument::record(self.document.clone(), BTreeMap::new(), regions)
            .map_err(|error| error.to_string())?;
        if let Some(earlier) = &self.regions {
            record.assignments.clone_from(&earlier.assignments);
        }
        self.commit_regions(record)
    }

    pub fn remove_region(&mut self, name: &str) -> Result<(), String> {
        if let Some(unmatched) = &self.unmatched {
            let mut record = unmatched.record.clone();
            record.regions.retain(|region| region.name != name);
            if self.repaired.is_none() {
                Self::write_regions(&self.path, &record)?;
            }
            self.take_regions(record);
            return Ok(());
        }
        let left = self
            .regions()
            .iter()
            .filter(|region| region.name != name)
            .cloned()
            .collect();
        self.set_regions(left)
    }

    pub fn assign_region(&mut self, name: &str, faces: Vec<FaceId>) {
        if let Some(unmatched) = &mut self.unmatched
            && !faces.is_empty()
        {
            unmatched.assigned.insert(name.to_owned(), faces);
        }
    }

    pub fn confirm_assignments(&mut self, engineer: &str, reason: &str) -> Result<(), String> {
        let Some(unmatched) = &self.unmatched else {
            return Ok(());
        };
        let record = unmatched
            .record
            .reassign(
                self.document.clone(),
                BTreeMap::new(),
                &unmatched.assigned,
                engineer,
                reason,
            )
            .map_err(|error| error.to_string())?;
        self.commit_regions(record)
    }

    pub fn save_repaired(&mut self) -> Result<PathBuf, String> {
        let shape = self.repaired.as_ref().ok_or("Nothing was repaired.")?;
        let stem = self
            .path
            .file_stem()
            .map_or_else(|| "shape".into(), |stem| stem.to_string_lossy());
        let wanted = self.path.with_file_name(format!("{stem} repaired.step"));
        let path = keep_copy(&wanted, shape)
            .map_err(|error| format!("Could not save {}: {error}", wanted.display()))?;
        if let Some(record) = self.current_regions()
            && let Err(error) = Self::write_regions(&path, &record)
        {
            return Err(format!("The STEP copy is at {}. {error}", path.display()));
        }
        self.path.clone_from(&path);
        self.repaired = None;
        Ok(path)
    }

    pub fn repair_job(&self) -> Result<GeometryJob, SolveError> {
        GeometryJob::apply(
            &self.reviewed_path,
            &self.document,
            &self.all_decisions(),
            GeometryLimits::default(),
        )
    }

    pub fn all_decisions(&self) -> BTreeMap<ChangeId, ChangeState> {
        self.document
            .changes
            .iter()
            .map(|change| (change.id.clone(), self.state_of(change)))
            .collect()
    }

    pub fn newly_accepted(&self) -> usize {
        self.document
            .changes
            .iter()
            .filter(|change| {
                change.state == ChangeState::Proposed
                    && self.state_of(change) == ChangeState::Accepted
            })
            .count()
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
            regions: None,
            unmatched: None,
            draft_regions: Vec::new(),
            repaired: None,
            decisions: BTreeMap::new(),
            hidden: BTreeSet::new(),
            reviewed_path: path.clone(),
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

    pub fn shows_nothing(&self) -> bool {
        !self
            .document
            .bodies
            .iter()
            .any(|body| self.is_shown(&body.part))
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
        if self.unmatched.is_some() {
            return Err("Assign or remove the regions that were not found again first.".into());
        }
        let mut regions: Vec<Region> = self
            .regions()
            .iter()
            .filter(|region| region.name != name)
            .cloned()
            .collect();
        regions.push(Region {
            name: name.to_owned(),
            faces: faces.to_vec(),
        });
        self.set_regions(regions)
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
            Picked::Part(id) => self
                .document
                .part(id)
                .map(|part| part_name(&part.name).to_owned()),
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

pub fn part_name(name: &str) -> &str {
    match name {
        "" | "COMPOUND" | "SOLID" => "Unnamed part",
        name => name
            .strip_prefix("Open CASCADE STEP translator ")
            .and_then(|rest| rest.split_once(' '))
            .map_or(name, |(_, number)| number),
    }
}

pub fn words(name: &str) -> String {
    let mut words = name.replace('_', " ");
    if let Some(first) = words.get(..1) {
        let first = first.to_uppercase();
        words.replace_range(..1, &first);
    }
    words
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

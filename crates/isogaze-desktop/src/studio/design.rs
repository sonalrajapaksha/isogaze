use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use eframe::egui;
use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::draft::Iteration;
use isogaze_pipeline::{
    ContactKind, ContactModel, ContactSearch, ContactState, ContactView, DesignShape, Docker,
    FaceId, FaceOrigins, FluidRequest, FluidState, FluidView, GEOMETRY_GRANT, GeometryDocument,
    GeometryJob, GeometryLimits, Leak, Opening, OpeningKind, OpeningPlace, ProductContent,
    ProductStore, ProjectRegions, Region, RegionDocument, RegionState, RegionView, SolveError,
    SolveLimits, WallTime, contact_states, region_views,
};
use serde::Deserialize;

use super::drafts::Draft;
use super::model::{CadModel, DOCUMENT_FILE, NAMES_FILE, Picked, Units, part_name};
use super::panels::{button, card, fact, heading, help, region_row, status};
use super::service::Task;
use super::viewport::Marks;
use crate::design::{ControlKind, Icon, Metrics, Palette, segmented_control};

const PROPOSER: &str = "Isogaze studio";
const MOVED_M: f64 = 1e-6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    Kept,
    Moved,
    Split,
    New,
    Assigned,
    NeedsYou,
    Lost,
}

impl Fate {
    pub fn words(self) -> &'static str {
        match self {
            Self::Kept => "Kept",
            Self::Moved => "Moved",
            Self::Split => "Kept, now on more faces",
            Self::New => "New",
            Self::Assigned => "Assigned again",
            Self::NeedsYou => "Needs you",
            Self::Lost => "Lost",
        }
    }

    pub fn is_open(self) -> bool {
        matches!(self, Self::NeedsYou | Self::Lost)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionRow {
    pub name: String,
    pub fate: Fate,
    pub faces: Vec<FaceId>,
    pub reason: Option<String>,
}

impl RegionRow {
    fn new(view: RegionView, record: &RegionDocument, now: &GeometryDocument) -> Self {
        let before = record
            .regions
            .iter()
            .find(|region| region.name == view.name)
            .map_or(&[][..], |region| &region.faces);
        let fate = match view.state {
            RegionState::Kept if has_moved(&record.geometry, before, now, &view.faces) => {
                Fate::Moved
            }
            RegionState::Kept => Fate::Kept,
            RegionState::Split => Fate::Split,
            RegionState::Ambiguous => Fate::NeedsYou,
            RegionState::Lost => Fate::Lost,
        };
        Self {
            name: view.name,
            fate,
            faces: if view.faces.is_empty() {
                view.candidates
            } else {
                view.faces
            },
            reason: view.reason,
        }
    }
}

fn has_moved(
    old: &GeometryDocument,
    before: &[FaceId],
    new: &GeometryDocument,
    after: &[FaceId],
) -> bool {
    let centres = |document: &GeometryDocument, faces: &[FaceId]| -> Vec<[f64; 3]> {
        faces
            .iter()
            .filter_map(|id| Some(document.face(id)?.centre_m))
            .collect()
    };
    let after = centres(new, after);
    centres(old, before).iter().any(|from| {
        !after.iter().any(|to| {
            from.iter()
                .zip(to)
                .all(|(from, to)| (from - to).abs() < MOVED_M)
        })
    })
}

#[derive(Deserialize)]
struct Built {
    regions: BTreeMap<String, Vec<FaceId>>,
    origins: FaceOrigins,
}

fn built(directory: &Path, at: usize) -> Option<(GeometryDocument, Built)> {
    let files = directory.join(at.to_string());
    let names = std::fs::read(files.join(NAMES_FILE)).ok()?;
    Some((
        GeometryDocument::read(&files.join(DOCUMENT_FILE)).ok()?,
        serde_json::from_slice(&names).ok()?,
    ))
}

pub fn draft_regions(draft: &Draft, at: usize) -> Vec<RegionRow> {
    let compare = || {
        let (now, names) = built(&draft.directory, at)?;
        let has_built = |iteration: &Iteration| iteration.result.get("error").is_none();
        let base = draft.iterations[..at].iter().rposition(has_built)?;
        let (before, old) = built(&draft.directory, base)?;
        let part = |at: usize| &draft.iterations[at].part.regions;
        let regions = old
            .regions
            .iter()
            .filter(|(name, _)| names.regions.contains_key(*name))
            .map(|(name, faces)| Region {
                name: name.clone(),
                faces: faces.clone(),
            })
            .collect::<Vec<_>>();
        let mut found = BTreeMap::new();
        if !regions.is_empty() {
            let record = RegionDocument::record(before, old.origins, regions).ok()?;
            for outcome in record.match_with(&now, &names.origins).regions {
                let row = RegionRow::new(outcome.into(), &record, &now);
                found.insert(row.name.clone(), row);
            }
        }
        let rows = names.regions.into_iter().map(|(name, given)| {
            let Some(row) = found.remove(&name) else {
                return RegionRow {
                    name,
                    fate: Fate::New,
                    faces: given,
                    reason: None,
                };
            };
            if part(base).get(&name) != part(at).get(&name) {
                return RegionRow {
                    fate: Fate::Assigned,
                    faces: given,
                    reason: None,
                    ..row
                };
            }
            let same = |faces: &[FaceId]| {
                faces.iter().collect::<BTreeSet<_>>() == given.iter().collect::<BTreeSet<_>>()
            };
            if row.fate.is_open() || same(&row.faces) {
                return row;
            }
            RegionRow {
                fate: Fate::NeedsYou,
                reason: Some("its expression now gives other faces than before".into()),
                faces: row.faces.into_iter().chain(given).collect(),
                name,
            }
        });
        Some(rows.collect())
    };
    compare().unwrap_or_default()
}

pub fn draft_regions_ui(
    ui: &mut egui::Ui,
    rows: &[RegionRow],
    picked: &[FaceId],
    shown: &mut Option<String>,
) -> Option<String> {
    let mut wanted = None;
    if !rows.iter().any(|row| row.fate.is_open()) {
        return None;
    }
    heading(ui, "Regions to assign again");
    help(
        ui,
        "Pick the faces in the view, then assign them. The preview shows the shape before your change joins the draft.",
    );
    for row in rows.iter().filter(|row| row.fate.is_open()) {
        if region_card(ui, row, None, picked, shown) {
            wanted = Some(row.name.clone());
        }
    }
    wanted
}

fn region_card(
    ui: &mut egui::Ui,
    row: &RegionRow,
    assigned: Option<&Vec<FaceId>>,
    picked: &[FaceId],
    shown: &mut Option<String>,
) -> bool {
    let palette = Palette::for_ui(ui);
    let selected = shown.as_deref() == Some(row.name.as_str());
    let wanted = card(ui, selected, |ui| {
        region_row(ui, palette, &row.name, &row.name, shown);
        if let Some(faces) = assigned {
            let text = format!("Assigned to {}", count(faces.len(), "face"));
            status(ui, Icon::Check, palette.pass, &text);
        } else {
            let (icon, colour) = match row.fate {
                Fate::NeedsYou => (Icon::Warning, palette.caution),
                Fate::Lost => (Icon::Error, palette.fault),
                _ => (Icon::Check, palette.secondary),
            };
            let text = match &row.reason {
                Some(reason) => format!("{}: {reason}", row.fate.words()),
                None => row.fate.words().to_owned(),
            };
            status(ui, icon, colour, &text);
        }
        if !row.fate.is_open() {
            return false;
        }
        if assigned.is_none() && !row.faces.is_empty() {
            let candidates = count(row.faces.len(), "candidate");
            let text = if selected {
                format!("The view marks {candidates}.")
            } else {
                format!("Select it to see {candidates}.")
            };
            help(ui, &text);
        }
        let label = format!("Assign picked faces ({})", picked.len());
        button(ui, &label, ControlKind::Secondary, !picked.is_empty())
    });
    ui.add_space(Metrics::UNIT);
    wanted
}

fn count(number: usize, what: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {what}{plural}")
}

fn limits() -> SolveLimits {
    GEOMETRY_GRANT.limits(WallTime::DEFAULT)
}

pub struct Facts {
    pub shape_sha256: String,
    pub regions: Result<Vec<RegionRow>, String>,
    region_shape: Option<String>,
    proposed: Option<String>,
    pub contacts: Result<Vec<ContactView>, String>,
}

impl Facts {
    pub fn read(project: &Path) -> Result<Self, SolveError> {
        let shape_sha256 = DesignShape::of_project(project)?.sha256;
        let views = region_views(project);
        let found = match &views {
            Ok(views) if !views.is_empty() => Some(ProjectRegions::of_project(project)?),
            _ => None,
        };
        let model = ProductStore::new(project)
            .read()
            .map_err(|error| SolveError::InvalidCase(error.to_string()))?;
        Ok(Self {
            regions: views.map_err(|error| error.to_string()).map(|views| {
                let Some(found) = &found else {
                    return Vec::new();
                };
                views
                    .into_iter()
                    .map(|view| RegionRow::new(view, &found.record, &found.geometry))
                    .collect()
            }),
            region_shape: found.map(|found| found.geometry.source.shape_sha256),
            proposed: model
                .entries
                .iter()
                .rev()
                .find(|entry| {
                    entry.confirmed.is_none()
                        && entry.withdrawn.is_none()
                        && matches!(entry.content, ProductContent::Regions(_))
                })
                .map(|entry| entry.id.clone()),
            contacts: contact_states(project).map_err(|error| error.to_string()),
            shape_sha256,
        })
    }
}

pub struct Fluid {
    pub view: FluidView,
    pub volume: Option<CadModel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Focus {
    Region(String),
    Contact(String),
    Fluid,
}

pub struct DesignState {
    project: Option<PathBuf>,
    changed: Option<SystemTime>,
    pub facts: Option<Result<Facts, String>>,
    reading: Option<Task<Facts>>,
    working: Option<Task<String>>,
    pub said: Option<Result<String, String>>,
    pub focus: Option<Focus>,
    pub assigned: BTreeMap<String, Vec<FaceId>>,
    pub reason: String,
    pub openings: Vec<Opening>,
    pub opening: String,
    kind: OpeningKind,
    extracting: Option<Task<Fluid>>,
    pub fluid: Option<Result<Fluid, String>>,
}

impl Default for DesignState {
    fn default() -> Self {
        Self {
            project: None,
            changed: None,
            facts: None,
            reading: None,
            working: None,
            said: None,
            focus: None,
            assigned: BTreeMap::new(),
            reason: String::new(),
            openings: Vec::new(),
            opening: String::new(),
            kind: OpeningKind::Inlet,
            extracting: None,
            fluid: None,
        }
    }
}

fn folder_of(project: &Path) -> &Path {
    project
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn free_folder(project: &Path) -> PathBuf {
    let folder = folder_of(project);
    (1..)
        .map(|number| folder.join(format!("fluid-{number}")))
        .find(|path| path.symlink_metadata().is_err())
        .unwrap_or_else(|| folder.join("fluid"))
}

pub fn read_shape(
    docker: &Docker,
    step: &Path,
    name: PathBuf,
    token: &CancellationToken,
) -> Result<CadModel, SolveError> {
    let staging = tempfile::tempdir()?;
    let read = docker.geometry(
        &GeometryJob::read(step, GeometryLimits::default())?,
        &staging.path().canonicalize()?,
        limits(),
        token,
    )?;
    CadModel::new(name, read.document, read.view)
        .map_err(|error| SolveError::InvalidCase(error.to_string()))
}

pub fn read_design(project: &Path, key: PathBuf) -> Task<CadModel> {
    let project = project.to_path_buf();
    Task::start("Reading the design".into(), move |token| {
        let folder = tempfile::tempdir()?;
        let step = folder.path().canonicalize()?.join("design.step");
        let shape = DesignShape::of_project(&project)?;
        if key != folder_of(&project).join(format!("design-{}", shape.sha256)) {
            return Err(SolveError::InvalidCase(
                "The design changed while loading the shape.".into(),
            ));
        }
        std::fs::write(&step, shape.step)?;
        read_shape(&Docker::local()?, &step, key, token)
    })
}

impl DesignState {
    pub fn is_busy(&self) -> bool {
        self.reading.is_some() || self.working.is_some() || self.extracting.is_some()
    }

    pub fn poll(&mut self, project: Option<&Path>) {
        if self.project.as_deref() != project {
            *self = Self {
                project: project.map(Path::to_path_buf),
                ..Self::default()
            };
        }
        let Some(project) = self.project.clone() else {
            return;
        };
        if let Some(done) = self.working.as_ref().and_then(Task::finished) {
            self.working = None;
            self.said = Some(done);
        }
        if let Some(done) = self.extracting.as_ref().and_then(Task::finished) {
            self.extracting = None;
            self.focus = done.is_ok().then_some(Focus::Fluid);
            self.fluid = Some(done);
        }
        if let Some(done) = self.reading.as_ref().and_then(Task::finished) {
            self.reading = None;
            let is_other = |old: &Result<Facts, String>| match (old, &done) {
                (Ok(old), Ok(new)) => old.shape_sha256 != new.shape_sha256,
                _ => true,
            };
            if self.facts.as_ref().is_some_and(is_other) {
                self.focus = None;
                self.fluid = None;
                self.extracting = None;
                self.openings.clear();
                self.assigned.clear();
            }
            self.facts = Some(done);
        }
        let changed = project.metadata().and_then(|file| file.modified()).ok();
        if self.reading.is_none() && (self.facts.is_none() || changed != self.changed) {
            self.changed = changed;
            self.reading = Some(Task::start("Reading the project".into(), move |_| {
                Facts::read(&project)
            }));
        }
    }

    pub fn look_again(&mut self) {
        self.changed = None;
    }

    pub fn shape_key(&self) -> Option<PathBuf> {
        let facts = self.facts.as_ref()?.as_ref().ok()?;
        Some(folder_of(self.project.as_ref()?).join(format!("design-{}", facts.shape_sha256)))
    }

    pub fn project(&self) -> Option<&Path> {
        self.project.as_deref()
    }

    pub fn why_empty(&self) -> String {
        match (&self.project, &self.facts) {
            (None, _) => {
                "Open a project to see the regions, contacts and fluid volume of its design.".into()
            }
            (_, Some(Err(error))) => format!("This project has no design to show yet. {error}"),
            _ => "Reading the design".into(),
        }
    }

    fn rows(&self) -> &[RegionRow] {
        match &self.facts {
            Some(Ok(Facts {
                regions: Ok(rows), ..
            })) => rows,
            _ => &[],
        }
    }

    pub fn marks(&self, picked: &[Picked]) -> Marks {
        let mut marks = Marks {
            picked: picked.to_vec(),
            ..Marks::default()
        };
        match &self.focus {
            Some(Focus::Region(name)) => {
                let faces = self
                    .assigned
                    .get(name)
                    .or_else(|| Some(&self.rows().iter().find(|row| row.name == *name)?.faces));
                marks.region = faces.into_iter().flatten().cloned().collect();
            }
            Some(Focus::Contact(entry)) => {
                if let Some(Ok(Facts {
                    contacts: Ok(contacts),
                    ..
                })) = &self.facts
                    && let Some(view) = contacts.iter().find(|view| view.entry == *entry)
                {
                    marks.fades = true;
                    marks.region = view
                        .contact
                        .pairs
                        .iter()
                        .flat_map(|pair| [pair.first_face.clone(), pair.second_face.clone()])
                        .collect();
                }
            }
            Some(Focus::Fluid) => marks.fades = true,
            None => {}
        }
        marks
    }

    pub fn volume(&self) -> Option<&CadModel> {
        match (&self.focus, &self.fluid) {
            (Some(Focus::Fluid), Some(Ok(fluid))) => fluid.volume.as_ref(),
            _ => None,
        }
    }

    pub fn leaks(&self) -> &[Leak] {
        match (&self.focus, &self.fluid) {
            (Some(Focus::Fluid), Some(Ok(fluid))) => match &fluid.view.result {
                FluidState::Leaks { leaks, .. } => leaks,
                _ => &[],
            },
            _ => &[],
        }
    }

    pub fn propose_regions(&mut self) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let assigned = std::mem::take(&mut self.assigned);
        let reason = std::mem::take(&mut self.reason);
        self.working = Some(Task::start("Proposing".into(), move |_| {
            ProductStore::new(&project)
                .propose_regions(assigned, &reason, PROPOSER)
                .map(|update| format!("{} waits for the decision of an engineer.", update.entry.id))
        }));
    }

    pub fn find_contacts(&mut self) {
        let Some(project) = self.project.clone() else {
            return;
        };
        self.said = None;
        self.working = Some(Task::start("Finding contacts".into(), move |token| {
            let search = ContactSearch::default();
            let found = Docker::local()?.propose_contacts(
                &project,
                search,
                &[],
                PROPOSER,
                limits(),
                token,
            )?;
            Ok::<_, SolveError>(match found.len() {
                0 => format!(
                    "No new contact. The search looks {} mm around each part.",
                    search.reach_m * 1e3
                ),
                new => format!("Found {}.", count(new, "new contact")),
            })
        }));
    }

    pub fn add_opening(&mut self, picked: &[Picked]) -> Result<(), String> {
        if self.extracting.is_some() {
            return Err("Wait for extraction to finish before changing openings.".into());
        }
        let name = self.opening.trim();
        if name.is_empty() || self.openings.iter().any(|opening| opening.name == name) {
            return Err("Give each opening its own name.".into());
        }
        let edges: Vec<_> = picked
            .iter()
            .filter_map(|item| match item {
                Picked::Edge(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        let at = match picked {
            [Picked::Face(face)] => OpeningPlace::RimFace(face.clone()),
            _ if !edges.is_empty() && edges.len() == picked.len() => OpeningPlace::Edges(edges),
            _ => {
                return Err(
                    "Pick the flat face around the opening, or all edges of its rim.".into(),
                );
            }
        };
        self.openings.push(Opening {
            name: name.to_owned(),
            kind: self.kind,
            at,
        });
        self.opening.clear();
        self.kind = OpeningKind::Outlet;
        self.fluid = None;
        Ok(())
    }

    pub fn extract(&mut self) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let request = FluidRequest {
            version: 1,
            openings: self.openings.clone(),
            wall: "wall".into(),
        };
        self.fluid = None;
        self.extracting = Some(Task::start(
            "Extracting the fluid volume".into(),
            move |token| {
                let docker = Docker::local()?;
                let destination = free_folder(&project);
                let view = docker.fluid_view(&project, &request, &destination, limits(), token)?;
                let volume = match &view.result {
                    FluidState::Closed { volume } => {
                        let step = destination.join(&volume.geometry);
                        Some(read_shape(&docker, &step, step.clone(), token)?)
                    }
                    _ => None,
                };
                Ok::<_, SolveError>(Fluid { view, volume })
            },
        ));
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, picked: &[Picked], units: Units) -> Option<String> {
        let palette = Palette::for_ui(ui);
        if let Some(work) = self.working.as_ref() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(&work.what);
                if button(ui, "Cancel", ControlKind::Secondary, true) {
                    work.cancel();
                }
            });
        }
        match &self.said {
            Some(Ok(text)) => status(ui, Icon::Check, palette.pass, text),
            Some(Err(text)) => status(ui, Icon::Error, palette.fault, text),
            None => {}
        }
        if !matches!(self.facts, Some(Ok(_))) {
            help(ui, &self.why_empty());
            return None;
        }
        let from_regions = self.regions_ui(ui, picked);
        let from_contacts = self.contacts_ui(ui, units);
        self.fluid_ui(ui, picked, units);
        from_regions.or(from_contacts)
    }

    fn regions_ui(&mut self, ui: &mut egui::Ui, picked: &[Picked]) -> Option<String> {
        heading(ui, "Regions");
        let Some(Ok(facts)) = &self.facts else {
            return None;
        };
        let rows = match &facts.regions {
            Err(error) => {
                help(ui, error);
                return None;
            }
            Ok(rows) if rows.is_empty() => {
                help(
                    ui,
                    "This design has no named regions yet. An engineer records them with `isogaze regions record`.",
                );
                return None;
            }
            Ok(rows) => rows,
        };
        if facts.region_shape.as_ref() != Some(&facts.shape_sha256) {
            help(
                ui,
                "The regions were compared with an older shape. Read the geometry of the design again before you assign one.",
            );
            return None;
        }
        let faces = picked_faces(picked);
        let mut shown = match &self.focus {
            Some(Focus::Region(name)) => Some(name.clone()),
            _ => None,
        };
        let before = shown.clone();
        for row in rows {
            if region_card(ui, row, self.assigned.get(&row.name), &faces, &mut shown) {
                self.assigned.insert(row.name.clone(), faces.clone());
            }
        }
        if shown != before {
            self.focus = shown.map(Focus::Region);
        }
        if let Some(entry) = &facts.proposed {
            help(ui, "An assignment waits for the decision of an engineer.");
            return button(ui, "Review and decide", ControlKind::Primary, true)
                .then(|| entry.clone());
        }
        let left = rows
            .iter()
            .filter(|row| row.fate.is_open() && !self.assigned.contains_key(&row.name))
            .count();
        if self.assigned.is_empty() {
            return None;
        }
        if left > 0 {
            help(ui, &format!("{} left to assign.", count(left, "region")));
            return None;
        }
        text_field(ui, &mut self.reason, "Reason for the assignment");
        let is_ready = !self.reason.trim().is_empty() && self.working.is_none();
        if button(ui, "Propose assignment", ControlKind::Primary, is_ready) {
            self.propose_regions();
        }
        None
    }

    fn contacts_ui(&mut self, ui: &mut egui::Ui, units: Units) -> Option<String> {
        let palette = Palette::for_ui(ui);
        heading(ui, "Contacts");
        let Some(Ok(facts)) = &self.facts else {
            return None;
        };
        let mut review = None;
        match &facts.contacts {
            Err(error) => help(ui, error),
            Ok(contacts) if contacts.is_empty() => help(
                ui,
                "None yet. Find the places where two parts touch or nearly touch.",
            ),
            Ok(contacts) => {
                for view in contacts {
                    let selected = self.focus == Some(Focus::Contact(view.entry.clone()));
                    card(ui, selected, |ui| {
                        let contact = &view.contact;
                        let title = format!(
                            "{} and {}",
                            part_name(&contact.first_name),
                            part_name(&contact.second_name)
                        );
                        let mut shown = selected.then(|| view.entry.clone());
                        region_row(ui, palette, &view.entry, &title, &mut shown);
                        if shown.is_some() != selected {
                            self.focus = shown.map(Focus::Contact);
                        }
                        let (icon, colour, text) = contact_state(view.state, palette);
                        status(ui, icon, colour, text);
                        let about = if contact.area_is_exact { "" } else { "about " };
                        fact(ui, "Kind", contact_kind(contact.kind));
                        fact(ui, "Gap", &units.length(contact.distance_m));
                        fact(
                            ui,
                            "Area",
                            &format!("{about}{}", units.area(contact.area_m2)),
                        );
                        fact(
                            ui,
                            "Solve as",
                            match contact.model {
                                ContactModel::Bonded => "bonded",
                                ContactModel::Contact => "sliding contact",
                            },
                        );
                        if view.state == ContactState::Proposed
                            && button(ui, "Review and decide", ControlKind::Secondary, true)
                        {
                            review = Some(view.entry.clone());
                        }
                    });
                    ui.add_space(Metrics::UNIT);
                }
            }
        }
        if button(
            ui,
            "Find contacts",
            ControlKind::Secondary,
            self.working.is_none(),
        ) {
            self.find_contacts();
        }
        review
    }

    fn fluid_ui(&mut self, ui: &mut egui::Ui, picked: &[Picked], units: Units) {
        let palette = Palette::for_ui(ui);
        heading(ui, "Fluid volume");
        help(
            ui,
            "Name each opening of the inside space: pick the flat face around it, or all edges of its rim. A volume needs an inlet and an outlet.",
        );
        let unlocked = self.extracting.is_none();
        let mut removed = None;
        for (at, opening) in self.openings.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("{}, {}", opening.name, opening_kind(opening.kind)));
                let name = format!("Remove opening {}", opening.name);
                if unlocked
                    && crate::design::icon_button(ui, Icon::Trash, &name, palette, false).clicked()
                {
                    removed = Some(at);
                }
            });
        }
        if let Some(at) = removed {
            self.openings.remove(at);
            self.fluid = None;
        }
        segmented_control(
            ui,
            palette,
            &mut self.kind,
            &[
                (OpeningKind::Inlet, "Inlet"),
                (OpeningKind::Outlet, "Outlet"),
            ],
        );
        ui.add_space(Metrics::UNIT);
        text_field(ui, &mut self.opening, "Name of the opening");
        ui.horizontal(|ui| {
            let can_add = unlocked && !picked.is_empty() && !self.opening.trim().is_empty();
            if button(ui, "Add opening", ControlKind::Secondary, can_add) {
                self.said = self.add_opening(picked).err().map(Err);
            }
            let has = |kind| self.openings.iter().any(|opening| opening.kind == kind);
            let is_ready =
                has(OpeningKind::Inlet) && has(OpeningKind::Outlet) && self.extracting.is_none();
            if button(ui, "Extract", ControlKind::Primary, is_ready) {
                self.extract();
            }
        });
        if let Some(work) = &self.extracting {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(&work.what);
                if button(ui, "Cancel", ControlKind::Secondary, true) {
                    work.cancel();
                }
            });
        }
        let fluid = match &self.fluid {
            None => return,
            Some(Err(error)) => {
                let text = error.strip_prefix("invalid case: ").unwrap_or(error);
                status(ui, Icon::Error, palette.fault, text);
                return;
            }
            Some(Ok(fluid)) => fluid,
        };
        match &fluid.view.result {
            FluidState::Closed { volume } => {
                status(ui, Icon::Check, palette.pass, "Closed");
                fact(ui, "Volume", &units.volume(volume.volume_m3));
                if let Some(shape) = &fluid.volume {
                    let folder = shape.path.parent().and_then(Path::file_name);
                    let folder =
                        folder.map_or_else(String::new, |name| name.to_string_lossy().into());
                    fact(ui, "Saved in", &folder);
                }
            }
            FluidState::Leaks {
                leaks, is_complete, ..
            } => {
                status(
                    ui,
                    Icon::Warning,
                    palette.caution,
                    "The space is not closed.",
                );
                for leak in leaks {
                    fact(ui, "Leak at", &units.point(leak.place_m));
                    fact(
                        ui,
                        "At least",
                        &format!("{} wide", units.length(leak.width_m)),
                    );
                }
                if !is_complete {
                    help(ui, "There may be more leaks.");
                }
                help(
                    ui,
                    "Close each leak in the design, or name it as an opening.",
                );
            }
            FluidState::Separate { volumes } => {
                let groups: Vec<_> = volumes.iter().map(|names| names.join(" with ")).collect();
                let text = format!(
                    "The openings lead to separate volumes: {}. Extract one at a time.",
                    groups.join(", ")
                );
                status(ui, Icon::Warning, palette.caution, &text);
            }
        }
        let is_shown = self.focus == Some(Focus::Fluid);
        let label = if is_shown {
            "Show the part"
        } else {
            "Show in the view"
        };
        if button(ui, label, ControlKind::Secondary, true) {
            self.focus = (!is_shown).then_some(Focus::Fluid);
        }
    }
}

pub fn picked_faces(picked: &[Picked]) -> Vec<FaceId> {
    picked
        .iter()
        .filter_map(|item| match item {
            Picked::Face(id) => Some(id.clone()),
            _ => None,
        })
        .collect()
}

fn text_field(ui: &mut egui::Ui, value: &mut String, name: &str) {
    let field = ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(f32::INFINITY)
            .hint_text(name),
    );
    field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
    ui.add_space(Metrics::UNIT);
}

fn opening_kind(kind: OpeningKind) -> &'static str {
    match kind {
        OpeningKind::Inlet => "inlet",
        OpeningKind::Outlet => "outlet",
    }
}

fn contact_kind(kind: ContactKind) -> &'static str {
    match kind {
        ContactKind::Touching => "touching",
        ContactKind::Gap => "gap",
        ContactKind::Overlap => "overlap",
    }
}

fn contact_state(state: ContactState, palette: Palette) -> (Icon, egui::Color32, &'static str) {
    match state {
        ContactState::Proposed => (Icon::Info, palette.caution, "Waiting for you"),
        ContactState::Accepted => (Icon::Check, palette.pass, "Accepted"),
        ContactState::Refused => (Icon::Error, palette.secondary, "Refused"),
        ContactState::OutOfDate => (
            Icon::Warning,
            palette.caution,
            "The shape changed. Find the contacts again.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openings_are_locked_during_extraction() {
        let mut state = DesignState {
            opening: "out".into(),
            extracting: Some(Task::start("Extracting".into(), |_| Err("cancelled"))),
            ..DesignState::default()
        };
        assert!(
            state
                .add_opening(&[Picked::Face(FaceId("face-3".into()))])
                .is_err()
        );
        assert!(state.openings.is_empty());
    }
}

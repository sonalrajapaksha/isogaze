use super::{NamedFaces, Part, Place, Setup};
use crate::{
    DesignDocument, EngineDigest, FaceOrigins, MeshRequest, ParameterValue, ProposedChange,
    SolveError, Solver, VolumeSelection, VolumeSelector,
};
use isogaze_core::{
    Association,
    project::{
        ContourSpec, PreviewProject, ProjectError, QualityMode, SliceSpec, SourceKind,
        ThresholdSpec, sha256_bytes,
    },
    sidecar::write_atomic,
};
use serde::{Deserialize, Serialize};
use serde_json::{Number, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read},
    path::Path,
};

const VERSION: u32 = 1;
const START_FILE: &str = "start.vtu";
const UNFINISHED: &str = ".unfinished";
const START: &str = include_str!("start.vtu");
pub(super) const GEOMETRY_FILE: &str = "shape.part";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartDocument {
    pub version: u32,
    pub part: Part,
    pub interfaces: BTreeMap<String, Vec<Place>>,
    pub support_zone_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built: Option<BuiltShape>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuiltShape {
    pub source_sha256: String,
    pub packages: EngineDigest,
    pub regions: NamedFaces,
    pub origins: FaceOrigins,
    pub step: String,
}

impl PartDocument {
    pub(super) fn new(part: Part, setup: &Setup, built: BuiltShape) -> Self {
        Self {
            version: VERSION,
            part,
            interfaces: setup.interfaces.clone(),
            support_zone_mm: setup.support_zone_mm,
            built: Some(built),
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, SolveError> {
        let document: Self = serde_json::from_slice(bytes)
            .map_err(|error| SolveError::Geometry(format!("the part file is damaged: {error}")))?;
        if document.version != VERSION {
            return Err(SolveError::Geometry(format!(
                "the part file has version {}, and this version reads {VERSION}",
                document.version
            )));
        }
        Ok(document)
    }

    pub(crate) fn step(bytes: &[u8]) -> Result<Vec<u8>, SolveError> {
        Self::parse(bytes)?
            .built
            .map(|built| built.step.into_bytes())
            .ok_or_else(|| {
                SolveError::Geometry(
                    "the project has no shape yet. Approve the proposal of a draft first".into(),
                )
            })
    }

    pub(super) fn text(&self) -> Result<String, SolveError> {
        Ok(serde_json::to_string_pretty(self).map_err(io::Error::other)? + "\n")
    }

    pub(crate) fn changes_to(&self, new: &Self) -> Vec<ProposedChange> {
        let mut changes = Vec::new();
        let mut add = |parameter: String, unit: Option<&String>, old, new| {
            if old != new {
                changes.push(ProposedChange {
                    document: DesignDocument::Geometry,
                    label: parameter.replace('/', " "),
                    parameter,
                    unit: unit.cloned(),
                    old,
                    new,
                });
            }
        };
        let (a, b) = (&self.part, &new.part);
        let names: BTreeSet<_> = a.parameters.keys().chain(b.parameters.keys()).collect();
        for name in names {
            let value = |part: &Part| {
                part.parameters
                    .get(name)
                    .and_then(|parameter| Number::from_f64(parameter.value))
                    .map_or(ParameterValue::Absent, ParameterValue::Number)
            };
            let unit = b.parameters.get(name).or(a.parameters.get(name));
            add(
                format!("parameter/{name}"),
                unit.map(|parameter| &parameter.unit),
                value(a),
                value(b),
            );
            let range = |part: &Part| {
                shown(
                    part.parameters
                        .get(name)
                        .map(|parameter| {
                            format!("{} to {} {}", parameter.min, parameter.max, parameter.unit)
                        })
                        .as_deref(),
                )
            };
            add(format!("parameter/{name}/range"), None, range(a), range(b));
        }
        let order = |part: &Part| {
            ParameterValue::Text(
                json!(
                    part.features
                        .iter()
                        .map(|feature| &feature.name)
                        .collect::<Vec<_>>()
                )
                .to_string(),
            )
        };
        add("feature_order".into(), None, order(a), order(b));
        let features: BTreeSet<_> = a
            .features
            .iter()
            .chain(&b.features)
            .map(|feature| &feature.name)
            .collect();
        for name in features {
            let source = |part: &Part| {
                shown(
                    part.features
                        .iter()
                        .find(|feature| feature.name == *name)
                        .map(|feature| feature.source.as_str()),
                )
            };
            add(format!("feature/{name}"), None, source(a), source(b));
        }
        let regions: BTreeSet<_> = a.regions.keys().chain(b.regions.keys()).collect();
        for name in regions {
            let region = |part: &Part| shown(part.regions.get(name).map(String::as_str));
            add(format!("region/{name}"), None, region(a), region(b));
        }
        let interfaces: BTreeSet<_> = self
            .interfaces
            .keys()
            .chain(new.interfaces.keys())
            .collect();
        for name in interfaces {
            let places = |document: &Self| {
                shown(
                    document
                        .interfaces
                        .get(name)
                        .map(|places| json!(places).to_string())
                        .as_deref(),
                )
            };
            add(format!("interface/{name}"), None, places(self), places(new));
        }
        let zone = |document: &Self| {
            Number::from_f64(document.support_zone_mm)
                .map_or(ParameterValue::Absent, ParameterValue::Number)
        };
        add(
            "support_zone_mm".into(),
            Some(&"mm".to_owned()),
            zone(self),
            zone(new),
        );
        let source =
            |part: &Part| shown(Some(part.source.as_str()).filter(|text| !text.is_empty()));
        add("source".into(), None, source(a), source(b));
        let sketch = |part: &Part| {
            shown(
                part.sketch
                    .as_ref()
                    .map(|sketch| json!(sketch).to_string())
                    .as_deref(),
            )
        };
        add("sketch".into(), None, sketch(a), sketch(b));
        let shape = |document: &Self| {
            shown(
                document
                    .built
                    .as_ref()
                    .map(|built| format!("sha256 {}", sha256_bytes(built.step.as_bytes())))
                    .as_deref(),
            )
        };
        add("shape".into(), None, shape(self), shape(new));
        changes
    }
}

fn shown(text: Option<&str>) -> ParameterValue {
    text.map_or(ParameterValue::Absent, |text| {
        ParameterValue::Text(text.into())
    })
}

pub fn create_project(path: &Path, name: &str, agent_scope: &Value) -> Result<(), SolveError> {
    let directory = crate::parent_directory(path);
    let design = directory.join("design");
    let taken = |file: &Path| {
        SolveError::Draft(format!(
            "{} already exists, so no project was made.",
            file.display()
        ))
    };
    let refused = |error: ProjectError| SolveError::Draft(error.to_string());
    let owner = path
        .file_name()
        .ok_or_else(|| SolveError::Draft("Give the project file a name.".into()))?
        .to_string_lossy();
    let project = starter_project(name, agent_scope).map_err(refused)?;
    project.validate().map_err(refused)?;
    if path.symlink_metadata().is_ok() {
        return Err(taken(path));
    }
    if design.symlink_metadata().is_err() {
        let start = directory.join(START_FILE);
        if start.symlink_metadata().is_ok() {
            return Err(taken(&start));
        }
        fs::create_dir_all(directory)?;
        let staged = tempfile::Builder::new()
            .prefix(".new-project-")
            .tempdir_in(directory)?;
        let staged = staged.path().join("design");
        fs::create_dir(&staged)?;
        write_starter_design(&staged)?;
        fs::write(staged.join(UNFINISHED), owner.as_bytes())?;
        if let Err(error) = fs::rename(&staged, &design)
            && design.symlink_metadata().is_err()
        {
            return Err(error.into());
        }
    }
    let mark = design.join(UNFINISHED);
    let mut lock = match File::options().read(true).write(true).open(&mark) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(taken(&design)),
        lock => lock?,
    };
    let busy = || SolveError::Draft("Another command makes this project now.".into());
    let mut marked = Vec::new();
    lock.read_to_end(&mut marked).map_err(|_| busy())?;
    if marked != owner.as_bytes() {
        return Err(taken(&design));
    }
    lock.try_lock().map_err(|_| busy())?;
    if path.symlink_metadata().is_ok() {
        return Err(taken(path));
    }
    write_atomic(&directory.join(START_FILE), START.as_bytes())?;
    project.save_atomic(path).map_err(refused)?;
    drop(lock);
    fs::remove_file(mark)?;
    Ok(())
}

fn write_starter_design(design: &Path) -> Result<(), SolveError> {
    let part = PartDocument {
        version: VERSION,
        ..PartDocument::default()
    };
    fs::write(design.join(GEOMETRY_FILE), part.text()?)?;
    let mesh = MeshRequest {
        version: 1,
        geometry: GEOMETRY_FILE.into(),
        solver: Solver::Calculix,
        maximum_size_m: 1e-3,
        selection_tolerance_m: 1e-6,
        boundaries: Vec::new(),
        volumes: vec![VolumeSelection {
            name: "part".into(),
            select: VolumeSelector::Remaining {},
        }],
        sweep: None,
        edges_per_turn: None,
        region_sizes_m: Default::default(),
        refined_places: Vec::new(),
        joins_bodies: false,
    };
    fs::write(design.join("mesh.json"), json!(mesh).to_string() + "\n")?;
    fs::write(design.join("case.json"), "{}\n")?;
    Ok(())
}

fn starter_project(name: &str, agent_scope: &Value) -> Result<PreviewProject, ProjectError> {
    let mut project = PreviewProject {
        schema_version: isogaze_core::project::PROJECT_SCHEMA_VERSION,
        name: name.into(),
        source_path: START_FILE.into(),
        source_kind: SourceKind::Vtu,
        source_sha256: sha256_bytes(START.as_bytes()),
        selected_frame_index: 0,
        selected_time: None,
        display_field: "start".into(),
        display_association: Association::Point,
        quality: QualityMode::Exact,
        slice: SliceSpec {
            field: "start".into(),
            normal: [0., 0., 1.],
            offset: 0.,
        },
        contour: ContourSpec {
            field: "start".into(),
            isovalue: 0.,
        },
        threshold: ThresholdSpec {
            field: "start".into(),
            minimum: 0.,
            maximum: 1.,
        },
        probe_point: [0.; 3],
        history_field: "start".into(),
        extensions: Default::default(),
    };
    let pipeline = json!({
        "version": 1,
        "mesh": "design/mesh.json",
        "case": "design/case.json",
        "wall_time_s": 600,
        "solve_resources": {"memory_bytes": 1u64 << 30},
    });
    for (key, value) in [("pipeline", &pipeline), ("agent_scope", agent_scope)] {
        project.extensions.insert(key, &value.to_string())?;
    }
    Ok(project)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reordering_a_cut_and_a_rib_is_listed() {
        let mut old = PartDocument::default();
        old.part.features = serde_json::from_value(json!([
            {"name": "cut", "source": "part -= Cylinder(1, 5)"},
            {"name": "rib", "source": "part += Box(2, 6, 3)"}
        ]))
        .unwrap();
        let mut new = old.clone();
        new.part.features.reverse();
        let changes = old.changes_to(&new);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].parameter, "feature_order");
        assert_ne!(changes[0].old, changes[0].new);
    }

    #[test]
    fn a_review_lists_the_unjudged_zone_the_places_the_regions_and_the_ranges() {
        let old = PartDocument::default();
        let mut new = old.clone();
        new.support_zone_mm = 500.;
        new.interfaces = serde_json::from_value(json!({
            "bolts": [{"centre_mm": [0.0, 20.0, 30.0], "direction": [1.0, 0.0, 0.0], "radius_mm": 3.3}],
        }))
        .unwrap();
        new.part = serde_json::from_value(json!({
            "parameters": {"arm": {"unit": "mm", "min": 3.0, "max": 12.0, "value": 5.0}},
            "regions": {"top": "part.faces().sort_by(Axis.Z)[-1]"},
        }))
        .unwrap();
        let changes = old.changes_to(&new);
        let listed = |name: &str| {
            let change = changes
                .iter()
                .find(|change| change.parameter == name)
                .unwrap_or_else(|| panic!("{name} is not listed"));
            json!(change.new).to_string()
        };
        assert!(listed("support_zone_mm").contains("500"));
        assert!(listed("interface/bolts").contains("3.3"));
        assert!(listed("region/top").contains("sort_by"));
        assert!(listed("parameter/arm/range").contains("3 to 12 mm"));

        let mut wider = new.clone();
        wider.part.parameters.get_mut("arm").unwrap().max = 40.;
        let changes = new.changes_to(&wider);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].parameter, "parameter/arm/range");
    }
}

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::path::{Path, PathBuf};

use eframe::egui;
use isogaze_pipeline::draft::{
    Draft, DraftBudget, Iteration, Parameter, Part, create_project, record,
};
use isogaze_pipeline::sketch::{Operation, Plane};
use isogaze_pipeline::{
    ChangeId, ChangeKind, ChangeState, ContactState, Docker, EdgeId, FaceId, FaceOrigins,
    GEOMETRY_GRANT, GeometryDocument, GeometryJob, GeometryLimits, GeometryView, ProductStore,
    Region, RegionDocument, SolveError, WallTime,
};
use serde_json::{Value, json};

use super::agent::{Against, AgentState};
use super::design::{DesignState, Fate, Focus, draft_regions};
use super::direct::{self, DirectEdit, hole};
use super::drafts::{self, Progress, Verdict, differences, outcome};
use super::model::{CadModel, DOCUMENT_FILE, OpenError, Picked, VIEW_FILE, number};
use super::panels::between;
use super::service::{Task, can_follow};
use super::sketch::{Item, SketchEditor, Tool};
use super::viewport::{CadView, Marks, Shown, ViewAction};
use super::{StudioState, StudioTab, shape_before};
use crate::design::{FontSet, Theme, ViewportBackground};
use isogaze_core::project::sha256_bytes;
use isogaze_core::workflow::{default_project_for_source, open_source};

const SIZE: [f64; 3] = [0.04, 0.02, 0.01];

fn block_json() -> (Value, Value) {
    let [x, y, z] = SIZE;
    type Side = (&'static str, [f64; 3], [[f64; 3]; 4]);
    let faces: [Side; 6] = [
        (
            "face-1",
            [0., 0., 1.],
            [[0., 0., z], [x, 0., z], [x, y, z], [0., y, z]],
        ),
        (
            "face-2",
            [0., 0., -1.],
            [[0., 0., 0.], [0., y, 0.], [x, y, 0.], [x, 0., 0.]],
        ),
        (
            "face-3",
            [1., 0., 0.],
            [[x, 0., 0.], [x, y, 0.], [x, y, z], [x, 0., z]],
        ),
        (
            "face-4",
            [-1., 0., 0.],
            [[0., 0., 0.], [0., 0., z], [0., y, z], [0., y, 0.]],
        ),
        (
            "face-5",
            [0., 1., 0.],
            [[0., y, 0.], [0., y, z], [x, y, z], [x, y, 0.]],
        ),
        (
            "face-6",
            [0., -1., 0.],
            [[0., 0., 0.], [x, 0., 0.], [x, 0., z], [0., 0., z]],
        ),
    ];
    let bounds = |points: &[[f64; 3]]| {
        let of = |pick: fn(f64, f64) -> f64| {
            points
                .iter()
                .copied()
                .reduce(|a, b| std::array::from_fn(|axis| pick(a[axis], b[axis])))
        };
        json!({"minimum_m": of(f64::min), "maximum_m": of(f64::max)})
    };
    let sides = [[x, y], [x, y], [y, z], [y, z], [x, z], [x, z]];
    let change_ids = ["change-1", "change-2", "change-3"];
    let document = json!({
        "version": 1,
        "source": {
            "name": "block.step", "sha256": "ab", "shape_sha256": "ab", "format": "step", "unit": "millimetre",
            "metres_per_unit": 0.001, "schema": null, "kernel": "test"
        },
        "parts": [{
            "id": "part-1", "parent": null, "name": "Block", "colour": "#4080C0",
            "placement": {
                "rotation": [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
                "translation_m": [0., 0., 0.]
            }
        }],
        "bodies": [{
            "id": "body-1", "part": "part-1", "kind": "solid", "volume_m3": x * y * z,
            "area_m2": 2. * (x * y + y * z + x * z), "centre_m": [x / 2., y / 2., z / 2.],
            "bounds": bounds(&[[0.; 3], SIZE]), "tolerance_m": 1e-7
        }],
        "faces": faces.iter().zip(sides).map(|((id, normal, points), [a, b])| json!({
            "id": id, "body": "body-1", "surface": {"type": "plane"}, "area_m2": a * b,
            "centre_m": std::array::from_fn::<_, 3, _>(|axis| {
                points.iter().map(|point| point[axis]).sum::<f64>() / 4.
            }),
            "normal": normal, "bounds": bounds(points), "colour": null, "neighbours": []
        })).collect::<Vec<_>>(),
        "edges": [{
            "id": "edge-1", "body": "body-1",
            "curve": {"type": "line", "direction": [1., 0., 0.]},
            "length_m": x, "ends_m": [[0., 0., z], [x, 0., z]], "centre_m": [x / 2., 0., z],
            "join": "convex", "faces": ["face-1", "face-6"]
        }],
        "tolerances": [], "findings": [],
        "changes": change_ids.iter().enumerate().map(|(at, id)| json!({
            "id": id, "kind": if at < 2 { "remove_small_edge" } else { "remove_hole" },
            "reason": "Too small to mesh", "size_m": 0.0002, "bodies": ["body-1"],
            "faces": ["face-1"], "edges": ["edge-1"], "state": "proposed", "effect": null
        })).collect::<Vec<_>>(),
        "not_read": []
    });
    let view = json!({
        "version": 1, "source_sha256": "ab", "deviation_m": 0.,
        "faces": faces.iter().map(|(id, _, points)| json!({
            "face": id, "points_m": points, "triangles": [[0, 1, 2], [0, 2, 3]]
        })).collect::<Vec<_>>(),
        "edges": [{"edge": "edge-1", "points_m": [[0., 0., z], [x, 0., z]]}]
    });
    (document, view)
}

fn block() -> CadModel {
    let (document, view) = block_json();
    CadModel::new(
        PathBuf::from("geometry.json"),
        GeometryDocument::parse(document.to_string().as_bytes()).unwrap(),
        GeometryView::parse(view.to_string().as_bytes()).unwrap(),
    )
    .unwrap()
}

fn face(id: &str) -> FaceId {
    FaceId(id.into())
}

fn change(id: &str) -> ChangeId {
    ChangeId(id.into())
}

fn part(thickness: f64) -> Part {
    Part {
        source: "box".into(),
        parameters: BTreeMap::from([(
            "thickness".into(),
            Parameter {
                unit: "mm".into(),
                min: 2.,
                max: 20.,
                value: thickness,
            },
        )]),
        ..Part::default()
    }
}

fn frame(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    mut show: impl FnMut(&mut egui::Ui),
) -> egui::FullOutput {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280., 800.),
        )),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| show(ui));
    });
    output.textures_delta.clear();
    output
}

#[test]
fn a_view_of_another_shape_is_refused() {
    assert!(matches!(
        CadModel::open(Path::new("part.xyz")),
        Err(OpenError::UnknownFormat(_))
    ));
    let (document, mut view) = block_json();
    view["source_sha256"] = json!("cd");
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(DOCUMENT_FILE);
    std::fs::write(&path, document.to_string()).unwrap();
    std::fs::write(folder.path().join(VIEW_FILE), view.to_string()).unwrap();
    assert!(matches!(
        CadModel::open(&path),
        Err(OpenError::OtherSource(_))
    ));
}

#[test]
fn measures_are_in_the_unit_of_the_file() {
    let model = block();
    let units = model.units();
    assert_eq!(units.volume(model.volume_m3().unwrap()), "8000 mm³");
    assert_eq!(
        units.length(model.edge(&EdgeId("edge-1".into())).unwrap().length_m),
        "40 mm"
    );
    let at = |id: &str| model.face(&face(id)).unwrap();
    assert_eq!(
        between(at("face-1"), at("face-2"), units),
        Some(("Distance", "10 mm".into()))
    );
    assert_eq!(
        between(at("face-1"), at("face-3"), units),
        Some(("Angle", "90°".into()))
    );
    assert_eq!(number(0.123_456_78), "0.12346");
    assert_eq!(number(-0.), "0");
}

#[test]
fn a_click_picks_the_face_or_edge_in_front_and_not_one_behind_it() {
    let model = block();
    let ctx = egui::Context::default();
    ctx.set_global_style(Theme::Light.style(&FontSet::default()));
    let mut view = CadView::default();
    view.camera.fit(&model);
    let click = |view: &mut CadView, at: egui::Pos2| {
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut picked = None;
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![press(true)],
            vec![press(false)],
        ] {
            let _ = frame(&ctx, events, |ui| {
                let shown = Shown {
                    inside: None,
                    places: &[],
                    model: &model,
                    marks: Marks::default(),
                    notice: None,
                    background: ViewportBackground::Automatic,
                };
                if let Some(ViewAction::Pick { item, .. }) = view.ui(ui, "test", &shown) {
                    picked = Some(item);
                }
            });
        }
        picked
    };
    view.camera.yaw = 0.;
    view.camera.pitch = 0.;
    assert_eq!(
        click(&mut view, egui::pos2(640., 420.)),
        Some(Picked::Face(face("face-3")))
    );
    view.camera.yaw = std::f64::consts::PI;
    assert_eq!(
        click(&mut view, egui::pos2(640., 420.)),
        Some(Picked::Face(face("face-4")))
    );
    assert_eq!(click(&mut view, egui::pos2(20., 780.)), None);
}

#[test]
fn repairs_are_decided_one_by_one_or_by_kind_and_the_document_stays_as_read() {
    let mut model = block();
    model.decide_kind(ChangeKind::RemoveSmallEdge, ChangeState::Accepted);
    model.decide(&change("change-2"), ChangeState::Refused);
    let states: Vec<_> = model
        .document
        .changes
        .iter()
        .map(|change| model.state_of(change))
        .collect();
    assert_eq!(
        states,
        [
            ChangeState::Accepted,
            ChangeState::Refused,
            ChangeState::Proposed
        ]
    );
    assert!(
        model
            .document
            .changes
            .iter()
            .all(|change| change.state == ChangeState::Proposed)
    );
}

fn saved_block(folder: &Path, edit: impl FnOnce(&mut Value)) -> CadModel {
    let (mut document, view) = block_json();
    edit(&mut document);
    let path = folder.join(DOCUMENT_FILE);
    std::fs::write(&path, document.to_string()).unwrap();
    std::fs::write(folder.join(VIEW_FILE), view.to_string()).unwrap();
    CadModel::open(&path).unwrap()
}

#[test]
fn a_region_is_kept_on_disk_and_a_lost_one_waits_for_an_engineer() {
    let folder = tempfile::tempdir().unwrap();
    let mut model = saved_block(folder.path(), |_| {});
    assert!(model.name_region(" ", &[face("face-1")]).is_err());
    assert!(model.name_region("load", &[]).is_err());
    assert!(model.name_region("load", &[face("face-99")]).is_err());
    model.name_region("load", &[face("face-1")]).unwrap();
    model.name_region("support", &[face("face-2")]).unwrap();
    assert!(model.name_region("other", &[face("face-1")]).is_err());
    assert_eq!(model.regions().len(), 2);

    let reopened = saved_block(folder.path(), |_| {});
    assert_eq!(reopened.region_faces("load"), [face("face-1")]);

    let mut changed = saved_block(folder.path(), |document| {
        document["source"]["shape_sha256"] = json!("cd");
        document["faces"][0]["surface"] = json!({"type": "freeform", "kernel_type": "bspline"});
    });
    assert!(changed.regions().is_empty());
    assert!(changed.name_region("new", &[face("face-3")]).is_err());
    assert!(
        changed
            .confirm_assignments("An engineer", "New top")
            .is_err()
    );
    changed.assign_region("load", vec![face("face-1")]);
    assert!(changed.confirm_assignments(" ", "New top").is_err());
    changed
        .confirm_assignments("An engineer", "New top")
        .unwrap();
    assert_eq!(changed.region_faces("load"), [face("face-1")]);
    assert_eq!(changed.region_faces("support"), [face("face-2")]);
}

#[test]
fn a_draft_is_asked_for_followed_changed_by_the_engineer_and_stopped() {
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().join("project.json");
    assert!(drafts::create(&project, "  ").is_err());
    let first = drafts::create(&project, "A lighter bracket").unwrap();
    let second = drafts::create(&project, "A stiffer bracket").unwrap();
    assert_ne!(first, second);
    let mut found = Vec::new();
    assert!(drafts::refresh(&project, &mut found).unwrap());
    assert!(!drafts::refresh(&project, &mut found).unwrap());
    assert_eq!(found[0].progress(), Progress::Waiting);
    let directory = found[0].directory.clone();
    for thickness in [12., 10.] {
        let iteration = Iteration {
            part: part(thickness),
            reason: "Try it".into(),
            result: json!({}),
            solve_ms: 0,
        };
        record(&directory, iteration, 9, 9).unwrap();
    }
    drafts::refresh(&project, &mut found).unwrap();
    assert_eq!(found[0].iterations.len(), 2);
    assert_eq!(found[0].progress(), Progress::Working);
    found[0].request_stop().unwrap();
    found[0].request_stop().unwrap();
    let mut reread = Vec::new();
    drafts::refresh(&project, &mut reread).unwrap();
    assert_eq!(reread[0].progress(), Progress::Stopping);
    let [before, after]: &[Iteration; 2] = reread[0].iterations.as_slice().try_into().unwrap();
    let changes = differences(&before.part, &after.part);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].before, "12 mm");
    assert_eq!(changes[0].after, "10 mm");
}

#[test]
fn a_draft_result_is_met_only_with_a_margin_and_without_an_error() {
    let verdict = |result: Value| outcome(&result).verdict;
    assert_eq!(verdict(json!({"margin": 0.1})), Verdict::Met);
    assert_eq!(verdict(json!({"margin": -0.1})), Verdict::Missed);
    assert_eq!(verdict(json!({"value": 5})), Verdict::NotChecked);
    assert_eq!(
        verdict(json!({"margin": 0.1, "meets_requirements": false})),
        Verdict::Unreliable
    );
    assert_eq!(
        verdict(json!({"margin": 1, "error": "missing solid"})),
        Verdict::Failed
    );
    let regions = json!({"region_state": {"bolts": "kept", "load": "split", "rib": "new"}});
    assert_eq!(
        outcome(&regions).facts,
        [("Regions", "load: split, rib: new".to_owned())]
    );
}

#[test]
fn every_tab_draws_in_both_themes() {
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().join("project.json");
    drafts::create(&project, "A lighter bracket").unwrap();
    for theme in [Theme::Light, Theme::Dark] {
        let ctx = egui::Context::default();
        ctx.set_global_style(theme.style(&FontSet::default()));
        let mut studio = StudioState::default();
        studio.show_model(block());
        studio.picked = vec![Picked::Face(face("face-1"))];
        for (tab, _) in StudioTab::ALL {
            studio.tab = tab;
            let output = frame(&ctx, Vec::new(), |ui| {
                studio.ui(ui, ViewportBackground::Automatic, Some(&project));
            });
            assert!(!output.shapes.is_empty());
        }
    }
}

#[test]
fn every_control_has_a_name_and_the_keyboard_reaches_the_tree_the_view_and_the_tabs() {
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().join("project.json");
    let id = drafts::create(&project, "A lighter bracket").unwrap();
    let mut found = Vec::new();
    drafts::refresh(&project, &mut found).unwrap();
    assert_eq!(found[0].id, id);
    for (tab, name) in StudioTab::ALL {
        let ctx = egui::Context::default();
        ctx.set_global_style(Theme::Light.style(&FontSet::default()));
        ctx.enable_accesskit();
        let mut studio = StudioState::default();
        studio.show_model(block());
        studio.picked = vec![Picked::Face(face("face-1"))];
        studio.tab = tab;
        let mut reached = BTreeSet::new();
        for _ in 0..60 {
            let tab_key = egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let output = frame(&ctx, vec![tab_key], |ui| {
                studio.ui(ui, ViewportBackground::Automatic, Some(&project));
            });
            let update = output.platform_output.accesskit_update.unwrap();
            for (id, node) in &update.nodes {
                let title = node.label().or(node.value()).unwrap_or_default();
                let is_scroll_bar = node.role() == egui::accesskit::Role::ScrollBar;
                if !is_scroll_bar && node.supports_action(egui::accesskit::Action::Click) {
                    assert!(!title.is_empty(), "{name}: {node:?}");
                }
                if *id == update.focus {
                    reached.insert(title.to_owned());
                }
            }
        }
        for (_, other) in StudioTab::ALL {
            assert!(reached.contains(other), "{name}: {other} in {reached:?}");
        }
        assert!(reached.iter().any(|at| at.contains("Faces")), "{reached:?}");
        assert!(reached.len() > 10, "{name}: {reached:?}");
    }
}

#[test]
fn a_drawn_rectangle_is_sized_and_saved_in_the_draft_and_an_open_line_is_not() {
    let mut editor = SketchEditor::default();
    editor.tool = Tool::Line;
    editor.click([0., 0.]);
    editor.click([5., 0.]);
    assert!(editor.finished().is_err());
    editor.undo();
    editor.tool = Tool::Rectangle;
    editor.click([0., 0.]);
    editor.click([20., 10.]);
    editor.selected = vec![Item::Curve(0)];
    editor.set_dimension(32.);
    let sketch = editor.finished().unwrap();
    let length = sketch.points_mm[1][0] - sketch.points_mm[0][0];
    assert!((length.abs() - 32.).abs() < 1e-6);
    assert!(sketch.points_mm[0][0].abs() < 1e-9);
    editor.selected = vec![Item::Curve(2)];
    editor.delete_selected();
    assert!(editor.finished().is_err());
    editor.undo();

    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().join("project.json");
    drafts::create(&project, "A plate").unwrap();
    let mut agent = AgentState::default();
    agent.set_project(Some(&project));
    agent.poll(&egui::Context::default());
    let candidate = agent.with_sketch(sketch).unwrap();
    assert_eq!(candidate.part.sketch.unwrap().curves.len(), 4);
    assert!(agent.with_feature("Move face", String::new()).is_none());
}

#[test]
fn a_step_file_is_read_repaired_saved_and_read_again() {
    let finish = |work: Task<CadModel>| {
        loop {
            if let Some(loaded) = work.finished() {
                return loaded;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("part.step");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/phase13/geometry/faults/features.step");
    std::fs::copy(fixture, &path).unwrap();
    let source = std::fs::read(&path).unwrap();
    let mut model = match finish(Task::open(path.clone())) {
        Ok(model) => model,
        Err(error) => {
            let error = error.to_string();
            assert!(
                error.contains("not installed") || error.contains("Docker"),
                "{error}"
            );
            eprintln!("skipped: {error}");
            return;
        }
    };
    assert!(!model.document.changes.is_empty());
    let largest = model
        .document
        .faces
        .iter()
        .max_by(|a, b| a.area_m2.total_cmp(&b.area_m2))
        .unwrap()
        .id
        .clone();
    model.name_region("load", &[largest]).unwrap();
    let kinds: Vec<_> = model.document.changes.iter().map(|it| it.kind).collect();
    for kind in kinds {
        model.decide_kind(kind, ChangeState::Accepted);
    }
    let before = model.volume_m3().unwrap();
    let mut repaired = finish(Task::apply(&model)).unwrap();
    assert!(repaired.repaired.is_some());
    assert_ne!(repaired.volume_m3().unwrap(), before);
    assert!(repaired.unmatched.is_none(), "{:?}", repaired.unmatched);
    let saved = repaired.save_repaired().unwrap();
    assert_ne!(saved, path);
    assert_eq!(std::fs::read(&path).unwrap(), source);
    let again = finish(Task::open(saved)).unwrap();
    assert!((again.volume_m3().unwrap() / repaired.volume_m3().unwrap() - 1.).abs() < 1e-9);
    assert_eq!(again.region_faces("load").len(), 1);
}

#[test]
fn a_face_is_moved_and_a_hole_changed_by_a_feature_that_finds_them_by_their_measures() {
    let base = "from build123d import *\npart = Box(40, 20, 10) - Pos(8, 0, 0) * Cylinder(4, 10)\n";
    let build = |source: &str| {
        let staging = tempfile::tempdir().unwrap();
        let job = GeometryJob::build(source, &BTreeMap::new(), GeometryLimits::default()).unwrap();
        Docker::local().and_then(|docker| {
            docker.geometry(
                &job,
                &staging.path().canonicalize().unwrap(),
                GEOMETRY_GRANT.limits(WallTime::DEFAULT),
                &Default::default(),
            )
        })
    };
    let volume = |document: &GeometryDocument| {
        1e9 * document
            .bodies
            .iter()
            .map(|body| body.volume_m3.unwrap())
            .sum::<f64>()
    };
    let start = match build(base) {
        Ok(result) => result.document,
        Err(SolveError::Unavailable(reason) | SolveError::Unsupported(reason)) => {
            eprintln!("skipped: {reason}");
            return;
        }
        Err(error) => panic!("{error}"),
    };
    let top = start.faces.iter().find(|it| it.normal[2] > 0.9).unwrap();
    let round = start.faces.iter().find(|it| hole(it).is_ok()).unwrap();
    assert!(DirectEdit::MoveFace { mm: 1. }.source(round).is_err());
    assert!(
        DirectEdit::ResizeHole { diameter_mm: 6. }
            .source(top)
            .is_err()
    );
    let solid = |height: f64, radius: f64| height * (800. - std::f64::consts::PI * radius * radius);
    for (edit, face, wanted) in [
        (DirectEdit::MoveFace { mm: 2.5 }, top, solid(12.5, 4.)),
        (DirectEdit::MoveFace { mm: -3. }, top, solid(7., 4.)),
        (
            DirectEdit::ResizeHole { diameter_mm: 10. },
            round,
            solid(10., 5.),
        ),
        (
            DirectEdit::ResizeHole { diameter_mm: 5. },
            round,
            solid(10., 2.5),
        ),
    ] {
        let made = build(&format!("{base}{}", edit.source(face).unwrap())).unwrap();
        let found = volume(&made.document);
        assert!(
            (found - wanted).abs() < 1e-3,
            "{edit:?}: {found} and {wanted}"
        );
    }
    let tube = "from build123d import *\npart = Cylinder(10, 10) - Cylinder(4, 10)\n";
    let walls = build(tube).unwrap().document;
    let inner = walls.faces.iter().find(|face| hole(face).is_ok()).unwrap();
    let selector = direct::region(&[inner], &walls.faces);
    build(&format!("{tube}selected = {selector}\nif len(selected) != 1 or abs(selected[0].area - 251.327412287) > 0.001:\n    raise ValueError('Wrong tube wall')\n")).unwrap();
    let gone = format!(
        "from build123d import *\npart = Box(5, 5, 5)\n{}",
        DirectEdit::MoveFace { mm: 1. }.source(top).unwrap()
    );
    let error = build(&gone).unwrap_err().to_string();
    assert!(error.contains("not there any more"), "{error}");
}

#[test]
fn a_second_repair_can_be_applied_after_the_first_was_saved() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("block.step");
    let source = b"ISO-10303-21; the original";
    std::fs::write(&path, source).unwrap();
    let (mut document, mut view) = block_json();
    document["source"]["sha256"] = json!(sha256_bytes(source));
    view["source_sha256"] = json!(sha256_bytes(source));
    let mut model = CadModel::new(
        path,
        GeometryDocument::parse(document.to_string().as_bytes()).unwrap(),
        GeometryView::parse(view.to_string().as_bytes()).unwrap(),
    )
    .unwrap();
    model.repaired = Some(b"ISO-10303-21; the repaired shape".to_vec());
    let saved = model.save_repaired().unwrap();
    assert_eq!(model.path, saved);
    model.decide(&change("change-2"), ChangeState::Accepted);
    model.repair_job().unwrap();
}

#[test]
fn an_edit_may_follow_a_shape_when_only_failed_iterations_came_after_it() {
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().canonicalize().unwrap().join("project.json");
    create_project(&project, "Plate", &json!({})).unwrap();
    let id = drafts::create(&project, "A plate").unwrap();
    let directory = Draft::directory(&project, &id).unwrap();
    let add = |at: usize, result: Value, has_shape: bool| {
        let iteration = Iteration {
            part: part(10.),
            reason: "Try it".into(),
            result,
            solve_ms: 0,
        };
        record(&directory, iteration, 9, 9).unwrap();
        if has_shape {
            let files = directory.join(at.to_string());
            std::fs::create_dir_all(&files).unwrap();
            std::fs::write(files.join(DOCUMENT_FILE), "{}").unwrap();
        }
    };
    let follows = |base| {
        let draft = Draft::start(&project, &id, "A plate", None, Default::default()).unwrap();
        can_follow(&draft, base)
    };
    add(0, json!({}), true);
    assert!(follows(Some(0)));
    assert!(!follows(None));
    add(1, json!({"error": "no solid"}), false);
    assert!(follows(Some(0)));
    assert!(follows(Some(1)));
    add(2, json!({"error": "the mesh is too distorted"}), true);
    assert!(!follows(Some(0)));
    assert!(follows(Some(2)));
    assert!(!follows(Some(3)));
}

#[test]
fn a_shape_that_failed_to_load_can_be_tried_again() {
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().join("project.json");
    let id = drafts::create(&project, "A block").unwrap();
    let directory = drafts::folder(&project).join(id);
    let iteration = Iteration {
        part: part(10.),
        reason: "Try it".into(),
        result: json!({}),
        solve_ms: 0,
    };
    record(&directory, iteration, 9, 9).unwrap();
    let files = directory.join("0");
    std::fs::create_dir_all(&files).unwrap();
    let path = files.join(DOCUMENT_FILE);
    std::fs::write(&path, "damaged").unwrap();
    let ctx = egui::Context::default();
    ctx.set_global_style(Theme::Light.style(&FontSet::default()));
    ctx.enable_accesskit();
    let mut studio = StudioState::default();
    let mut show = |events, is_done: &dyn Fn(&StudioState) -> bool| {
        let mut events = Some(events);
        for _ in 0..4000 {
            let output = frame(&ctx, events.take().unwrap_or_default(), |ui| {
                studio.ui(ui, ViewportBackground::Automatic, Some(&project));
            });
            if is_done(&studio) {
                return output.platform_output.accesskit_update.unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the shape did not finish loading");
    };
    let failed = |studio: &StudioState| studio.shapes.ready.get(&path).is_some_and(Result::is_err);
    show(Vec::new(), &failed);
    let update = show(Vec::new(), &failed);
    let (target_node, _) = update
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some("Try again"))
        .expect("a button to try again");
    saved_block(&files, |_| {});
    let click = egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Click,
        target_tree: egui::accesskit::TreeId::ROOT,
        target_node: *target_node,
        data: None,
    };
    show(
        vec![egui::Event::AccessKitActionRequest(click)],
        &|studio| studio.shapes.ready.get(&path).is_some_and(Result::is_ok),
    );
}

#[test]
fn trying_a_design_again_reads_a_shape_that_changed_meanwhile() {
    let folder = tempfile::tempdir().unwrap();
    let project = project_of(folder.path(), "longer-cantilever");
    let ctx = egui::Context::default();
    ctx.set_global_style(Theme::Light.style(&FontSet::default()));
    ctx.enable_accesskit();
    let mut studio = StudioState {
        tab: StudioTab::Design,
        ..StudioState::default()
    };
    settle(&mut studio.design, &project);
    let old = studio.design.shape_key().unwrap();
    let show = |studio: &mut StudioState, events| {
        frame(&ctx, events, |ui| {
            studio.ui(ui, ViewportBackground::Automatic, Some(&project));
        })
        .platform_output
        .accesskit_update
        .unwrap()
    };
    let failed = || Err("Docker is not running".to_string());
    studio.shapes.ready.insert(old.clone(), failed());
    show(&mut studio, Vec::new());
    let update = show(&mut studio, Vec::new());
    for (from, to) in [("geometry.json", "geometry.json"), ("step", "shape.step")] {
        let changed = shape_fixture(&format!("housing.{from}"));
        std::fs::copy(changed, project.with_file_name(to)).unwrap();
    }
    let (target_node, _) = update
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some("Try again"))
        .expect("a button to try again");
    let click = egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Click,
        target_tree: egui::accesskit::TreeId::ROOT,
        target_node: *target_node,
        data: None,
    };
    show(
        &mut studio,
        vec![egui::Event::AccessKitActionRequest(click)],
    );
    settle(&mut studio.design, &project);
    assert_ne!(studio.design.shape_key().unwrap(), old);
}

#[test]
fn the_engineer_edits_the_same_draft_as_the_agent_until_it_is_stopped() {
    fn wait<T>(task: Task<T>) -> Result<T, String> {
        loop {
            if let Some(result) = task.finished() {
                return result;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().canonicalize().unwrap().join("project.json");
    create_project(&project, "Plate", &json!({})).unwrap();
    let id = drafts::create(&project, "A plate with a hole").unwrap();
    let first = Part {
        source: "part = Box(40, 20, thickness) - Pos(8, 0, 0) * Cylinder(4, thickness)".into(),
        ..part(10.)
    };
    let add = |part: Part, base| wait(Task::record(&project, &id, "A plate", part, "Try it", base));
    match add(first, None) {
        Err(error) if error.contains("not installed") || error.contains("Docker") => {
            eprintln!("skipped: {error}");
            return;
        }
        added => assert_eq!(added, Ok(0)),
    }
    let mut agent = AgentState::default();
    agent.set_project(Some(&project));
    agent.poll(&egui::Context::default());
    let shown = wait(Task::open(agent.shape(0).unwrap())).unwrap();
    assert!(shown.regions().is_empty());
    let top = shown
        .document
        .faces
        .iter()
        .find(|face| face.normal[2] > 0.9)
        .unwrap();
    let source = DirectEdit::MoveFace { mm: 2. }.source(top).unwrap();
    let candidate = agent.with_feature("move_face", source).unwrap();
    let preview = wait(Task::build(candidate.part.clone())).unwrap();
    let grown = preview.volume_m3().unwrap() / shown.volume_m3().unwrap();
    assert!((grown - 1.2).abs() < 1e-6, "{grown}");
    assert_eq!(add(candidate.part.clone(), candidate.base), Ok(1));
    assert!(
        add(candidate.part.clone(), candidate.base)
            .unwrap_err()
            .contains("draft changed")
    );
    let mut found = Vec::new();
    drafts::refresh(&project, &mut found).unwrap();
    assert_eq!(found[0].iterations.len(), 2);
    assert!(found[0].shape_path(1).is_some());

    let on_top = agent
        .with_region("top", direct::region(&[top], &shown.document.faces))
        .unwrap();
    let mut boss = SketchEditor::default();
    boss.sketch.plane = Plane::Region("top".into());
    boss.sketch.operation = Operation::ExtrudeMm(3.);
    boss.tool = Tool::Rectangle;
    boss.click([-12., -5.]);
    boss.click([-2., 5.]);
    let with_boss = Part {
        sketch: Some(boss.finished().unwrap()),
        ..on_top.part.clone()
    };
    let raised = wait(Task::build(with_boss)).unwrap();
    assert_eq!(raised.region_faces("top").len(), 1);
    let added = 1e9 * (raised.volume_m3().unwrap() - shown.volume_m3().unwrap());
    assert!((added - 300.).abs() < 1e-3, "{added}");
    let mut pocket = SketchEditor::default();
    pocket.sketch.plane = Plane::Region("top".into());
    pocket.sketch.operation = Operation::CutMm(4.);
    pocket.tool = Tool::Circle;
    pocket.click([-10., 0.]);
    pocket.click([-7., 0.]);
    let with_pocket = Part {
        sketch: Some(pocket.finished().unwrap()),
        ..on_top.part
    };
    let cut = wait(Task::build(with_pocket)).unwrap();
    let removed = 1e9 * (shown.volume_m3().unwrap() - cut.volume_m3().unwrap());
    assert!((removed - 36. * PI).abs() < 1e-3, "{removed}");
    let mut ring = SketchEditor::default();
    ring.sketch.plane = Plane::Xz;
    ring.sketch.operation = Operation::RevolveDegrees(360.);
    ring.tool = Tool::Rectangle;
    ring.click([5., 0.]);
    ring.click([10., 4.]);
    let turned = wait(Task::build(Part {
        sketch: Some(ring.finished().unwrap()),
        ..Part::default()
    }))
    .unwrap();
    let volume = 1e9 * turned.volume_m3().unwrap();
    assert!((volume - 300. * PI).abs() < 1e-3, "{volume}");

    let record_file = found[0].directory.join("draft.json");
    let mut draft: Value = serde_json::from_slice(&std::fs::read(&record_file).unwrap()).unwrap();
    draft["start"] = json!({
        "from_design": true, "part": found[0].iterations[0].part, "setup": null,
        "requirements": [], "budget": DraftBudget::default(),
    });
    std::fs::write(&record_file, draft.to_string()).unwrap();
    let ctx = egui::Context::default();
    ctx.set_global_style(Theme::Light.style(&FontSet::default()));
    let mut studio = StudioState::default();
    studio.agent.compared_with = Some(Against::Design);
    let design = found[0].directory.join("design");
    while !studio.shapes.ready.contains_key(&design) {
        frame(&ctx, Vec::new(), |ui| {
            studio.ui(ui, ViewportBackground::Automatic, Some(&project));
        });
        studio.agent.compared_with = Some(Against::Design);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let design = shape_before(&studio.agent, &studio.shapes, Against::Design).unwrap();
    let same = design.volume_m3().unwrap() / shown.volume_m3().unwrap();
    assert!((same - 1.).abs() < 1e-9, "{same}");

    let mut gone = candidate.part.clone();
    gone.regions
        .insert("top".into(), direct::region(&[top], &shown.document.faces));
    gone.sketch.clone_from(&boss.finished().ok());
    assert!(wait(Task::build(gone)).is_err());
    found[0].request_stop().unwrap();
    assert!(
        add(candidate.part, Some(1))
            .unwrap_err()
            .contains("stopped")
    );
}

#[test]
fn a_proposal_can_refer_to_an_earlier_iteration() {
    let title = "Draft plate, iteration 1. Keep the thinner plate.";
    assert_eq!(drafts::proposed_iteration("plate", title, 3), Some(1));
    assert_eq!(drafts::proposed_iteration("plate", title, 1), None);
    assert_eq!(drafts::proposed_iteration("other", title, 3), None);
}

#[test]
fn a_failed_region_write_keeps_the_assignment_pending() {
    let folder = tempfile::tempdir().unwrap();
    let mut model = saved_block(folder.path(), |_| {});
    model.name_region("load", &[face("face-1")]).unwrap();
    let mut changed = saved_block(folder.path(), |document| {
        document["faces"][0]["surface"] = json!({"type": "freeform", "kernel_type": "bspline"});
        document["source"]["shape_sha256"] = json!("cd");
    });
    changed.assign_region("load", vec![face("face-1")]);
    let path = changed.path.with_extension("regions.json");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert!(changed.confirm_assignments("Engineer", "Top").is_err());
    assert!(changed.regions().is_empty());
    assert_eq!(
        changed.unmatched.unwrap().assigned["load"],
        [face("face-1")]
    );
}

#[test]
fn discard_is_disabled_until_the_save_result_is_consumed() {
    let ctx = egui::Context::default();
    ctx.set_global_style(Theme::Light.style(&FontSet::default()));
    ctx.enable_accesskit();
    let project = Path::new("project.json");
    let candidate = super::preview::Candidate {
        base: None,
        what: "plate".into(),
        part: part(5.),
    };
    let building = Task::start("Building".into(), |_| Err("Build failed"));
    let mut preview =
        super::preview::Preview::new(candidate, project, "plate".into(), "Plate".into(), building);
    preview.saving = Some(Task::start("Adding".into(), |_| Ok::<_, String>(1)));
    let output = frame(&ctx, Vec::new(), |ui| {
        preview.ui(ui, project, None);
    });
    let update = output.platform_output.accesskit_update.unwrap();
    let discard = update
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some("Discard"))
        .unwrap();
    assert!(discard.1.is_disabled());
}

#[test]
fn a_missing_curve_point_keeps_the_existing_sketch_open() {
    let mut editor = SketchEditor::default();
    let original = editor.sketch.clone();
    let mut broken = original.clone();
    broken.points_mm = vec![[0., 0.], [1., 0.]];
    broken
        .curves
        .push(isogaze_pipeline::sketch::Curve::Line([0, 99]));
    assert!(editor.load(broken).is_err());
    assert_eq!(editor.sketch, original);
}

fn shape_fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/phase13/regions")
        .join(name)
}

pub(super) fn project_of(folder: &Path, shape: &str) -> PathBuf {
    let root = folder.canonicalize().unwrap();
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cube = root.join("cube.vtu");
    std::fs::copy(repository.join("fixtures/phase-02/f-cube.vtu"), &cube).unwrap();
    let project = root.join("project.json");
    default_project_for_source(&open_source(&cube).unwrap(), &project)
        .unwrap()
        .save_atomic(&project)
        .unwrap();
    let write =
        |name: &str, value: Value| std::fs::write(root.join(name), value.to_string()).unwrap();
    let regions = [("root", "face-1"), ("tip", "face-2")].map(|(name, id)| Region {
        name: name.into(),
        faces: vec![face(id)],
    });
    let before = GeometryDocument::read(&shape_fixture("cantilever.geometry.json")).unwrap();
    let record = RegionDocument::record(before, FaceOrigins::new(), regions.to_vec()).unwrap();
    write("regions.json", json!(record));
    for (from, to) in [("geometry.json", "geometry.json"), ("step", "shape.step")] {
        std::fs::copy(shape_fixture(&format!("{shape}.{from}")), root.join(to)).unwrap();
    }
    write(
        "mesh.json",
        json!({
            "version": 1, "geometry": "shape.step", "solver": "calculix", "maximum_size_m": 0.02,
            "boundaries": [{"name": "root", "select": {"by": "region"}}],
            "volumes": [{"name": "beam", "select": {"by": "remaining"}}]
        }),
    );
    std::fs::copy(
        repository.join("crates/isogaze-pipeline/templates/linear-cantilever.json"),
        root.join("case.json"),
    )
    .unwrap();
    let mut document: Value = serde_json::from_slice(&std::fs::read(&project).unwrap()).unwrap();
    document["pipeline"] = json!({
        "version": 1, "mesh": "mesh.json", "case": "case.json",
        "regions": {"record": "regions.json", "geometry": "geometry.json"}
    });
    std::fs::write(&project, document.to_string()).unwrap();
    project
}

pub(super) fn settle(design: &mut DesignState, project: &Path) {
    design.poll(Some(project));
    while design.is_busy() {
        std::thread::sleep(std::time::Duration::from_millis(20));
        design.poll(Some(project));
    }
}

fn fates(design: &DesignState) -> Vec<(String, Fate)> {
    let facts = design.facts.as_ref().unwrap().as_ref().unwrap();
    let rows = facts.regions.as_ref().unwrap();
    rows.iter()
        .map(|row| (row.name.clone(), row.fate))
        .collect()
}

fn needs_docker<T>(result: &Option<Result<T, String>>) -> bool {
    match result {
        Some(Err(error)) if error.contains("not installed") || error.contains("Docker") => {
            eprintln!("skipped: {error}");
            true
        }
        _ => false,
    }
}

#[test]
fn a_moved_region_is_kept_and_a_lost_one_is_assigned_by_picking_and_an_engineer() {
    let folder = tempfile::tempdir().unwrap();
    let project = project_of(folder.path(), "longer-cantilever");
    let mut design = DesignState::default();
    settle(&mut design, &project);
    assert_eq!(
        fates(&design),
        [("root".into(), Fate::Kept), ("tip".into(), Fate::Moved)]
    );
    let folder = tempfile::tempdir().unwrap();
    let project = project_of(folder.path(), "housing");
    settle(&mut design, &project);
    let lost = [("root".into(), Fate::Lost), ("tip".into(), Fate::Lost)];
    assert_eq!(fates(&design), lost);
    design.assigned = BTreeMap::from([
        ("root".into(), vec![face("face-3")]),
        ("tip".into(), vec![face("face-2")]),
    ]);
    design.focus = Some(Focus::Region("root".into()));
    assert_eq!(design.marks(&[]).region, BTreeSet::from([face("face-3")]));
    design.reason = "The part is a pipe now".into();
    design.propose_regions();
    settle(&mut design, &project);
    assert!(matches!(design.said, Some(Ok(_))), "{:?}", design.said);
    assert_eq!(fates(&design), lost);
    let store = ProductStore::new(&project);
    let entry = store.read().unwrap().entries.pop().unwrap();
    store.confirm(&entry, "Test Engineer").unwrap();
    let mut design = DesignState::default();
    settle(&mut design, &project);
    assert!(fates(&design).iter().all(|(_, fate)| *fate == Fate::Kept));
}

#[test]
fn a_draft_names_the_region_that_needs_faces_and_shows_its_candidates() {
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().join("project.json");
    draft_with_a_lost_region(&project);
    let mut found = Vec::new();
    drafts::refresh(&project, &mut found).unwrap();
    let rows = draft_regions(&found[0], 1);
    assert_eq!(rows[0].fate, Fate::Kept);
    assert_eq!(
        (rows[1].name.as_str(), rows[1].fate),
        ("tip", Fate::NeedsYou)
    );
    assert_eq!(rows[1].faces, [face("face-2"), face("face-3")]);
    assert!(draft_regions(&found[0], 0).is_empty());
}

pub(super) fn draft_with_a_lost_region(project: &Path) {
    let id = drafts::create(project, "A longer beam").unwrap();
    let directory = drafts::folder(project).join(id);
    let regions = [("root", "face-1", "a"), ("tip", "face-2", "b")];
    for (at, shape, tip, result) in [
        (0, "cantilever", "face-2", json!({})),
        (
            1,
            "longer-cantilever",
            "face-3",
            json!({"error": "regions"}),
        ),
    ] {
        let files = directory.join(at.to_string());
        std::fs::create_dir_all(&files).unwrap();
        let document = shape_fixture(&format!("{shape}.geometry.json"));
        std::fs::copy(document, files.join(DOCUMENT_FILE)).unwrap();
        let names = json!({"regions": {"root": ["face-1"], "tip": [tip]}, "origins": {}});
        std::fs::write(files.join("names.json"), names.to_string()).unwrap();
        let iteration = Iteration {
            part: Part {
                regions: regions
                    .map(|(name, _, source)| (name.into(), source.into()))
                    .into(),
                ..part(10.)
            },
            reason: "Try it".into(),
            result,
            solve_ms: 0,
        };
        record(&directory, iteration, 9, 9).unwrap();
    }
}

#[test]
fn contacts_are_found_shown_and_decided_only_by_an_engineer() {
    let folder = tempfile::tempdir().unwrap();
    let project = project_of(folder.path(), "blocks");
    let mut design = DesignState::default();
    settle(&mut design, &project);
    design.find_contacts();
    settle(&mut design, &project);
    if needs_docker(&design.said) {
        return;
    }
    let contacts = |design: &DesignState| {
        let facts = design.facts.as_ref().unwrap().as_ref().unwrap();
        facts.contacts.as_ref().unwrap().clone()
    };
    let found = contacts(&design);
    assert_eq!(found.len(), 3, "{:?}", design.said);
    assert!(
        found
            .iter()
            .all(|view| view.state == ContactState::Proposed)
    );
    design.focus = Some(Focus::Contact(found[0].entry.clone()));
    let marks = design.marks(&[]);
    let pair = &found[0].contact.pairs[0];
    assert!(marks.fades);
    assert!(marks.region.contains(&pair.first_face) && marks.region.contains(&pair.second_face));
    let mut studio = StudioState {
        tab: StudioTab::Design,
        design,
        ..StudioState::default()
    };
    let key = studio.design.shape_key().unwrap();
    studio.shapes.ready.insert(key, Ok(block()));
    let ctx = egui::Context::default();
    ctx.set_global_style(Theme::Light.style(&FontSet::default()));
    ctx.enable_accesskit();
    let mut action = None;
    let mut show = |events| {
        let output = frame(&ctx, events, |ui| {
            action = studio.ui(ui, ViewportBackground::Automatic, Some(&project));
        });
        output.platform_output.accesskit_update.unwrap()
    };
    show(Vec::new());
    let update = show(Vec::new());
    let (target_node, _) = update
        .nodes
        .iter()
        .filter(|(_, node)| node.label() == Some("Review and decide"))
        .min_by(|(_, a), (_, b)| {
            let top = |node: &egui::accesskit::Node| node.bounds().unwrap().y0;
            top(a).total_cmp(&top(b))
        })
        .expect("a button to decide");
    show(vec![egui::Event::AccessKitActionRequest(
        egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: *target_node,
            data: None,
        },
    )]);
    assert_eq!(
        action,
        Some(super::StudioAction::ReviewEntry(found[0].entry.clone()))
    );
    let store = ProductStore::new(&project);
    let model = store.read().unwrap();
    let engineer = "Test Engineer";
    assert!(model.entry(&found[0].entry).unwrap().confirmed.is_none());
    store
        .confirm(model.entry(&found[0].entry).unwrap(), engineer)
        .unwrap();
    let refused = store.read().unwrap();
    store
        .withdraw(refused.entry(&found[1].entry).unwrap(), engineer, "Too far")
        .unwrap();
    let mut design = DesignState::default();
    settle(&mut design, &project);
    let states: Vec<_> = contacts(&design).iter().map(|view| view.state).collect();
    assert_eq!(
        states,
        [
            ContactState::Accepted,
            ContactState::Refused,
            ContactState::Proposed
        ]
    );
}

#[test]
fn a_fluid_volume_is_shown_inside_the_part_and_a_leak_is_pointed_at() {
    let extracted = |shape: &str, outlet: &str| {
        let folder = tempfile::tempdir().unwrap();
        let project = project_of(folder.path(), shape);
        let mut design = DesignState::default();
        settle(&mut design, &project);
        for (name, id) in [("inlet", "face-3"), ("outlet", outlet)] {
            design.opening = name.into();
            design.add_opening(&[Picked::Face(face(id))]).unwrap();
        }
        design.opening = "inlet".into();
        assert!(design.add_opening(&[Picked::Face(face("face-3"))]).is_err());
        design.extract();
        settle(&mut design, &project);
        design
    };
    let closed = extracted("housing", "face-2");
    if needs_docker(&closed.fluid) {
        return;
    }
    if let Some(Err(error)) = &closed.fluid {
        panic!("{error}");
    }
    let volume = closed.volume().expect("a closed volume");
    assert!((volume.volume_m3().unwrap() / (PI * 1e-5) - 1.).abs() < 1e-6);
    assert!(closed.marks(&[]).fades && closed.leaks().is_empty());
    let leaking = extracted("leaking-housing", "face-4");
    assert!(leaking.volume().is_none());
    let place = leaking.leaks().first().expect("a leak").place_m;
    assert!((place[2] - 0.06).abs() < 0.003, "{place:?}");
}

#[test]
fn design_does_not_inherit_an_imported_face_pick() {
    let mut studio = StudioState::default();
    studio.show_model(block());
    studio.picked.push(Picked::Face(face("face-3")));
    studio.tab = StudioTab::Design;
    frame(&egui::Context::default(), vec![], |ui| {
        studio.ui(ui, ViewportBackground::Automatic, None);
    });
    assert!(studio.picked.is_empty());
}

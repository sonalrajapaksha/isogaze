use super::*;
use crate::{Template, proposal::ParameterValue};
use isogaze_core::workflow::{default_project_for_source, open_source};

const PIPE: &str = "SetFactory(\"OpenCASCADE\");
length = 0.1;
radius = 0.005;
Cylinder(1) = {0, 0, 0, length, 0, 0, radius};
Physical Surface(\"inlet\") = {3};
Physical Surface(\"outlet\") = {2};
Physical Surface(\"wall\") = {1};
Physical Volume(\"fluid\") = {1};
";
const PIPE_MESH: &str =
    r#"{"version":1,"geometry":"pipe.geo","solver":"open_foam","maximum_size_m":0.0016}"#;

struct Fixture {
    root: tempfile::TempDir,
    store: ProposalStore,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("cube.vtu");
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu"),
            &source,
        )
        .unwrap();
        let manifest = root.path().join("project.json");
        let mut project =
            default_project_for_source(&open_source(&source).unwrap(), &manifest).unwrap();
        project
            .extensions
            .insert(
                "pipeline",
                r#"{"version":1,"mesh":"inputs/mesh.json","case":"case.json"}"#,
            )
            .unwrap();
        project.save_atomic(&manifest).unwrap();
        fs::create_dir(root.path().join("inputs")).unwrap();
        fs::write(root.path().join("inputs/pipe.geo"), PIPE).unwrap();
        fs::write(root.path().join("inputs/mesh.json"), PIPE_MESH).unwrap();
        fs::write(
            root.path().join("case.json"),
            Template::LaminarPipe.document(),
        )
        .unwrap();
        Self {
            store: ProposalStore::new(&manifest).unwrap(),
            root,
        }
    }

    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.root.path().join(path)).unwrap()
    }

    fn design(&self) -> [String; 3] {
        ["inputs/pipe.geo", "inputs/mesh.json", "case.json"].map(|path| self.text(path))
    }

    fn submit(&self, changes: Vec<ChangeRequest>) -> Result<Proposal, ProposalError> {
        self.store.submit(
            ProposalDraft {
                changes,
                rationale: "Lower the pressure drop".into(),
            },
            Submitter::new("test\u{1b}", 7),
        )
    }

    fn approve(&self, proposal: &Proposal) -> Result<DecidedProposal, ProposalError> {
        self.store.approve(proposal, "A. Engineer", None)
    }

    fn journal(&self) -> Vec<(String, String)> {
        AgentJournal::read_tail(&self.store.manifest, 100)
            .unwrap()
            .entries
            .into_iter()
            .map(|entry| (entry.tool.unwrap(), entry.decision))
            .collect()
    }

    fn interrupt(&self, proposal: &Proposal, written: usize) {
        let design = Design::read(&self.store.manifest).unwrap();
        let (_, rewrites) = design.change(&resize()).unwrap();
        let mut record = self.store.record(&proposal.id).unwrap();
        record.proposal.status = ProposalState::Approved {
            decision: decision("A. Engineer", None).unwrap(),
        };
        record.rewrites = Some(rewrites.clone());
        self.store.save(&record).unwrap();
        for rewrite in &rewrites[..written] {
            let path = self.root.path().join(&rewrite.path);
            self.store.replace(&path, &rewrite.after).unwrap();
        }
    }

    fn recover(&self) -> Vec<ProposalState> {
        self.store
            .recover(&self.store.lock().unwrap())
            .unwrap()
            .into_iter()
            .map(|decided| decided.proposal.status)
            .collect()
    }
}

fn change(
    document: DesignDocument,
    parameter: &str,
    old: impl Serialize,
    new: impl Serialize,
) -> ChangeRequest {
    let value = |value: Value| serde_json::from_value::<ParameterValue>(value).unwrap();
    ChangeRequest {
        document,
        parameter: parameter.into(),
        old: value(json!(old)),
        new: value(json!(new)),
    }
}

fn velocity(old: f64, new: f64) -> ChangeRequest {
    change(
        DesignDocument::Case,
        "/boundaries/0/mean_velocity_m_s",
        old,
        new,
    )
}

fn resize() -> Vec<ChangeRequest> {
    vec![
        change(DesignDocument::Geometry, "radius", 0.005, 0.006),
        change(DesignDocument::Mesh, "/maximum_size_m", 0.0016, 0.0018),
        change(DesignDocument::Case, "/reference/radius_m", 0.005, 0.006),
    ]
}

#[test]
fn an_approved_proposal_changes_every_named_input_once() {
    let fixture = Fixture::new();
    let before = fixture.design();
    let proposal = fixture.submit(resize()).unwrap();
    assert_eq!(proposal.id.as_str(), "p-0001");
    assert_eq!(proposal.submitted_by, Submitter::new("test", 7));
    assert_eq!(proposal.changes[2].label, "reference.radius_m");
    assert_eq!(proposal.changes[2].unit.as_deref(), Some("m"));
    assert_eq!(proposal.inputs[1].path, "inputs/mesh.json");
    assert_eq!(fixture.design(), before);

    let applied = fixture.approve(&proposal).unwrap();
    assert_eq!(applied.warnings, [""; 0]);
    assert_eq!(applied.proposal.status.name(), "applied");
    let after = fixture.design();
    assert_eq!(after[0], PIPE.replace("0.005", "0.006"));
    let mesh: Value = serde_json::from_str(&after[1]).unwrap();
    assert_eq!(mesh["maximum_size_m"], 0.0018);
    let case: Value = serde_json::from_str(&after[2]).unwrap();
    let mut expected: Value = serde_json::from_str(&before[2]).unwrap();
    expected["reference"]["radius_m"] = json!(0.006);
    assert_eq!(case, expected);

    for reviewed in [&proposal, &applied.proposal] {
        assert!(matches!(
            fixture.approve(reviewed),
            Err(ProposalError::AlreadyDecided {
                state: "applied",
                ..
            })
        ));
    }
    assert_eq!(fixture.design(), after);
    let decisions: Vec<_> = fixture.journal().into_iter().map(|row| row.1).collect();
    assert_eq!(
        decisions,
        [
            "received", "applied", "received", "refused", "received", "refused"
        ]
    );
}

#[test]
fn a_changed_project_makes_a_proposal_stale() {
    type Edit = fn(&Fixture);
    let edits: [(Edit, &str); 4] = [
        (
            |fixture| {
                let path = fixture.root.path().join("inputs/pipe.geo");
                fs::write(path, PIPE.replace("0.1", "0.2")).unwrap();
            },
            "geometry",
        ),
        (
            |fixture| {
                let path = fixture.root.path().join("inputs/mesh.json");
                fs::write(path, PIPE_MESH.replace("0.0016", "0.0017")).unwrap();
            },
            "mesh",
        ),
        (
            |fixture| {
                let first = fixture.submit(vec![velocity(0.002, 0.0015)]).unwrap();
                fixture.approve(&first).unwrap();
            },
            "case",
        ),
        (
            |fixture| {
                let text = fixture.text("project.json").replace(
                    "\"case\": \"case.json\"",
                    "\"case\": \"case.json\", \"wall_time_s\": 60",
                );
                fs::write(&fixture.store.manifest, text).unwrap();
            },
            "project pipeline",
        ),
    ];
    for (edit, changed) in edits {
        let fixture = Fixture::new();
        let proposal = fixture.submit(vec![velocity(0.002, 0.001)]).unwrap();
        assert!(!fixture.store.staleness(&proposal).is_stale());
        edit(&fixture);
        let before = fixture.design();
        assert_eq!(fixture.store.staleness(&proposal).to_string(), changed);
        let error = fixture.approve(&proposal).unwrap_err();
        assert!(matches!(error, ProposalError::Stale { .. }), "{error}");
        assert!(error.to_string().contains(changed), "{error}");
        assert_eq!(fixture.design(), before);
        assert_eq!(
            fixture.store.read(&proposal.id).unwrap().status,
            ProposalState::Pending
        );
        fixture
            .store
            .reject(&proposal.id, "A. Engineer", "Out of date")
            .unwrap();
        assert_eq!(fixture.design(), before);
    }
}

#[test]
fn an_approval_cut_short_at_any_file_is_finished_once() {
    for written in 0..=3 {
        let fixture = Fixture::new();
        let proposal = fixture.submit(resize()).unwrap();
        fixture.interrupt(&proposal, written);
        assert!(matches!(
            fixture.submit(vec![velocity(0.002, 0.001)]),
            Err(ProposalError::ApprovalInProgress(_))
        ));
        let states = fixture.recover();
        assert_eq!(states.len(), 1);
        assert_eq!(states[0].name(), "applied", "{written} files");
        let after = fixture.design();
        assert!(after[0].contains("radius = 0.006;"));
        assert!(after[1].contains("0.0018") && after[2].contains("0.006"));
        assert_eq!(fixture.recover(), []);
        assert_eq!(fixture.design(), after);
        assert_eq!(
            fixture.journal(),
            [("proposal_recover".into(), "applied".into())]
        );
    }
}

#[test]
fn an_edit_during_an_interrupted_approval_abandons_all_of_it() {
    for written in 0..=2 {
        let fixture = Fixture::new();
        let [geometry, mesh, _] = fixture.design();
        let proposal = fixture.submit(resize()).unwrap();
        fixture.interrupt(&proposal, written);
        let case = fixture.root.path().join("case.json");
        fs::write(&case, "edited by hand").unwrap();
        let states = fixture.recover();
        assert_eq!(states[0].name(), "abandoned");
        assert_eq!(fixture.design(), [geometry, mesh, "edited by hand".into()]);
        assert_eq!(fixture.recover(), []);
    }
}

#[test]
fn a_change_is_validated_with_the_rules_of_its_document() {
    use DesignDocument::*;
    let fixture = Fixture::new();
    let before = fixture.design();
    for (changes, expected) in [
        (vec![], "1 to 32 changes"),
        (vec![velocity(0.002, 0.002)], "already has"),
        (vec![velocity(0.003, 0.001)], "is 0.002, not 0.003"),
        (
            vec![velocity(0.002, 0.001), velocity(0.001, 0.003)],
            "changed twice",
        ),
        (vec![velocity(0.002, -1.)], "mean_velocity_m_s"),
        (vec![velocity(0.002, 1e300)], "mean_velocity_m_s"),
        (
            vec![change(Case, "/version", 2, 1)],
            "no changeable parameter",
        ),
        (
            vec![change(Case, "/problem", "laminar_pipe_flow", "x")],
            "no changeable",
        ),
        (
            vec![change(Case, "/fluid", Value::Null, 1)],
            "no changeable",
        ),
        (
            vec![change(Case, "/fluid/command", Value::Null, "id")],
            "command",
        ),
        (
            vec![change(Case, "/fluid/regions", ["fluid"], ["water"])],
            "water",
        ),
        (vec![change(Case, "", Value::Null, 1)], "no changeable"),
        (
            vec![change(Case, "/boundaries/9/region", Value::Null, "a")],
            "no changeable",
        ),
        (
            vec![change(Mesh, "/geometry", "pipe.geo", "../secret.geo")],
            "no changeable",
        ),
        (
            vec![change(Mesh, "/solver", "open_foam", "calculix")],
            "no changeable",
        ),
        (
            vec![change(Mesh, "/maximum_size_m", 0.0016, 0.)],
            "positive",
        ),
        (
            vec![change(Mesh, "/maximum_size_m", 0.0016, "big")],
            "invalid type",
        ),
        (
            vec![change(Mesh, "/edges_per_turn", Value::Null, 2)],
            "edges_per_turn",
        ),
        (
            vec![change(Geometry, "radius", 0.005, "x; SystemCall \"id\"")],
            "stay a number",
        ),
        (vec![change(Geometry, "Pi", 3, 4)], "no changeable"),
        (
            vec![change(Geometry, &"x".repeat(9000), 3, 4)],
            "no changeable",
        ),
    ] {
        let error = fixture.submit(changes).unwrap_err().to_string();
        assert!(error.contains(expected), "{expected}: {error}");
        assert!(error.len() < 1000, "{error}");
    }
    for rationale in ["", " \n", "\u{1b}[2J", &"x".repeat(4001)] {
        let draft = ProposalDraft {
            changes: vec![velocity(0.002, 0.001)],
            rationale: rationale.into(),
        };
        assert!(fixture.store.submit(draft, Submitter::new("a", 1)).is_err());
    }
    assert_eq!(fixture.design(), before);
    assert_eq!(fixture.store.list().unwrap().proposals, []);
}

#[test]
fn an_optional_setting_can_be_added_and_removed() {
    let fixture = Fixture::new();
    let edges =
        |old: Value, new: Value| vec![change(DesignDocument::Mesh, "/edges_per_turn", old, new)];
    let added = fixture.submit(edges(Value::Null, json!(56))).unwrap();
    fixture.approve(&added).unwrap();
    assert!(
        fixture
            .text("inputs/mesh.json")
            .contains("\"edges_per_turn\": 56")
    );
    let removed = fixture.submit(edges(json!(56), Value::Null)).unwrap();
    fixture.approve(&removed).unwrap();
    assert!(!fixture.text("inputs/mesh.json").contains("edges_per_turn"));
}

#[test]
fn listed_parameters_can_be_proposed_and_show_their_region_and_unit() {
    let fixture = Fixture::new();
    let parameters = fixture.store.parameters().unwrap();
    let find = |label: &str| {
        parameters
            .iter()
            .find(|parameter| parameter.label == label)
            .unwrap_or_else(|| panic!("{label}: {parameters:?}"))
    };
    let inlet = find("boundaries.inlet.mean_velocity_m_s");
    assert_eq!(inlet.parameter, "/boundaries/0/mean_velocity_m_s");
    assert_eq!(inlet.unit.as_deref(), Some("m/s"));
    assert_eq!(find("fluid.density_kg_m3").unit.as_deref(), Some("kg/m³"));
    assert_eq!(find("length").document, DesignDocument::Geometry);
    assert!(parameters.iter().all(|parameter| {
        !["/version", "/problem", "/geometry", "/solver"].contains(&parameter.parameter.as_str())
    }));
}

#[test]
fn a_record_that_was_altered_or_replaced_is_not_approved() {
    let fixture = Fixture::new();
    let before = fixture.design();
    let proposal = fixture.submit(vec![velocity(0.002, 0.001)]).unwrap();
    let file = fixture.store.file(&proposal.id);
    let original = fs::read_to_string(&file).unwrap();
    fs::write(&file, original.replace("0.001", "0.0019")).unwrap();
    assert!(matches!(
        fixture.approve(&proposal),
        Err(ProposalError::ReviewedAnother(_))
    ));
    fs::write(
        &file,
        original.replace(
            "mean_velocity_m_s\",\n        \"unit",
            "x\",\n        \"unit",
        ),
    )
    .unwrap();
    let altered = fixture.store.read(&proposal.id).unwrap();
    assert_ne!(altered, proposal);
    assert!(matches!(
        fixture.approve(&altered),
        Err(ProposalError::Damaged { .. })
    ));
    fs::write(&file, original.replace("\"pending\"", "\"approved\"")).unwrap();
    assert_eq!(fixture.store.list().unwrap().unreadable.len(), 1);
    assert!(fixture.approve(&proposal).is_err());
    fs::write(&file, original.replace("p-0001", "p-0002")).unwrap();
    assert!(fixture.approve(&proposal).is_err());
    fs::write(&file, &original).unwrap();
    #[cfg(unix)]
    {
        let moved = fixture.root.path().join("moved.json");
        fs::rename(&file, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &file).unwrap();
        assert!(fixture.approve(&proposal).is_err());
        fs::remove_file(&file).unwrap();
        fs::rename(&moved, &file).unwrap();
    }
    assert_eq!(fixture.design(), before);
    fixture.approve(&proposal).unwrap();
}

#[test]
fn a_running_project_an_unnamed_engineer_or_a_blocked_journal_stops_a_decision() {
    let fixture = Fixture::new();
    let before = fixture.design();
    let proposal = fixture.submit(vec![velocity(0.002, 0.001)]).unwrap();
    let running = fixture.store.lock().unwrap();
    let error = fixture.approve(&proposal).unwrap_err().to_string();
    assert!(error.contains("another run"), "{error}");
    drop(running);
    assert!(fixture.store.approve(&proposal, " ", None).is_err());
    assert!(
        fixture
            .store
            .reject(&proposal.id, "A. Engineer", "")
            .is_err()
    );
    let journal = AgentJournal::path_for(&fixture.store.manifest);
    fs::remove_file(&journal).unwrap();
    fs::create_dir(&journal).unwrap();
    assert!(matches!(
        fixture.approve(&proposal),
        Err(ProposalError::Journal(_))
    ));
    assert_eq!(fixture.design(), before);
    assert_eq!(fixture.store.read(&proposal.id).unwrap(), proposal);
}

#[test]
fn pending_proposals_are_limited() {
    let fixture = Fixture::new();
    for index in 1..=MAX_PENDING {
        let new = 0.002 + index as f64 * 1e-6;
        fixture.submit(vec![velocity(0.002, new)]).unwrap();
    }
    assert!(matches!(
        fixture.submit(vec![velocity(0.002, 0.001)]),
        Err(ProposalError::TooManyPending(MAX_PENDING))
    ));
    let listed = fixture.store.list().unwrap().proposals;
    assert_eq!(listed.len(), MAX_PENDING);
    assert!(listed.is_sorted_by_key(|proposal| proposal.id.number()));
}

#[test]
fn proposal_ids_cannot_name_another_file() {
    for text in [
        "",
        "p-",
        "p-1",
        "../p-0001",
        "p-0001/..",
        "p-+001",
        "P-0001",
        "p-00001",
    ] {
        assert!(text.parse::<ProposalId>().is_err(), "{text}");
    }
    assert_eq!("p-12345".parse::<ProposalId>().unwrap().number(), 12345);
}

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

const DESIGN: [&str; 3] = ["inputs/pipe.geo", "inputs/mesh.json", "case.json"];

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
        DESIGN.map(|path| self.text(path))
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
        self.store.stage_rewrites(&proposal.id, &rewrites).unwrap();
        self.store.save(&record).unwrap();
        for rewrite in &rewrites[..written] {
            let path = self.root.path().join(&rewrite.path);
            rename(&staged_path(&path, &proposal.id), &path).unwrap();
        }
    }

    fn write(&self, index: usize, text: &str) {
        fs::write(self.root.path().join(DESIGN[index]), text).unwrap();
    }

    fn require_nothing_staged(&self) {
        for directory in ["", "inputs"] {
            for entry in fs::read_dir(self.root.path().join(directory)).unwrap() {
                let name = entry.unwrap().file_name().into_string().unwrap();
                assert!(!name.starts_with('.'), "{name}");
            }
        }
    }

    fn conflict(&self) -> String {
        let error = self.store.recover(&self.store.lock().unwrap()).unwrap_err();
        assert!(matches!(error, ProposalError::Conflict { .. }), "{error}");
        error.to_string()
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
            .reject(&proposal, "A. Engineer", "Out of date")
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
        fixture.require_nothing_staged();
    }
}

#[test]
fn an_edit_after_a_file_was_replaced_is_kept_and_the_approval_is_finished() {
    for written in 1..=3 {
        for edited in 0..written {
            let fixture = Fixture::new();
            let proposal = fixture.submit(resize()).unwrap();
            fixture.interrupt(&proposal, 3);
            let mut expected = fixture.design();
            expected[edited].push('\n');

            let fixture = Fixture::new();
            let proposal = fixture.submit(resize()).unwrap();
            fixture.interrupt(&proposal, written);
            fixture.write(edited, &expected[edited]);
            let states = fixture.recover();
            assert_eq!(states[0].name(), "applied", "{written} {edited}");
            assert_eq!(fixture.design(), expected, "{written} {edited}");
            fixture.require_nothing_staged();
        }
    }
}

#[test]
fn a_file_that_the_engineer_put_back_is_never_overwritten_by_recovery() {
    for written in 1..=3 {
        for restored in 0..written {
            let fixture = Fixture::new();
            let before = fixture.design();
            let proposal = fixture.submit(resize()).unwrap();
            fixture.interrupt(&proposal, written);
            fixture.write(restored, &before[restored]);
            let found = fixture.design();
            for _ in 0..2 {
                let conflict = fixture.conflict();
                assert!(conflict.contains(DESIGN[restored]), "{conflict}");
                assert!(conflict.contains("isogaze proposal resolve"), "{conflict}");
                assert_eq!(fixture.design(), found, "{written} {restored}");
            }
            assert_eq!(
                fixture.store.read(&proposal.id).unwrap().status.name(),
                "approved"
            );
        }
    }
}

#[test]
fn an_approval_without_its_staged_files_is_not_guessed() {
    for written in 0..=3 {
        let fixture = Fixture::new();
        let proposal = fixture.submit(resize()).unwrap();
        fixture.interrupt(&proposal, written);
        fixture.store.discard_staged(&proposal);
        let found = fixture.design();
        if written == 3 {
            assert_eq!(fixture.recover()[0].name(), "applied");
        } else {
            fixture.conflict();
        }
        assert_eq!(fixture.design(), found);
    }
}

fn edited_on_both_sides() -> (Fixture, Proposal, [String; 3], [String; 3]) {
    let fixture = Fixture::new();
    let before = fixture.design();
    let proposal = fixture.submit(resize()).unwrap();
    fixture.interrupt(&proposal, 1);
    fixture.write(0, &(fixture.text(DESIGN[0]) + "\n"));
    fixture.write(2, "edited by hand");
    let edited = fixture.design();
    (fixture, proposal, before, edited)
}

#[test]
fn a_conflict_keeps_every_version_beside_the_input() {
    let (fixture, proposal, before, edited) = edited_on_both_sides();
    let version = |index: usize, kind: &str| {
        fixture.text(&format!("{}.{}.{kind}", DESIGN[index], proposal.id))
    };
    fixture.conflict();
    let after = version(0, "approved");
    assert_eq!(after, before[0].replace("0.005", "0.006"));
    for (index, content) in before.iter().enumerate() {
        assert_eq!(&version(index, "before"), content);
    }
    assert!(version(1, "approved").contains("0.0018"));
    assert!(version(2, "approved").contains("0.006"));
    assert_eq!(version(0, "edited"), edited[0]);
    assert_eq!(version(2, "edited"), edited[2]);

    fixture.write(2, "edited again");
    fixture.conflict();
    fixture.conflict();
    assert_eq!(version(2, "edited"), edited[2]);
    let again = format!("case.json.{}-2.edited", proposal.id);
    assert_eq!(fixture.text(&again), "edited again");
    assert_eq!(fs::read_dir(fixture.root.path()).unwrap().count(), 12);
}

#[test]
fn an_undone_edit_ends_a_conflict() {
    let (fixture, _, before, edited) = edited_on_both_sides();
    fixture.conflict();
    fixture.write(2, &before[2]);
    assert_eq!(fixture.recover()[0].name(), "applied");
    let after = fixture.design();
    assert_eq!(after[0], edited[0]);
    assert!(after[1].contains("0.0018") && after[2].contains("0.006"));
}

#[test]
fn an_engineer_continues_with_either_version_of_a_conflict() {
    for choice in [KeptVersion::Current, KeptVersion::Approved] {
        let (fixture, proposal, _, edited) = edited_on_both_sides();
        let conflict = fixture.store.conflict(&proposal.id).unwrap();
        assert_eq!(fixture.design(), edited);
        let resolved = fixture
            .store
            .resolve(&conflict, choice, "B. Engineer", "Checked both")
            .unwrap();
        let design = fixture.design();
        let state = match choice {
            KeptVersion::Current => {
                assert_eq!(design, edited);
                let ProposalState::Abandoned { cause, .. } = &resolved.proposal.status else {
                    panic!("{resolved:?}");
                };
                assert!(cause.contains("B. Engineer") && cause.contains("Checked both"));
                "abandoned"
            }
            KeptVersion::Approved => {
                assert!(design[0].contains("radius = 0.006;") && !design[0].ends_with("\n\n"));
                assert!(design[1].contains("0.0018") && design[2].contains("0.006"));
                "applied"
            }
        };
        assert_eq!(resolved.proposal.status.name(), state);
        assert_eq!(
            resolved.proposal.status.decision().unwrap().engineer,
            "A. Engineer"
        );
        let kept = fixture.text(&format!("case.json.{}.edited", proposal.id));
        assert_eq!(kept, "edited by hand");
        assert_eq!(
            fixture.journal(),
            ["received", state].map(|decision| ("proposal_resolve".into(), decision.into()))
        );
        assert_eq!(fixture.recover(), []);
        fixture.require_nothing_staged();
        assert!(fixture.store.conflict(&proposal.id).is_err());
    }
}

#[test]
fn a_conflict_that_changed_after_the_review_is_not_resolved() {
    let (fixture, proposal, _, _) = edited_on_both_sides();
    let reviewed = fixture.store.conflict(&proposal.id).unwrap();
    fixture.write(2, "edited after the review");
    let found = fixture.design();
    for choice in [KeptVersion::Current, KeptVersion::Approved] {
        assert!(matches!(
            fixture
                .store
                .resolve(&reviewed, choice, "A. Engineer", "Because"),
            Err(ProposalError::ReviewedAnother(_))
        ));
        assert_eq!(fixture.design(), found);
    }
    assert_eq!(
        fixture.store.read(&proposal.id).unwrap().status.name(),
        "approved"
    );
}

#[test]
fn an_approval_that_recovery_can_finish_needs_no_resolution() {
    let fixture = Fixture::new();
    let proposal = fixture.submit(resize()).unwrap();
    assert!(fixture.store.conflict(&proposal.id).is_err());
    fixture.interrupt(&proposal, 1);
    let error = fixture
        .store
        .conflict(&proposal.id)
        .unwrap_err()
        .to_string();
    assert!(error.contains("isogaze project recover"), "{error}");
}

#[test]
fn an_unreadable_record_stops_every_run_and_decision() {
    let fixture = Fixture::new();
    let proposal = fixture.submit(resize()).unwrap();
    let other = fixture.submit(vec![velocity(0.002, 0.001)]).unwrap();
    fixture.interrupt(&proposal, 1);
    let file = fixture.store.file(&proposal.id);
    let stored = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("<<<<<<< ours\n{stored}")).unwrap();
    let design = fixture.design();
    let recovered = fixture.store.recover(&fixture.store.lock().unwrap());
    let refusals = [
        recovered.map(|_| ()).unwrap_err(),
        fixture.store.interrupted().unwrap_err(),
        fixture.submit(vec![velocity(0.002, 0.001)]).unwrap_err(),
        fixture.approve(&other).unwrap_err(),
        fixture
            .store
            .reject(&other, "A. Engineer", "Because")
            .unwrap_err(),
    ];
    for error in refusals {
        assert!(matches!(error, ProposalError::Damaged { .. }), "{error}");
        assert!(error.to_string().contains("p-0001.json"), "{error}");
        assert!(error.to_string().contains("backup"), "{error}");
    }
    assert_eq!(fixture.design(), design);
    fs::write(&file, stored).unwrap();
    fs::write(fixture.store.root.join(".DS_Store"), "Finder").unwrap();
    assert_eq!(fixture.recover()[0].name(), "applied");
}

#[test]
fn a_record_that_names_a_file_outside_the_project_is_damaged() {
    let fixture = Fixture::new();
    let proposal = fixture.submit(resize()).unwrap();
    let file = fixture.store.file(&proposal.id);
    let stored = fs::read_to_string(&file).unwrap();
    for path in ["../case.json", "/case.json"] {
        fs::write(&file, stored.replace("\"case.json\"", &format!("{path:?}"))).unwrap();
        assert!(matches!(
            fixture.store.read(&proposal.id),
            Err(ProposalError::Damaged { .. })
        ));
    }
}

#[cfg(unix)]
#[test]
fn an_approval_whose_record_was_stored_is_never_reported_as_refused() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let before = fixture.design();
    let proposal = fixture.submit(resize()).unwrap();
    let design = Design::read(&fixture.store.manifest).unwrap();
    let (_, rewrites) = design.change(&resize()).unwrap();
    let mut record = fixture.store.record(&proposal.id).unwrap();
    record.proposal.status = ProposalState::Approved {
        decision: decision("A. Engineer", None).unwrap(),
    };
    record.rewrites = Some(rewrites);
    let mode = |mode| {
        fs::set_permissions(&fixture.store.root, fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0o300);
    let error = fixture.store.store_intent(&record).unwrap_err();
    mode(0o700);
    assert!(
        matches!(error, ProposalError::Interrupted { .. }),
        "{error}"
    );
    assert_eq!(
        fixture.store.read(&proposal.id).unwrap().status.name(),
        "approved"
    );
    assert_eq!(fixture.design(), before);

    fixture.write(0, &before[0].replace("0.1", "0.2"));
    let edited = fixture.design();
    assert_eq!(fixture.recover()[0].name(), "abandoned");
    assert_eq!(fixture.design(), edited);
}

#[cfg(unix)]
#[test]
fn an_approval_whose_record_was_not_stored_leaves_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let proposal = fixture.submit(resize()).unwrap();
    let mut record = fixture.store.record(&proposal.id).unwrap();
    let design = Design::read(&fixture.store.manifest).unwrap();
    record.rewrites = Some(design.change(&resize()).unwrap().1);
    let mode = |mode| {
        fs::set_permissions(&fixture.store.root, fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0o500);
    assert!(fixture.store.store_intent(&record).is_err());
    mode(0o700);
    assert_eq!(fixture.store.read(&proposal.id).unwrap(), proposal);
    fixture.require_nothing_staged();
}

#[test]
fn a_decision_that_missed_the_journal_is_added_by_the_next_one() {
    let decision = || decision("A. Engineer", Some("Because")).unwrap();
    for status in [
        ProposalState::Applied {
            decision: decision(),
        },
        ProposalState::Rejected {
            decision: decision(),
        },
    ] {
        let fixture = Fixture::new();
        let proposal = fixture.submit(resize()).unwrap();
        let mut record = fixture.store.record(&proposal.id).unwrap();
        record.proposal.status = status.clone();
        record.unjournaled = true;
        fixture.store.save(&record).unwrap();
        let expected = [("proposal_recover".to_owned(), status.name().to_owned())];
        for _ in 0..2 {
            assert_eq!(fixture.recover(), []);
            assert_eq!(fixture.journal(), expected);
        }
        assert_eq!(fixture.store.read(&proposal.id).unwrap().status, status);
    }
}

#[test]
fn a_submission_waits_for_an_approval_that_is_writing_the_design() {
    let fixture = Fixture::new();
    let first = fixture.submit(vec![velocity(0.002, 0.001)]).unwrap();
    fixture
        .store
        .reject(&first, "A. Engineer", "Not needed")
        .unwrap();
    std::thread::scope(|scope| {
        let writing = fixture.store.writing().unwrap();
        fixture.write(0, &PIPE.replace("0.005", "0.006"));
        let submitting = scope.spawn(|| fixture.submit(vec![velocity(0.002, 0.001)]));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!submitting.is_finished());
        let case = fixture.text(DESIGN[2]).replace("0.005", "0.006");
        fixture.write(2, &case);
        drop(writing);
        let proposal = submitting.join().unwrap().unwrap();
        assert!(!fixture.store.staleness(&proposal).is_stale());
    });
}

#[cfg(unix)]
#[test]
fn a_huge_replacement_of_an_input_is_not_read() {
    let fixture = Fixture::new();
    let [geometry, mesh, _] = fixture.design();
    let proposal = fixture.submit(resize()).unwrap();
    fixture.interrupt(&proposal, 1);
    let case = File::create(fixture.root.path().join(DESIGN[2])).unwrap();
    case.set_len(1 << 40).unwrap();
    assert_eq!(fixture.recover()[0].name(), "abandoned");
    assert_eq!(
        [fixture.text(DESIGN[0]), fixture.text(DESIGN[1])],
        [geometry, mesh]
    );
}

#[test]
fn text_direction_characters_are_refused() {
    let fixture = Fixture::new();
    for letter in ['\u{202e}', '\u{2066}', '\u{200f}', '\u{61c}', '\u{9b}'] {
        let hidden = format!("a{letter}b");
        assert_eq!(Submitter::new(&hidden, 1).client, "ab");
        let draft = ProposalDraft {
            changes: vec![velocity(0.002, 0.001)],
            rationale: hidden.clone(),
        };
        assert!(fixture.store.submit(draft, Submitter::new("a", 1)).is_err());
        let profile = change(
            DesignDocument::Case,
            "/boundaries/0/profile",
            "fully_developed",
            &hidden,
        );
        let error = fixture.submit(vec![profile]).unwrap_err().to_string();
        assert!(error.contains("text direction"), "{error}");
        let proposal = fixture.submit(vec![velocity(0.002, 0.001)]).unwrap();
        assert!(fixture.store.reject(&proposal, &hidden, "No").is_err());
        assert!(
            fixture
                .store
                .reject(&proposal, "A. Engineer", &hidden)
                .is_err()
        );
    }
}

#[test]
fn a_spaced_minus_sign_is_part_of_a_geometry_parameter() {
    let fixture = Fixture::new();
    fixture.write(
        0,
        &PIPE.replace("length = 0.1;", "length = 0.1;\nstart = - 0.5;"),
    );
    let start = change(DesignDocument::Geometry, "start", -0.5, 0.25);
    let proposal = fixture.submit(vec![start]).unwrap();
    fixture.approve(&proposal).unwrap();
    assert!(fixture.text(DESIGN[0]).contains("start = 0.25;"));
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
    assert!(matches!(
        fixture.store.reject(&proposal, "A. Engineer", "Not needed"),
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
    assert!(fixture.store.reject(&proposal, "A. Engineer", "").is_err());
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
    for proposal in &listed[..2] {
        fixture
            .store
            .reject(proposal, "A. Engineer", "Not needed")
            .unwrap();
    }
    let accepted = std::thread::scope(|scope| {
        let submissions: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| fixture.submit(vec![velocity(0.002, 0.001)]).is_ok()))
            .collect();
        submissions
            .into_iter()
            .map(|submission| submission.join().unwrap())
            .filter(|accepted| *accepted)
            .count()
    });
    assert_eq!(accepted, 2);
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

#[cfg(unix)]
fn with_mode<T>(path: &Path, mode: u32, work: impl FnOnce() -> T) -> T {
    use std::os::unix::fs::PermissionsExt;
    let set = |mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    set(mode);
    let result = work();
    set(0o700);
    result
}

#[cfg(unix)]
fn half_resolved() -> (Fixture, Proposal, [String; 3], ProposalError) {
    let fixture = Fixture::new();
    let before = fixture.design();
    let proposal = fixture.submit(resize()).unwrap();
    fixture.interrupt(&proposal, 3);
    let approved = fixture.design();
    fixture.write(0, &before[0]);
    fixture.write(2, "edited by hand");
    fixture.conflict();
    let conflict = fixture.store.conflict(&proposal.id).unwrap();
    drop(ProjectLock::try_acquire(&fixture.store.manifest).unwrap());
    let error = with_mode(fixture.root.path(), 0o500, || {
        fixture
            .store
            .resolve(&conflict, KeptVersion::Approved, "B. Engineer", "Checked")
            .unwrap_err()
    });
    assert_eq!(
        fixture.design(),
        [
            approved[0].clone(),
            approved[1].clone(),
            "edited by hand".into()
        ],
        "{error}"
    );
    (fixture, proposal, approved, error)
}

#[cfg(unix)]
#[test]
fn a_choice_that_was_cut_short_is_finished_as_the_engineer_chose() {
    let (fixture, _, approved, error) = half_resolved();
    assert_eq!(fixture.recover()[0].name(), "applied");
    assert_eq!(fixture.design(), approved);
    fixture.require_nothing_staged();
    assert!(
        matches!(error, ProposalError::Interrupted { .. }),
        "{error}"
    );
}

#[cfg(unix)]
#[test]
fn an_edit_after_a_choice_was_cut_short_needs_a_new_choice() {
    for choice in [KeptVersion::Current, KeptVersion::Approved] {
        let (fixture, proposal, approved, _) = half_resolved();
        fixture.write(2, "edited again");
        let found = fixture.design();
        fixture.conflict();
        assert_eq!(fixture.design(), found);
        let conflict = fixture.store.conflict(&proposal.id).unwrap();
        fixture
            .store
            .resolve(&conflict, choice, "B. Engineer", "Checked again")
            .unwrap();
        let expected = match choice {
            KeptVersion::Current => &found,
            KeptVersion::Approved => &approved,
        };
        assert_eq!(&fixture.design(), expected);
        assert_eq!(fixture.recover(), []);
    }
}

#[test]
fn a_decision_that_reached_the_journal_is_not_repeated_after_a_crash() {
    let fixture = Fixture::new();
    let first = fixture.submit(resize()).unwrap();
    fixture.approve(&first).unwrap();
    let journal = fixture.journal();
    let mut record = fixture.store.record(&first.id).unwrap();
    record.unjournaled = true;
    fixture.store.save(&record).unwrap();
    assert_eq!(fixture.recover(), []);
    assert_eq!(fixture.journal(), journal);
    assert!(!fixture.store.record(&first.id).unwrap().unjournaled);
}

#[test]
fn a_decision_reports_the_other_approval_that_it_finished() {
    let fixture = Fixture::new();
    let interrupted = fixture.submit(resize()).unwrap();
    let other = fixture.submit(vec![velocity(0.002, 0.001)]).unwrap();
    fixture.interrupt(&interrupted, 1);
    let rejected = fixture
        .store
        .reject(&other, "A. Engineer", "Not needed")
        .unwrap();
    let warnings = rejected.warnings.join("\n");
    assert!(warnings.contains("p-0001: applied"), "{warnings}");
}

#[test]
fn a_conflict_of_another_approval_refuses_the_decision_in_the_journal() {
    let (fixture, _, _, _) = edited_on_both_sides();
    let other = Fixture::new();
    let pending = other.submit(vec![velocity(0.002, 0.001)]).unwrap();
    let mut record = other.store.record(&pending.id).unwrap();
    record.proposal.id = ProposalId::numbered(2);
    fixture.store.save(&record).unwrap();
    let error = fixture.approve(&record.proposal).unwrap_err();
    assert!(matches!(error, ProposalError::Conflict { .. }), "{error}");
    assert_eq!(fixture.journal().last().unwrap().1, "refused");
}

#[cfg(unix)]
#[test]
fn the_command_in_a_conflict_works_for_any_project_path() {
    let project = PathBuf::from("/work/Anna's $HOME pump/project.json");
    let text = ProposalError::Conflict {
        id: ProposalId::numbered(1),
        project: project.clone(),
        inputs: String::new(),
    }
    .to_string();
    let command = text.split('`').nth(1).unwrap();
    let printed = std::process::Command::new("/bin/sh")
        .args(["-c", &command.replace("isogaze", "printf '%s\\n'")])
        .output()
        .unwrap();
    let words = String::from_utf8(printed.stdout).unwrap();
    assert_eq!(words.lines().nth(2), project.to_str(), "{words}");
}

#[test]
fn a_blocked_journal_does_not_deny_a_stored_decision() {
    for (interrupted, state) in [(false, "rejected"), (true, "approved")] {
        let fixture = Fixture::new();
        let proposal = fixture.submit(resize()).unwrap();
        if interrupted {
            fixture.interrupt(&proposal, 1);
        } else {
            let mut record = fixture.store.record(&proposal.id).unwrap();
            record.proposal.status = ProposalState::Rejected {
                decision: decision("A. Engineer", Some("Because")).unwrap(),
            };
            record.unjournaled = true;
            fixture.store.save(&record).unwrap();
        }
        let journal = AgentJournal::path_for(&fixture.store.manifest);
        let held = fs::read(&journal).unwrap_or_default();
        let _ = fs::remove_file(&journal);
        fs::create_dir(&journal).unwrap();
        let stored = fixture.store.read(&proposal.id).unwrap();
        let blocked = crate::recover_pipeline_project(&fixture.store.manifest, &[]).unwrap();
        let shown = blocked.failures[0].to_string();
        assert!(!shown.contains("nothing was decided"), "{shown}");
        let expected = format!("decision on proposal {} is stored as {state}", proposal.id);
        assert!(shown.contains(&expected), "{shown}");
        assert_eq!(fixture.store.read(&proposal.id).unwrap(), stored);

        fs::remove_dir(&journal).unwrap();
        fs::write(&journal, held).unwrap();
        let recovered = crate::recover_pipeline_project(&fixture.store.manifest, &[]).unwrap();
        assert!(recovered.failures.is_empty());
        assert!(!fixture.store.has_unfinished().unwrap());
    }
}

#[test]
fn project_recovery_adds_a_decision_that_missed_the_journal() {
    let fixture = Fixture::new();
    let proposal = fixture.submit(resize()).unwrap();
    let mut record = fixture.store.record(&proposal.id).unwrap();
    record.proposal.status = ProposalState::Rejected {
        decision: decision("A. Engineer", Some("Because")).unwrap(),
    };
    record.unjournaled = true;
    fixture.store.save(&record).unwrap();
    crate::recover_pipeline_project(&fixture.store.manifest, &[]).unwrap();
    assert_eq!(
        fixture.journal(),
        [("proposal_recover".into(), "rejected".into())]
    );
}

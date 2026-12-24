use isogaze_core::{
    admission::ProductBudgets,
    graph::CancellationToken,
    project::{PreviewProject, ProjectError, SourceKind},
    project_source::{IMPORTED_PROJECT_VERSION, SourceSelection},
    relink::{RelinkDecision, relink_preview_source},
    resources::Resources,
    safe_open::{InputResolution, SafeOpenOptions, safe_open},
    workflow::{
        default_project_for_source, open_imported_source, open_source, run_project_file_admitted,
    },
};
use std::{fs, path::Path};
use tempfile::tempdir;

fn budgets() -> ProductBudgets {
    ProductBudgets::with_limits(Resources {
        memory: 2 << 30,
        disk: 1 << 30,
        shared: 1 << 30,
    })
}

#[test]
fn imports_create_version_two_projects_and_reopen_after_relink() {
    let folder = tempdir().unwrap();
    let manifest = folder.path().join("project.json");
    let mesh = folder.path().join("mesh.obj");
    fs::write(&mesh, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    let token = CancellationToken::default();
    let budgets = budgets();
    let (opened, _) = open_imported_source(&mesh, None, &budgets, &token, 1).unwrap();
    let project = default_project_for_source(&opened, &manifest).unwrap();
    assert_eq!(project.schema_version, IMPORTED_PROJECT_VERSION);
    assert_eq!(project.source_kind, SourceKind::Imported);
    project.save_atomic(&manifest).unwrap();
    let (loaded, source, output, _) =
        run_project_file_admitted(&manifest, 1, true, &token, &budgets).unwrap();
    assert!(loaded.source_fingerprint_matches);
    assert_eq!(source.frame_dataset(0).unwrap().cells.types.as_ref(), &[5]);
    assert!(output.filters.is_empty());
    assert!(matches!(
        safe_open(&manifest, &SafeOpenOptions::default())
            .unwrap()
            .source,
        InputResolution::Resolved { .. }
    ));

    let relocated = folder.path().join("moved.obj");
    fs::rename(mesh, &relocated).unwrap();
    assert!(matches!(
        PreviewProject::load_safe(&manifest),
        Err(ProjectError::MissingSourceFile { .. })
    ));
    let located = safe_open(&manifest, &SafeOpenOptions::default())
        .unwrap()
        .source;
    assert!(
        matches!(located, InputResolution::Missing { candidates, .. }
        if candidates.iter().any(|candidate| candidate.fingerprint_matches && candidate.path.ends_with("moved.obj")))
    );
    relink_preview_source(
        &manifest,
        &relocated,
        RelinkDecision::RequireMatchingFingerprint,
    )
    .unwrap();
    let recovered = PreviewProject::load_safe(&manifest).unwrap();
    assert!(recovered.source_fingerprint_matches);
    assert_eq!(recovered.project.source_path, "moved.obj");
    fs::write(&relocated, "v 0 0 0\nv 2 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    assert!(
        !PreviewProject::load_safe(&manifest)
            .unwrap()
            .source_fingerprint_matches
    );
    assert!(run_project_file_admitted(&manifest, 1, true, &token, &budgets).is_err());
}

#[test]
fn a_saved_vtm_leaf_is_named_by_its_index_and_includes_its_file_in_the_fingerprint() {
    let folder = tempdir().unwrap();
    let manifest = folder.path().join("project.json");
    let mesh = folder.path().join("collection.vtm");
    let cube = folder.path().join("cube.vtu");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu"),
        &cube,
    )
    .unwrap();
    fs::write(&mesh, r#"<VTKFile type="vtkMultiBlockDataSet" version="1.0"><vtkMultiBlockDataSet><Block index="3"><DataSet index="5" name="cube" file="cube.vtu"/></Block></vtkMultiBlockDataSet></VTKFile>"#).unwrap();
    let token = CancellationToken::default();
    let budgets = budgets();
    let selection = SourceSelection::Multiblock {
        indices: vec![3, 5],
        name: Some("cube".into()),
        leaf_file: Some("cube.vtu".into()),
    };
    let (opened, _) = open_imported_source(&mesh, Some(&selection), &budgets, &token, 1).unwrap();
    default_project_for_source(&opened, &manifest)
        .unwrap()
        .save_atomic(&manifest)
        .unwrap();
    let (loaded, found, _, _) =
        run_project_file_admitted(&manifest, 1, true, &token, &budgets).unwrap();
    assert_eq!(
        SourceSelection::from_project(&loaded.project).unwrap(),
        Some(selection)
    );
    assert_eq!(
        found.frame_dataset(0).unwrap().points,
        opened.frame_dataset(0).unwrap().points
    );
    let mut original = fs::read(&cube).unwrap();
    original.push(b'\n');
    fs::write(cube, original).unwrap();
    assert!(
        !PreviewProject::load_safe(&manifest)
            .unwrap()
            .source_fingerprint_matches
    );
}

#[test]
fn reordered_nested_vtm_keeps_the_selected_leaf_even_with_duplicate_names() {
    let folder = tempdir().unwrap();
    let manifest = folder.path().join("project.json");
    let mesh = folder.path().join("collection.vtm");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02");
    fs::copy(fixtures.join("f-cube.vtu"), folder.path().join("cube.vtu")).unwrap();
    fs::copy(fixtures.join("f-mesh.vtu"), folder.path().join("mesh.vtu")).unwrap();
    let write_collection = |left: &str, right: &str| {
        fs::write(
            &mesh,
            format!(
                r#"<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet><Block index="3"><Block index="6"><DataSet index="1" name="shared" file="{left}"/><DataSet index="2" name="shared" file="{right}"/></Block></Block></vtkMultiBlockDataSet></VTKFile>"#
            ),
        )
        .unwrap();
    };
    write_collection("cube.vtu", "mesh.vtu");
    let token = CancellationToken::default();
    let budgets = budgets();
    let selection = SourceSelection::Multiblock {
        indices: vec![3, 6, 2],
        name: Some("shared".into()),
        leaf_file: Some("mesh.vtu".into()),
    };
    let (opened, _) = open_imported_source(&mesh, Some(&selection), &budgets, &token, 1).unwrap();
    let expected = opened.frame_dataset(0).unwrap();
    assert!(expected.cells.types.len() > 1);
    default_project_for_source(&opened, &manifest)
        .unwrap()
        .save_atomic(&manifest)
        .unwrap();

    write_collection("mesh.vtu", "cube.vtu");
    assert!(matches!(
        run_project_file_admitted(&manifest, 1, true, &token, &budgets),
        Err(isogaze_core::workflow::WorkflowError::Project(
            ProjectError::SourceFingerprintMismatch { .. }
        ))
    ));
    let (loaded, source, _, _) =
        run_project_file_admitted(&manifest, 1, false, &token, &budgets).unwrap();
    assert!(!loaded.source_fingerprint_matches);
    assert_eq!(source.frame_dataset(0).unwrap().cells, expected.cells);
    assert_eq!(
        SourceSelection::from_project(&default_project_for_source(&source, &manifest).unwrap())
            .unwrap(),
        Some(SourceSelection::Multiblock {
            indices: vec![3, 6, 1],
            name: Some("shared".into()),
            leaf_file: Some("mesh.vtu".into()),
        })
    );

    write_collection("cube.vtu", "cube.vtu");
    assert!(
        PreviewProject::load_safe(&manifest)
            .unwrap_err()
            .to_string()
            .contains("leaf is missing or ambiguous")
    );
}

#[test]
fn a_project_cannot_substitute_an_adapter_reader_or_supply_adapter_options() {
    let folder = tempdir().unwrap();
    let mesh = folder.path().join("mesh.obj");
    fs::write(&mesh, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    let (opened, _) =
        open_imported_source(&mesh, None, &budgets(), &CancellationToken::default(), 1).unwrap();
    let manifest = folder.path().join("project.json");
    let mut project = default_project_for_source(&opened, &manifest).unwrap();
    for replacement in [
        r#"{"reader":"adapter","format":"openfoam","block":null,"time":null}"#,
        r#"{"reader":"native","format":"obj","extent":[0,0,0,1,1,1]}"#,
    ] {
        project
            .extensions
            .insert("source_selection", replacement)
            .unwrap();
        assert!(project.save_atomic(&manifest).is_err());
    }
}

#[test]
fn native_fingerprinting_uses_the_readers_size_limit() {
    let folder = tempdir().unwrap();
    let file = folder.path().join("huge.obj");
    fs::File::create(&file)
        .unwrap()
        .set_len(isogaze_core::formats::INPUT_LIMIT as u64 + 1)
        .unwrap();
    let error = SourceSelection::native(isogaze_core::formats::Format::Obj)
        .fingerprint(&file)
        .unwrap_err();
    assert!(error.to_string().contains("reader's size limit"));
}

#[test]
fn openfoam_fingerprint_ignores_unrelated_project_writes_and_detects_case_inputs() {
    let folder = tempdir().unwrap();
    let marker = folder.path().join("case.foam");
    let constant = folder.path().join("constant");
    fs::create_dir(&constant).unwrap();
    fs::write(&marker, []).unwrap();
    let input = constant.join("transportProperties");
    fs::write(&input, "one").unwrap();
    let selection = SourceSelection::Adapter {
        format: "openfoam".into(),
        block: None,
        time: None,
        decoded_sha256: None,
    };
    let copied = selection.fingerprint(&marker).unwrap();
    fs::write(folder.path().join("project.json"), "{}").unwrap();
    assert_eq!(selection.fingerprint(&marker).unwrap(), copied);
    fs::write(input, "two").unwrap();
    assert_ne!(selection.fingerprint(&marker).unwrap(), copied);
}

#[test]
fn the_default_vtu_manifest_stays_in_schema_one() {
    let cube = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
    let opened = open_source(&cube).unwrap();
    let project = default_project_for_source(&opened, cube.with_extension("json")).unwrap();
    assert_eq!(project.schema_version, 1);
    assert!(project.extensions.get("source_selection").is_none());
    assert_eq!(
        PreviewProject::from_json(&project.to_json().unwrap()).unwrap(),
        project
    );
}

#[test]
fn selected_vtk_adapter_projects_reopen_through_the_confined_reader() {
    if std::env::var_os("ISOGAZE_VTK_PYTHON").is_none() {
        isogaze_test_support::skip("imported adapter projects require ISOGAZE_VTK_PYTHON");
        return;
    }
    if !isogaze_core::confinement::FilesystemConfinement::available() {
        isogaze_test_support::skip("imported adapter projects require filesystem confinement");
        return;
    }
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-04");
    let folder = tempdir().unwrap();
    let manifest = folder.path().join("project.json");
    let token = CancellationToken::default();
    let budgets = budgets();
    for (file, expected_cells) in [
        ("openfoam-cube/case.foam", 1),
        ("openfoam-decomposed/case.foam", 2),
        ("cube.vtkhdf", 1),
        ("cube-time.e", 1),
    ] {
        let path = fixtures.join(file);
        let (opened, _) = open_imported_source(&path, None, &budgets, &token, 1)
            .unwrap_or_else(|error| panic!("{file}: {error}"));
        let project = default_project_for_source(&opened, &manifest).unwrap();
        assert!(matches!(
            SourceSelection::from_project(&project).unwrap(),
            Some(SourceSelection::Adapter {
                decoded_sha256: Some(_),
                ..
            })
        ));
        project.save_atomic(&manifest).unwrap();
        let (loaded, read, _, _) = run_project_file_admitted(&manifest, 1, true, &token, &budgets)
            .unwrap_or_else(|error| panic!("{file}: {error}"));
        assert!(loaded.source_fingerprint_matches);
        let before = opened.frame_dataset(0).unwrap();
        let after = read.frame_dataset(0).unwrap();
        assert_eq!(before.cells.types.len(), expected_cells, "{file}");
        assert_eq!(before.cells, after.cells, "{file}");
        assert_eq!(before.fields, after.fields, "{file}");
    }
}

#[test]
fn an_exodus_project_with_the_earlier_decoded_fingerprint_still_opens() {
    if std::env::var_os("ISOGAZE_VTK_PYTHON").is_none() {
        isogaze_test_support::skip("the saved Exodus fingerprint test: set ISOGAZE_VTK_PYTHON");
        return;
    }
    use isogaze_core::{
        Association,
        adapter::{AdapterConfig, AdapterRequest, read_adapter},
        project_source::AdapterBlock,
        vtk_series::SourceGeneration,
    };

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-04/tetra-stress.e");
    let budgets = budgets();
    let token = CancellationToken::default();
    let authority = SourceGeneration::default();
    let mut config = AdapterConfig::discover_default().unwrap();
    if isogaze_core::confinement::FilesystemConfinement::available() {
        config.readable_roots = Some(vec![path.parent().unwrap().canonicalize().unwrap()]);
    }
    let request = AdapterRequest {
        format: "exodus".into(),
        source: path.clone(),
        block: Some("block_1".into()),
        object_kind: None,
        time: Some(0.0),
        fields: None,
        extent: None,
    };
    let old = read_adapter(
        &config,
        &request,
        budgets.budget(),
        &token,
        &authority,
        authority.current(),
    )
    .unwrap();
    assert!(old.dataset.field(Association::Cell, "S_Mises").is_none());
    let (now, admission) = open_imported_source(&path, None, &budgets, &token, 1).unwrap();
    assert!(
        now.frame_dataset(0)
            .unwrap()
            .field(Association::Cell, "S_Mises")
            .is_some()
    );
    drop(admission);

    let selection = SourceSelection::Adapter {
        format: request.format,
        block: Some(AdapterBlock {
            name: request.block.unwrap(),
            index: Some(0),
        }),
        time: request.time,
        decoded_sha256: Some(old.decoded_sha256),
    };
    let (reopened, _) = open_imported_source(&path, Some(&selection), &budgets, &token, 1).unwrap();
    let manifest = path.with_extension("json");
    let project = default_project_for_source(&reopened, &manifest).unwrap();
    assert_eq!(
        SourceSelection::from_project(&project).unwrap(),
        Some(selection)
    );
    assert_eq!(
        reopened.frame_dataset(0).unwrap().fields,
        old.dataset.fields
    );
}

#[test]
fn accepting_changed_adapter_content_reopens_the_relinked_project_strictly() {
    if std::env::var_os("ISOGAZE_VTK_PYTHON").is_none() {
        isogaze_test_support::skip("the adapter relink test: set ISOGAZE_VTK_PYTHON");
        return;
    }
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-04");
    let folder = tempdir().unwrap();
    let manifest = folder.path().join("project.json");
    let original = folder.path().join("original.e");
    fs::copy(fixtures.join("cube-time.e"), &original).unwrap();
    let token = CancellationToken::default();
    let budgets = budgets();
    let (opened, _) = open_imported_source(&original, None, &budgets, &token, 1).unwrap();
    default_project_for_source(&opened, &manifest)
        .unwrap()
        .save_atomic(&manifest)
        .unwrap();

    let changed = folder.path().join("reexport.e");
    let mut bytes = fs::read(&original).unwrap();
    let pressure = 135_f32.to_be_bytes();
    let replacement = 250_f32.to_be_bytes();
    let value = bytes
        .windows(4)
        .position(|bytes| bytes == pressure)
        .unwrap();
    bytes[value..value + 4].copy_from_slice(&replacement);
    fs::write(&changed, bytes).unwrap();
    assert!(
        relink_preview_source(&manifest, &changed, RelinkDecision::AcceptChangedContent)
            .unwrap()
            .content_changed
    );
    let (_, read, _, _) = run_project_file_admitted(&manifest, 1, true, &token, &budgets).unwrap();
    assert_eq!(
        read.frame_dataset(0)
            .unwrap()
            .field(isogaze_core::Association::Cell, "p")
            .unwrap()
            .values
            .value_f64(0),
        Some(250.0)
    );
}

fn copied_openfoam_case(folder: &Path) -> std::path::PathBuf {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-04/openfoam-cube");
    for rel in [
        "case.foam",
        "0/p",
        "1/p",
        "constant/polyMesh/owner",
        "constant/polyMesh/boundary",
        "constant/polyMesh/neighbour",
        "constant/polyMesh/points",
        "constant/polyMesh/faces",
    ] {
        let file = folder.join(rel);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::copy(fixture.join(rel), file).unwrap();
    }
    folder.join("case.foam")
}

fn assert_viewable_openfoam(path: &Path, reason: &str) {
    let (source, _) =
        open_imported_source(path, None, &budgets(), &CancellationToken::default(), 1).unwrap();
    assert_eq!(source.frame_dataset(0).unwrap().cells.types.len(), 1);
    let error = default_project_for_source(&source, path.with_extension("json")).unwrap_err();
    assert!(error.to_string().contains(reason), "{error}");
}

#[test]
fn an_openfoam_case_beyond_the_save_limit_is_viewable() {
    if std::env::var_os("ISOGAZE_VTK_PYTHON").is_none() {
        isogaze_test_support::skip("the large case test: set ISOGAZE_VTK_PYTHON");
        return;
    }
    let folder = tempdir().unwrap();
    let path = copied_openfoam_case(folder.path());
    fs::File::create(folder.path().join("1/large"))
        .unwrap()
        .set_len(6 << 30)
        .unwrap();
    assert_viewable_openfoam(&path, "size limit");
}

#[cfg(unix)]
#[test]
fn an_openfoam_case_with_linked_mesh_files_is_viewable() {
    if std::env::var_os("ISOGAZE_VTK_PYTHON").is_none() {
        isogaze_test_support::skip("the linked case test: set ISOGAZE_VTK_PYTHON");
        return;
    }
    let folder = tempdir().unwrap();
    let path = copied_openfoam_case(folder.path());
    let mesh = folder.path().join("constant/polyMesh");
    fs::rename(&mesh, folder.path().join("mesh")).unwrap();
    std::os::unix::fs::symlink("../mesh", mesh).unwrap();
    assert_viewable_openfoam(&path, "symbolic links");
}

#[test]
fn collated_case_inputs_participate_in_the_fingerprint_and_watch_paths() {
    let folder = tempdir().unwrap();
    let path = copied_openfoam_case(folder.path());
    let selection = SourceSelection::Adapter {
        format: "openfoam".into(),
        block: None,
        time: None,
        decoded_sha256: None,
    };
    for dir in ["processors4", "processors4_0-1"] {
        let field = folder.path().join(dir).join("1/p");
        fs::create_dir_all(field.parent().unwrap()).unwrap();
        fs::write(&field, "before").unwrap();
        assert!(
            selection
                .dependency_paths(&path)
                .unwrap()
                .iter()
                .any(|path| path.ends_with(format!("{dir}/1/p")))
        );
        let before = selection.fingerprint(&path).unwrap();
        fs::write(&field, "after").unwrap();
        assert_ne!(before, selection.fingerprint(&path).unwrap());
    }
}

#[test]
fn an_openfoam_case_being_written_is_viewable() {
    if std::env::var_os("ISOGAZE_VTK_PYTHON").is_none() {
        isogaze_test_support::skip("the changing case test: set ISOGAZE_VTK_PYTHON");
        return;
    }
    let folder = tempdir().unwrap();
    let path = copied_openfoam_case(folder.path());
    let solver_output = folder.path().join("1/p");
    let original = fs::read_to_string(&solver_output).unwrap();
    let (stop, writing) = std::sync::mpsc::channel();
    let writer = std::thread::spawn(move || {
        let mut step = 0;
        while matches!(
            writing.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ) {
            let temporary = solver_output
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join("solver-next");
            fs::write(&temporary, format!("{original}\n// solver write {step}\n")).unwrap();
            fs::rename(temporary, &solver_output).unwrap();
            step += 1;
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    });
    let opened = open_imported_source(&path, None, &budgets(), &CancellationToken::default(), 1);
    stop.send(()).unwrap();
    writer.join().unwrap();
    let (source, _) = opened.unwrap();
    assert_eq!(source.frame_dataset(0).unwrap().cells.types.len(), 1);
    let error = default_project_for_source(&source, path.with_extension("json")).unwrap_err();
    assert!(error.to_string().contains("changed"), "{error}");
}

#[test]
fn an_exodus_file_beyond_the_save_limit_is_viewable() {
    if std::env::var_os("ISOGAZE_VTK_PYTHON").is_none() {
        isogaze_test_support::skip("the large Exodus test: set ISOGAZE_VTK_PYTHON");
        return;
    }
    let folder = tempdir().unwrap();
    let path = folder.path().join("large.e");
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-04/tetra-stress.e");
    fs::copy(fixture, &path).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(5 << 30)
        .unwrap();
    let (source, _) =
        open_imported_source(&path, None, &budgets(), &CancellationToken::default(), 1).unwrap();
    assert_eq!(source.frame_dataset(0).unwrap().cells.types.len(), 1);
    let error = default_project_for_source(&source, path.with_extension("json")).unwrap_err();
    assert!(error.to_string().contains("size limit"), "{error}");
}

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use isogaze_core::{
    Association, VtkDtype,
    export::{
        ExportError, FigureSpec, OverwritePolicy, export_history_csv, export_history_png,
        export_history_svg, export_slice_csv,
    },
    graph::CancellationToken,
    operators::{OperatorError, Plane, contour_hex, extract_hex_surface, slice_hex},
    project::{
        ContourSpec, PROJECT_SCHEMA_VERSION, PreviewProject, ProjectError, QualityMode, SliceSpec,
        SourceKind, ThresholdSpec, portable_relative_source_path, sha256_file,
    },
    publication::PublicationSink,
    vtk_series::catalog_vtu_series,
    workflow::{
        WorkflowError, WorkflowOutputs, execute_and_publish_workflow, execute_workflow,
        open_source, run_project_file,
    },
};

const TOL: f64 = 1e-12;
static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

fn channel_pvd() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("fixtures/phase-03/openfoam-channel/channel.pvd")
}

fn temp_dir(tag: &str) -> PathBuf {
    let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!(
            "isogaze-phase03-{tag}-{}-{seq}",
            std::process::id()
        ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn make_channel_project(project_path: &std::path::Path, source_sha256: String) -> PreviewProject {
    let rel = portable_relative_source_path(project_path, channel_pvd()).unwrap();
    PreviewProject {
        extensions: Default::default(),
        schema_version: PROJECT_SCHEMA_VERSION,
        name: "openfoam-channel-preview".to_string(),
        source_path: rel,
        source_kind: SourceKind::Pvd,
        source_sha256,
        selected_frame_index: 2,
        selected_time: Some(0.75),
        display_field: "p".to_string(),
        display_association: Association::Point,
        quality: QualityMode::Exact,
        slice: SliceSpec {
            field: "p".to_string(),
            normal: [0.0, 0.0, 1.0],
            offset: 0.5,
        },
        contour: ContourSpec {
            field: "p".to_string(),
            isovalue: 128.0,
        },
        threshold: ThresholdSpec {
            field: "p".to_string(),
            minimum: 120.0,
            maximum: 140.0,
        },
        probe_point: [2.0, 0.5, 0.5],
        history_field: "p".to_string(),
    }
}

#[test]
fn openfoam_channel_fixture_matches_analytic_geometry_fields_seams_and_history() {
    let pvd = channel_pvd();
    let dir = pvd.parent().unwrap();

    // Verify exact committed fixture SHA-256 digests.
    assert_eq!(
        sha256_file(&pvd).unwrap(),
        "ae15485139f123b74981cf5bbf1b87344ebe500d6603123c67966aafb17b54fd"
    );
    assert_eq!(
        sha256_file(dir.join("channel_0000.vtu")).unwrap(),
        "5a7c1810e296e62118d381bd12edf0425ab8f69b5d0ac98eb58da513917d5548"
    );
    assert_eq!(
        sha256_file(dir.join("channel_0001.vtu")).unwrap(),
        "096c6b1db916460207600e621977944089d02c97fb0c286392ed054f6362e6b9"
    );
    assert_eq!(
        sha256_file(dir.join("channel_0002.vtu")).unwrap(),
        "404a9799a356de923cd9fab68ca0af886c0c51eac5e200b929ad8e2374544426"
    );
    assert_eq!(
        sha256_file(dir.join("channel_0003.vtu")).unwrap(),
        "3d459c59fcc3611de40b9b00a1b038c925d65f5f41778c43160dcc73ea5c8379"
    );

    // B02 catalog discovery without decoding numeric arrays.
    let catalog = catalog_vtu_series(&pvd).unwrap();
    assert_eq!(catalog.frames.len(), 4);
    assert_eq!(
        catalog.frames.iter().map(|f| f.time).collect::<Vec<_>>(),
        vec![0.0, 0.25, 0.75, 1.5]
    );
    assert_eq!(catalog.reference_frame.number_of_points, 45);
    assert_eq!(catalog.reference_frame.number_of_cells, 16);
    assert_eq!(catalog.reference_frame.fields.len(), 5);

    // Open full source and test catalog search + physical time seek.
    let source = open_source(&pvd).unwrap();
    assert_eq!(source.frame_count(), 4);
    assert_eq!(source.search_fields("u").len(), 2); // Point U + Cell U
    assert_eq!(source.search_fields("cellid").len(), 1);
    assert_eq!(source.nearest_frame_index(0.5), Some(1)); // midpoint tie between 0.25 and 0.75 -> earlier index 1
    assert_eq!(source.nearest_frame_index(0.75), Some(2));

    let frame2 = source.frame_dataset(2).unwrap();
    assert_eq!(frame2.bounds(), Some([[0.0, 4.0], [0.0, 1.0], [0.0, 1.0]]));

    // Multi-cell outward surface cancels all 28 shared interior faces, leaving 40 exterior faces.
    let surface = extract_hex_surface(&frame2).unwrap();
    assert_eq!(surface.faces.len(), 40);
    assert!((surface.total_area - 18.0).abs() <= TOL);

    // Exact seam slice at x = 2.0 (internal seam between columns 1 & 2) must not double-count.
    let seam_x = slice_hex(
        &frame2,
        Plane {
            normal: [1.0, 0.0, 0.0],
            offset: 2.0,
        },
        "p",
    )
    .unwrap();
    assert_eq!(seam_x.polygons.len(), 4);
    assert!((seam_x.area - 1.0).abs() <= TOL);
    assert_eq!(seam_x.value_range(), Some((128.0, 128.0)));
    assert!((seam_x.area_weighted_mean().unwrap() - 128.0).abs() <= TOL);

    // Interior cross-section slice at x = 1.5.
    let interior_x = slice_hex(
        &frame2,
        Plane {
            normal: [1.0, 0.0, 0.0],
            offset: 1.5,
        },
        "p",
    )
    .unwrap();
    assert_eq!(interior_x.polygons.len(), 4);
    assert!((interior_x.area - 1.0).abs() <= TOL);
    assert!((interior_x.area_weighted_mean().unwrap() - 134.0).abs() <= TOL);

    // Longitudinal mid-plane seam slice at z = 0.5.
    let seam_z = slice_hex(
        &frame2,
        Plane {
            normal: [0.0, 0.0, 1.0],
            offset: 0.5,
        },
        "p",
    )
    .unwrap();
    assert_eq!(seam_z.polygons.len(), 8);
    assert!((seam_z.area - 4.0).abs() <= TOL);
    assert_eq!(seam_z.value_range(), Some((104.0, 152.0)));
    assert!((seam_z.area_weighted_mean().unwrap() - 128.0).abs() <= TOL);

    // Contour at p = 128.0 lands directly on interior seam x = 2.0 -> deduplicated to 4 polygons.
    let contour_seam = contour_hex(&frame2, "p", 128.0).unwrap();
    assert_eq!(contour_seam.polygons.len(), 4);
    assert!((contour_seam.area - 1.0).abs() <= TOL);
    let centroid = contour_seam.centroid().unwrap();
    assert!((centroid[0] - 2.0).abs() <= TOL);
    assert!((centroid[1] - 0.5).abs() <= TOL);
    assert!((centroid[2] - 0.5).abs() <= TOL);

    // Contour at p = 134.0 lands in interior x = 1.5.
    let contour_mid = contour_hex(&frame2, "p", 134.0).unwrap();
    assert_eq!(contour_mid.polygons.len(), 4);
    assert!((contour_mid.area - 1.0).abs() <= TOL);
    assert!((contour_mid.centroid().unwrap()[0] - 1.5).abs() <= TOL);

    // Typed science preservation: non-scalar vector U cannot be contoured directly.
    assert!(matches!(
        contour_hex(&frame2, "U", 1.0),
        Err(OperatorError::NonScalarField {
            association: Association::Point,
            components: 3,
            ..
        })
    ));

    // Velocity vector magnitude range check on PointData U (at t = 0.75, u_max = 3.0).
    let u_range = frame2
        .field(Association::Point, "U")
        .unwrap()
        .finite_range();
    assert_eq!(u_range.min, Some(0.0));
    assert_eq!(u_range.max, Some(3.0));
    assert_eq!(u_range.finite_count, 45);
    assert_eq!(u_range.non_finite_count, 0);

    // Run complete unified workflow and verify probe + irregular physical-time pressure history.
    let tmp = temp_dir("analytic");
    let proj_path = tmp.join("channel.isogaze.json");
    let project = make_channel_project(&proj_path, source.sha256().to_string());
    let outputs = execute_workflow(&project, &source, 1, &CancellationToken::default()).unwrap();

    assert_eq!(outputs.frame_index, 2);
    assert_eq!(outputs.physical_time, Some(0.75));
    assert_eq!(outputs.surface.as_ref().unwrap().faces.len(), 40);
    assert!((outputs.surface.as_ref().unwrap().total_area - 18.0).abs() <= TOL);
    assert_eq!(outputs.slice.as_ref().unwrap().polygons.len(), 8);
    assert!((outputs.slice.as_ref().unwrap().area - 4.0).abs() <= TOL);
    assert!(
        (outputs
            .slice
            .as_ref()
            .unwrap()
            .area_weighted_mean()
            .unwrap()
            - 128.0)
            .abs()
            <= TOL
    );
    assert_eq!(outputs.contour.as_ref().unwrap().polygons.len(), 4);
    assert!((outputs.contour.as_ref().unwrap().area - 1.0).abs() <= TOL);
    assert_eq!(
        outputs.threshold.as_ref().unwrap().selected_cell_indices,
        vec![1, 2, 5, 6, 9, 10, 13, 14]
    );

    // Probe preserves Point vs Cell association and dtypes for both p and U.
    let probed_pt_p = outputs
        .probe
        .as_ref()
        .unwrap()
        .field(Association::Point, "p")
        .unwrap();
    assert_eq!(probed_pt_p.source_dtype, VtkDtype::Float64);
    assert!((probed_pt_p.values[0] - 128.0).abs() <= TOL);
    let probed_pt_u = outputs
        .probe
        .as_ref()
        .unwrap()
        .field(Association::Point, "U")
        .unwrap();
    assert_eq!(probed_pt_u.source_dtype, VtkDtype::Float32);
    assert_eq!(probed_pt_u.values, vec![3.0, 0.0, 0.0]);
    let probed_cell_u = outputs
        .probe
        .as_ref()
        .unwrap()
        .field(Association::Cell, "U")
        .unwrap();
    assert_eq!(probed_cell_u.source_dtype, VtkDtype::Float32);
    assert_eq!(probed_cell_u.values, vec![1.6875, 0.0, 0.0]);

    // Exact irregular physical-time pressure history: sample_mean 119.75 vs time_weighted_mean 121.75.
    assert_eq!(outputs.history.times(), vec![0.0, 0.25, 0.75, 1.5]);
    assert_eq!(outputs.history.values(), vec![116.0, 121.0, 128.0, 114.0]);
    assert!((outputs.history.sample_mean().unwrap() - 119.75).abs() <= TOL);
    assert!((outputs.history.trapezoidal_time_integral().unwrap() - 182.625).abs() <= TOL);
    assert!((outputs.history.time_weighted_mean().unwrap() - 121.75).abs() <= TOL);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn slice_export_requires_a_node_when_multiple_slices_exist() {
    use isogaze_core::{execution::ExecutionOutput, graph::NodeId};

    let tmp = temp_dir("ambiguous-slice");
    let source = open_source(channel_pvd()).unwrap();
    let project = make_channel_project(&tmp.join("project.isogaze.json"), source.sha256().into());
    let token = CancellationToken::default();
    let mut outputs = execute_workflow(&project, &source, 1, &token).unwrap();
    let first = outputs.slice.take().unwrap();
    let mut other_project = project.clone();
    other_project.slice.offset = 0.75;
    let second = execute_workflow(&other_project, &source, 1, &token)
        .unwrap()
        .slice
        .unwrap();
    outputs
        .filters
        .insert(NodeId(7), ExecutionOutput::Slice(first));
    outputs
        .filters
        .insert(NodeId(9), ExecutionOutput::Slice(second));
    let dest = tmp.join("slice.csv");
    let result = export_slice_csv(
        &outputs,
        &project,
        source.sha256(),
        &dest,
        OverwritePolicy::FailIfExists,
        &token,
    );
    assert!(matches!(result, Err(ExportError::AmbiguousSlice { nodes }) if nodes == [7, 9]));
    assert!(!dest.exists());
    let export = |node| {
        isogaze_core::export::export_slice_csv_for_node(
            &outputs,
            &project,
            source.sha256(),
            Some(NodeId(node)),
            &dest,
            OverwritePolicy::FailIfExists,
            &token,
        )
    };
    assert!(matches!(
        export(3),
        Err(ExportError::SliceUnavailable { node: 3 })
    ));
    assert!(!dest.exists());
    export(9).unwrap();
    let csv = fs::read_to_string(&dest).unwrap();
    let coordinates = csv
        .lines()
        .skip(1)
        .map(|line| line.split(',').nth(5).unwrap().parse::<f64>().unwrap())
        .collect::<Vec<_>>();
    assert!(!coordinates.is_empty());
    assert!(coordinates.iter().all(|&z| (z - 0.75).abs() < TOL));
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn save_reopen_exports_exact_csv_svg_png_and_enforces_cancellation_and_quality_guards() {
    let tmp = temp_dir("exports");
    let proj_path = tmp.join("review.isogaze.json");
    let source = open_source(channel_pvd()).unwrap();
    let project = make_channel_project(&proj_path, source.sha256().to_string());

    // Save atomically, then safe-open and execute -> exact parity with direct execution.
    project.save_atomic(&proj_path).unwrap();
    let direct = execute_workflow(&project, &source, 7, &CancellationToken::default()).unwrap();
    let (loaded, _reopened, from_disk) =
        run_project_file(&proj_path, 7, true, &CancellationToken::default()).unwrap();
    assert!(loaded.source_fingerprint_matches);
    assert_eq!(direct.graph_signature, from_disk.graph_signature);
    assert_eq!(direct, from_disk);

    // Exact CSV (history + slice), vector SVG, and exact-DPI PNG exports.
    let history_csv = tmp.join("history.csv");
    let slice_csv = tmp.join("slice.csv");
    let figure_svg = tmp.join("history.svg");
    let figure_png = tmp.join("history.png");
    let mut spec = FigureSpec::default_history("p");
    spec.width = 640;
    spec.height = 360;
    spec.dpi = 200;

    let token = CancellationToken::default();
    let art_hcsv = export_history_csv(
        &from_disk,
        &loaded.project,
        &loaded.observed_source_sha256,
        &history_csv,
        OverwritePolicy::FailIfExists,
        &token,
    )
    .unwrap();
    let art_scsv = export_slice_csv(
        &from_disk,
        &loaded.project,
        &loaded.observed_source_sha256,
        &slice_csv,
        OverwritePolicy::FailIfExists,
        &token,
    )
    .unwrap();
    let art_svg = export_history_svg(
        &from_disk,
        &loaded.project,
        &loaded.observed_source_sha256,
        &spec,
        &figure_svg,
        OverwritePolicy::FailIfExists,
        &token,
    )
    .unwrap();
    let art_png = export_history_png(
        &from_disk,
        &loaded.project,
        &loaded.observed_source_sha256,
        &spec,
        &figure_png,
        OverwritePolicy::FailIfExists,
        &token,
    )
    .unwrap();

    // Verify SHA-256 digests and exact CSV content.
    assert_eq!(sha256_file(&history_csv).unwrap(), art_hcsv.sha256);
    assert_eq!(sha256_file(&slice_csv).unwrap(), art_scsv.sha256);
    assert_eq!(sha256_file(&figure_svg).unwrap(), art_svg.sha256);
    assert_eq!(sha256_file(&figure_png).unwrap(), art_png.sha256);

    let hcsv_text = fs::read_to_string(&history_csv).unwrap();
    let h_lines: Vec<&str> = hcsv_text.lines().collect();
    assert_eq!(h_lines.len(), 5); // header + 4 exact samples
    assert_eq!(
        h_lines[0],
        "time,source_generation,value,field,association,dtype,x,y,z"
    );
    assert_eq!(h_lines[1], "0,1,116,p,point,Float64,2,0.5,0.5");
    assert_eq!(h_lines[2], "0.25,2,121,p,point,Float64,2,0.5,0.5");
    assert_eq!(h_lines[3], "0.75,3,128,p,point,Float64,2,0.5,0.5");
    assert_eq!(h_lines[4], "1.5,4,114,p,point,Float64,2,0.5,0.5");

    let scsv_text = fs::read_to_string(&slice_csv).unwrap();
    assert_eq!(scsv_text.lines().count(), 1 + 8 * 4); // header + 8 quad polygons * 4 vertices

    // Verify true vector SVG content.
    let svg_text = fs::read_to_string(&figure_svg).unwrap();
    assert!(svg_text.contains("width=\"640\" height=\"360\""));
    assert!(svg_text.contains("<polyline"));
    assert!(svg_text.contains("quality=exact"));
    assert!(svg_text.contains("sample_mean=119.75"));
    assert!(svg_text.contains("time_weighted_mean=121.75"));

    // Verify PNG header, exact IHDR dimensions, pHYs DPI metadata, and IEND.
    let png_bytes = fs::read(&figure_png).unwrap();
    assert_eq!(&png_bytes[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    assert_eq!(&png_bytes[12..16], b"IHDR");
    assert_eq!(
        u32::from_be_bytes(png_bytes[16..20].try_into().unwrap()),
        640
    );
    assert_eq!(
        u32::from_be_bytes(png_bytes[20..24].try_into().unwrap()),
        360
    );
    // pHYs immediately follows IHDR (offset 33: 4 len + 4 type + 9 data + 4 crc)
    assert_eq!(&png_bytes[37..41], b"pHYs");
    let ppm_x = u32::from_be_bytes(png_bytes[41..45].try_into().unwrap());
    let ppm_y = u32::from_be_bytes(png_bytes[45..49].try_into().unwrap());
    assert_eq!(ppm_x, (200.0_f64 / 0.0254).round() as u32);
    assert_eq!(ppm_y, ppm_x);
    assert_eq!(png_bytes[49], 1); // meters
    assert!(png_bytes.ends_with(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82]));

    // OverwritePolicy::FailIfExists protects existing file.
    assert!(matches!(
        export_history_csv(
            &from_disk,
            &loaded.project,
            &loaded.observed_source_sha256,
            &history_csv,
            OverwritePolicy::FailIfExists,
            &token,
        ),
        Err(ExportError::DestinationExists { .. })
    ));

    // Cancellation before export commit leaves existing destination untouched.
    let sentinel = "EXISTING-COMMITTED-DATA\n";
    let guarded = tmp.join("guarded.csv");
    fs::write(&guarded, sentinel).unwrap();
    let cancelled = CancellationToken::default();
    cancelled.cancel();
    assert!(matches!(
        export_history_csv(
            &from_disk,
            &loaded.project,
            &loaded.observed_source_sha256,
            &guarded,
            OverwritePolicy::Overwrite,
            &cancelled,
        ),
        Err(ExportError::Cancelled)
    ));
    assert_eq!(fs::read_to_string(&guarded).unwrap(), sentinel);

    // B14: Preview outputs cannot satisfy exact exports.
    let mut preview_outputs = from_disk.clone();
    preview_outputs.quality = QualityMode::Preview;
    assert!(matches!(
        export_history_csv(
            &preview_outputs,
            &loaded.project,
            &loaded.observed_source_sha256,
            tmp.join("refused.csv"),
            OverwritePolicy::Overwrite,
            &token,
        ),
        Err(ExportError::PreviewSubstitutionForbidden)
    ));

    // B09: PublicationSink preserves revision 1 snapshot when revision 2 is cancelled.
    let sink: PublicationSink<WorkflowOutputs> = PublicationSink::new();
    let snap1 = execute_and_publish_workflow(&sink, &project, &source, 1).unwrap();
    let cancelled_run = execute_workflow(&project, &source, 2, &cancelled);
    assert!(matches!(cancelled_run, Err(WorkflowError::Cancelled)));
    let current = sink.snapshot().unwrap().unwrap();
    assert_eq!(current.revision, 1);
    assert!(Arc::ptr_eq(&current.output, &snap1.output));

    // Safe-open detects changed source frame fingerprint.
    let copy_dir = tmp.join("copied-case");
    fs::create_dir_all(&copy_dir).unwrap();
    for name in [
        "channel.pvd",
        "channel_0000.vtu",
        "channel_0001.vtu",
        "channel_0002.vtu",
        "channel_0003.vtu",
    ] {
        fs::copy(
            channel_pvd().parent().unwrap().join(name),
            copy_dir.join(name),
        )
        .unwrap();
    }
    let copy_pvd = copy_dir.join("channel.pvd");
    let copy_source = open_source(&copy_pvd).unwrap();
    let copy_proj_path = copy_dir.join("case.isogaze.json");
    let mut copy_project = make_channel_project(&copy_proj_path, copy_source.sha256().to_string());
    copy_project.source_path = "channel.pvd".to_string();
    copy_project.save_atomic(&copy_proj_path).unwrap();

    // Mutate one frame file after saving project -> safe-open detects mismatch.
    let frame_path = copy_dir.join("channel_0002.vtu");
    let mutated = fs::read_to_string(&frame_path).unwrap() + "<!-- changed -->\n";
    fs::write(&frame_path, mutated).unwrap();

    let reloaded = PreviewProject::load_safe(&copy_proj_path).unwrap();
    assert!(!reloaded.source_fingerprint_matches);
    assert!(matches!(
        reloaded.verify_source_fingerprint(),
        Err(ProjectError::SourceFingerprintMismatch { .. })
    ));

    let _ = fs::remove_dir_all(&tmp);
}

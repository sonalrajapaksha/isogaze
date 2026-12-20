use isogaze_core::{
    graph::CancellationToken,
    resources::{Budget, ResourceError, Resources},
    vtk_multiblock::{MultiblockCatalog, MultiblockError},
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::Duration,
};

const UNIT: &str = "-125.75 -42.125 -0.5 10.25 12.5 3.125 250.5 88.25 19.875 0.0 -1.25 7.5\n";

fn write_block(path: &PathBuf, reps: usize, shift: f64) {
    let points = reps * 4;
    let mut body = format!(
        "<VTKFile type=\"UnstructuredGrid\"><UnstructuredGrid><Piece NumberOfPoints=\"{points}\" NumberOfCells=\"0\"><Points><DataArray type=\"Float64\" NumberOfComponents=\"3\" format=\"ascii\">"
    );
    body.push_str(
        &UNIT
            .replace("250.5", &format!("{}", 250.5 + shift))
            .repeat(reps),
    );
    body.push_str("</DataArray></Points><Cells><DataArray type=\"Int64\" Name=\"connectivity\" format=\"ascii\"></DataArray><DataArray type=\"Int64\" Name=\"offsets\" format=\"ascii\"></DataArray><DataArray type=\"UInt8\" Name=\"types\" format=\"ascii\"></DataArray></Cells></Piece></UnstructuredGrid></VTKFile>");
    fs::write(path, body).unwrap();
}

fn composite(name: &str, blocks: usize, reps: usize) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("isogaze-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    let mut manifest =
        String::from("<VTKFile type=\"vtkMultiBlockDataSet\"><vtkMultiBlockDataSet>");
    for i in 0..blocks {
        write_block(&dir.join(format!("b{i}.vtu")), reps, i as f64);
        manifest.push_str(&format!("<DataSet index=\"{i}\" file=\"b{i}.vtu\"/>"));
    }
    manifest.push_str("</vtkMultiBlockDataSet></VTKFile>");
    let path = dir.join("c.vtm");
    fs::write(&path, manifest).unwrap();
    (dir, path)
}

#[test]
fn assembly_and_preview_agree_and_release_budget() {
    let (dir, manifest) = composite("comp-agree", 3, 50);
    let catalog = MultiblockCatalog::open(&manifest).unwrap();
    let budget = Budget::new(Resources {
        memory: 1 << 20,
        disk: 0,
        ..Resources::default()
    });
    let preview = catalog
        .composite_preview(&budget, &CancellationToken::default())
        .unwrap();
    assert_eq!(budget.used().memory, 0);
    let assembled = catalog
        .assemble_composite(1, 50 * 4 * 24, &budget, &CancellationToken::default())
        .unwrap();
    assert_eq!(budget.used().memory, 3 * 50 * 4 * 24);
    assert_eq!(assembled.datasets.len(), 3);
    assert_eq!(assembled.points, 600);
    assert_eq!(preview.points, assembled.points);
    assert_eq!(preview.blocks, 3);
    assert_eq!(preview.bounds, assembled.bounds);
    assert_eq!(assembled.bounds.unwrap()[0], [-125.75, 252.5]);
    drop(assembled);
    assert_eq!(budget.used().memory, 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn oversize_assembly_is_refused_before_opening_any_block() {
    let (dir, manifest) = composite("comp-refuse", 3, 5);
    let catalog = MultiblockCatalog::open(&manifest).unwrap();
    for i in 0..3 {
        fs::remove_file(dir.join(format!("b{i}.vtu"))).unwrap();
    }
    let budget = Budget::new(Resources {
        memory: 100,
        disk: 0,
        ..Resources::default()
    });
    let error = catalog
        .assemble_composite(1, 64, &budget, &CancellationToken::default())
        .unwrap_err();
    assert!(
        matches!(error, MultiblockError::Resource(ResourceError::TooLarge)),
        "{error:?}"
    );
    assert_eq!(budget.used().memory, 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cancel_during_observed_read_stops_midfile_and_keeps_prior_result() {
    let (dir, manifest) = composite("comp-cancel", 1, 400_000);
    let catalog = MultiblockCatalog::open(&manifest).unwrap();
    let file_len = fs::metadata(dir.join("b0.vtu")).unwrap().len();
    let prior = catalog.read_block(&[0], 1, None).unwrap();
    let progress = AtomicU64::new(0);
    let token = CancellationToken::default();
    let (result, at_cancel) = thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            while progress.load(Ordering::Acquire) < file_len / 8 {
                thread::sleep(Duration::from_micros(50));
            }
            let seen = progress.load(Ordering::Acquire);
            token.cancel();
            seen
        });
        let result = catalog.read_block_observed(&[0], 1, None, &token, &progress);
        (result, watcher.join().unwrap())
    });
    assert!(
        matches!(result, Err(MultiblockError::Cancelled)),
        "{result:?}"
    );
    assert!(at_cancel >= file_len / 8, "read was active at cancel");
    assert!(
        progress.load(Ordering::Acquire) < file_len,
        "stopped before end of file"
    );
    assert_eq!(catalog.read_block(&[0], 1, None).unwrap(), prior);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn numeric_parse_stage_observes_cancellation() {
    use isogaze_core::vtk_xml::{VtkXmlError, parse_vtu_ascii, with_parse_cancellation};
    let xml = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu"),
    )
    .unwrap();
    let token = CancellationToken::default();
    assert!(with_parse_cancellation(&token, || parse_vtu_ascii(&xml, 1)).is_ok());
    token.cancel();
    assert!(matches!(
        with_parse_cancellation(&token, || parse_vtu_ascii(&xml, 1)),
        Err(VtkXmlError::Cancelled)
    ));
    // The scope ends with the call: later parses on this thread are unaffected.
    assert!(parse_vtu_ascii(&xml, 1).is_ok());
}

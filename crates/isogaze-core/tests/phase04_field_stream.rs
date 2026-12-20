use isogaze_core::{
    Association,
    admission::{AdmissionError, Dimension, ProductBudgets},
    graph::CancellationToken,
    resources::Resources,
    vtk_stream::{FieldStreamError, stream_field_stats, stream_reservation},
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

fn scratch(tag: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("isogaze-fieldstream-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes `n` points with a point field `t` = i % 1000 (a few MB so tokens cross the
/// reader buffer) and a cell field `c` over `n / 2` cells, then returns the path.
fn write_vtu(dir: &Path, n: usize) -> PathBuf {
    let cells = n / 2;
    let path = dir.join("big.vtu");
    let mut f = std::io::BufWriter::new(fs::File::create(&path).unwrap());
    writeln!(f, "<?xml version=\"1.0\"?>").unwrap();
    writeln!(
        f,
        "<VTKFile type=\"UnstructuredGrid\" version=\"1.0\" byte_order=\"LittleEndian\">"
    )
    .unwrap();
    writeln!(f, "<UnstructuredGrid>").unwrap();
    writeln!(
        f,
        "<Piece NumberOfPoints=\"{n}\" NumberOfCells=\"{cells}\">"
    )
    .unwrap();
    writeln!(f, "<PointData Scalars=\"t\">").unwrap();
    writeln!(
        f,
        "<DataArray type=\"Float64\" Name=\"decoy\" format=\"ascii\">"
    )
    .unwrap();
    for i in 0..n {
        write!(f, "{}.5 ", i % 7).unwrap();
    }
    writeln!(f, "</DataArray>").unwrap();
    writeln!(
        f,
        "<DataArray type=\"Float64\" Name=\"t\" format=\"ascii\">"
    )
    .unwrap();
    for i in 0..n {
        write!(f, "{}{}", i % 1000, if i % 10 == 9 { "\n" } else { " " }).unwrap();
    }
    writeln!(f, "</DataArray>").unwrap();
    writeln!(f, "</PointData>").unwrap();
    writeln!(f, "<CellData>").unwrap();
    writeln!(
        f,
        "<DataArray type=\"Float64\" Name=\"c\" format=\"ascii\">"
    )
    .unwrap();
    for i in 0..cells {
        write!(f, "{:.3e} ", (i % 10) as f64 * 1000.0).unwrap();
    }
    writeln!(f, "</DataArray>").unwrap();
    writeln!(f, "</CellData>").unwrap();
    writeln!(
        f,
        "<Points><DataArray type=\"Float64\" NumberOfComponents=\"3\" format=\"ascii\">"
    )
    .unwrap();
    writeln!(f, "</DataArray></Points>").unwrap();
    writeln!(f, "</Piece></UnstructuredGrid></VTKFile>").unwrap();
    path
}

fn budgets(memory: u64, shared: u64) -> ProductBudgets {
    ProductBudgets::with_limits(Resources {
        memory,
        disk: 0,
        shared,
    })
}

#[test]
fn streams_point_and_cell_fields_exactly_with_a_small_tile() {
    let dir = scratch("exact");
    let n = 600_000;
    let path = write_vtu(&dir, n);
    assert!(fs::metadata(&path).unwrap().len() > 2 * 1024 * 1024);
    let b = budgets(1 << 30, 1 << 30);
    let token = CancellationToken::default();

    let (point, admission) =
        stream_field_stats(&path, Association::Point, "t", &b, 4096, &token).unwrap();
    let expected_sum: f64 = (0..n).map(|i| (i % 1000) as f64).sum();
    assert_eq!(point.stats.count, n as u64);
    assert_eq!((point.stats.min, point.stats.max), (0.0, 999.0));
    assert_eq!(point.stats.sum, expected_sum);
    assert_eq!(point.reserved, stream_reservation(4096));
    assert_eq!(b.held(), point.reserved);
    assert!(
        point.bytes_read < point.file_bytes,
        "scan stops after the field"
    );
    drop(admission);
    assert_eq!(b.held(), Resources::default());

    let (cell, _) = stream_field_stats(&path, Association::Cell, "c", &b, 1000, &token).unwrap();
    assert_eq!(cell.stats.count, (n / 2) as u64);
    assert_eq!((cell.stats.min, cell.stats.max), (0.0, 9000.0));

    let missing = stream_field_stats(&path, Association::Cell, "t", &b, 64, &token);
    assert!(matches!(missing, Err(FieldStreamError::FieldNotFound(_))));
    assert_eq!(b.held(), Resources::default());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn refusal_holds_nothing_and_the_next_request_recovers() {
    let dir = scratch("recover");
    let path = write_vtu(&dir, 50_000);
    let token = CancellationToken::default();
    let tile = 1 << 20;
    let need = stream_reservation(tile);
    let b = budgets(need.memory, need.shared);

    let first = stream_field_stats(&path, Association::Point, "t", &b, tile, &token).unwrap();
    // While the first stream's admission is held a second is refused and changes nothing.
    let busy = stream_field_stats(&path, Association::Point, "t", &b, tile, &token);
    assert!(matches!(
        busy,
        Err(FieldStreamError::Admission(AdmissionError::Refused { .. }))
    ));
    assert_eq!(b.held(), first.0.reserved);
    drop(first);
    assert_eq!(b.held(), Resources::default());
    stream_field_stats(&path, Association::Point, "t", &b, tile, &token).unwrap();

    let tiny = budgets(1 << 30, 1024);
    match stream_field_stats(&path, Association::Point, "t", &tiny, tile, &token) {
        Err(FieldStreamError::Admission(AdmissionError::Refused { dimension, .. })) => {
            assert_eq!(dimension, Dimension::Shared)
        }
        other => panic!("expected shared refusal, got {other:?}"),
    }
    assert_eq!(tiny.held(), Resources::default());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn cancellation_stops_the_stream_and_releases_the_ledger() {
    let dir = scratch("cancel");
    let path = write_vtu(&dir, 50_000);
    let b = budgets(1 << 30, 1 << 30);
    let token = CancellationToken::default();
    token.cancel();
    let result = stream_field_stats(&path, Association::Point, "t", &b, 64, &token);
    assert!(matches!(result, Err(FieldStreamError::Cancelled)));
    assert_eq!(b.held(), Resources::default());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn count_mismatch_is_rejected() {
    let dir = scratch("mismatch");
    let path = dir.join("bad.vtu");
    fs::write(&path, "<VTKFile><UnstructuredGrid><Piece NumberOfPoints=\"3\" NumberOfCells=\"0\"><PointData><DataArray type=\"Float64\" Name=\"t\" format=\"ascii\">1 2</DataArray></PointData></Piece></UnstructuredGrid></VTKFile>").unwrap();
    let b = budgets(1 << 30, 1 << 30);
    let result = stream_field_stats(
        &path,
        Association::Point,
        "t",
        &b,
        8,
        &CancellationToken::default(),
    );
    assert!(
        matches!(result, Err(FieldStreamError::Payload(_))),
        "{result:?}"
    );
    let _ = fs::remove_dir_all(dir);
}

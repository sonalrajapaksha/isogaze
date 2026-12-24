use std::{fs, io::Write, path::Path};

use flate2::{Compression, write::ZlibEncoder};
use isogaze_core::{
    admission::{AdmissionError, ProductBudgets},
    formats::{Format, FormatError, ReadProgress, read_mesh, read_vtk_file_admitted},
    graph::CancellationToken,
    resources::Resources,
};
use tempfile::tempdir;

fn budgets(memory: u64) -> ProductBudgets {
    ProductBudgets::with_limits(Resources {
        memory,
        shared: 2 << 30,
        disk: 1 << 30,
    })
}

fn arrays() -> Vec<Vec<u8>> {
    vec![
        [0.0f32, 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect(),
        [0i32, 1, 2, 3]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect(),
        4i32.to_le_bytes().to_vec(),
        vec![10],
        [1.0f32, 2., 3., 4.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect(),
    ]
}

fn write_vtu(
    path: &Path,
    datasets: &[Vec<u8>],
    compressor: &str,
    points: usize,
    wrong_offset: bool,
) {
    let mut offset = 0usize;
    let offsets = datasets
        .iter()
        .map(|bytes| {
            let current = offset;
            offset += bytes.len();
            current
        })
        .collect::<Vec<_>>();
    let p = offsets[0];
    let c = if wrong_offset { offsets[2] } else { offsets[1] };
    let o = offsets[2];
    let t = offsets[3];
    let f = offsets[4];
    let xml = format!(
        r#"<VTKFile type="UnstructuredGrid" byte_order="LittleEndian"{compressor}><UnstructuredGrid><Piece NumberOfPoints="{points}" NumberOfCells="1"><PointData><DataArray type="Float32" Name="p" format="appended" offset="{f}"/></PointData><Points><DataArray type="Float32" NumberOfComponents="3" format="appended" offset="{p}"/></Points><Cells><DataArray type="Int32" Name="connectivity" format="appended" offset="{c}"/><DataArray type="Int32" Name="offsets" format="appended" offset="{o}"/><DataArray type="UInt8" Name="types" format="appended" offset="{t}"/></Cells></Piece></UnstructuredGrid><AppendedData encoding="raw">_"#
    );
    let mut file = fs::File::create(path).unwrap();
    file.write_all(xml.as_bytes()).unwrap();
    for data in datasets {
        file.write_all(data).unwrap();
    }
    file.write_all(b"</AppendedData></VTKFile>\n").unwrap();
}

fn plain(arrays: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    arrays
        .into_iter()
        .map(|bytes| {
            let mut tagged = (bytes.len() as u32).to_le_bytes().to_vec();
            tagged.extend(bytes);
            tagged
        })
        .collect()
}

fn compressed(bytes: &[u8], promised: usize) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).unwrap();
    let compressed = encoder.finish().unwrap();
    let mut tagged = [1, promised as u32, promised as u32, compressed.len() as u32]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    tagged.extend(compressed);
    tagged
}

fn repeated_zero_blocks(total: usize, block: usize) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&vec![0; block]).unwrap();
    let encoded = encoder.finish().unwrap();
    assert_eq!(total % block, 0);
    let count = total / block;
    let mut result = [count as u32, block as u32, block as u32]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    for _ in 0..count {
        result.extend((encoded.len() as u32).to_le_bytes());
    }
    for _ in 0..count {
        result.extend(&encoded);
    }
    result
}

#[test]
fn streamed_binary_matches_bounded_reference_and_reports_progress() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("valid.vtu");
    let mut events = Vec::new();
    let bytes = plain(arrays());
    write_vtu(&path, &bytes, "", 4, false);
    let budgets = budgets(512 << 20);
    let token = CancellationToken::default();
    let (result, lease) =
        read_vtk_file_admitted(&path, Format::Vtu, 1, &budgets, &token, &mut |p| {
            events.push(p)
        })
        .unwrap()
        .unwrap();
    assert_eq!(result, read_mesh(&path, Format::Vtu, 1).unwrap());
    assert_eq!(events.first().unwrap().completed, 0);
    let ReadProgress { completed, total } = events.last().unwrap();
    assert_eq!(completed, total);
    let retained =
        4 * size_of::<[f64; 3]>() + size_of::<u8>() + 5 * size_of::<u64>() + 4 * size_of::<f32>();
    assert_eq!(lease.reserved.memory, retained as u64);
    assert_eq!(budgets.held().memory, retained as u64);
    assert!(budgets.budget().peak_used().memory > budgets.held().memory);
    drop(lease);
    assert_eq!(budgets.held().memory, 0);
}

#[test]
fn truncated_or_inconsistent_lengths_fail_before_reserving() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("invalid.vtu");
    let token = CancellationToken::default();
    let budgets = budgets(0);
    for (points, offset) in [(usize::MAX, false), (4, true)] {
        write_vtu(&path, &plain(arrays()), "", points, offset);
        assert!(matches!(
            read_vtk_file_admitted(&path, Format::Vtu, 1, &budgets, &token, &mut |_| {}),
            Err(FormatError::Malformed(_))
        ));
        assert_eq!(budgets.held().memory, 0);
    }
    fs::write(&path, b"# vtk DataFile Version 4.2\nempty\nBINARY\nDATASET UNSTRUCTURED_GRID\nPOINTS 1234567890 float\n").unwrap();
    assert!(matches!(
        read_vtk_file_admitted(&path, Format::Vtk, 1, &budgets, &token, &mut |_| {}),
        Err(FormatError::Malformed(_))
    ));
}

#[test]
fn compression_cannot_expand_past_the_admitted_array() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("wrong-expansion.vtu");
    let mut packed = arrays()
        .iter()
        .map(|bytes| compressed(bytes, bytes.len()))
        .collect::<Vec<_>>();
    let compressor = r#" compressor="vtkZLibDataCompressor""#;
    write_vtu(&path, &packed, compressor, 4, false);
    let budgets = budgets(512 << 20);
    let token = CancellationToken::default();
    let (actual, _) = read_vtk_file_admitted(&path, Format::Vtu, 1, &budgets, &token, &mut |_| {})
        .unwrap()
        .unwrap();
    assert_eq!(actual, read_mesh(&path, Format::Vtu, 1).unwrap());

    packed[0] = compressed(&vec![0; 128 * 1024], 48);
    write_vtu(&path, &packed, compressor, 4, false);
    assert!(matches!(
        read_vtk_file_admitted(&path, Format::Vtu, 1, &budgets, &token, &mut |_| {}),
        Err(FormatError::Malformed(_))
    ));
    assert_eq!(budgets.held().memory, 0);
}

#[test]
fn independently_encoded_lz4_literals_preserve_the_dataset() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("literal-blocks.vtu");
    let packed = arrays()
        .iter()
        .map(|bytes| {
            let mut block = vec![(bytes.len().min(15) as u8) << 4];
            if bytes.len() >= 15 {
                block.push((bytes.len() - 15) as u8);
            }
            block.extend(bytes);
            let mut tagged = [
                1,
                bytes.len() as u32,
                bytes.len() as u32,
                block.len() as u32,
            ]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>();
            tagged.extend(block);
            tagged
        })
        .collect::<Vec<_>>();
    write_vtu(
        &path,
        &packed,
        r#" compressor="vtkLZ4DataCompressor""#,
        4,
        false,
    );
    let (actual, _) = read_vtk_file_admitted(
        &path,
        Format::Vtu,
        1,
        &budgets(512 << 20),
        &CancellationToken::default(),
        &mut |_| {},
    )
    .unwrap()
    .unwrap();
    assert_eq!(actual, read_mesh(&path, Format::Vtu, 1).unwrap());
}

#[test]
fn reserved_memory_is_refused_or_released_on_cancellation() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("cancel.vtu");
    write_vtu(&path, &plain(arrays()), "", 4, false);
    let token = CancellationToken::default();
    let insufficient = budgets(256);
    let refusal = read_vtk_file_admitted(&path, Format::Vtu, 1, &insufficient, &token, &mut |_| {})
        .unwrap_err();
    assert!(matches!(
        refusal,
        FormatError::Admission(AdmissionError::Refused { limit: 256, .. })
    ));
    assert!(refusal.to_string().contains("256 bytes are available"));
    let budgets = budgets(512 << 20);
    let error = read_vtk_file_admitted(&path, Format::Vtu, 1, &budgets, &token, &mut |_| {
        token.cancel()
    })
    .unwrap_err();
    assert!(matches!(
        error,
        FormatError::Admission(AdmissionError::Cancelled)
    ));
    assert_eq!(budgets.held().memory, 0);
}

#[test]
fn cancellation_during_a_streamed_array_releases_the_admission() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("interrupt.vtu");
    let points = 512 * 1024;
    let mut packed = arrays()
        .iter()
        .map(|bytes| compressed(bytes, bytes.len()))
        .collect::<Vec<_>>();
    packed[0] = repeated_zero_blocks(points * 12, 2 * 1024 * 1024);
    packed[4] = repeated_zero_blocks(points * 4, 2 * 1024 * 1024);
    write_vtu(
        &path,
        &packed,
        r#" compressor="vtkZLibDataCompressor""#,
        points,
        false,
    );
    assert!(fs::metadata(&path).unwrap().len() < 128 * 1024);
    let token = CancellationToken::default();
    let budgets = budgets(512 << 20);
    let mut cancelled_at = None;
    let error = read_vtk_file_admitted(&path, Format::Vtu, 1, &budgets, &token, &mut |progress| {
        if progress.completed > 0 && progress.completed < progress.total {
            cancelled_at = Some(progress.completed);
            token.cancel();
        }
    })
    .unwrap_err();
    assert!(matches!(
        error,
        FormatError::Admission(AdmissionError::Cancelled)
    ));
    assert_eq!(cancelled_at, Some(4 * 1024 * 1024));
    assert_eq!(budgets.held().memory, 0);
}

#[test]
fn binary_legacy_four_and_five_match_the_bounded_reader() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("legacy.vtk");
    let budgets = budgets(512 << 20);
    let token = CancellationToken::default();
    for (mesh, types, word_count, indices) in [
        ("UNSTRUCTURED_GRID", "CELLS", 4usize, vec![0i32, 1, 2, 3]),
        ("POLYDATA", "POLYGONS", 3usize, vec![0i32, 1, 2]),
    ] {
        for modern in [false, true] {
            let version = if modern { "5.1" } else { "4.2" };
            let mut bytes = format!(
                "# vtk DataFile Version {version}\n\nBINARY\nDATASET {mesh}\nPOINTS 4 float\n"
            )
            .into_bytes();
            bytes.extend(
                [0.0f32, 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1.]
                    .into_iter()
                    .flat_map(f32::to_be_bytes),
            );
            if modern {
                let ids = if mesh == "POLYDATA" {
                    "vtkIdType"
                } else {
                    "vtktypeint32"
                };
                bytes.extend(format!("\n{types} 2 {word_count}\nOFFSETS {ids}\n").as_bytes());
                bytes.extend(0i32.to_be_bytes());
                bytes.extend((word_count as i32).to_be_bytes());
                bytes.extend(format!("\nCONNECTIVITY {ids}\n").as_bytes());
            } else {
                bytes.extend(format!("\n{types} 1 {}\n", word_count + 1).as_bytes());
                bytes.extend((word_count as i32).to_be_bytes());
            }
            bytes.extend(indices.iter().copied().flat_map(i32::to_be_bytes));
            if mesh == "UNSTRUCTURED_GRID" {
                bytes.extend(b"\nCELL_TYPES 1\n");
                bytes.extend(10i32.to_be_bytes());
            }
            bytes.extend(b"\nCELL_DATA 1\nSCALARS Pressure float\nLOOKUP_TABLE default\n");
            bytes.extend(12.5f32.to_be_bytes());
            bytes.push(b'\n');
            fs::write(&path, &bytes).unwrap();
            let (actual, _) =
                read_vtk_file_admitted(&path, Format::Vtk, 1, &budgets, &token, &mut |_| {})
                    .unwrap()
                    .unwrap();
            assert_eq!(actual, read_mesh(&path, Format::Vtk, 1).unwrap());
        }
    }
}

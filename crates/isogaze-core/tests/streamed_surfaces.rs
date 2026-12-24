use std::{
    fs::{self, File},
    io::{BufWriter, Write},
};

use isogaze_core::{
    admission::{AdmissionError, ProductBudgets},
    formats::{Format, FormatError, INPUT_LIMIT, read_surface_file_admitted},
    graph::CancellationToken,
    resources::Resources,
};

#[test]
fn binary_surface_files_above_the_small_reader_limit_keep_their_geometry() {
    let directory = tempfile::tempdir().unwrap();
    let stl = directory.path().join("surface.stl");
    let ply = directory.path().join("surface.ply");
    let facets = 350_000u32;
    let points = facets * 3;
    let xyz = [[0.0f32, 0., 0.], [1., 0., 0.], [0., 1., 0.]];
    let mut output = BufWriter::new(File::create(&stl).unwrap());
    output.write_all(&[0; 80]).unwrap();
    output.write_all(&facets.to_le_bytes()).unwrap();
    let mut triangle = [0; 50];
    for (index, value) in xyz.into_iter().flatten().enumerate() {
        triangle[12 + index * 4..16 + index * 4].copy_from_slice(&value.to_le_bytes());
    }
    for _ in 0..facets {
        output.write_all(&triangle).unwrap();
    }
    output.flush().unwrap();
    drop(output);
    let mut output = BufWriter::new(File::create(&ply).unwrap());
    writeln!(output, "ply\nformat binary_big_endian 1.0\nelement vertex {points}\nproperty float x\nproperty float y\nproperty float z\nelement face {facets}\nproperty list uchar int vertex_indices\nend_header").unwrap();
    for _ in 0..facets {
        for value in xyz.into_iter().flatten() {
            output.write_all(&value.to_be_bytes()).unwrap();
        }
    }
    for facet in 0..facets {
        output.write_all(&[3]).unwrap();
        for point in facet * 3..facet * 3 + 3 {
            output.write_all(&point.to_be_bytes()).unwrap();
        }
    }
    output.flush().unwrap();
    drop(output);

    let resources = |memory| {
        ProductBudgets::with_limits(Resources {
            memory,
            shared: 1 << 30,
            ..Resources::default()
        })
    };
    let cancelled = CancellationToken::default();
    let cancelled_budget = resources(256 << 20);
    assert!(matches!(
        read_surface_file_admitted(
            &stl,
            Format::Stl,
            1,
            &cancelled_budget,
            &cancelled,
            &mut |progress| {
                if progress.completed >= 4 << 20 && progress.completed < progress.total {
                    cancelled.cancel();
                }
            },
        ),
        Err(FormatError::Admission(AdmissionError::Cancelled))
    ));
    assert_eq!(cancelled_budget.held(), Resources::default());
    let mut reference = None;
    for (path, format) in [(stl, Format::Stl), (ply, Format::Ply)] {
        assert!(fs::metadata(&path).unwrap().len() > INPUT_LIMIT as u64);
        let token = CancellationToken::default();
        assert!(matches!(
            read_surface_file_admitted(&path, format, 1, &resources(1), &token, &mut |_| {}),
            Err(FormatError::Admission(AdmissionError::Refused { .. }))
        ));
        let budgets = resources(256 << 20);
        let (mesh, admission) =
            read_surface_file_admitted(&path, format, 1, &budgets, &token, &mut |_| {})
                .unwrap()
                .unwrap();
        assert_eq!(mesh.points.len(), points as usize);
        assert_eq!(mesh.cells.types.len(), facets as usize);
        assert_eq!(
            &mesh.cells.connectivity[(points - 3) as usize..],
            &[
                u64::from(points - 3),
                u64::from(points - 2),
                u64::from(points - 1)
            ]
        );
        if let Some(previous) = &reference {
            assert_eq!(&mesh, previous);
        } else {
            reference = Some(mesh);
        }
        assert_eq!(
            admission.reserved.memory,
            u64::from(points) * 32 + u64::from(facets) * 9
        );
    }
}

#[test]
fn incomplete_binary_surface_headers_are_refused_before_admission() {
    let directory = tempfile::tempdir().unwrap();
    let stl = directory.path().join("hostile.stl");
    let ply = directory.path().join("hostile.ply");
    let mut header = [0; 84];
    header[80..].copy_from_slice(&u32::MAX.to_le_bytes());
    fs::write(&stl, header).unwrap();
    fs::write(&ply, b"ply\nformat binary_little_endian 1.0\nelement vertex 999999999999\nproperty float x\nproperty float y\nproperty float z\nend_header\n").unwrap();
    let budgets = ProductBudgets::with_limits(Resources::default());
    for (path, format) in [(stl, Format::Stl), (ply, Format::Ply)] {
        assert!(matches!(
            read_surface_file_admitted(
                &path,
                format,
                1,
                &budgets,
                &CancellationToken::default(),
                &mut |_| {}
            ),
            Err(FormatError::Malformed(_))
        ));
        assert_eq!(budgets.held(), Resources::default());
    }
}

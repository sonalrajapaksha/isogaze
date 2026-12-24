use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
    sync::Arc,
};

use isogaze_core::{
    Association,
    admission::{AdmissionError, ProductBudgets},
    formats::{FormatError, INPUT_LIMIT, read_frd_file_admitted},
    graph::CancellationToken,
    resources::Resources,
};

const POINTS: usize = 190_000;

fn budgets(memory: u64) -> ProductBudgets {
    ProductBudgets::with_limits(Resources {
        memory,
        shared: 1 << 30,
        disk: 0,
    })
}

fn generate(path: &Path, binary: bool) {
    let mut output = BufWriter::new(File::create(path).unwrap());
    let encoding = if binary { 3 } else { 1 };
    writeln!(output, "    2C {POINTS} {encoding}").unwrap();
    for point in 0..POINTS {
        let coordinates = match point {
            1 => [1., 0., 0.],
            2 => [0., 1., 0.],
            3 => [0., 0., 1.],
            _ => [0., 0., 0.],
        };
        tuple(&mut output, binary, point + 1, &coordinates);
    }
    if !binary {
        writeln!(output, " -3").unwrap();
    }
    writeln!(output, "    3C 1 {encoding}").unwrap();
    if binary {
        for value in [1i32, 3, 1, 1, 1, 2, 3, 4] {
            output.write_all(&value.to_le_bytes()).unwrap();
        }
    } else {
        writeln!(output, " -1         1    3    1    1").unwrap();
        writeln!(output, " -2         1         2         3         4").unwrap();
        writeln!(output, " -3").unwrap();
    }
    for step in 1..=2 {
        writeln!(output, "    1PSTEP {step} 2 {step}").unwrap();
        writeln!(output, "  100CL {step} {step}.0E+00 {POINTS} {encoding}").unwrap();
        writeln!(output, " -4 STRESS 6 1").unwrap();
        for component in ["SXX", "SYY", "SZZ", "SXY", "SYZ", "SZX"] {
            writeln!(output, " -5 {component} 1").unwrap();
        }
        for point in 0..POINTS {
            let stress = [step as f64 * 30.0, 0., 0., 0., 0., 0.];
            tuple(&mut output, binary, point + 1, &stress);
        }
        if !binary {
            writeln!(output, " -3").unwrap();
        }
    }
    writeln!(output, " 9999").unwrap();
}

fn tuple(output: &mut impl Write, binary: bool, id: usize, values: &[f64]) {
    if binary {
        output.write_all(&(id as i32).to_le_bytes()).unwrap();
        for value in values {
            output.write_all(&value.to_le_bytes()).unwrap();
        }
    } else {
        write!(output, " -1{id:10}").unwrap();
        for value in values {
            write!(output, "{value:12.5E}").unwrap();
        }
        writeln!(output).unwrap();
    }
}

#[test]
fn ascii_and_binary_frd_keep_large_result_steps_and_share_geometry() {
    let directory = tempfile::tempdir().unwrap();
    for binary in [false, true] {
        let path = directory.path().join("stress.frd");
        generate(&path, binary);
        let len = fs::metadata(&path).unwrap().len();
        assert!(len > INPUT_LIMIT as u64);
        let budgets = budgets(256 << 20);
        let token = CancellationToken::default();
        let mut progress = Vec::new();
        let (frames, admission) =
            read_frd_file_admitted(&path, 4, &budgets, &token, &mut |status| {
                progress.push(status)
            })
            .unwrap();
        assert_eq!(frames.len(), 2);
        assert!(Arc::ptr_eq(
            &frames[0].dataset.points,
            &frames[1].dataset.points
        ));
        for (index, frame) in frames.iter().enumerate() {
            assert_eq!(frame.step, index as u32 + 1);
            assert_eq!(frame.increment, 2);
            assert_eq!(frame.time, index as f64 + 1.0);
            assert_eq!(frame.dataset.points.len(), POINTS);
            assert_eq!(&*frame.dataset.cells.connectivity, &[0, 1, 2, 3]);
            let field = frame
                .dataset
                .field(Association::Point, "STRESS von Mises")
                .unwrap();
            assert_eq!(field.values.value_f64(POINTS - 1), Some(frame.time * 30.0));
        }
        let retained = (POINTS * (24 + 2 * 7 * 8) + 9 + 4 * 8) as u64;
        assert_eq!(admission.reserved.memory, retained);
        assert_eq!(budgets.held().memory, retained);
        assert_eq!(progress.last().unwrap().completed, len * 2);
        assert!(
            progress
                .windows(2)
                .all(|pair| pair[0].completed <= pair[1].completed)
        );
        drop(admission);
        assert_eq!(budgets.held().memory, 0);
    }
}

#[test]
fn frd_rejects_hostile_counts_and_releases_memory_on_cancel() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("stress.frd");
    let empty = budgets(0);
    let token = CancellationToken::default();
    for content in [
        "    2C 99999999999999 3\n 9999\n",
        "    2C 0 3\n    3C 999999999 3\n 9999\n",
    ] {
        fs::write(&path, content).unwrap();
        assert!(matches!(
            read_frd_file_admitted(&path, 1, &empty, &token, &mut |_| {}),
            Err(FormatError::Malformed(_) | FormatError::Limit)
        ));
        assert_eq!(empty.held(), Resources::default());
    }
    generate(&path, true);
    assert!(matches!(
        read_frd_file_admitted(&path, 1, &empty, &token, &mut |_| {}),
        Err(FormatError::Admission(AdmissionError::Refused { .. }))
    ));
    let len = fs::metadata(&path).unwrap().len();
    let roomy = budgets(256 << 20);
    let mut reached_decode = false;
    assert!(matches!(
        read_frd_file_admitted(&path, 1, &roomy, &token, &mut |status| {
            if status.completed > len {
                reached_decode = true;
                token.cancel();
            }
        }),
        Err(FormatError::Admission(AdmissionError::Cancelled))
    ));
    assert!(reached_decode);
    assert_eq!(roomy.held(), Resources::default());
}

use std::sync::Arc;

use isogaze_core::{Association, formats::read_frd_bytes};

const ASCII: &[u8] = include_bytes!("../../../fixtures/frd/tetra-ascii.frd");
const BINARY: &[u8] = include_bytes!("../../../fixtures/frd/tetra-binary.frd");

#[test]
fn calculix_223_same_steps_and_fields_in_both_encodings() {
    for bytes in [ASCII, BINARY] {
        let steps = read_frd_bytes(bytes, 9).unwrap();
        assert_eq!(steps.len(), 2);
        assert!(Arc::ptr_eq(
            &steps[0].dataset.points,
            &steps[1].dataset.points
        ));
        for (i, frame) in steps.iter().enumerate() {
            let ordinal = i + 1;
            assert_eq!(
                (frame.step, frame.increment, frame.time),
                (ordinal as u32, 1, ordinal as f64)
            );
            let data = &frame.dataset;
            assert_eq!(data.source_generation, 9 + i as u64);
            assert_eq!(&*data.cells.types, &[10]);
            for (name, index, expected) in [
                ("DISP", 3, ordinal as f64 * 0.005),
                ("DISP magnitude", 1, ordinal as f64 * 0.005),
                ("STRESS", 0, ordinal as f64 * 6.0),
                ("STRESS von Mises", 0, ordinal as f64 * 4.0),
                ("TOSTRAIN", 0, ordinal as f64 * 0.005),
                ("FORC", 0, -(ordinal as f64)),
                ("NDTEMP", 3, 15.0 + ordinal as f64 * 10.0),
            ] {
                let actual = data
                    .field(Association::Point, name)
                    .unwrap()
                    .values
                    .value_f64(index)
                    .unwrap();
                assert!(
                    (actual - expected).abs() < 1e-7,
                    "{name}: {actual} != {expected}"
                );
            }
        }
    }
}

#[test]
fn truncations_and_invalid_node_ids_are_rejected() {
    for bytes in [ASCII, BINARY] {
        for discard in [20, 120, 220, 1000] {
            assert!(read_frd_bytes(&bytes[..bytes.len() - discard], 1).is_err());
        }
    }
    let text = std::str::from_utf8(ASCII)
        .unwrap()
        .replace(" -1         2 5.00000E-03", " -1        92 5.00000E-03");
    assert!(read_frd_bytes(text.as_bytes(), 1).is_err());
}

#[test]
fn modal_and_user_header_records_do_not_stop_the_results() {
    let plain = read_frd_bytes(ASCII, 1).unwrap();
    let text = std::str::from_utf8(ASCII).unwrap();
    let headers = "    1PGM                1.000000E+00\n    1PGK                2.000000E+03\n    1PHID                         -1\n    1PSUBC                         0\n    1PMODE                         1\n    1PSTEP";
    let modal = text.replace("    1PSTEP", headers);
    let modes = read_frd_bytes(modal.as_bytes(), 1).unwrap();
    assert_eq!(modes.len(), plain.len());
    for (mode, plain) in modes.into_iter().zip(plain) {
        let mut data = (*mode.dataset).clone();
        assert_eq!(data.mode_shape.take().unwrap().number, 1);
        assert_eq!(data, *plain.dataset);
    }
    assert!(read_frd_bytes(text.replace("    1PSTEP", "    1XSTEP").as_bytes(), 1).is_err());
    assert!(read_frd_bytes(format!("    1PSTEP 1 1 1\n{text}").as_bytes(), 1).is_err());
}

#[test]
fn two_modes_of_equal_frequency_stay_two_frames() {
    let text = std::str::from_utf8(ASCII).unwrap();
    let start = text.find("    1PSTEP").unwrap();
    let after = start + 1 + text[start + 1..].find("    1PSTEP").unwrap();
    let (head, block) = (&text[..start], &text[start..after]);
    let end = " 9999\n";
    let modes = format!(
        "{head}    1PMODE                         1\n{block}    1PMODE                         2\n{block}{end}"
    );
    assert_eq!(read_frd_bytes(modes.as_bytes(), 1).unwrap().len(), 2);
}

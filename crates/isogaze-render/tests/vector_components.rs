use isogaze_core::{Association, Field, NumericBuffer};
use isogaze_render::{VectorDisplay, evaluate_tuple_scalar, field_stats};

fn pairs(scale: f64) -> Field {
    Field {
        name: "uv".into(),
        association: Association::Point,
        components: 2,
        values: NumericBuffer::F64(
            [1.0, 2.0, 3.0, 4.0]
                .map(|value| value * scale)
                .to_vec()
                .into(),
        ),
    }
}

#[test]
fn a_missing_component_has_no_value_instead_of_the_next_tuple() {
    for scale in [1e-6, 1e3] {
        let field = pairs(scale);
        for index in 0..2 {
            assert!(evaluate_tuple_scalar(&field, index, VectorDisplay::Z).is_nan());
        }
        assert_eq!(field_stats(&field, VectorDisplay::Z).finite_count, 0);
        let y = field_stats(&field, VectorDisplay::Y);
        assert_eq!([y.min, y.max], [2.0 * scale, 4.0 * scale]);
    }
}

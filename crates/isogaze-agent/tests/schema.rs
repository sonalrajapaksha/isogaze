use isogaze_agent::{Association, FieldArgs, SliceArgs, ToolArgs};
use serde_json::json;

#[test]
fn schemas_and_arguments_round_trip() {
    let raw = json!({"path":"cube.vtu","field":"pressure","normal":[0,0,1],"offset":0.5});
    let schema = schemars::schema_for!(SliceArgs);
    let encoded = serde_json::to_value(&schema).unwrap();
    assert_eq!(encoded["properties"]["normal"]["minItems"], 3);
    assert_eq!(
        serde_json::from_value::<schemars::Schema>(encoded).unwrap(),
        schema
    );
    let ToolArgs::Slice(parsed) = ToolArgs::parse("operator.slice", raw.clone()).unwrap() else {
        panic!("expected slice arguments");
    };
    assert_eq!(parsed.plane().normal, [0.0, 0.0, 1.0]);
    let decoded = serde_json::to_value(parsed).unwrap();
    assert_eq!(decoded["path"], raw["path"]);
    assert_eq!(decoded["offset"], raw["offset"]);
    let field: FieldArgs =
        serde_json::from_value(json!({"path":"cube.vtu","field":"pressure"})).unwrap();
    assert_eq!(field.association, Association::Point);
    assert!(ToolArgs::parse("operator.slice", json!({"path":"cube.vtu"})).is_err());
}

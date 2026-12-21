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

#[test]
fn generated_outputs_describe_tool_specific_payloads() {
    use isogaze_agent::{JobHandle, SliceResult, ToolResult, definitions};

    let tools = definitions();
    assert_eq!(tools.len(), 13);
    for tool in &tools {
        for schema in [&tool.input_schema, &tool.output_schema] {
            let value = serde_json::to_value(schema).unwrap();
            assert_eq!(value["type"], "object");
            assert_eq!(
                &serde_json::from_value::<schemars::Schema>(value).unwrap(),
                schema
            );
        }
    }
    let slice = tools
        .iter()
        .find(|tool| tool.name == "operator.slice")
        .unwrap();
    assert_eq!(
        slice.output_schema,
        schemars::schema_for!(ToolResult<SliceResult>)
    );
    let export = tools
        .iter()
        .find(|tool| tool.name == "export.result")
        .unwrap();
    assert_eq!(
        export.output_schema,
        schemars::schema_for!(ToolResult<JobHandle>)
    );
}

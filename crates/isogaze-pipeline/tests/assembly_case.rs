use isogaze_pipeline::{CaseError, GeneralCase};
use isogaze_verify::Capability;
use serde_json::{Value, json};

fn contact(behaviour: &str) -> Value {
    json!({
        "kind": "contact", "name": "seat", "bodies": ["block", "plate"],
        "surfaces": ["block_bottom", "plate_top"], "behaviour": behaviour
    })
}

fn stacked(interactions: Value) -> Value {
    json!({
        "version": 3, "intent": "Press a block on a plate.",
        "materials": [{"name": "steel", "elastic": {"young_modulus_pa": 2.1e11, "poisson_ratio": 0.3}}],
        "bodies": [
            {"name": "block", "regions": ["block"], "material": "steel"},
            {"name": "plate", "regions": ["plate"], "material": "steel"}
        ],
        "interactions": interactions,
        "steps": [{"name": "press", "analysis": "static", "displacement": "small", "conditions": [
            {"region": "plate_bottom", "condition": "fixed", "axes": ["x", "y", "z"]},
            {"region": "block_top", "condition": "pressure", "pressure_pa": 1e6}
        ]}],
        "outputs": []
    })
}

fn parse(document: &Value) -> Result<GeneralCase, CaseError> {
    GeneralCase::parse(document.to_string().as_bytes())
}

#[test]
fn the_interactions_decide_the_capability_and_survive_writing() {
    let mut friction = contact("friction");
    friction["friction_coefficient"] = json!(0.2);
    let mut sliding = contact("frictionless");
    sliding["sliding"] = json!("large");
    let fold = json!({
        "kind": "contact", "name": "fold", "bodies": ["block"], "surfaces": ["block_bottom"],
        "behaviour": "frictionless"
    });
    let bolt = json!({
        "kind": "bolt", "name": "m10", "model": "simple", "bodies": ["block", "plate"],
        "surfaces": ["head_seat", "nut_seat"], "material": "steel", "stress_area_m2": 5.8e-5,
        "preload_n": 2e4
    });
    let hinge = json!({
        "kind": "joint", "name": "pin", "joint": "hinge", "bodies": ["block", "plate"],
        "surfaces": ["bore", "eye"], "point_m": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0]
    });
    for (interactions, capability) in [
        (json!([contact("bonded")]), Capability::LinearStaticAssembly),
        (
            json!([contact("frictionless")]),
            Capability::BondedFrictionlessContact,
        ),
        (json!([friction]), Capability::FrictionContact),
        (json!([sliding]), Capability::FrictionContact),
        (
            json!([contact("bonded"), fold]),
            Capability::FrictionContact,
        ),
        (
            json!([contact("frictionless"), bolt]),
            Capability::BoltedJoints,
        ),
        (json!([hinge]), Capability::BoltedJoints),
    ] {
        let document = stacked(interactions);
        let case = parse(&document).unwrap();
        assert_eq!(case.capability(), capability);
        let written = serde_json::to_value(&case).unwrap();
        assert_eq!(written["interactions"], document["interactions"]);
        assert_eq!(parse(&written).unwrap(), case);
    }
}

#[test]
fn unsuitable_interactions_are_refused_with_the_reason() {
    let mut without_coefficient = contact("friction");
    without_coefficient["name"] = json!("rub");
    let mut sliding_bond = contact("bonded");
    sliding_bond["sliding"] = json!("large");
    let mut turned = contact("frictionless");
    turned["name"] = json!("again");
    turned["surfaces"] = json!(["plate_top", "block_bottom"]);
    let mut unknown = contact("frictionless");
    unknown["bodies"] = json!(["block", "lid"]);
    for (interactions, reason) in [
        (json!([without_coefficient]), "friction_coefficient"),
        (json!([sliding_bond]), "joins two surfaces for good"),
        (
            json!([contact("frictionless"), turned]),
            "would count twice",
        ),
        (json!([unknown]), "refers to lid"),
        (json!([]), "no bonded interaction, contact, bolt or joint"),
    ] {
        let error = parse(&stacked(interactions)).expect_err(reason).to_string();
        assert!(error.contains(reason), "{reason}: {error}");
    }
}

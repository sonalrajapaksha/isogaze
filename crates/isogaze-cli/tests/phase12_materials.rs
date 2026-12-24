use serde_json::Value;
use std::process::Command;

fn isogaze_bin() -> &'static str {
    env!("CARGO_BIN_EXE_isogaze")
}

#[test]
fn material_cli_lists_shows_resolves_and_creates_custom_records() {
    let list_out = Command::new(isogaze_bin())
        .args(["material", "list"])
        .output()
        .expect("run material list");
    assert!(list_out.status.success(), "{list_out:?}");
    let list: Value = serde_json::from_slice(&list_out.stdout).expect("parse list");
    let items = list.as_array().expect("list array");
    assert!(items.len() >= 8);
    assert!(items.iter().any(|item| item["id"] == "al-6061-t6"));

    let show_out = Command::new(isogaze_bin())
        .args(["material", "show", "al-6061-t6"])
        .output()
        .expect("run material show");
    assert!(show_out.status.success());
    let shown: Value = serde_json::from_slice(&show_out.stdout).expect("parse show");
    assert_eq!(
        shown["properties"]["yield_strength_pa"]["is_lower_bound"],
        false
    );
    assert_eq!(
        shown["properties"]["yield_strength_pa"]["provenance"]["rank"],
        "estimate"
    );
    assert_eq!(
        shown["properties"]["young_modulus_pa"]["provenance"]["rank"],
        "standard"
    );

    let warn_out = Command::new(isogaze_bin())
        .args([
            "material",
            "resolve",
            "al-6061-t6",
            "--temperature-k",
            "550",
            "--thickness-m",
            "0.025",
        ])
        .output()
        .expect("run material resolve");
    assert!(warn_out.status.success());
    let resolved: Value = serde_json::from_slice(&warn_out.stdout).expect("parse resolve");
    let warnings = resolved["warnings"].as_array().expect("warnings array");
    assert!(warnings.len() >= 2);
    assert_eq!(resolved["origin"]["record"], "al-6061-t6");
    assert_eq!(resolved["origin"]["strength_is_lower_bound"], false);

    let dir = tempfile::tempdir().expect("tempdir");
    let custom_path = dir.path().join("custom-alloy.json");
    let custom_out = Command::new(isogaze_bin())
        .args([
            "material",
            "custom",
            "--id",
            "cust-ti-1",
            "--name",
            "Customer Titanium",
            "--source",
            "Lab report 2026-04",
            "--condition",
            "Annealed plate",
            "--scatter",
            "Lower bound of 6 coupons",
            "--rank",
            "customer_measured",
            "--young-modulus-pa",
            "110e9",
            "--poisson-ratio",
            "0.31",
            "--density-kg-m3",
            "4430",
            "--yield-strength-pa",
            "820e6",
            "--lower-bound",
            "--thickness-range-m",
            "0.001,0.008",
            "--temperature-range-k",
            "273.15,500",
            "--out",
            custom_path.to_str().expect("utf8 path"),
        ])
        .output()
        .expect("run material custom");
    assert!(
        custom_out.status.success(),
        "{}",
        String::from_utf8_lossy(&custom_out.stderr)
    );

    let resolve_custom = Command::new(isogaze_bin())
        .args([
            "material",
            "resolve",
            custom_path.to_str().expect("utf8 path"),
            "--temperature-k",
            "300",
            "--thickness-m",
            "0.004",
        ])
        .output()
        .expect("resolve custom file");
    assert!(resolve_custom.status.success());
    let custom_resolved: Value =
        serde_json::from_slice(&resolve_custom.stdout).expect("parse custom resolve");
    assert_eq!(custom_resolved["origin"]["record"], "cust-ti-1");
    assert!(custom_resolved.get("warnings").is_none());
}

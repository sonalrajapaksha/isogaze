use isogaze_core::formats::{Format, read_mesh};

fn names(arrays: &str) -> Vec<String> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("names.vtk");
    std::fs::write(
        &path,
        format!(
            "# vtk DataFile Version 3.0\nnames\nASCII\nDATASET UNSTRUCTURED_GRID\nPOINTS 3 float\n0 0 0 1 0 0 0 1 0\nCELLS 1 4\n3 0 1 2\nCELL_TYPES 1\n5\nPOINT_DATA 3\n{arrays}"
        ),
    )
    .unwrap();
    let data = read_mesh(&path, Format::Vtk, 1).unwrap();
    data.fields.iter().map(|field| field.name.clone()).collect()
}

#[test]
fn encoded_array_names_are_read_as_the_user_wrote_them() {
    let found = names(
        "SCALARS wall%20shear float 1\nLOOKUP_TABLE default\n1 2 3\nVECTORS 100%25%20flow float\n1 0 0 1 0 0 1 0 0\nFIELD FieldData 2\ntemp%c3%a9rature 1 3 float\n4 5 6\n%22q%22 1 3 float\n4 5 6\n",
    );
    assert_eq!(found, ["wall shear", "100% flow", "température", "\"q\""]);
}

#[test]
fn a_percent_sign_that_encodes_nothing_is_kept() {
    let found = names("FIELD FieldData 2\n50%_open 1 3 float\n4 5 6\nlast% 1 3 float\n4 5 6\n");
    assert_eq!(found, ["50%_open", "last%"]);
}

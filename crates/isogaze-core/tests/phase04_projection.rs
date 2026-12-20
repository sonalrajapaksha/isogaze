use isogaze_core::{
    Association,
    vtk_xml::{VtkXmlError, read_vtu_ascii_projected_reader},
};
use std::io::Cursor;

#[test]
fn projection_decodes_only_selected_arrays_and_preserves_association() {
    let xml = include_str!("../../../fixtures/phase-02/f-cube.vtu").replacen(
        "0 1 2 3 4 5 6 7\n        </DataArray>",
        "not-a-number\n        </DataArray>",
        1,
    );
    assert!(read_vtu_ascii_projected_reader(Cursor::new(&xml), 1, None).is_err());
    let projection = [(Association::Cell, "pressure".to_owned())];
    let dataset = read_vtu_ascii_projected_reader(Cursor::new(&xml), 5, Some(&projection)).unwrap();
    assert_eq!(dataset.fields.len(), 1);
    assert_eq!(
        dataset
            .field(Association::Cell, "pressure")
            .unwrap()
            .values
            .value_f64(0),
        Some(135.0)
    );
    assert!(dataset.field(Association::Point, "pressure").is_none());
    assert_eq!(dataset.cells.connectivity.len(), 8);
    assert!(matches!(
        read_vtu_ascii_projected_reader(
            Cursor::new(&xml),
            5,
            Some(&[(Association::Point, "absent".to_owned())])
        ),
        Err(VtkXmlError::MissingProjectedField { .. })
    ));
}

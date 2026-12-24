use isogaze_core::formats::{Format, FormatError, read_mesh, read_mesh_bytes, write_dataset};
use tempfile::tempdir;

const MESHES: &[(Format, &str)] = &[
    (
        Format::Vtk,
        "# vtk DataFile Version 3.0\nTriangle\nASCII\nDATASET UNSTRUCTURED_GRID\nPOINTS 3 float\n0 0 0 1 0 0 0 1 0\nCELLS 1 4\n3 0 1 2\nCELL_TYPES 1\n5\n",
    ),
    (Format::Obj, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf -3/1 -2/2 -1/3\n"),
    (Format::Off, "OFF\n3 1 0\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n"),
    (
        Format::Ply,
        "ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n",
    ),
    (
        Format::Stl,
        "solid sample\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid sample\n",
    ),
    (
        Format::Msh,
        "$MeshFormat\n2.2 0 8\n$EndMeshFormat\n$Nodes\n3\n3 0 0 0\n8 1 0 0\n16 0 1 0\n$EndNodes\n$Elements\n1\n1 2 2 17 20 3 8 16\n$EndElements\n",
    ),
    (
        Format::Msh,
        "$MeshFormat\n4.1 0 8\n$EndMeshFormat\n$Nodes\n1 3 3 16\n2 1 0 3\n3\n8\n16\n0 0 0\n1 0 0\n0 1 0\n$EndNodes\n$Elements\n1 1 1 1\n2 1 2 1\n1 3 8 16\n$EndElements\n",
    ),
    (
        Format::Inp,
        "*Heading\nA triangle\n*Node\n3,0,0,0\n8,1,0,0\n16,0,1,0\n*Element, TYPE=S3\n1,3,8,16\n",
    ),
];

#[test]
fn generated_meshes_agree_on_triangle_geometry() {
    for &(format, text) in MESHES {
        let dataset = read_mesh_bytes(text.as_bytes(), format, 1).unwrap();
        assert_eq!(
            &*dataset.points,
            &[[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            "{format:?}"
        );
        assert_eq!(&*dataset.cells.types, &[5], "{format:?}");
        assert_eq!(&*dataset.cells.connectivity, &[0, 1, 2], "{format:?}");
    }
}

#[test]
fn binary_stl_decodes_a_little_endian_facet_even_with_solid_header() {
    let mut bytes = vec![0; 134];
    bytes[..5].copy_from_slice(b"solid");
    bytes[80..84].copy_from_slice(&1_u32.to_le_bytes());
    bytes[108..112].copy_from_slice(&1_f32.to_le_bytes());
    bytes[124..128].copy_from_slice(&1_f32.to_le_bytes());
    let dataset = read_mesh_bytes(&bytes, Format::Stl, 7).unwrap();
    assert_eq!(
        &*dataset.points,
        &[[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
    );
    assert_eq!(dataset.source_generation, 7);
    assert!(read_mesh_bytes(&bytes[..133], Format::Stl, 1).is_err());
}

#[test]
fn writers_reimport_geometry() {
    let dataset = read_mesh_bytes(MESHES[0].1.as_bytes(), MESHES[0].0, 1).unwrap();
    let directory = tempdir().unwrap();
    for format in [Format::Stl, Format::Ply, Format::Vtu, Format::Csv] {
        let path = directory.path().join(format!("out.{}", format.extension()));
        write_dataset(&path, format, &dataset).unwrap();
        let imported = match format {
            Format::Vtu => isogaze_core::vtk_xml::read_vtu_ascii(&path, 1).unwrap(),
            _ => read_mesh(&path, format, 1).unwrap(),
        };
        assert_eq!(imported.points, dataset.points);
        if format != Format::Csv {
            assert_eq!(imported.cells, dataset.cells);
        }
    }
}

#[test]
fn damaged_inputs_never_panic_and_successful_reads_remain_valid() {
    for (format, data) in MESHES.iter().copied().chain([
        (Format::Csv, "z,y,x,p\n3,2,1,100\n"),
        (Format::Tsv, "x\ty\tz\tp\n1\t2\t3\t100\n"),
    ]) {
        let originals = data.as_bytes();
        for cut in 0..originals.len() {
            let mut altered = originals.to_vec();
            altered[cut] ^= 0xff;
            for variant in [&originals[..cut], &altered] {
                if let Ok(dataset) = read_mesh_bytes(variant, format, 1) {
                    assert!(
                        dataset
                            .cells
                            .connectivity
                            .iter()
                            .all(|&index| index < dataset.points.len() as u64)
                    );
                }
            }
        }
    }
    let malformed = "OFF\n18446744073709551615 0 0\n0 0 0";
    assert!(matches!(
        read_mesh_bytes(malformed.as_bytes(), Format::Off, 1),
        Err(FormatError::Malformed(_))
    ));
    assert!(matches!(
        read_mesh_bytes(b"*Include, INPUT=outside.inp", Format::Inp, 1),
        Err(FormatError::Unsupported(_))
    ));
}

#[test]
fn generated_frd_joins_noncontiguous_node_identifiers() {
    let mut frd = String::from(
        "    1C
    2C
",
    );
    for (id, point) in [(7, [0., 0., 0.]), (13, [1., 0., 0.]), (29, [0., 1., 0.])] {
        let [x, y, z] = point;
        frd.push_str(&format!(
            " -1{id:10}{x:12.5E}{y:12.5E}{z:12.5E}
"
        ));
    }
    frd.push_str(&format!(
        " -3
    3C
 -1{:10}{:5}{:5}{:5}
 -2{:10}{:10}{:10}
 -3
 9999
",
        1, 7, 1, 1, 7, 13, 29
    ));
    let mesh = read_mesh_bytes(frd.as_bytes(), Format::Frd, 1).unwrap();
    assert_eq!(&*mesh.cells.types, &[5]);
    assert_eq!(&*mesh.cells.connectivity, &[0, 1, 2]);
    assert_eq!(mesh.bounds().unwrap(), [[0., 1.], [0., 1.], [0., 0.]]);
    assert!(read_mesh_bytes(frd.replace(" 9999", "").as_bytes(), Format::Frd, 1).is_err());
}

#[test]
fn numeric_csv_and_tsv_preserve_extra_scalar_columns() {
    for (format, separator) in [(Format::Csv, ","), (Format::Tsv, "\t")] {
        let header = ["pressure", "Z", "x", "y"].join(separator);
        let row = ["135", "3", "1", "2"].join(separator);
        let csv = format!("{header}\n{row}\n");
        let mesh = read_mesh_bytes(csv.as_bytes(), format, 1).unwrap();
        assert_eq!(&*mesh.points, &[[1.0, 2.0, 3.0]]);
        assert_eq!(&*mesh.cells.types, &[1]);
        assert_eq!(mesh.fields[0].name, "pressure");
        assert_eq!(mesh.fields[0].values.value_f64(0), Some(135.0));
    }
}

#[test]
fn documented_open_extensions_match_the_shared_registry() {
    use std::collections::BTreeSet;

    let docs = include_str!("../../../docs/data/formats.md");
    let documented = docs
        .lines()
        .filter_map(|line| line.strip_prefix("| ."))
        .filter_map(|line| line.split_once(" |").map(|(extensions, _)| extensions))
        .flat_map(|extensions| extensions.split(", ."))
        .collect::<BTreeSet<_>>();
    let registered = isogaze_core::formats::extensions().collect::<BTreeSet<_>>();
    assert_eq!(documented, registered);
}

const PLATE: &str = "*Node, NSET=Nall
1, 0., 0.
2, 1., 0.
3, 1., 1.,
4, 0., 1., 0.5
*Element, TYPE=S4, ELSET=Eall
1, 1, 2, 3, 4
";

#[test]
fn a_node_set_name_and_two_coordinates_are_read_from_an_input_deck() {
    for header in ["*Node, NSET=Nall", "*NODE", "*node , nset = Nall"] {
        let text = PLATE.replace("*Node, NSET=Nall", header);
        let mesh = read_mesh_bytes(text.as_bytes(), Format::Inp, 1).unwrap();
        assert_eq!(
            &*mesh.points,
            &[[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.5]]
        );
        assert_eq!(&*mesh.cells.types, &[9]);
    }
}

#[test]
fn node_sections_that_need_another_file_or_system_stay_refused() {
    for header in [
        "*Node, INPUT=nodes.inp",
        "*Node, SYSTEM=C",
        "*Node, NSET=Nall, SYSTEM=S",
        "*Node, OTHER",
    ] {
        let text = PLATE.replace("*Node, NSET=Nall", header);
        assert!(
            matches!(
                read_mesh_bytes(text.as_bytes(), Format::Inp, 1),
                Err(FormatError::Unsupported(
                    "external or parameterized INP node sections"
                ))
            ),
            "{header}"
        );
    }
    for row in ["1", "1, 0.", "1, , 0.", "1, 0., 0., 0., 0.", "1, 0., 0., x"] {
        let text = PLATE.replace("1, 0., 0.\n", &format!("{row}\n"));
        assert!(
            read_mesh_bytes(text.as_bytes(), Format::Inp, 1).is_err(),
            "{row}"
        );
    }
}

#[test]
fn a_byte_order_mark_does_not_hide_the_start_of_a_text_file() {
    let triangle = "0 0 0\n1 0 0\n0 1 0\n";
    for (format, text) in [
        (Format::Csv, "x,y,z\n0,0,0\n".to_owned()),
        (Format::Tsv, "x\ty\tz\n0\t0\t0\n".to_owned()),
        (Format::Inp, PLATE.to_owned()),
        (Format::Off, format!("OFF\n3 1 0\n{triangle}3 0 1 2\n")),
        (
            Format::Obj,
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_owned(),
        ),
        (
            Format::Stl,
            "solid a\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid a\n".to_owned(),
        ),
        (
            Format::Ply,
            format!("ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n{triangle}3 0 1 2\n"),
        ),
    ] {
        let plain = read_mesh_bytes(text.as_bytes(), format, 1).unwrap();
        let marked = format!("\u{feff}{text}");
        match read_mesh_bytes(marked.as_bytes(), format, 1) {
            Ok(mesh) => assert_eq!(mesh, plain, "{format:?}"),
            Err(error) => panic!("{format:?}: {error}"),
        }
    }
}

#[test]
fn gmsh_result_sections_match_entity_tags_in_both_versions() {
    for &(format, text) in MESHES.iter().filter(|(format, _)| *format == Format::Msh) {
        let results = r#"$NodeData
1
"DISP"
1
0.0
3
0
3
2
16 6 8 0
3 0 0 0
$EndNodeData
$ElementData
1
"SMises"
1
0.0
3
0
1
1
1 42
$EndElementData
"#;
        let dataset = read_mesh_bytes(format!("{text}{results}").as_bytes(), format, 1).unwrap();
        let movement = dataset
            .field(isogaze_core::Association::Point, "DISP")
            .unwrap();
        assert_eq!(movement.values.value_f64(6), Some(6.0));
        assert!(movement.values.value_f64(3).unwrap().is_nan());
        let stress = dataset
            .field(isogaze_core::Association::Cell, "SMises")
            .unwrap();
        assert_eq!(stress.values.value_f64(0), Some(42.0));
        for damaged in [
            results.trim_end_matches("$EndElementData\n").to_owned(),
            results.replace("\n1\n1 42\n", "\n18446744073709551615\n1 42\n"),
            results.replace("\n16 6 8 0\n", "\n3 6 8 0\n"),
        ] {
            assert!(read_mesh_bytes(format!("{text}{damaged}").as_bytes(), format, 1).is_err());
        }
    }
}

use std::{fs, path::Path, process::Command};

use isogaze_core::{
    Association, CellBlock, Dataset, Field, NumericBuffer,
    formats::{Format, read_mesh, write_dataset},
};
use serde_json::{Value, json};
use tempfile::tempdir;

fn patch(points: Vec<[f64; 3]>, ids: Vec<u64>, indices: Vec<u64>) -> Dataset {
    let count = indices.len() / 3;
    let field = Field {
        name: "pressure".into(),
        association: Association::Point,
        components: 1,
        values: NumericBuffer::F64(vec![2.0; points.len()].into()),
    };
    Dataset::new(
        1,
        points,
        CellBlock {
            types: vec![5; count].into(),
            offsets: (1..=count as u64).map(|n| n * 3).collect(),
            connectivity: indices.into(),
        },
        vec![
            Field {
                name: "global_point_id".into(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::U64(ids.into()),
            },
            field,
            Field {
                name: "selected".into(),
                association: Association::Cell,
                components: 1,
                values: NumericBuffer::F64(vec![1.0; count].into()),
            },
        ],
    )
    .unwrap()
}

fn run(path: &Path) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("partition")
        .arg(path)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn two_processes_match_one_for_topology_statistics_integrals_and_pixels() {
    let temp = tempdir().unwrap();
    for scale in [1e-6, 1e3] {
        let root = temp.path();
        let a = root.join("a.vtu");
        let b = root.join("b.vtu");
        let serial = root.join("serial.vtu");
        let raised = root.join("raised.vtu");
        let [p0, p1, p2, p3, q0, q1, q2] = [
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [1., 1., 0.],
            [0.1, 0.1, 0.25],
            [0.9, 0.1, 0.25],
            [0.1, 0.9, 0.25],
        ]
        .map(|point| point.map(|coordinate| coordinate * scale));
        write_dataset(
            &a,
            Format::Vtu,
            &patch(vec![p0, p1, p2], vec![1, 2, 3], vec![0, 1, 2]),
        )
        .unwrap();
        write_dataset(
            &b,
            Format::Vtu,
            &patch(vec![p1, p3, p2], vec![2, 4, 3], vec![0, 1, 2]),
        )
        .unwrap();
        write_dataset(
            &raised,
            Format::Vtu,
            &patch(vec![q0, q1, q2], vec![5, 6, 7], vec![0, 1, 2]),
        )
        .unwrap();
        let reference = patch(
            vec![p0, p1, p2, p3, q0, q1, q2],
            vec![1, 2, 3, 4, 5, 6, 7],
            vec![0, 1, 2, 1, 3, 2, 4, 5, 6],
        );
        write_dataset(&serial, Format::Vtu, &reference).unwrap();
        let evaluate = |sources: &[&Path], result: &str| {
            let output = root.join(format!("{result}.vtu"));
            let picture = root.join(format!("{result}.png"));
            let plan = root.join(format!("{result}.json"));
            let fields = json!([{"name":"pressure","association":"point"}]);
            fs::write(&plan, serde_json::to_vec(&json!({
                "version":1,
                "partitions":sources.iter().map(|source| json!({"source":source})).collect::<Vec<_>>(),
                "filters":[{"id":7,"input":1,"kind":"threshold","field":"selected","minimum":0.5,"maximum":1.5}],
                "statistics":fields,
                "surface_integrals":fields,
                "output":output,
                "picture":{"path":picture,"width":128,"height":96},
            })).unwrap()).unwrap();
            let report = run(&plan);
            (
                report,
                read_mesh(&output, Format::Vtu, 1).unwrap(),
                fs::read(picture).unwrap(),
            )
        };
        let distributed = evaluate(&[&a, &b, &raised], "distributed");
        let single = evaluate(&[&serial], "single");
        assert_eq!(distributed, single);
        assert_eq!(distributed.1, reference);
        assert_eq!(distributed.0["statistics"][0]["sum"], 14.0);
        let expected = 2.64 * scale * scale;
        let result = distributed.0["surface_integrals"][0]["value"]
            .as_f64()
            .unwrap();
        assert!((result - expected).abs() <= expected * 1e-14);
        assert_eq!(&distributed.2[..8], b"\x89PNG\r\n\x1a\n");
        assert!(distributed.2.len() > 128 * 96 * 3);
    }
}

#[test]
fn conflicting_shared_coordinates_are_refused() {
    let a = patch(
        vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        vec![1, 2, 3],
        vec![0, 1, 2],
    );
    let b = patch(
        vec![[0., 0., 1.], [1., 0., 0.], [0., 1., 0.]],
        vec![1, 2, 3],
        vec![0, 1, 2],
    );
    assert!(matches!(
        isogaze_core::partition::join(&[a, b], 1),
        Err(isogaze_core::partition::PartitionError::SharedPointConflict(1))
    ));
}

#[test]
fn the_shared_face_of_two_owned_tetrahedra_is_internal() {
    for scale in [1e-6, 1e3] {
        let make = |height: f64, indices: Vec<u64>, fourth_id| {
            Dataset::new(
                1,
                vec![
                    [0., 0., 0.],
                    [scale, 0., 0.],
                    [0., scale, 0.],
                    [0., 0., height],
                ],
                CellBlock {
                    types: vec![10].into(),
                    offsets: vec![4].into(),
                    connectivity: indices.into(),
                },
                vec![Field {
                    name: "global_point_id".into(),
                    association: Association::Point,
                    components: 1,
                    values: NumericBuffer::U64(vec![1, 2, 3, fourth_id].into()),
                }],
            )
            .unwrap()
        };
        let upper = make(scale, vec![0, 1, 2, 3], 4);
        let lower = make(-scale, vec![0, 2, 1, 3], 5);
        let joined = isogaze_core::partition::join(&[upper, lower], 1).unwrap();
        assert_eq!(joined.points.len(), 5);
        let (report, surface) = isogaze_core::operators::extract_surface(&joined).unwrap();
        assert_eq!(surface.cells.types.len(), 6);
        let expected = (2.0 + 3.0_f64.sqrt()) * scale * scale;
        assert!((report.total_area - expected).abs() <= expected * 1e-14);
    }
}

#[test]
fn neighbor_filters_are_refused_inside_partition_local_chains() {
    let directory = tempdir().unwrap();
    let plan = directory.path().join("neighbors.json");
    for filters in [
        json!([{"id":7, "input":1, "kind":"convert", "to":"point"}]),
        json!([{"id":7, "input":1, "kind":"warp", "by":{"type":"vector", "field":"velocity"}}]),
        json!([{"id":7, "input":1, "kind":"clip", "shape":{"type":"plane","normal":[0,0,1],"offset":0},"side":"inside"}]),
        json!([{"id":7, "input":1, "kind":"integrate"}, {"id":8, "input":7, "kind":"surface"}]),
        json!([{"id":7, "input":1, "kind":"streamlines", "field":"velocity", "association":"point"}]),
        json!([{"id":7, "input":1, "kind":"derivative", "field":"pressure", "association":"point", "quantity":"gradient"}]),
        json!([{"id":7, "input":1, "kind":"slice", "field":"pressure", "normal":[0.,0.,1.], "offset":0.},
               {"id":8, "input":7, "kind":"contour", "field":"pressure", "value":1.}]),
    ] {
        fs::write(
            &plan,
            serde_json::to_vec(&json!({
                "version":1, "partitions":[{"source":"must-not-open.vtu"}], "filters":filters,
            }))
            .unwrap(),
        )
        .unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .arg("partition")
            .arg(&plan)
            .output()
            .unwrap();
        assert!(!result.status.success());
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(message.contains("global_filters"), "{message}");
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn joined_filters_match_serial_for_gradient_streamlines_and_contour_of_slice() {
    let directory = tempdir().unwrap();
    let root = directory.path();
    let tetrahedra = |both: bool, upper: bool| {
        let points = vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
        let mut points = points;
        if upper || both {
            points.push([0., 0., 1.]);
        }
        if !upper || both {
            points.push([0., 0., -1.]);
        }
        let point_ids = if both {
            vec![1, 2, 3, 4, 5]
        } else if upper {
            vec![1, 2, 3, 4]
        } else {
            vec![1, 2, 3, 5]
        };
        let connectivity = if both {
            vec![0, 1, 2, 3, 0, 2, 1, 4]
        } else if upper {
            vec![0, 1, 2, 3]
        } else {
            vec![0, 2, 1, 3]
        };
        let point_count = points.len();
        let count = connectivity.len() / 4;
        let pressure = points
            .iter()
            .map(|point| point[0] + 2.0 * point[1] + 3.0 * point[2])
            .collect();
        Dataset::new(
            1,
            points,
            CellBlock {
                types: vec![10; count].into(),
                offsets: (1..=count as u64).map(|index| 4 * index).collect(),
                connectivity: connectivity.into(),
            },
            vec![
                Field {
                    name: "global_point_id".into(),
                    components: 1,
                    association: Association::Point,
                    values: NumericBuffer::U64(point_ids.into()),
                },
                Field {
                    name: "pressure".into(),
                    components: 1,
                    association: Association::Point,
                    values: NumericBuffer::F64(pressure),
                },
                Field {
                    name: "velocity".into(),
                    components: 3,
                    association: Association::Point,
                    values: NumericBuffer::F64([0.0, 0.0, 1.0].repeat(point_count).into()),
                },
            ],
        )
        .unwrap()
    };
    let upper = root.join("upper.vtu");
    let lower = root.join("lower.vtu");
    let serial = root.join("serial.vtu");
    for (path, data) in [
        (&upper, tetrahedra(false, true)),
        (&lower, tetrahedra(false, false)),
        (&serial, tetrahedra(true, true)),
    ] {
        write_dataset(path, Format::Vtu, &data).unwrap();
    }
    for filters in [
        json!([{"id":7,"input":1,"kind":"derivative","field":"pressure","association":"point","quantity":"gradient"}]),
        json!([{"id":7,"input":1,"kind":"streamlines","field":"velocity","association":"point","seeds":{"point":[0.1,0.1,-0.25]}}]),
        json!([{"id":7,"input":1,"kind":"slice","field":"pressure","normal":[1.,0.,0.],"offset":0.2},
               {"id":8,"input":7,"kind":"contour","field":"pressure","value":0.65}]),
    ] {
        let evaluate = |paths: &[&Path], name: &str| {
            let output = root.join(format!("{name}.vtu"));
            let plan = root.join(format!("{name}.json"));
            fs::write(&plan, serde_json::to_vec(&json!({
                "version":1, "partitions":paths.iter().map(|path| json!({"source":path})).collect::<Vec<_>>(),
                "global_filters":filters, "output":output,
            })).unwrap()).unwrap();
            let report = run(&plan);
            assert!(report["cells"].as_u64().unwrap() > 0);
            (report, fs::read(output).unwrap())
        };
        assert_eq!(
            evaluate(&[&upper, &lower], "joined"),
            evaluate(&[&serial], "one")
        );
    }
}

#[cfg(unix)]
#[test]
fn interrupted_workers_retry_once_and_publish_only_complete_runs() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempdir().unwrap();
    let root = directory.path();
    let input = root.join("surface.vtu");
    let output = root.join("result.vtu");
    let picture = root.join("result.png");
    let launcher = root.join("launch");
    let attempts = root.join("attempts");
    let plan = root.join("plan.json");
    write_dataset(
        &input,
        Format::Vtu,
        &patch(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![1, 2, 3],
            vec![0, 1, 2],
        ),
    )
    .unwrap();

    fs::write(
        &launcher,
        r#"#!/bin/sh
mode="$1"
attempts="$2"
program="$3"
IFS= read -r request
case "$request" in
    *'"operation":"raster"'*) stage=raster ;;
    *) stage=filter ;;
esac
first=false
if [ ! -s "$attempts" ]; then first=true; fi
printf '%s\n' "$stage" >> "$attempts"
case "$mode:$stage:$first" in
    first:filter:true|always:filter:*|picture:raster:*) exit 75 ;;
esac
printf '%s\n' "$request" | "$program" partition-worker
"#,
    )
    .unwrap();
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o700)).unwrap();

    for (mode, expected, success) in [
        ("first", "filter\nfilter\n", true),
        ("always", "filter\nfilter\n", false),
        ("picture", "filter\nraster\nraster\n", false),
    ] {
        fs::write(&attempts, []).unwrap();
        fs::write(&output, b"prior bytes").unwrap();
        let picture_request =
            (mode == "picture").then(|| json!({"path":picture,"width":64,"height":64}));
        fs::write(&plan, serde_json::to_vec(&json!({
            "version":1,"output":output,"picture":picture_request,
            "partitions":[{
                "source":input, "ssh":{
                    "command":[launcher.to_str().unwrap(), mode, attempts.to_str().unwrap(), env!("CARGO_BIN_EXE_isogaze")],
                    "host":"local-test", "executable":"isogaze"
                }
            }]
        })).unwrap()).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_isogaze"))
            .arg("partition")
            .arg(&plan)
            .output()
            .unwrap();
        assert_eq!(
            result.status.success(),
            success,
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(fs::read_to_string(&attempts).unwrap(), expected);
        if success {
            assert_eq!(
                read_mesh(&output, Format::Vtu, 1)
                    .unwrap()
                    .cells
                    .types
                    .len(),
                1
            );
        } else {
            assert!(String::from_utf8_lossy(&result.stderr).contains("failed after one restart"));
            assert!(result.stdout.is_empty());
            assert_eq!(fs::read(&output).unwrap(), b"prior bytes");
            assert!(!picture.exists());
        }
    }
}

#[test]
fn local_shape_and_field_filters_and_ordered_quadrature_equal_a_serial_graph() {
    let temp = tempdir().unwrap();
    let points = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
    ];
    let first = patch(points[..3].to_vec(), vec![1, 2, 3], vec![0, 1, 2]);
    let second = patch(
        vec![points[1], points[3], points[2]],
        vec![2, 4, 3],
        vec![0, 1, 2],
    );
    let removed = patch(
        vec![[0.0, 10.0, 0.0], [1.0, 10.0, 0.0], [0.0, 11.0, 0.0]],
        vec![5, 6, 7],
        vec![0, 1, 2],
    );
    let serial =
        isogaze_core::partition::join(&[first.clone(), second.clone(), removed.clone()], 1)
            .unwrap();
    for (name, data) in [
        ("first", first),
        ("second", second),
        ("removed", removed),
        ("serial", serial),
    ] {
        write_dataset(&temp.path().join(format!("{name}.vtu")), Format::Vtu, &data).unwrap();
    }
    let filters = json!([
        {"id":7,"input":1,"kind":"calculator","name":"shift","association":"point","formula":"pressure + x"},
        {"id":8,"input":7,"kind":"convert","to":"cell"},
        {"id":9,"input":8,"kind":"warp","by":{"type":"scalar","field":"shift","direction":[0.0,0.0,1.0]},"scale":0.25},
        {"id":10,"input":9,"kind":"clip","shape":{"type":"plane","normal":[0.0,1.0,0.0],"offset":0.5},"side":"inside","whole_cells":true},
        {"id":11,"input":10,"kind":"integrate"}
    ]);
    let evaluate = |name: &str, sources: &[&str], scope| {
        let plan = temp.path().join(format!("{name}.json"));
        let output = temp.path().join(format!("{name}.vtu"));
        let mut document = json!({
            "version": 1,
            "partitions": sources.iter().map(|name| json!({"source":temp.path().join(format!("{name}.vtu"))})).collect::<Vec<_>>(),
            "statistics": [{"name":"shift","association":"cell"}],
            "surface_integrals": [{"name":"pressure","association":"point"}],
            "output":output,
        });
        document[scope] = filters.clone();
        fs::write(&plan, document.to_string()).unwrap();
        (run(&plan), read_mesh(&output, Format::Vtu, 1).unwrap())
    };
    let (parallel, parallel_mesh) = evaluate("local", &["first", "second", "removed"], "filters");
    let (serial, serial_mesh) = evaluate("joined", &["serial"], "global_filters");
    assert_eq!(parallel_mesh, serial_mesh);
    assert_eq!(parallel_mesh.cells.types.len(), 2);
    assert_eq!(parallel_mesh.points[0], [0.0, 0.0, 0.5]);
    assert_eq!(parallel["statistics"], serial["statistics"]);
    assert_eq!(parallel["surface_integrals"], serial["surface_integrals"]);
    assert_eq!(parallel["local_integral"][0], serial["global_filters"][4]);
    let area = parallel["local_integral"][0]["measures"]["area"][0]
        .as_f64()
        .unwrap();
    assert!((area - 1.0625_f64.sqrt()).abs() < 1e-14);
}

#[test]
fn disconnected_partition_worker_does_not_publish_a_result() {
    use std::io::Write;
    use std::process::Stdio;

    let root = tempdir().unwrap();
    let path = root.path().join("grid.vtu");
    let count = 40_000_u64;
    let points = (0..count)
        .flat_map(|index| {
            let x = index as f64;
            [[x, 0.0, 0.0], [x + 0.4, 0.0, 0.0], [x, 1.0, 0.0]]
        })
        .collect();
    let dataset = patch(points, (0..3 * count).collect(), (0..3 * count).collect());
    write_dataset(&path, Format::Vtu, &dataset).unwrap();
    let mut worker = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .args(["partition-worker", "--parent-pipe"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = worker.stdin.take().unwrap();
    let request = json!({"version":1,"work":{"operation":"filter","source":path,"filters":[]}});
    writeln!(input, "{request}").unwrap();
    drop(input);
    let output = worker.wait_with_output().unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

#[cfg(unix)]
#[test]
fn a_worker_that_ends_after_its_reply_is_not_run_again() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempdir().unwrap();
    let [input, launcher, attempts, plan] =
        ["surface.vtu", "launch", "attempts", "plan.json"].map(|name| directory.path().join(name));
    write_dataset(
        &input,
        Format::Vtu,
        &patch(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![1, 2, 3],
            vec![0, 1, 2],
        ),
    )
    .unwrap();
    fs::write(
        &launcher,
        r#"#!/bin/sh
echo run >> "$1"
"$2" partition-worker
sleep 0.3
echo
"#,
    )
    .unwrap();
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(
        &plan,
        json!({"version":1,"partitions":[{"source":input,"ssh":{
            "command":[launcher, attempts, env!("CARGO_BIN_EXE_isogaze")],
            "host":"local-test","executable":"isogaze"
        }}]})
        .to_string(),
    )
    .unwrap();
    run(&plan);
    assert_eq!(fs::read_to_string(&attempts).unwrap(), "run\n");
}

#[test]
fn a_mesh_that_is_too_large_for_the_protocol_is_refused_with_the_limit() {
    let directory = tempdir().unwrap();
    let input = directory.path().join("large.vtu");
    let plan = directory.path().join("plan.json");
    let mut mesh = patch(
        vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        vec![1, 2, 3],
        vec![0, 1, 2],
    );
    let mut fields = mesh.fields.to_vec();
    fields[1].name = "\\".repeat(11 * 1024 * 1024);
    mesh.fields = fields.into();
    write_dataset(&input, Format::Vtu, &mesh).unwrap();
    fs::write(
        &plan,
        json!({"version":1,"partitions":[{"source":input}]}).to_string(),
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_isogaze"))
        .arg("partition")
        .arg(&plan)
        .output()
        .unwrap();
    let message = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success());
    assert!(message.contains("refused the request"), "{message}");
    assert!(message.contains("the limit of 20 MiB"), "{message}");
    assert!(!message.contains("restart"), "{message}");
}

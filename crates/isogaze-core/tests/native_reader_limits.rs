use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use isogaze_core::formats::{Format, FormatError, read_mesh, read_mesh_bytes};
use tempfile::tempdir;

struct ObservedAllocator;

static TRACKING: AtomicBool = AtomicBool::new(false);
static LARGEST: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: ObservedAllocator = ObservedAllocator;

unsafe impl GlobalAlloc for ObservedAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if TRACKING.load(Ordering::Relaxed) {
            LARGEST.fetch_max(layout.size(), Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[test]
fn every_native_mesh_reader_refuses_oversized_files_before_decoding() {
    use isogaze_core::formats::INPUT_LIMIT;
    let directory = tempdir().unwrap();
    for format in [
        Format::Vtu,
        Format::Vtp,
        Format::Vti,
        Format::Vtr,
        Format::Vts,
        Format::Pvtu,
        Format::Pvtp,
        Format::Pvti,
        Format::Pvtr,
        Format::Pvts,
        Format::Vtk,
        Format::Frd,
        Format::Stl,
        Format::Obj,
        Format::Ply,
        Format::Off,
        Format::Csv,
        Format::Tsv,
        Format::Msh,
        Format::Inp,
    ] {
        let path = directory
            .path()
            .join(format!("oversized.{}", format.extension()));
        let text_header = match format {
            Format::Stl => "solid oversized\n",
            Format::Ply => {
                "ply\nformat ascii 1.0\nelement vertex 1\nproperty float x\nproperty float y\nproperty float z\nend_header\n"
            }
            _ => "",
        };
        std::fs::write(&path, text_header).unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(INPUT_LIMIT as u64 + 1)
            .unwrap();
        assert!(
            matches!(read_mesh(&path, format, 1), Err(FormatError::Limit)),
            "{format:?}"
        );
    }
}

#[test]
fn oversized_binary_surfaces_with_a_wrong_length_are_refused() {
    use isogaze_core::formats::INPUT_LIMIT;
    let directory = tempdir().unwrap();
    for format in [Format::Stl, Format::Ply] {
        let path = directory
            .path()
            .join(format!("wrong-length.{}", format.extension()));
        std::fs::File::create(&path)
            .unwrap()
            .set_len(INPUT_LIMIT as u64 + 1)
            .unwrap();
        assert!(
            matches!(
                read_mesh(&path, format, 1),
                Err(FormatError::Malformed("invalid binary surface mesh length"))
            ),
            "{format:?}"
        );
    }
}

#[test]
fn declared_mesh_sizes_are_checked_against_short_payloads() {
    let directory = tempdir().unwrap();
    let pvd = directory.path().join("oversized.pvd");
    let vtm = directory.path().join("oversized.vtm");
    let attribute = "a".repeat(1024 * 1024);
    std::fs::write(&pvd, format!("<VTKFile type=\"Collection\"><Collection><DataSet timestep=\"0\" file=\"{attribute}\"/></Collection></VTKFile>")).unwrap();
    std::fs::write(&vtm, format!("<VTKFile type=\"vtkMultiBlockDataSet\"><vtkMultiBlockDataSet><DataSet index=\"0\" file=\"{attribute}\"/></vtkMultiBlockDataSet></VTKFile>")).unwrap();
    TRACKING.store(true, Ordering::Relaxed);
    let series = isogaze_core::vtk_series::catalog_vtu_series(pvd).unwrap_err();
    let multiblock = isogaze_core::vtk_multiblock::MultiblockCatalog::open(vtm).unwrap_err();
    assert!(series.to_string().contains("collection XML record exceeds"));
    assert!(
        multiblock
            .to_string()
            .contains("collection XML record exceeds")
    );

    let huge = "18446744073709551615";
    let samples = [
        (
            Format::Vtk,
            format!(
                "# vtk DataFile Version 3.0\nToo many points\nASCII\nDATASET UNSTRUCTURED_GRID\nPOINTS {huge} float\n"
            ),
        ),
        (Format::Off, format!("OFF\n{huge} 0 0\n")),
        (
            Format::Ply,
            format!(
                "ply\nformat ascii 1.0\nelement vertex {huge}\nproperty float x\nproperty float y\nproperty float z\nend_header\n"
            ),
        ),
        (
            Format::Msh,
            format!("$MeshFormat\n2.2 0 8\n$EndMeshFormat\n$Nodes\n{huge}\n"),
        ),
        (
            Format::Msh,
            format!("$MeshFormat\n4.1 0 8\n$EndMeshFormat\n$Nodes\n1 {huge} 1 2\n"),
        ),
        (Format::Frd, format!("    2C{huge:>24} 2\n")),
        (Format::Obj, format!("v 0 0 0\nf 1 1 {huge}\n")),
        (
            Format::Inp,
            format!("*Node\n1,0,0,0\n*Element,TYPE=S3\n1,1,1,{huge}\n"),
        ),
        (
            Format::Vtu,
            format!(
                "<VTKFile type=\"UnstructuredGrid\"><UnstructuredGrid><Piece NumberOfPoints=\"{huge}\" NumberOfCells=\"0\"/></UnstructuredGrid></VTKFile>"
            ),
        ),
        (
            Format::Vtp,
            format!(
                "<VTKFile type=\"PolyData\"><PolyData><Piece NumberOfPoints=\"{huge}\" /></PolyData></VTKFile>"
            ),
        ),
    ];
    for (format, sample) in samples {
        assert!(
            read_mesh_bytes(sample.as_bytes(), format, 1).is_err(),
            "{format:?}"
        );
    }
    for (format, kind) in [
        (Format::Vti, "ImageData"),
        (Format::Vtr, "RectilinearGrid"),
        (Format::Vts, "StructuredGrid"),
    ] {
        let sample = format!(
            "<VTKFile type=\"{kind}\"><{kind} WholeExtent=\"0 2147483647 0 2147483647 0 2147483647\"><Piece Extent=\"0 2147483647 0 2147483647 0 2147483647\"/></{kind}></VTKFile>"
        );
        assert!(
            read_mesh_bytes(sample.as_bytes(), format, 1).is_err(),
            "{format:?}"
        );
    }
    let mut stl = [0; 84];
    stl[80..].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(read_mesh_bytes(&stl, Format::Stl, 1).is_err());

    let directory = tempdir().unwrap();
    for (format, kind) in [
        (Format::Pvtu, "PUnstructuredGrid"),
        (Format::Pvtp, "PPolyData"),
        (Format::Pvti, "PImageData"),
        (Format::Pvtr, "PRectilinearGrid"),
        (Format::Pvts, "PStructuredGrid"),
    ] {
        let path = directory
            .path()
            .join(format!("too-many.{}", format.extension()));
        let pieces = "<Piece Source=\"piece.vtu\"/>".repeat(129);
        std::fs::write(
            &path,
            format!("<VTKFile type=\"{kind}\"><{kind}>{pieces}</{kind}></VTKFile>"),
        )
        .unwrap();
        assert!(
            matches!(read_mesh(&path, format, 1), Err(FormatError::Limit)),
            "{format:?}"
        );
    }
    TRACKING.store(false, Ordering::Relaxed);
    let largest = LARGEST.load(Ordering::Relaxed);
    assert!(
        largest <= 512 * 1024,
        "largest allocation request was {largest} bytes"
    );
}

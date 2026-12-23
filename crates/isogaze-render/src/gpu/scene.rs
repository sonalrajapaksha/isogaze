use crate::{EdgeKind, GLYPH_TIP, RenderSnapshot};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use super::{GpuError, volume::GpuVolume};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuTriangle {
    vertices: [u32; 3],
    color: [u8; 4],
    normal: [f32; 3],
    is_closed: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuLine {
    ends: [u32; 2],
    color: [u8; 4],
    style: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuPoint {
    vertex: u32,
    color: [u8; 4],
    kind: u32,
}

const GLYPH_LINE: u32 = 3;
const OVERLAY_LINE: u32 = 4;
const PLAIN_POINT: u32 = 0;
const VERTEX_CELL: u32 = 1;
const GLYPH_POINT: u32 = 2;

pub(super) struct GpuScene {
    pub(super) group: wgpu::BindGroup,
    pub(super) light_group: wgpu::BindGroup,
    pub(super) triangles: u32,
    pub(super) first_contour_triangle: u32,
    pub(super) lines: u32,
    pub(super) points: u32,
    pub(super) bytes: u64,
    pub(super) volume: Option<GpuVolume>,
    pub(super) is_see_through: bool,
}

fn with_opacity([red, green, blue]: [u8; 3], opacity: u8) -> [u8; 4] {
    [red, green, blue, opacity]
}

fn line_style(kind: u32, width: u8) -> u32 {
    kind | u32::from(width) << 8
}

fn storage<T: Pod>(
    device: &wgpu::Device,
    label: &str,
    count: usize,
    values: impl Iterator<Item = T>,
) -> Result<wgpu::Buffer, GpuError> {
    let bytes = (count.max(1) * size_of::<T>()) as u64;
    let limits = device.limits();
    let most = limits
        .max_buffer_size
        .min(limits.max_storage_buffer_binding_size);
    if bytes > most {
        return Err(GpuError::TooLarge { bytes, most });
    }
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: true,
    });
    {
        let mut mapped = buffer
            .get_mapped_range_mut(..)
            .map_err(|error| GpuError::Device(error.to_string()))?;
        let mut rest = mapped.slice(..);
        for value in values {
            let (slot, after) = rest.split_at(size_of::<T>());
            let mut slot = slot;
            slot.copy_from_slice(bytemuck::bytes_of(&value));
            rest = after;
        }
    }
    buffer.unmap();
    Ok(buffer)
}

impl GpuScene {
    pub(super) fn upload(
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        (layout, volume_layout): (&wgpu::BindGroupLayout, &wgpu::BindGroupLayout),
        [frame, light]: [&wgpu::Buffer; 2],
        frame_size: wgpu::BufferSize,
        snapshot: &RenderSnapshot,
    ) -> Result<Self, GpuError> {
        let types = &snapshot.dataset.cells.types;
        let mesh_vertices = snapshot.vertices.len() as u32;
        let glyphs = snapshot.glyphs.len();
        let segments = snapshot.glyphs.iter().chain(&snapshot.overlay_edges);
        let vertex_count = snapshot.vertices.len() + 2 * (glyphs + snapshot.overlay_edges.len());
        let positions = storage(
            device,
            "positions",
            vertex_count,
            snapshot
                .vertices
                .iter()
                .copied()
                .chain(segments.clone().flat_map(|segment| [segment.a, segment.b])),
        )?;
        let triangles = storage(
            device,
            "triangles",
            snapshot.triangles.len(),
            snapshot
                .triangles
                .iter()
                .enumerate()
                .map(|(index, triangle)| GpuTriangle {
                    vertices: triangle.vertices,
                    color: with_opacity(triangle.color, triangle.opacity),
                    normal: triangle.normal,
                    is_closed: u32::from(
                        triangle.layer == 0
                            && index < snapshot.first_contour_triangle
                            && matches!(
                                types.get(triangle.source_cell_id as usize),
                                Some(10 | 12 | 14)
                            ),
                    ),
                }),
        )?;
        let line_count = snapshot.edges.len() + glyphs + snapshot.overlay_edges.len();
        let lines = storage(
            device,
            "lines",
            line_count,
            snapshot
                .edges
                .iter()
                .map(|edge| GpuLine {
                    ends: edge.vertices,
                    color: with_opacity(edge.color, edge.opacity),
                    style: line_style(
                        match edge.kind {
                            EdgeKind::Skin => 0,
                            EdgeKind::Shell => 1,
                            EdgeKind::Line => 2,
                        },
                        edge.width,
                    ),
                })
                .chain(segments.enumerate().map(|(index, segment)| {
                    let first = mesh_vertices + 2 * index as u32;
                    GpuLine {
                        ends: [first, first + 1],
                        color: with_opacity(segment.color, u8::MAX),
                        style: line_style(
                            if index < glyphs {
                                GLYPH_LINE
                            } else {
                                OVERLAY_LINE
                            },
                            crate::ONE_PIXEL,
                        ),
                    }
                })),
        )?;
        let point_count = snapshot.points.len() + glyphs;
        let points = storage(
            device,
            "points",
            point_count,
            snapshot
                .points
                .iter()
                .map(|point| GpuPoint {
                    vertex: point.vertex,
                    color: with_opacity(point.color, point.opacity),
                    kind: if snapshot.is_vertex_cell(point) {
                        VERTEX_CELL
                    } else {
                        PLAIN_POINT
                    },
                })
                .chain((0..glyphs as u32).map(|glyph| GpuPoint {
                    vertex: mesh_vertices + 2 * glyph + 1,
                    color: with_opacity(GLYPH_TIP, u8::MAX),
                    kind: GLYPH_POINT,
                })),
        )?;
        let smooth = snapshot.smooth_normals.as_deref();
        let normals = storage(
            device,
            "corner normals",
            smooth.map_or(0, Vec::len),
            smooth.into_iter().flatten().copied(),
        )?;
        let group_for = |frame| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("scene"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: frame,
                            offset: 0,
                            size: Some(frame_size),
                        }),
                    },
                    entry(1, &positions),
                    entry(2, &triangles),
                    entry(3, &lines),
                    entry(4, &points),
                    entry(5, &normals),
                ],
            })
        };
        let volume = snapshot
            .volume
            .as_ref()
            .map(|volume| GpuVolume::upload(device, queue, volume_layout, frame, volume))
            .transpose()?;
        Ok(Self {
            group: group_for(frame),
            light_group: group_for(light),
            triangles: snapshot.triangles.len() as u32,
            first_contour_triangle: snapshot.first_contour_triangle as u32,
            lines: line_count as u32,
            points: point_count as u32,
            bytes: [&positions, &triangles, &lines, &points, &normals]
                .iter()
                .map(|buffer| buffer.size())
                .sum::<u64>()
                + volume.as_ref().map_or(0, |volume| volume.bytes),
            volume,
            is_see_through: snapshot.is_see_through(),
        })
    }
}

fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

pub(super) fn frame_buffer<T: Pod>(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("frame"),
        contents: &vec![0; size_of::<T>()],
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    })
}

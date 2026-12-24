use crate::{EdgeKind, GLYPH_TIP, RenderSnapshot, RepresentationMode, ViewStyle};
use bytemuck::{Pod, Zeroable};
use isogaze_core::graph::CancellationToken;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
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

pub(super) const CARD_PATIENCE: Duration = Duration::from_secs(60);
const BETWEEN_POLLS: Duration = Duration::from_micros(200);
const PART_BYTES: usize = 8 << 20;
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
    pub(super) has_true_lines: bool,
    pub(super) has_true_points: bool,
}

fn with_opacity([red, green, blue]: [u8; 3], opacity: u8) -> [u8; 4] {
    [red, green, blue, opacity]
}

fn line_style(kind: u32, width: u8) -> u32 {
    kind | u32::from(width) << 8
}

pub(super) fn wait_without_blocking_others(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    patience: &Patience,
) -> Result<(), GpuError> {
    let is_done = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&is_done);
    queue.on_submitted_work_done(move || done.store(true, Ordering::Release));
    patience.wait_until(|| {
        device
            .poll(wgpu::PollType::Poll)
            .map_err(|error| GpuError::Device(error.to_string()))?;
        Ok(is_done.load(Ordering::Acquire))
    })
}

pub(super) struct Patience<'a> {
    pub(super) cancellation: &'a CancellationToken,
    pub(super) is_lost: &'a AtomicBool,
    pub(super) limit: Duration,
}

impl Patience<'_> {
    fn wait_until(
        &self,
        mut is_done: impl FnMut() -> Result<bool, GpuError>,
    ) -> Result<(), GpuError> {
        let started = Instant::now();
        loop {
            if self.cancellation.is_cancelled() {
                return Err(GpuError::Stopped);
            }
            if self.is_lost.load(Ordering::Acquire) {
                return Err(GpuError::lost());
            }
            if is_done()? {
                return Ok(());
            }
            if started.elapsed() >= self.limit {
                return Err(GpuError::silent(self.limit));
            }
            std::thread::sleep(BETWEEN_POLLS);
        }
    }
}

#[cfg(test)]
#[path = "patience_tests.rs"]
mod patience_tests;

pub(super) struct Loading<'a> {
    pub(super) device: &'a wgpu::Device,
    pub(super) queue: &'a wgpu::Queue,
    pub(super) cancellation: &'a CancellationToken,
    pub(super) is_lost: &'a AtomicBool,
}

impl Loading<'_> {
    fn stop_if_cancelled(&self) -> Result<(), GpuError> {
        if self.cancellation.is_cancelled() {
            return Err(GpuError::Stopped);
        }
        Ok(())
    }

    fn send(&self, buffer: &wgpu::Buffer, offset: u64, part: &[u8]) -> Result<(), GpuError> {
        self.stop_if_cancelled()?;
        self.queue.write_buffer(buffer, offset, part);
        self.queue.submit([]);
        wait_without_blocking_others(
            self.device,
            self.queue,
            &Patience {
                cancellation: self.cancellation,
                is_lost: self.is_lost,
                limit: CARD_PATIENCE,
            },
        )
    }

    fn storage<T: Pod>(
        &self,
        label: &str,
        count: usize,
        values: impl Iterator<Item = T>,
    ) -> Result<wgpu::Buffer, GpuError> {
        let bytes = (count.max(1) * size_of::<T>()) as u64;
        let limits = self.device.limits();
        let most = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        if bytes > most {
            return Err(GpuError::TooLarge { bytes, most });
        }
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut part = Vec::with_capacity(PART_BYTES.min(bytes as usize) + size_of::<T>());
        let mut offset = 0;
        for value in values {
            part.extend_from_slice(bytemuck::bytes_of(&value));
            if part.len() >= PART_BYTES {
                self.send(&buffer, offset, &part)?;
                offset += part.len() as u64;
                part.clear();
            }
        }
        self.stop_if_cancelled()?;
        if !part.is_empty() {
            self.queue.write_buffer(&buffer, offset, &part);
        }
        Ok(buffer)
    }

    pub(super) fn scene(&self, snapshot: &RenderSnapshot) -> Result<SceneBuffers, GpuError> {
        let types = &snapshot.dataset.cells.types;
        let mesh_vertices = snapshot.vertices.len() as u32;
        let glyphs = snapshot.glyphs.len();
        let segments = snapshot.glyphs.iter().chain(&snapshot.overlay_edges);
        let vertex_count = snapshot.vertices.len() + 2 * (glyphs + snapshot.overlay_edges.len());
        let positions = self.storage(
            "positions",
            vertex_count,
            snapshot
                .vertices
                .iter()
                .copied()
                .chain(segments.clone().flat_map(|segment| [segment.a, segment.b])),
        )?;
        let triangles = self.storage(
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
        let lines = self.storage(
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
        let points = self.storage(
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
        let normals = self.storage(
            "corner normals",
            smooth.map_or(0, Vec::len),
            smooth.into_iter().flatten().copied(),
        )?;
        Ok(SceneBuffers {
            bytes: [&positions, &triangles, &lines, &points, &normals]
                .iter()
                .map(|buffer| buffer.size())
                .sum(),
            triangles: snapshot.triangles.len() as u32,
            first_contour_triangle: snapshot.first_contour_triangle as u32,
            lines: line_count as u32,
            points: point_count as u32,
            is_see_through: snapshot.is_see_through(),
            has_true_lines: line_count > snapshot.edges.len()
                || snapshot
                    .edges
                    .iter()
                    .any(|edge| edge.kind == EdgeKind::Line),
            has_true_points: glyphs > 0
                || snapshot
                    .points
                    .iter()
                    .any(|point| snapshot.is_vertex_cell(point)),
            stored: [positions, triangles, lines, points, normals],
        })
    }
}

#[derive(Debug, Clone)]
pub(super) struct SceneBuffers {
    stored: [wgpu::Buffer; 5],
    triangles: u32,
    first_contour_triangle: u32,
    lines: u32,
    points: u32,
    bytes: u64,
    is_see_through: bool,
    has_true_lines: bool,
    has_true_points: bool,
}

impl GpuScene {
    pub(super) fn new(
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        (layout, volume_layout): (&wgpu::BindGroupLayout, &wgpu::BindGroupLayout),
        [frame, light]: [&wgpu::Buffer; 2],
        frame_size: wgpu::BufferSize,
        snapshot: &RenderSnapshot,
        buffers: SceneBuffers,
    ) -> Result<Self, GpuError> {
        let [positions, triangles, lines, points, normals] = &buffers.stored;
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
                    entry(1, positions),
                    entry(2, triangles),
                    entry(3, lines),
                    entry(4, points),
                    entry(5, normals),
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
            triangles: buffers.triangles,
            first_contour_triangle: buffers.first_contour_triangle,
            lines: buffers.lines,
            points: buffers.points,
            bytes: buffers.bytes + volume.as_ref().map_or(0, |volume| volume.bytes),
            volume,
            is_see_through: buffers.is_see_through,
            has_true_lines: buffers.has_true_lines,
            has_true_points: buffers.has_true_points,
        })
    }
}

impl GpuScene {
    pub(super) fn shown_lines(&self, style: &ViewStyle) -> u32 {
        let hides_the_mesh = matches!(
            style.representation,
            RepresentationMode::Surface | RepresentationMode::Points
        );
        if hides_the_mesh && !self.has_true_lines {
            return 0;
        }
        self.lines
    }

    pub(super) fn shown_points(&self, style: &ViewStyle) -> u32 {
        if style.representation == RepresentationMode::Points || self.has_true_points {
            self.points
        } else {
            0
        }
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

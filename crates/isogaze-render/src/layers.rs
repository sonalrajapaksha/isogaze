use crate::{
    ColorTransfer, Coloring, EdgeKind, FieldStats, RenderSnapshot, RenderTri, VectorDisplay,
    cross3, dot3, field_stats,
    mesh::{Mesh, MeshRequest},
    norm3,
    outer_faces::corners_of,
    shaded_triangle, sub3,
};
use isogaze_core::{Association, Dataset};
use std::sync::Arc;
use thiserror::Error;

const MOST_LINE_PIXELS: f32 = 31.0;
const TUBE_SIDES: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    Solid([u8; 3]),
    Field {
        association: Association,
        name: String,
        display: VectorDisplay,
        colors: ColorTransfer,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineLook {
    Pixels(f32),
    Tubes { radius: f64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub paint: Paint,
    pub opacity: f32,
    pub lines: LineLook,
    pub point_radius: Option<f64>,
}

impl Style {
    pub fn solid(color: [u8; 3]) -> Self {
        Self {
            paint: Paint::Solid(color),
            opacity: 1.0,
            lines: LineLook::Pixels(1.0),
            point_radius: None,
        }
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum LayerError {
    #[error("the dataset has no {association:?} field named '{name}'")]
    MissingField {
        association: Association,
        name: String,
    },
    #[error("opacity must be between 0 and 1")]
    Opacity,
    #[error("line width must be above 0 and at most 31 pixels")]
    LineWidth,
    #[error("a tube or point radius must be a positive number")]
    Radius,
}

#[derive(Debug, Clone)]
pub struct Layer {
    pub dataset: Arc<Dataset>,
    pub style: Style,
    pub stats: Option<FieldStats>,
}

fn is_positive(radius: f64) -> bool {
    radius.is_finite() && radius > 0.0
}

impl RenderSnapshot {
    pub fn with_layer(
        self: Arc<Self>,
        dataset: Arc<Dataset>,
        style: Style,
    ) -> Result<Arc<Self>, LayerError> {
        if !(0.0..=1.0).contains(&style.opacity) {
            return Err(LayerError::Opacity);
        }
        let line_width = match style.lines {
            LineLook::Pixels(width) if width > 0.0 && width <= MOST_LINE_PIXELS => {
                (width * f32::from(crate::ONE_PIXEL)).round().max(1.0) as u8
            }
            LineLook::Pixels(_) => return Err(LayerError::LineWidth),
            LineLook::Tubes { radius } if is_positive(radius) => crate::ONE_PIXEL,
            LineLook::Tubes { .. } => return Err(LayerError::Radius),
        };
        if style
            .point_radius
            .is_some_and(|radius| !is_positive(radius))
        {
            return Err(LayerError::Radius);
        }
        let (coloring, stats) = match &style.paint {
            Paint::Solid(color) => (Coloring::Solid(*color), None),
            Paint::Field {
                association,
                name,
                display,
                colors,
            } => {
                let field =
                    dataset
                        .field(*association, name)
                        .ok_or_else(|| LayerError::MissingField {
                            association: *association,
                            name: name.clone(),
                        })?;
                let stats = field_stats(field, *display);
                let coloring = Coloring::Field {
                    field,
                    display: *display,
                    colors,
                    domain: colors.domain(
                        (stats.finite_count > 0).then_some([stats.min, stats.max]),
                        None,
                    ),
                };
                (coloring, Some(stats))
            }
        };
        let mut snapshot = Arc::unwrap_or_clone(self);
        snapshot.smooth_normals = None;
        let layer = snapshot.layers.len() as u32 + 1;
        let opacity = (style.opacity * 255.0).round() as u8;
        let request = MeshRequest {
            dataset: &dataset,
            origin: snapshot.origin_f64,
            stride: 1,
            coloring,
            opacity,
            line_width,
            layer,
            rough_radius: None,
            cancellation: None,
        };
        let mut mesh = request.build();
        if let LineLook::Tubes { radius } = style.lines {
            mesh.edges.retain(|edge| edge.kind != EdgeKind::Line);
            add_tubes(&request, radius as f32, &mut mesh);
        }
        if let Some(radius) = style.point_radius {
            add_balls(&request, radius as f32, &mut mesh);
        }
        snapshot.append(mesh);
        snapshot.layers.push(Layer {
            dataset,
            style,
            stats,
        });
        Ok(Arc::new(snapshot))
    }

    fn append(&mut self, mesh: Mesh) {
        let first = self.vertices.len() as u32;
        self.vertices.extend(mesh.vertices);
        self.triangles
            .extend(mesh.triangles.into_iter().map(|triangle| RenderTri {
                vertices: triangle.vertices.map(|vertex| vertex + first),
                ..triangle
            }));
        self.edges
            .extend(mesh.edges.into_iter().map(|edge| crate::RenderEdge {
                vertices: edge.vertices.map(|vertex| vertex + first),
                ..edge
            }));
        self.points
            .extend(mesh.points.into_iter().map(|point| crate::RenderPoint {
                vertex: point.vertex + first,
                ..point
            }));
        self.count_bytes();
    }
}

impl MeshRequest<'_> {
    fn local(&self, point: u64) -> [f32; 3] {
        let position = self.dataset.points[point as usize];
        std::array::from_fn(|axis| (position[axis] - self.origin[axis]) as f32)
    }

    fn push(&self, mesh: &mut Mesh, vertices: [u32; 3], color: [u8; 3], cell: usize) {
        let mut triangle = shaded_triangle(&mesh.vertices, vertices, (color, cell as u64));
        triangle.opacity = self.opacity;
        triangle.layer = self.layer;
        mesh.triangles.push(triangle);
    }
}

fn moved(from: [f32; 3], along: [f32; 3], distance: f32) -> [f32; 3] {
    std::array::from_fn(|axis| from[axis] + along[axis] * distance)
}

fn any_across(along: [f32; 3]) -> [f32; 3] {
    let least = (0..3).fold(0, |least, axis| {
        if along[axis].abs() < along[least].abs() {
            axis
        } else {
            least
        }
    });
    let mut other = [0.0; 3];
    other[least] = 1.0;
    norm3(cross3(along, other))
}

struct TubePath {
    places: Vec<[f32; 3]>,
    segment_colors: Vec<[u8; 3]>,
    end_colors: [[u8; 3]; 2],
}

impl TubePath {
    fn of(request: &MeshRequest<'_>, cell: usize, corners: &[u64]) -> Option<Self> {
        match request.dataset.cells.types[cell] {
            3 | 4 => Self::straight(request, cell, corners),
            21 => Self::curved(request, cell, corners),
            _ => None,
        }
    }

    fn straight(request: &MeshRequest<'_>, cell: usize, corners: &[u64]) -> Option<Self> {
        let mut path: Vec<u64> = Vec::with_capacity(corners.len());
        for &corner in corners {
            if path
                .last()
                .is_none_or(|&last| request.local(last) != request.local(corner))
            {
                path.push(corner);
            }
        }
        let color = |points: &[u64]| request.coloring.face(cell, corners, points);
        (path.len() >= 2).then(|| Self {
            places: path.iter().map(|&point| request.local(point)).collect(),
            segment_colors: path.windows(2).map(color).collect(),
            end_colors: [color(&path[..1]), color(&path[path.len() - 1..])],
        })
    }

    fn curved(request: &MeshRequest<'_>, cell: usize, nodes: &[u64]) -> Option<Self> {
        let path = request.curved_path(nodes, cell);
        let place = |weights: &crate::curved::Weights| -> [f32; 3] {
            let position = crate::curved::place(request.dataset, nodes, weights);
            std::array::from_fn(|axis| (position[axis] - request.origin[axis]) as f32)
        };
        let places: Vec<_> = path
            .iter()
            .step_by(2)
            .map(|(weights, _)| place(weights))
            .collect();
        let end_colors = [path.first()?.1, path.last()?.1];
        places
            .windows(2)
            .all(|pair| pair[0] != pair[1])
            .then(|| Self {
                segment_colors: path.iter().skip(1).step_by(2).map(|part| part.1).collect(),
                places,
                end_colors,
            })
    }
}

fn add_tubes(request: &MeshRequest<'_>, radius: f32, mesh: &mut Mesh) {
    let cells = &request.dataset.cells;
    for cell in 0..cells.types.len() {
        let corners = corners_of(cells, cell);
        let Some(TubePath {
            places,
            segment_colors,
            end_colors,
        }) = TubePath::of(request, cell, corners)
        else {
            continue;
        };
        let along = |index: usize| {
            let before = index.saturating_sub(1);
            let after = (index + 1).min(places.len() - 1);
            let direction = norm3(sub3(places[after], places[before]));
            if places[after] == places[before] {
                norm3(sub3(places[index], places[before]))
            } else {
                direction
            }
        };
        let mut across = any_across(along(0));
        let first_ring = mesh.vertices.len() as u32;
        for (index, &place) in places.iter().enumerate() {
            let direction = along(index);
            let drift = dot3(across, direction);
            let straightened = moved(across, direction, -drift);
            across = if dot3(straightened, straightened) > 1e-6 {
                norm3(straightened)
            } else {
                any_across(direction)
            };
            let other = cross3(direction, across);
            for side in 0..TUBE_SIDES {
                let angle = std::f32::consts::TAU * side as f32 / TUBE_SIDES as f32;
                let outward = moved(across.map(|part| part * angle.cos()), other, angle.sin());
                mesh.vertices.push(moved(place, outward, radius));
            }
        }
        let sides = TUBE_SIDES as u32;
        for (segment, &color) in segment_colors.iter().enumerate() {
            let ring = first_ring + segment as u32 * sides;
            for side in 0..sides {
                let next = (side + 1) % sides;
                let (a, b) = (ring + side, ring + next);
                request.push(mesh, [a, b, b + sides], color, cell);
                request.push(mesh, [a, b + sides, a + sides], color, cell);
            }
        }
        for (ring, color) in [0, places.len() as u32 - 1].into_iter().zip(end_colors) {
            let start = first_ring + ring * sides;
            for side in 2..sides {
                let turn = [start, start + side - 1, start + side];
                let turn = if ring == 0 {
                    [turn[0], turn[2], turn[1]]
                } else {
                    turn
                };
                request.push(mesh, turn, color, cell);
            }
        }
    }
}

const BALL_CORNERS: [[f32; 3]; 12] = {
    const A: f32 = 0.525_731_1;
    const B: f32 = 0.850_650_8;
    [
        [-A, B, 0.0],
        [A, B, 0.0],
        [-A, -B, 0.0],
        [A, -B, 0.0],
        [0.0, -A, B],
        [0.0, A, B],
        [0.0, -A, -B],
        [0.0, A, -B],
        [B, 0.0, -A],
        [B, 0.0, A],
        [-B, 0.0, -A],
        [-B, 0.0, A],
    ]
};
const BALL_FACES: [[u32; 3]; 20] = [
    [0, 11, 5],
    [0, 5, 1],
    [0, 1, 7],
    [0, 7, 10],
    [0, 10, 11],
    [1, 5, 9],
    [5, 11, 4],
    [11, 10, 2],
    [10, 7, 6],
    [7, 1, 8],
    [3, 9, 4],
    [3, 4, 2],
    [3, 2, 6],
    [3, 6, 8],
    [3, 8, 9],
    [4, 9, 5],
    [2, 4, 11],
    [6, 2, 10],
    [8, 6, 7],
    [9, 8, 1],
];

fn add_balls(request: &MeshRequest<'_>, radius: f32, mesh: &mut Mesh) {
    let cells = &request.dataset.cells;
    for cell in 0..cells.types.len() {
        if cells.types[cell] != 1 {
            continue;
        }
        let corners = corners_of(cells, cell);
        let center = request.local(corners[0]);
        let color = request.coloring.face(cell, corners, corners);
        let first = mesh.vertices.len() as u32;
        mesh.vertices.extend(
            BALL_CORNERS
                .iter()
                .map(|&corner| moved(center, corner, radius)),
        );
        for face in BALL_FACES {
            request.push(mesh, face.map(|corner| corner + first), color, cell);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Camera, ColorMap, Framebuffer, RenderQuality, ViewStyle,
        outer_faces::tests::box_of_hexahedra, render_view,
    };
    use isogaze_core::CellBlock;

    fn base() -> Arc<RenderSnapshot> {
        base_of_size(1.0)
    }

    fn base_of_size(size: f64) -> Arc<RenderSnapshot> {
        RenderSnapshot::build(
            Arc::new(box_of_hexahedra([2, 2, 2], size)),
            None,
            1,
            RenderQuality::Exact,
            None,
            VectorDisplay::Magnitude,
            ColorMap::Viridis,
            false,
        )
    }

    fn line(points: Vec<[f64; 3]>) -> Arc<Dataset> {
        let count = points.len() as u64;
        Arc::new(
            Dataset::new(
                1,
                points,
                CellBlock {
                    types: vec![4].into(),
                    offsets: vec![count].into(),
                    connectivity: (0..count).collect(),
                },
                Vec::new(),
            )
            .unwrap(),
        )
    }

    fn enclosed_volume(snapshot: &RenderSnapshot, layer: u32) -> f32 {
        snapshot
            .triangles
            .iter()
            .filter(|triangle| triangle.layer == layer)
            .map(|triangle| {
                let [a, b, c] = triangle
                    .vertices
                    .map(|vertex| snapshot.vertices[vertex as usize]);
                dot3(a, cross3(b, c)) / 6.0
            })
            .sum()
    }

    #[test]
    fn a_tube_is_closed_and_has_the_volume_of_a_prism() {
        for scale in [1e-6, 1.0, 1e3] {
            let style = Style {
                lines: LineLook::Tubes {
                    radius: 0.1 * scale,
                },
                ..Style::solid([255, 0, 0])
            };
            let path = line(vec![
                [0.0; 3],
                [scale, 0.0, 0.0],
                [scale, 0.0, 0.0],
                [2.0 * scale, 0.0, 0.0],
            ]);
            let snapshot = base_of_size(scale).with_layer(path, style).unwrap();
            let sides = TUBE_SIDES as f64;
            let area = 0.5 * sides * (std::f64::consts::TAU / sides).sin() * (0.1 * scale).powi(2);
            let volume = f64::from(enclosed_volume(&snapshot, 1));
            if scale > 1e-3 {
                let expected = area * 2.0 * scale;
                assert!(
                    (volume / expected - 1.0).abs() < 1e-3,
                    "{volume} {expected}"
                );
            }
        }
    }

    #[test]
    fn a_layer_is_picked_as_itself_and_keeps_the_model() {
        let above = line(vec![[-1.0, 1.0, 2.4], [3.0, 1.0, 2.4]]);
        let style = Style {
            lines: LineLook::Tubes { radius: 0.2 },
            ..Style::solid([255, 0, 0])
        };
        let snapshot = base().with_layer(above, style).unwrap();
        let mut camera = Camera {
            pitch: 1.4,
            ..Camera::default()
        };
        camera.distance = 8.0;
        let mut fb = Framebuffer::new(200, 200);
        render_view(&snapshot, &camera, &ViewStyle::default(), &mut fb);
        let layers: std::collections::BTreeSet<_> = (0..200)
            .flat_map(|x| (0..200).map(move |y| (x, y)))
            .filter_map(|(x, y)| fb.pick(&snapshot, x, y))
            .map(|pick| pick.layer)
            .collect();
        assert_eq!(layers.into_iter().collect::<Vec<_>>(), [0, 1]);
    }

    #[test]
    fn a_style_that_cannot_be_drawn_is_refused() {
        let path = || line(vec![[0.0; 3], [1.0; 3]]);
        let plain = Style::solid([1, 2, 3]);
        for (style, expected) in [
            (
                Style {
                    opacity: 1.5,
                    ..plain.clone()
                },
                LayerError::Opacity,
            ),
            (
                Style {
                    lines: LineLook::Pixels(0.0),
                    ..plain.clone()
                },
                LayerError::LineWidth,
            ),
            (
                Style {
                    lines: LineLook::Tubes { radius: f64::NAN },
                    ..plain.clone()
                },
                LayerError::Radius,
            ),
            (
                Style {
                    paint: Paint::Field {
                        association: Association::Point,
                        name: "speed".into(),
                        display: VectorDisplay::Magnitude,
                        colors: ColorTransfer::default(),
                    },
                    ..plain
                },
                LayerError::MissingField {
                    association: Association::Point,
                    name: "speed".into(),
                },
            ),
        ] {
            assert_eq!(base().with_layer(path(), style).unwrap_err(), expected);
        }
    }
}

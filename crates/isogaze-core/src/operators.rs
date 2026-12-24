//! Analytic Phase 02 operators targeting canonical single-cell `VTK_HEXAHEDRON` datasets (`F-CUBE`).
//!
//! # Scope and Assumptions
//! These operators implement the initial exact analytic reference slice for Phase 02 rather than a
//! general unstructured-mesh operator suite:
//!
//! - **Supported geometry** (`extract_hex_surface`, `contour_hex`, `probe_hex`,
//!   `probe_point_scalar`): a single cell (`cells.types.len() == 1`) of type `VTK_HEXAHEDRON` (`12`)
//!   whose 8 vertices follow the canonical axis-aligned VTK ordering on `[x0, x1] x [y0, y1] x [z0, z1]`
//!   with strictly positive extents `dx, dy, dz > GEOMETRY_TOL`:
//!   - `0: (x0, y0, z0)`, `1: (x1, y0, z0)`, `2: (x1, y1, z0)`, `3: (x0, y1, z0)`
//!   - `4: (x0, y0, z1)`, `5: (x1, y0, z1)`, `6: (x1, y1, z1)`, `7: (x0, y1, z1)`
//! - **Plane convention** (`slice_hex`): implicit plane `dot(normal, x) = offset` with finite,
//!   non-zero `normal` and finite `offset`. Polygon vertices are ordered counter-clockwise around
//!   the unit normal `normal / |normal|`. Empty intersections and vertex/edge grazes (< 3 distinct
//!   points) return an empty polygon with `area = 0.0`.
//! - **Contour convention** (`contour_hex`): exact planar isosurface extraction for scalar point
//!   fields that are affine/linear over the canonical hexahedron within `LINEARITY_TOL` and have a
//!   non-zero gradient (`|grad| > GEOMETRY_TOL`). Non-linear or spatially constant fields return a
//!   typed error rather than silently approximating a curved trilinear isosurface.
//! - **Threshold convention** (`threshold_cells`): applies to any valid [`Dataset`] with a named
//!   scalar `Cell` field, selecting cells with finite `f64` values in `[minimum, maximum]`
//!   (inclusive) and reporting the count of skipped non-finite cell values.
//! - **Probe convention** (`probe_hex`, `probe_point_scalar`): exact closed-form trilinear
//!   interpolation inside the canonical axis-aligned hexahedron (inclusive of boundary within
//!   `BOUNDARY_TOL`). Results explicitly preserve each field's source [`Association`] and flag
//!   whether values were trilinearly interpolated from point vertices or read directly from cell data.
//!
//! # Tolerances
//! - [`GEOMETRY_TOL`] (`1e-12`): canonical box vertex alignment, positive extents, non-zero normal
//!   and gradient checks, and vertex deduplication.
//! - [`BOUNDARY_TOL`] (`1e-12`): parametric `[0, 1]^3` domain containment tolerance for probes.
//! - [`LINEARITY_TOL`] (`1e-10`): relative residual threshold verifying that a contour scalar field
//!   is linear over the hexahedron vertices.

use std::collections::{BTreeMap, HashSet};

use thiserror::Error;

use crate::{
    Association, DataError, Dataset, Field, VtkDtype,
    shape::{Edge, element},
};

pub mod balance;
mod calculator;
mod cell_contour;
mod cell_probe;
mod cell_shape;
pub(crate) use cell_shape::solid_cells;
mod cell_slice;
mod cell_surface;
mod clip;
mod convert;
mod curved;
mod curved_samples;
mod derivative;
mod derived;
mod filter;
mod flat_section;
mod integrate;
mod model_outline;
mod neighbours;
mod quadrature;
mod section;
mod warp;

pub use calculator::Calculator;
pub use cell_contour::contour_cells;
pub(crate) use cell_contour::contour_pieces;
pub use cell_probe::probe;
pub(crate) use cell_probe::shape_functions;
pub use cell_slice::slice_cells;
pub(crate) use cell_slice::sliced_cells;
pub use cell_surface::extract_surface;
pub(crate) use cell_surface::extract_surface_until;
pub(crate) use clip::ClipReach;
pub(crate) use clip::CurvedPieces;
pub use clip::{Clip, ClipShape, ClipSide};
pub use convert::convert;
pub use curved::Approximation;
pub(crate) use curved::{curved_contour_pieces, curved_slice_pieces, first_curved};
pub use derivative::{Derivative, DerivativeKind};
pub use integrate::{
    IntegralSamples, collect_integral_samples, combine_integral_samples, integrate,
};
pub use model_outline::{model_outline, outline_dataset};
pub(crate) use quadrature::sample_cell;
pub(crate) use section::{contour_until, slice_until};
pub use section::{contour_with_dataset, slice};
pub use warp::{Warp, WarpBy};

use derived::{Blend, DerivedMesh};
pub(crate) use derived::{extract_cells as select_cells, gathered_field};

/// VTK cell type identifier for a linear 8-node hexahedron (`VTK_HEXAHEDRON`).
pub const VTK_HEXAHEDRON: u8 = 12;

/// Geometric tolerance for canonical box alignment, deduplication, and degeneracy checks.
pub const GEOMETRY_TOL: f64 = 1e-12;

/// Parametric boundary tolerance for inclusive point-in-hexahedron containment checks.
pub const BOUNDARY_TOL: f64 = 1e-12;

/// Relative residual tolerance for verifying scalar field linearity in `contour_hex`.
pub const LINEARITY_TOL: f64 = 1e-10;

/// Outward-oriented boundary faces of a positively oriented VTK hexahedron (right-hand rule).
const HEX_OUTWARD_FACES: [[usize; 4]; 6] = [
    [0, 3, 2, 1], // z = z0 (-z)
    [4, 5, 6, 7], // z = z1 (+z)
    [0, 1, 5, 4], // y = y0 (-y)
    [3, 7, 6, 2], // y = y1 (+y)
    [0, 4, 7, 3], // x = x0 (-x)
    [1, 2, 6, 5], // x = x1 (+x)
];

/// Typed errors returned by Phase 02 analytic operators.
#[derive(Debug, Error, PartialEq)]
pub enum OperatorError {
    #[error("operator requires {expected} cell(s), found {actual}")]
    UnsupportedCellCount { actual: usize, expected: usize },
    #[error(
        "cell {cell_index} has unsupported VTK cell type {cell_type}; only VTK_HEXAHEDRON (12) is supported"
    )]
    UnsupportedCellType { cell_index: usize, cell_type: u8 },
    #[error(
        "Cell {cell_index} has curved edges (VTK type {cell_type}), and this filter works only on cells with straight edges"
    )]
    CurvedCell { cell_index: usize, cell_type: u8 },
    #[error(
        "The middle nodes of cell {cell_index} (VTK type {cell_type}) turn a part of it inside out, so it has no correct size or values. Correct the mesh at this cell"
    )]
    TurnedCell { cell_index: usize, cell_type: u8 },
    #[error("the operator needs tetrahedra, hexahedra, wedges or pyramids, and the mesh has none")]
    NoSolidCells,
    #[error("the operator needs lines, surfaces or solids, and the input has only points")]
    OnlyPoints,
    #[error("a surface needs solid cells, triangles or quads, and the input has none")]
    NoSurface,
    #[error(
        "the input lies in the plane of the slice; move or turn the plane so that it crosses the input"
    )]
    LiesInPlane,
    #[error("the result is not a valid dataset: {0}")]
    InvalidOutput(#[from] DataError),
    #[error("unsupported hexahedron geometry: {reason}")]
    UnsupportedHexahedronShape { reason: String },
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    InvalidShape(&'static str),
    #[error("the formula is not valid: {0}")]
    Formula(#[from] crate::formula::FormulaError),
    #[error(
        "{association:?} field '{name}' has {components} component(s); this filter needs {needed}"
    )]
    WrongComponents {
        association: Association,
        name: String,
        components: usize,
        needed: String,
    },
    #[error(
        "Contour needs a scalar Point field. Convert Cell field '{name}' to Point data before contouring."
    )]
    CellContourField { name: String },
    #[error("field name must not be empty")]
    EmptyFieldName,
    #[error("missing {association:?} field '{name}'")]
    MissingField {
        association: Association,
        name: String,
    },
    #[error(
        "{association:?} field '{name}' has {components} components; operator requires a 1-component scalar field"
    )]
    NonScalarField {
        association: Association,
        name: String,
        components: usize,
    },
    #[error("parameter '{parameter}' contains a non-finite value")]
    NonFiniteParameter { parameter: &'static str },
    #[error("plane normal must be non-zero")]
    ZeroPlaneNormal,
    #[error("threshold minimum ({minimum}) exceeds maximum ({maximum})")]
    InvalidThresholdBounds { minimum: f64, maximum: f64 },
    #[error("probe point {point:?} is outside hexahedron bounds {bounds:?}")]
    PointOutsideDomain {
        point: [f64; 3],
        bounds: [[f64; 2]; 3],
    },
    #[error("{association:?} field '{name}' has a non-finite value at index {index}")]
    NonFiniteFieldValue {
        association: Association,
        name: String,
        index: usize,
    },
    #[error(
        "point field '{name}' is not linear on the hexahedron (max residual {max_residual}); exact planar contour is unsupported"
    )]
    UnsupportedNonLinearField { name: String, max_residual: f64 },
    #[error("point field '{name}' has zero gradient on the hexahedron; contour is degenerate")]
    DegenerateConstantField { name: String },
}

/// Implicit cutting plane defined by `dot(normal, x) = offset`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    pub normal: [f64; 3],
    pub offset: f64,
}

/// One outward-oriented quadrilateral face extracted from a hexahedron boundary.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceFace {
    pub point_indices: [usize; 4],
    pub vertices: [[f64; 3]; 4],
    pub outward_normal: [f64; 3],
    pub area: f64,
}

/// Boundary surface extracted from a single supported hexahedron.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceResult {
    pub source_cell_index: usize,
    pub faces: Vec<SurfaceFace>,
    pub total_area: f64,
}

/// One convex planar polygon produced by slicing a single hexahedron cell.
#[derive(Debug, Clone, PartialEq)]
pub struct SlicePolygon {
    pub cell_index: usize,
    pub points: Vec<[f64; 3]>,
    pub values: Vec<f64>,
    pub area: f64,
}

/// Planar polygon(s) and interpolated scalar values produced by slicing canonical hexahedra.
#[derive(Debug, Clone, PartialEq)]
pub struct SliceResult {
    pub plane: Plane,
    pub unit_normal: [f64; 3],
    pub field_name: String,
    pub source_association: Association,
    pub source_dtype: VtkDtype,
    pub points: Vec<[f64; 3]>,
    pub values: Vec<f64>,
    pub area: f64,
    pub polygons: Vec<SlicePolygon>,
    pub approximation: Option<Approximation>,
}

impl SliceResult {
    fn new(plane: Plane, unit_normal: [f64; 3], field: Option<&Field>) -> Self {
        Self {
            plane,
            unit_normal,
            field_name: field.map_or_else(String::new, |field| field.name.clone()),
            source_association: Association::Point,
            source_dtype: field.map_or(VtkDtype::Float64, |field| field.values.dtype()),
            points: Vec::new(),
            values: Vec::new(),
            area: 0.0,
            polygons: Vec::new(),
            approximation: None,
        }
    }

    fn add_polygon(&mut self, cell_index: usize, hits: &[Hit], area: f64) {
        let points: Vec<_> = hits.iter().map(|hit| hit.position).collect();
        let values: Vec<_> = if self.field_name.is_empty() {
            Vec::new()
        } else {
            hits.iter().map(|hit| hit.value).collect()
        };
        self.area += area;
        self.points.extend_from_slice(&points);
        self.values.extend_from_slice(&values);
        self.polygons.push(SlicePolygon {
            cell_index,
            points,
            values,
            area,
        });
    }

    /// Returns `true` when the plane does not produce a non-degenerate polygon intersection.
    pub fn is_empty(&self) -> bool {
        self.polygons.is_empty()
    }

    /// Minimum and maximum interpolated scalar values across polygon vertices.
    pub fn value_range(&self) -> Option<(f64, f64)> {
        let first = *self.values.first()?;
        let (min, max) = self
            .values
            .iter()
            .skip(1)
            .fold((first, first), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        Some((min, max))
    }

    /// Unweighted arithmetic mean of interpolated scalar values at the polygon vertices.
    pub fn vertex_mean(&self) -> Option<f64> {
        if self.values.is_empty() {
            return None;
        }
        Some(self.values.iter().sum::<f64>() / self.values.len() as f64)
    }

    /// Exact area-weighted mean scalar value over all slice polygons (exact for linear fields).
    pub fn area_weighted_mean(&self) -> Option<f64> {
        if self.values.is_empty() || self.polygons.is_empty() || self.area <= 0.0 {
            return None;
        }
        let mut integral = 0.0;
        for poly in &self.polygons {
            if poly.points.len() < 3 || poly.area <= 0.0 {
                continue;
            }
            let p0 = poly.points[0];
            let v0 = poly.values[0];
            for i in 1..(poly.points.len() - 1) {
                let tri_area = 0.5
                    * dot(
                        cross(sub(poly.points[i], p0), sub(poly.points[i + 1], p0)),
                        self.unit_normal,
                    );
                let tri_mean = (v0 + poly.values[i] + poly.values[i + 1]) / 3.0;
                integral += tri_area * tri_mean;
            }
        }
        Some(integral / self.area)
    }
}

/// One convex planar isosurface polygon extracted from a single hexahedron cell.
#[derive(Debug, Clone, PartialEq)]
pub struct ContourPolygon {
    pub cell_index: usize,
    pub points: Vec<[f64; 3]>,
    pub area: f64,
    pub gradient: [f64; 3],
    pub unit_normal: [f64; 3],
}

/// Planar isosurface polygon(s) extracted from a linear scalar point field on canonical hexahedra.
#[derive(Debug, Clone, PartialEq)]
pub struct ContourResult {
    pub field_name: String,
    pub source_association: Association,
    pub source_dtype: VtkDtype,
    pub isovalue: f64,
    pub gradient: [f64; 3],
    pub unit_normal: [f64; 3],
    pub points: Vec<[f64; 3]>,
    pub area: f64,
    pub polygons: Vec<ContourPolygon>,
    pub approximation: Option<Approximation>,
}

impl ContourResult {
    fn empty(field: &Field, isovalue: f64) -> Self {
        Self {
            field_name: field.name.clone(),
            source_association: field.association,
            source_dtype: field.values.dtype(),
            isovalue,
            gradient: [0.0; 3],
            unit_normal: [0.0; 3],
            points: Vec::new(),
            area: 0.0,
            polygons: Vec::new(),
            approximation: None,
        }
    }

    /// Returns `true` when the isovalue does not form a non-degenerate polygon inside any cell.
    pub fn is_empty(&self) -> bool {
        self.polygons.is_empty()
    }

    /// Exact area-weighted centroid across all contour polygons.
    pub fn centroid(&self) -> Option<[f64; 3]> {
        if self.polygons.is_empty() || self.area <= 0.0 {
            return None;
        }
        let mut accum = [0.0; 3];
        for poly in &self.polygons {
            if poly.points.len() < 3 || poly.area <= 0.0 {
                continue;
            }
            let p0 = poly.points[0];
            for i in 1..(poly.points.len() - 1) {
                let p1 = poly.points[i];
                let p2 = poly.points[i + 1];
                let tri_area = 0.5 * dot(cross(sub(p1, p0), sub(p2, p0)), poly.unit_normal);
                for axis in 0..3 {
                    accum[axis] += tri_area * (p0[axis] + p1[axis] + p2[axis]) / 3.0;
                }
            }
        }
        Some([
            accum[0] / self.area,
            accum[1] / self.area,
            accum[2] / self.area,
        ])
    }

    /// Returns `true` when `point` lies on and inside/on the boundary of at least one contour polygon.
    pub fn contains_point(&self, point: [f64; 3], tolerance: f64) -> bool {
        if self.polygons.is_empty()
            || !tolerance.is_finite()
            || tolerance < 0.0
            || point.iter().any(|v| !v.is_finite())
        {
            return false;
        }
        self.polygons.iter().any(|poly| {
            if poly.points.len() < 3 {
                return false;
            }
            let plane_dist = dot(sub(point, poly.points[0]), poly.unit_normal).abs();
            if plane_dist > tolerance {
                return false;
            }
            for i in 0..poly.points.len() {
                let a = poly.points[i];
                let b = poly.points[(i + 1) % poly.points.len()];
                let edge = sub(b, a);
                let edge_len = norm(edge);
                let signed = dot(cross(edge, sub(point, a)), poly.unit_normal);
                if signed < -tolerance * edge_len.max(1.0) {
                    return false;
                }
            }
            true
        })
    }
}

/// Cells selected by an inclusive scalar cell-field threshold.
#[derive(Debug, Clone, PartialEq)]
pub struct CellThreshold {
    pub field_name: String,
    pub association: Association,
    pub source_dtype: VtkDtype,
    pub minimum: f64,
    pub maximum: f64,
    pub selected_cell_indices: Vec<usize>,
    pub selected_values: Vec<f64>,
    pub skipped_non_finite: usize,
}

impl CellThreshold {
    pub fn len(&self) -> usize {
        self.selected_cell_indices.len()
    }

    pub fn is_empty(&self) -> bool {
        self.selected_cell_indices.is_empty()
    }
}

/// Single field sample produced by probing a canonical hexahedron at a point.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbedField {
    pub name: String,
    pub source_association: Association,
    pub source_dtype: VtkDtype,
    pub components: usize,
    /// `true` for trilinearly interpolated point data; `false` for constant cell data.
    pub interpolated_from_points: bool,
    pub values: Vec<f64>,
}

/// Complete field probe result at one interior or boundary point of a canonical hexahedron.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeResult {
    pub point: [f64; 3],
    pub parametric_coords: [f64; 3],
    pub cell_index: usize,
    pub fields: Vec<ProbedField>,
}

impl ProbeResult {
    /// Looks up a probed field by its original association and name.
    pub fn field(&self, association: Association, name: &str) -> Option<&ProbedField> {
        self.fields
            .iter()
            .find(|f| f.source_association == association && f.name == name)
    }

    /// Convenience accessor for a 1-component trilinearly interpolated point scalar field.
    pub fn interpolated_point_scalar(&self, name: &str) -> Option<f64> {
        let field = self.field(Association::Point, name)?;
        if field.components == 1 && field.interpolated_from_points {
            field.values.first().copied()
        } else {
            None
        }
    }

    /// Convenience accessor for a 1-component cell scalar field.
    pub fn cell_scalar(&self, name: &str) -> Option<f64> {
        let field = self.field(Association::Cell, name)?;
        if field.components == 1 && !field.interpolated_from_points {
            field.values.first().copied()
        } else {
            None
        }
    }
}

/// Single-field trilinear probe result for a named scalar point field.
#[derive(Debug, Clone, PartialEq)]
pub struct ScalarPointProbe {
    pub field_name: String,
    pub source_association: Association,
    pub source_dtype: VtkDtype,
    pub point: [f64; 3],
    pub parametric_coords: [f64; 3],
    pub interpolated_value: f64,
}

/// (1) Extracts outward-oriented exterior boundary faces of one or more canonical axis-aligned
/// `VTK_HEXAHEDRON` cells, cancelling interior faces shared by two adjacent cells.
pub fn extract_hex_surface(dataset: &Dataset) -> Result<SurfaceResult, OperatorError> {
    let hexes = CanonicalHex::all_from_dataset(dataset)?;
    let mut face_counts: BTreeMap<[usize; 4], usize> = BTreeMap::new();
    let mut candidates: Vec<([usize; 4], SurfaceFace)> = Vec::with_capacity(hexes.len() * 6);

    for hex in &hexes {
        let hex_center = hex.center();
        for local_face in HEX_OUTWARD_FACES {
            let point_indices = [
                hex.point_indices[local_face[0]],
                hex.point_indices[local_face[1]],
                hex.point_indices[local_face[2]],
                hex.point_indices[local_face[3]],
            ];
            let vertices = [
                hex.vertices[local_face[0]],
                hex.vertices[local_face[1]],
                hex.vertices[local_face[2]],
                hex.vertices[local_face[3]],
            ];
            let c1 = cross(sub(vertices[1], vertices[0]), sub(vertices[2], vertices[0]));
            let c2 = cross(sub(vertices[2], vertices[0]), sub(vertices[3], vertices[0]));
            let area_vec = add(c1, c2);
            let double_area = norm(area_vec);
            if double_area <= GEOMETRY_TOL {
                return Err(OperatorError::UnsupportedHexahedronShape {
                    reason: "hexahedron has a degenerate zero-area boundary face".to_string(),
                });
            }
            let outward_normal = scale(area_vec, 1.0 / double_area);
            let face_center = [
                (vertices[0][0] + vertices[1][0] + vertices[2][0] + vertices[3][0]) * 0.25,
                (vertices[0][1] + vertices[1][1] + vertices[2][1] + vertices[3][1]) * 0.25,
                (vertices[0][2] + vertices[1][2] + vertices[2][2] + vertices[3][2]) * 0.25,
            ];
            if dot(outward_normal, sub(face_center, hex_center)) <= 0.0 {
                return Err(OperatorError::UnsupportedHexahedronShape {
                    reason: "hexahedron face winding is inverted".to_string(),
                });
            }
            let area = 0.5 * double_area;
            let mut key = point_indices;
            key.sort_unstable();
            let count = face_counts.entry(key).or_insert(0);
            *count += 1;
            if *count > 2 {
                return Err(OperatorError::UnsupportedHexahedronShape {
                    reason: "non-manifold face shared by more than two hexahedra".to_string(),
                });
            }
            candidates.push((
                key,
                SurfaceFace {
                    point_indices,
                    vertices,
                    outward_normal,
                    area,
                },
            ));
        }
    }

    let mut faces = Vec::new();
    let mut total_area = 0.0;
    for (key, face) in candidates {
        if face_counts.get(&key) == Some(&1) {
            total_area += face.area;
            faces.push(face);
        }
    }

    Ok(SurfaceResult {
        source_cell_index: 0,
        faces,
        total_area,
    })
}

/// (2) Intersects one or more canonical axis-aligned `VTK_HEXAHEDRON` cells with a plane and
/// linearly interpolates a named scalar point field onto the resulting convex polygon vertices.
/// Coplanar faces shared on internal cell seams are deduplicated deterministically so seam slices
/// are never double-counted.
pub fn slice_hex(
    dataset: &Dataset,
    plane: Plane,
    scalar_point_field: &str,
) -> Result<SliceResult, OperatorError> {
    let mut mesh = DerivedMesh::default();
    let field = slice_scalar_field(dataset, scalar_point_field)?;
    match slice_hex_into(dataset, plane, field, &mut mesh)? {
        HexSlice::Sliced(result) => Ok(result),
        HexSlice::NeedsGeneralCells => slice_cells(dataset, plane, scalar_point_field),
    }
}

enum HexSlice {
    Sliced(SliceResult),
    NeedsGeneralCells,
}

fn slice_hex_into(
    dataset: &Dataset,
    plane: Plane,
    field: Option<&Field>,
    mesh: &mut DerivedMesh,
) -> Result<HexSlice, OperatorError> {
    let tolerance = match Tolerance::for_boxes(dataset) {
        Err(
            OperatorError::UnsupportedCellType { .. }
            | OperatorError::UnsupportedHexahedronShape { .. },
        ) => return Ok(HexSlice::NeedsGeneralCells),
        tolerance => tolerance?,
    };
    let (unit_normal, normal_len) = validate_plane(plane)?;
    let mut result = SliceResult::new(plane, unit_normal, field);
    let mut seen_coplanar_faces: HashSet<[usize; 4]> = HashSet::new();

    for hex in CanonicalHex::each(dataset)? {
        let hex = &hex?;
        let vertex_values = field
            .map(|field| extract_hex_scalar_values(field, hex))
            .transpose()?;
        let signed_distances: [f64; 8] = std::array::from_fn(|i| {
            (dot(plane.normal, hex.vertices[i]) - plane.offset) / normal_len
        });

        if let Some(face_key) = coplanar_face_key(hex, &signed_distances, tolerance.length)
            && !seen_coplanar_faces.insert(face_key)
        {
            continue;
        }

        let (hits, area) = intersect_cell_with_signed_level(
            &hex.vertices,
            &signed_distances,
            hex_edges(),
            vertex_values.as_ref().map(|values| values.as_slice()),
            unit_normal,
            tolerance,
        );
        if area > 0.0 && hits.len() >= 3 {
            add_section(
                mesh,
                &hits,
                &hex.point_indices.map(|id| id as u64),
                hex.cell_index,
            );
            result.add_polygon(hex.cell_index, &hits, area);
        }
    }

    Ok(HexSlice::Sliced(result))
}

/// (3) Extracts exact planar scalar contour polygons across one or more canonical axis-aligned
/// `VTK_HEXAHEDRON` cells for a verified-linear named scalar point field at one finite isovalue.
/// Coplanar faces shared on internal cell seams are emitted at most once.
pub fn contour_hex(
    dataset: &Dataset,
    scalar_point_field: &str,
    isovalue: f64,
) -> Result<ContourResult, OperatorError> {
    let mut mesh = DerivedMesh::default();
    contour_hex_into(dataset, scalar_point_field, isovalue, &mut mesh)
}

fn contour_hex_into(
    dataset: &Dataset,
    scalar_point_field: &str,
    isovalue: f64,
    mesh: &mut DerivedMesh,
) -> Result<ContourResult, OperatorError> {
    if !isovalue.is_finite() {
        return Err(OperatorError::NonFiniteParameter {
            parameter: "isovalue",
        });
    }
    let tolerance = Tolerance::for_boxes(dataset)?;
    let field = contour_scalar_field(dataset, scalar_point_field)?;

    let mut polygons = Vec::new();
    let mut all_points = Vec::new();
    let mut total_area = 0.0;
    let mut first_gradient: Option<([f64; 3], [f64; 3])> = None;
    let mut any_non_zero_gradient = false;
    let mut seen_coplanar_faces: HashSet<[usize; 4]> = HashSet::new();

    for hex in CanonicalHex::each(dataset)? {
        let hex = &hex?;
        let vertex_values = extract_hex_scalar_values(field, hex)?;
        let [dx, dy, dz] = hex.extents();
        let s0 = vertex_values[0];
        let gradient = [
            (vertex_values[1] - s0) / dx,
            (vertex_values[3] - s0) / dy,
            (vertex_values[4] - s0) / dz,
        ];
        let field_scale = vertex_values
            .iter()
            .fold(1.0_f64, |acc, &v| acc.max(v.abs()));
        let mut max_residual = 0.0_f64;
        for (vertex, &value) in hex.vertices.iter().zip(vertex_values.iter()) {
            let predicted = s0 + dot(gradient, sub(*vertex, hex.origin()));
            let residual = (value - predicted).abs();
            max_residual = max_residual.max(residual);
        }
        if max_residual > LINEARITY_TOL * field_scale {
            return Err(OperatorError::UnsupportedNonLinearField {
                name: field.name.clone(),
                max_residual,
            });
        }

        let grad_len = norm(gradient);
        if grad_len <= GEOMETRY_TOL {
            if (s0 - isovalue).abs() <= GEOMETRY_TOL * field_scale {
                return Err(OperatorError::DegenerateConstantField {
                    name: field.name.clone(),
                });
            }
            continue;
        }
        any_non_zero_gradient = true;
        let unit_normal = scale(gradient, 1.0 / grad_len);
        if first_gradient.is_none() {
            first_gradient = Some((gradient, unit_normal));
        }
        let signed_distances: [f64; 8] =
            std::array::from_fn(|i| (vertex_values[i] - isovalue) / grad_len);

        if let Some(face_key) = coplanar_face_key(hex, &signed_distances, tolerance.length)
            && !seen_coplanar_faces.insert(face_key)
        {
            continue;
        }

        let (hits, area) = intersect_cell_with_signed_level(
            &hex.vertices,
            &signed_distances,
            hex_edges(),
            None,
            unit_normal,
            tolerance,
        );
        if area > 0.0 && hits.len() >= 3 {
            add_section(
                mesh,
                &hits,
                &hex.point_indices.map(|id| id as u64),
                hex.cell_index,
            );
            let points: Vec<_> = hits.iter().map(|hit| hit.position).collect();
            if polygons.is_empty() {
                first_gradient = Some((gradient, unit_normal));
            }
            total_area += area;
            all_points.extend_from_slice(&points);
            polygons.push(ContourPolygon {
                cell_index: hex.cell_index,
                points,
                area,
                gradient,
                unit_normal,
            });
        }
    }

    if !any_non_zero_gradient {
        return Err(OperatorError::DegenerateConstantField {
            name: field.name.clone(),
        });
    }

    let (gradient, unit_normal) = first_gradient.unwrap_or(([0.0; 3], [0.0; 3]));
    Ok(ContourResult {
        field_name: field.name.clone(),
        source_association: field.association,
        source_dtype: field.values.dtype(),
        isovalue,
        gradient,
        unit_normal,
        points: all_points,
        area: total_area,
        polygons,
        approximation: None,
    })
}

pub fn contour(
    dataset: &Dataset,
    scalar_point_field: &str,
    isovalue: f64,
) -> Result<ContourResult, OperatorError> {
    match contour_hex(dataset, scalar_point_field, isovalue) {
        Err(
            OperatorError::UnsupportedCellType { .. }
            | OperatorError::UnsupportedHexahedronShape { .. }
            | OperatorError::UnsupportedNonLinearField { .. }
            | OperatorError::DegenerateConstantField { .. },
        ) => contour_cells(dataset, scalar_point_field, isovalue),
        result => result,
    }
}

/// (4) Selects cells whose named scalar `Cell` field value lies within `[minimum, maximum]`
/// (inclusive). Non-finite cell values are excluded and counted in `skipped_non_finite`.
pub fn threshold_cells(
    dataset: &Dataset,
    scalar_cell_field: &str,
    minimum: f64,
    maximum: f64,
) -> Result<CellThreshold, OperatorError> {
    if scalar_cell_field.trim().is_empty() {
        return Err(OperatorError::EmptyFieldName);
    }
    if !minimum.is_finite() {
        return Err(OperatorError::NonFiniteParameter {
            parameter: "minimum",
        });
    }
    if !maximum.is_finite() {
        return Err(OperatorError::NonFiniteParameter {
            parameter: "maximum",
        });
    }
    if minimum > maximum {
        return Err(OperatorError::InvalidThresholdBounds { minimum, maximum });
    }

    let field = dataset
        .field(Association::Cell, scalar_cell_field)
        .ok_or_else(|| OperatorError::MissingField {
            association: Association::Cell,
            name: scalar_cell_field.to_string(),
        })?;
    if field.components != 1 {
        return Err(OperatorError::NonScalarField {
            association: Association::Cell,
            name: field.name.clone(),
            components: field.components,
        });
    }

    let cell_count = dataset.cells.types.len();
    let mut selected_cell_indices = Vec::new();
    let mut selected_values = Vec::new();
    let mut skipped_non_finite = 0_usize;

    for cell_index in 0..cell_count {
        let value = field.values.value_f64(cell_index).ok_or_else(|| {
            OperatorError::NonFiniteFieldValue {
                association: Association::Cell,
                name: field.name.clone(),
                index: cell_index,
            }
        })?;
        if !value.is_finite() {
            skipped_non_finite += 1;
            continue;
        }
        if value >= minimum && value <= maximum {
            selected_cell_indices.push(cell_index);
            selected_values.push(value);
        }
    }

    Ok(CellThreshold {
        field_name: field.name.clone(),
        association: Association::Cell,
        source_dtype: field.values.dtype(),
        minimum,
        maximum,
        selected_cell_indices,
        selected_values,
        skipped_non_finite,
    })
}

pub fn threshold_with_dataset(
    dataset: &Dataset,
    scalar_cell_field: &str,
    minimum: f64,
    maximum: f64,
) -> Result<(CellThreshold, Dataset), OperatorError> {
    let selected = threshold_cells(dataset, scalar_cell_field, minimum, maximum)?;
    let cells = derived::extract_cells(dataset, &selected.selected_cell_indices)?;
    Ok((selected, cells))
}

/// (5) Probes all point and cell fields at a point inside (or on the boundary of) one or more
/// canonical `VTK_HEXAHEDRON` cells, using deterministic lowest-cell-index ownership on shared
/// boundaries, exact trilinear interpolation for `Point` fields, and preserving field associations.
/// Fields containing non-finite samples at the owning cell are omitted.
pub fn probe_hex(dataset: &Dataset, point: [f64; 3]) -> Result<ProbeResult, OperatorError> {
    let (hex, parametric_coords) = locate_hex(dataset, point)?;
    let weights = trilinear_weights(parametric_coords);

    let mut fields = Vec::with_capacity(dataset.fields.len());
    'fields: for field in dataset.fields.iter() {
        match field.association {
            Association::Point => {
                let values = match interpolate_point_field(field, &hex.point_indices, &weights) {
                    Ok(values) => values,
                    Err(OperatorError::NonFiniteFieldValue { .. }) => continue,
                    Err(error) => return Err(error),
                };
                fields.push(ProbedField {
                    name: field.name.clone(),
                    source_association: Association::Point,
                    source_dtype: field.values.dtype(),
                    components: field.components,
                    interpolated_from_points: true,
                    values,
                });
            }
            Association::Cell => {
                let base = hex.cell_index * field.components;
                let mut values = Vec::with_capacity(field.components);
                for comp in 0..field.components {
                    let Some(value) = field
                        .values
                        .value_f64(base + comp)
                        .filter(|value| value.is_finite())
                    else {
                        continue 'fields;
                    };
                    values.push(value);
                }
                fields.push(ProbedField {
                    name: field.name.clone(),
                    source_association: Association::Cell,
                    source_dtype: field.values.dtype(),
                    components: field.components,
                    interpolated_from_points: false,
                    values,
                });
            }
        }
    }

    Ok(ProbeResult {
        point,
        parametric_coords,
        cell_index: hex.cell_index,
        fields,
    })
}

/// Convenience trilinear probe for a single named scalar `Point` field inside one or more
/// canonical `VTK_HEXAHEDRON` cells.
pub fn probe_point_scalar(
    dataset: &Dataset,
    scalar_point_field: &str,
    point: [f64; 3],
) -> Result<ScalarPointProbe, OperatorError> {
    let field = lookup_scalar_point_field(dataset, scalar_point_field)?;
    let (parametric_coords, interpolated_value) = match locate_hex(dataset, point) {
        Err(
            OperatorError::UnsupportedCellType { .. }
            | OperatorError::UnsupportedHexahedronShape { .. },
        ) => cell_probe::interpolate_scalar(dataset, scalar_point_field, point)?,
        located => {
            let (hex, parametric_coords) = located?;
            let vertex_values = extract_hex_scalar_values(field, &hex)?;
            let weights = trilinear_weights(parametric_coords);
            let value = vertex_values.iter().zip(weights).map(|(v, w)| v * w).sum();
            (parametric_coords, value)
        }
    };

    Ok(ScalarPointProbe {
        field_name: field.name.clone(),
        source_association: Association::Point,
        source_dtype: field.values.dtype(),
        point,
        parametric_coords,
        interpolated_value,
    })
}

/// Validated canonical axis-aligned `VTK_HEXAHEDRON` cell.
struct CanonicalHex {
    cell_index: usize,
    point_indices: [usize; 8],
    vertices: [[f64; 3]; 8],
    bounds: [[f64; 2]; 3],
}

impl CanonicalHex {
    fn all_from_dataset(dataset: &Dataset) -> Result<Vec<Self>, OperatorError> {
        Self::each(dataset)?.collect()
    }

    fn each(
        dataset: &Dataset,
    ) -> Result<impl Iterator<Item = Result<Self, OperatorError>>, OperatorError> {
        let cell_count = dataset.cells.types.len();
        if cell_count == 0 {
            return Err(OperatorError::UnsupportedCellCount {
                actual: 0,
                expected: 1,
            });
        }
        Ok((0..cell_count).map(|cell_index| Self::from_cell(dataset, cell_index)))
    }

    fn from_cell(dataset: &Dataset, cell_index: usize) -> Result<Self, OperatorError> {
        let start = cell_index
            .checked_sub(1)
            .map_or(0, |before| dataset.cells.offsets[before] as usize);
        let cell_type = dataset.cells.types[cell_index];
        if cell_type != VTK_HEXAHEDRON {
            return Err(OperatorError::UnsupportedCellType {
                cell_index,
                cell_type,
            });
        }
        let end = usize::try_from(dataset.cells.offsets[cell_index]).map_err(|_| {
            OperatorError::UnsupportedHexahedronShape {
                reason: format!("cell {cell_index} offset exceeds platform usize"),
            }
        })?;
        if end < start || end - start != 8 || end > dataset.cells.connectivity.len() {
            return Err(OperatorError::UnsupportedHexahedronShape {
                reason: format!(
                    "VTK_HEXAHEDRON cell {cell_index} must have exactly 8 connectivity indices"
                ),
            });
        }

        let mut point_indices = [0_usize; 8];
        let mut vertices = [[0.0_f64; 3]; 8];
        for i in 0..8 {
            let raw_idx = dataset.cells.connectivity[start + i];
            let idx = usize::try_from(raw_idx).map_err(|_| {
                OperatorError::UnsupportedHexahedronShape {
                    reason: format!("connectivity index {raw_idx} exceeds platform usize"),
                }
            })?;
            let point = *dataset.points.get(idx).ok_or_else(|| {
                OperatorError::UnsupportedHexahedronShape {
                    reason: format!("connectivity index {idx} is out of bounds"),
                }
            })?;
            if point.iter().any(|v| !v.is_finite()) {
                return Err(OperatorError::UnsupportedHexahedronShape {
                    reason: format!("vertex {i} of cell {cell_index} has non-finite coordinates"),
                });
            }
            point_indices[i] = idx;
            vertices[i] = point;
        }

        let [x0, y0, z0] = vertices[0];
        let [x1, y1, z1] = vertices[6];
        let dx = x1 - x0;
        let dy = y1 - y0;
        let dz = z1 - z0;
        if dx <= GEOMETRY_TOL || dy <= GEOMETRY_TOL || dz <= GEOMETRY_TOL {
            return Err(OperatorError::UnsupportedHexahedronShape {
                reason: format!(
                    "expected positive axis-aligned extents from vertex 0 to vertex 6 on cell {cell_index}, got ({dx}, {dy}, {dz})"
                ),
            });
        }

        let expected = [
            [x0, y0, z0],
            [x1, y0, z0],
            [x1, y1, z0],
            [x0, y1, z0],
            [x0, y0, z1],
            [x1, y0, z1],
            [x1, y1, z1],
            [x0, y1, z1],
        ];
        let scale = dx.max(dy).max(dz).max(1.0);
        for i in 0..8 {
            for axis in 0..3 {
                if (vertices[i][axis] - expected[i][axis]).abs() > GEOMETRY_TOL * scale {
                    return Err(OperatorError::UnsupportedHexahedronShape {
                        reason: format!(
                            "vertex {i} {:?} of cell {cell_index} deviates from canonical axis-aligned VTK_HEXAHEDRON corner {:?}",
                            vertices[i], expected[i]
                        ),
                    });
                }
            }
        }

        Ok(Self {
            cell_index,
            point_indices,
            vertices,
            bounds: [[x0, x1], [y0, y1], [z0, z1]],
        })
    }

    fn origin(&self) -> [f64; 3] {
        [self.bounds[0][0], self.bounds[1][0], self.bounds[2][0]]
    }

    fn extents(&self) -> [f64; 3] {
        [
            self.bounds[0][1] - self.bounds[0][0],
            self.bounds[1][1] - self.bounds[1][0],
            self.bounds[2][1] - self.bounds[2][0],
        ]
    }

    fn center(&self) -> [f64; 3] {
        [
            0.5 * (self.bounds[0][0] + self.bounds[0][1]),
            0.5 * (self.bounds[1][0] + self.bounds[1][1]),
            0.5 * (self.bounds[2][0] + self.bounds[2][1]),
        ]
    }

    fn parametric_coords(&self, point: [f64; 3]) -> Result<[f64; 3], OperatorError> {
        if point.iter().any(|v| !v.is_finite()) {
            return Err(OperatorError::NonFiniteParameter { parameter: "point" });
        }
        let extents = self.extents();
        let mut uvw = [0.0; 3];
        for axis in 0..3 {
            let coord = (point[axis] - self.bounds[axis][0]) / extents[axis];
            if !(-BOUNDARY_TOL..=1.0 + BOUNDARY_TOL).contains(&coord) {
                return Err(OperatorError::PointOutsideDomain {
                    point,
                    bounds: self.bounds,
                });
            }
            uvw[axis] = coord.clamp(0.0, 1.0);
        }
        Ok(uvw)
    }
}

fn validate_plane(plane: Plane) -> Result<([f64; 3], f64), OperatorError> {
    if plane.normal.iter().any(|v| !v.is_finite()) {
        return Err(OperatorError::NonFiniteParameter {
            parameter: "plane.normal",
        });
    }
    if !plane.offset.is_finite() {
        return Err(OperatorError::NonFiniteParameter {
            parameter: "plane.offset",
        });
    }
    let length = norm(plane.normal);
    if length <= GEOMETRY_TOL {
        return Err(OperatorError::ZeroPlaneNormal);
    }
    Ok((scale(plane.normal, 1.0 / length), length))
}

fn locate_hex(
    dataset: &Dataset,
    point: [f64; 3],
) -> Result<(CanonicalHex, [f64; 3]), OperatorError> {
    let is_finite = point.iter().all(|v| v.is_finite());
    let mut located = None;
    let mut bounds = [[f64::INFINITY, f64::NEG_INFINITY]; 3];
    for hex in CanonicalHex::each(dataset)? {
        let hex = hex?;
        for (all, own) in bounds.iter_mut().zip(hex.bounds) {
            *all = [all[0].min(own[0]), all[1].max(own[1])];
        }
        if located.is_none()
            && is_finite
            && let Ok(uvw) = hex.parametric_coords(point)
        {
            located = Some((hex, uvw));
        }
    }
    if !is_finite {
        return Err(OperatorError::NonFiniteParameter { parameter: "point" });
    }
    located.ok_or(OperatorError::PointOutsideDomain { point, bounds })
}

fn coplanar_face_key(
    hex: &CanonicalHex,
    signed_distances: &[f64; 8],
    tolerance: f64,
) -> Option<[usize; 4]> {
    for local_face in HEX_OUTWARD_FACES {
        if local_face
            .iter()
            .all(|&v| signed_distances[v].abs() <= tolerance)
        {
            let mut key = [
                hex.point_indices[local_face[0]],
                hex.point_indices[local_face[1]],
                hex.point_indices[local_face[2]],
                hex.point_indices[local_face[3]],
            ];
            key.sort_unstable();
            return Some(key);
        }
    }
    None
}

fn slice_scalar_field<'a>(
    dataset: &'a Dataset,
    name: &str,
) -> Result<Option<&'a Field>, OperatorError> {
    if name.trim().is_empty() {
        Ok(None)
    } else {
        lookup_scalar_point_field(dataset, name).map(Some)
    }
}

fn contour_scalar_field<'a>(dataset: &'a Dataset, name: &str) -> Result<&'a Field, OperatorError> {
    match lookup_scalar_point_field(dataset, name) {
        Err(OperatorError::MissingField { .. })
            if dataset.field(Association::Cell, name).is_some() =>
        {
            Err(OperatorError::CellContourField {
                name: name.to_owned(),
            })
        }
        result => result,
    }
}

fn lookup_scalar_point_field<'a>(
    dataset: &'a Dataset,
    field_name: &str,
) -> Result<&'a Field, OperatorError> {
    if field_name.trim().is_empty() {
        return Err(OperatorError::EmptyFieldName);
    }
    let field = dataset
        .field(Association::Point, field_name)
        .ok_or_else(|| OperatorError::MissingField {
            association: Association::Point,
            name: field_name.to_string(),
        })?;
    if field.components != 1 {
        return Err(OperatorError::NonScalarField {
            association: Association::Point,
            name: field.name.clone(),
            components: field.components,
        });
    }
    Ok(field)
}

fn finite_value(field: &Field, index: u64) -> Result<f64, OperatorError> {
    field
        .values
        .value_f64(index as usize)
        .filter(|value| value.is_finite())
        .ok_or_else(|| OperatorError::NonFiniteFieldValue {
            association: field.association,
            name: field.name.clone(),
            index: index as usize,
        })
}

fn extract_hex_scalar_values(field: &Field, hex: &CanonicalHex) -> Result<[f64; 8], OperatorError> {
    let mut values = [0.0_f64; 8];
    for (local, &pt_idx) in hex.point_indices.iter().enumerate() {
        let value = field
            .values
            .value_f64(pt_idx)
            .filter(|v| v.is_finite())
            .ok_or_else(|| OperatorError::NonFiniteFieldValue {
                association: Association::Point,
                name: field.name.clone(),
                index: pt_idx,
            })?;
        values[local] = value;
    }
    Ok(values)
}

fn interpolate_point_field(
    field: &Field,
    point_indices: &[usize; 8],
    weights: &[f64; 8],
) -> Result<Vec<f64>, OperatorError> {
    let mut result = vec![0.0_f64; field.components];
    for (local, &pt_idx) in point_indices.iter().enumerate() {
        let base = pt_idx * field.components;
        let w = weights[local];
        for (comp, slot) in result.iter_mut().enumerate() {
            let idx = base + comp;
            let value = field
                .values
                .value_f64(idx)
                .filter(|v| v.is_finite())
                .ok_or_else(|| OperatorError::NonFiniteFieldValue {
                    association: Association::Point,
                    name: field.name.clone(),
                    index: idx,
                })?;
            *slot += value * w;
        }
    }
    Ok(result)
}

fn trilinear_weights([u, v, w]: [f64; 3]) -> [f64; 8] {
    let u0 = 1.0 - u;
    let v0 = 1.0 - v;
    let w0 = 1.0 - w;
    [
        u0 * v0 * w0, // 0: (0,0,0)
        u * v0 * w0,  // 1: (1,0,0)
        u * v * w0,   // 2: (1,1,0)
        u0 * v * w0,  // 3: (0,1,0)
        u0 * v0 * w,  // 4: (0,0,1)
        u * v0 * w,   // 5: (1,0,1)
        u * v * w,    // 6: (1,1,1)
        u0 * v * w,   // 7: (0,1,1)
    ]
}

#[derive(Clone, Copy)]
struct Tolerance {
    length: f64,
    area: f64,
}

impl Tolerance {
    const CANONICAL: Self = Self {
        length: GEOMETRY_TOL,
        area: GEOMETRY_TOL,
    };

    fn for_boxes(dataset: &Dataset) -> Result<Self, OperatorError> {
        let mut smallest = 1.0_f64;
        for hex in CanonicalHex::each(dataset)? {
            smallest = hex?.extents().into_iter().fold(smallest, f64::min);
        }
        Ok(Self {
            length: Self::CANONICAL.length * smallest,
            area: Self::CANONICAL.area * smallest * smallest,
        })
    }
}

struct Hit {
    position: [f64; 3],
    value: f64,
    ends: [usize; 2],
    share: f64,
}

fn hex_edges() -> &'static [Edge] {
    element(VTK_HEXAHEDRON).map_or(&[], |hexahedron| hexahedron.edges)
}

fn intersect_cell_with_signed_level(
    vertices: &[[f64; 3]],
    signed_distances: &[f64],
    edges: &[Edge],
    vertex_scalars: Option<&[f64]>,
    unit_normal: [f64; 3],
    tolerance: Tolerance,
) -> (Vec<Hit>, f64) {
    let mut hits: Vec<Hit> = Vec::new();
    let push_unique = |hits: &mut Vec<Hit>, hit: Hit| {
        if !hits
            .iter()
            .any(|existing| norm(sub(existing.position, hit.position)) <= tolerance.length)
        {
            hits.push(hit);
        }
    };

    for i in 0..vertices.len() {
        if signed_distances[i].abs() <= tolerance.length {
            let val = vertex_scalars.map_or(0.0, |s| s[i]);
            push_unique(
                &mut hits,
                Hit {
                    position: vertices[i],
                    value: val,
                    ends: [i, i],
                    share: 0.0,
                },
            );
        }
    }

    for &Edge { ends: [a, b], .. } in edges {
        let da = signed_distances[a];
        let db = signed_distances[b];
        let crosses = (da > tolerance.length && db < -tolerance.length)
            || (da < -tolerance.length && db > tolerance.length);
        if crosses {
            let t = da / (da - db);
            let pt = lerp3(vertices[a], vertices[b], t);
            let val = vertex_scalars.map_or(0.0, |s| s[a] + t * (s[b] - s[a]));
            push_unique(
                &mut hits,
                Hit {
                    position: pt,
                    value: val,
                    ends: [a, b],
                    share: t,
                },
            );
        }
    }

    if hits.len() < 3 {
        return (Vec::new(), 0.0);
    }

    let n = hits.len() as f64;
    let centroid = hits.iter().fold([0.0; 3], |acc, hit| {
        let p = hit.position;
        [acc[0] + p[0] / n, acc[1] + p[1] / n, acc[2] + p[2] / n]
    });

    let mut basis_u = None;
    for hit in &hits {
        let dir = sub(hit.position, centroid);
        let len = norm(dir);
        if len > tolerance.length {
            basis_u = Some(scale(dir, 1.0 / len));
            break;
        }
    }
    let Some(e1) = basis_u else {
        return (Vec::new(), 0.0);
    };
    let e2 = cross(unit_normal, e1);

    hits.sort_by(|a, b| {
        let ra = sub(a.position, centroid);
        let rb = sub(b.position, centroid);
        let angle_a = dot(ra, e2).atan2(dot(ra, e1));
        let angle_b = dot(rb, e2).atan2(dot(rb, e1));
        angle_a.total_cmp(&angle_b)
    });

    let p0 = hits[0].position;
    let mut area = 0.0;
    for i in 1..(hits.len() - 1) {
        area += 0.5
            * dot(
                cross(sub(hits[i].position, p0), sub(hits[i + 1].position, p0)),
                unit_normal,
            );
    }
    if area <= tolerance.area {
        return (Vec::new(), 0.0);
    }

    (hits, area)
}

fn add_section(mesh: &mut DerivedMesh, hits: &[Hit], corners: &[u64], cell: usize) {
    mesh.polygon(
        hits.iter()
            .map(|hit| Blend::between(corners[hit.ends[0]], corners[hit.ends[1]], hit.share)),
        cell,
    );
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: [f64; 3], factor: f64) -> [f64; 3] {
    [a[0] * factor, a[1] * factor, a[2] * factor]
}

fn lerp3(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [
        a[0] + t * (b[0] - a[0]),
        a[1] + t * (b[1] - a[1]),
        a[2] + t * (b[2] - a[2]),
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CellBlock, NumericBuffer, vtk_xml::parse_vtu_ascii};

    const F_CUBE: &str = include_str!("../../../fixtures/phase-02/f-cube.vtu");

    fn f_cube() -> Dataset {
        parse_vtu_ascii(F_CUBE, 1).expect("F-CUBE fixture should parse")
    }

    #[test]
    fn f_cube_surface_has_six_outward_unit_faces() {
        let data = f_cube();
        let surface = extract_hex_surface(&data).unwrap();
        assert_eq!(surface.source_cell_index, 0);
        assert_eq!(surface.faces.len(), 6);
        assert!((surface.total_area - 6.0).abs() <= 1e-12);

        let expected_normals = [
            [0.0, 0.0, -1.0],
            [0.0, 0.0, 1.0],
            [0.0, -1.0, 0.0],
            [0.0, 1.0, 0.0],
            [-1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
        ];
        for (face, expected) in surface.faces.iter().zip(expected_normals) {
            assert!((face.area - 1.0).abs() <= 1e-12);
            assert!((norm(face.outward_normal) - 1.0).abs() <= 1e-12);
            for (actual, exp) in face.outward_normal.into_iter().zip(expected) {
                assert!((actual - exp).abs() <= 1e-12);
            }
        }
    }

    #[test]
    fn f_cube_z_half_slice_matches_area_and_pressure_statistics() {
        let data = f_cube();
        let slice = slice_hex(
            &data,
            Plane {
                normal: [0.0, 0.0, 1.0],
                offset: 0.5,
            },
            "pressure",
        )
        .unwrap();

        assert_eq!(slice.source_association, Association::Point);
        assert_eq!(slice.source_dtype, VtkDtype::Float64);
        assert_eq!(slice.points.len(), 4);
        assert_eq!(slice.values.len(), 4);
        assert!((slice.area - 1.0).abs() <= 1e-12);
        for p in &slice.points {
            assert!((p[2] - 0.5).abs() <= 1e-12);
        }

        let (min_p, max_p) = slice.value_range().unwrap();
        assert!((min_p - 120.0).abs() <= 1e-12);
        assert!((max_p - 150.0).abs() <= 1e-12);
        assert!((slice.vertex_mean().unwrap() - 135.0).abs() <= 1e-12);
        assert!((slice.area_weighted_mean().unwrap() - 135.0).abs() <= 1e-12);

        let outside = slice_hex(
            &data,
            Plane {
                normal: [0.0, 0.0, 1.0],
                offset: 1.5,
            },
            "pressure",
        )
        .unwrap();
        assert!(outside.is_empty());
        assert_eq!(outside.area, 0.0);
    }

    #[test]
    fn f_cube_contour_p135_passes_through_cube_center() {
        let data = f_cube();
        let contour = contour_hex(&data, "pressure", 135.0).unwrap();

        assert_eq!(contour.source_association, Association::Point);
        assert_eq!(contour.source_dtype, VtkDtype::Float64);
        assert_eq!(contour.points.len(), 4);
        assert!((contour.gradient[0] - 10.0).abs() <= 1e-12);
        assert!((contour.gradient[1] - 20.0).abs() <= 1e-12);
        assert!((contour.gradient[2] - 40.0).abs() <= 1e-12);
        assert!((contour.area - 21.0_f64.sqrt() / 4.0).abs() <= 1e-12);

        for &[x, y, z] in &contour.points {
            let p = 100.0 + 10.0 * x + 20.0 * y + 40.0 * z;
            assert!((p - 135.0).abs() <= 1e-12);
        }

        let center = [0.5, 0.5, 0.5];
        assert!(contour.contains_point(center, 1e-12));
        let centroid = contour.centroid().unwrap();
        for axis in 0..3 {
            assert!((centroid[axis] - center[axis]).abs() <= 1e-12);
        }

        let empty = contour_hex(&data, "pressure", 200.0).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.area, 0.0);
    }

    #[test]
    fn f_cube_cell_threshold_applies_inclusive_bounds() {
        let data = f_cube();

        let exact = threshold_cells(&data, "pressure", 135.0, 135.0).unwrap();
        assert_eq!(exact.association, Association::Cell);
        assert_eq!(exact.source_dtype, VtkDtype::Float64);
        assert_eq!(exact.selected_cell_indices, vec![0]);
        assert_eq!(exact.selected_values, vec![135.0]);
        assert_eq!(exact.skipped_non_finite, 0);

        let below = threshold_cells(&data, "pressure", 100.0, 134.9).unwrap();
        assert!(below.is_empty());

        let above = threshold_cells(&data, "pressure", 135.1, 200.0).unwrap();
        assert!(above.is_empty());
    }

    #[test]
    fn f_cube_probe_at_center_and_corner_preserves_field_associations() {
        let data = f_cube();

        let center_probe = probe_hex(&data, [0.5, 0.5, 0.5]).unwrap();
        assert_eq!(center_probe.cell_index, 0);
        assert_eq!(center_probe.parametric_coords, [0.5, 0.5, 0.5]);
        assert!(
            (center_probe.interpolated_point_scalar("pressure").unwrap() - 135.0).abs() <= 1e-12
        );
        assert!((center_probe.cell_scalar("pressure").unwrap() - 135.0).abs() <= 1e-12);
        let grad = center_probe
            .field(Association::Point, "grad_pressure")
            .unwrap();
        assert!(grad.interpolated_from_points);
        assert_eq!(grad.source_dtype, VtkDtype::Float32);
        assert_eq!(grad.values, vec![10.0, 20.0, 40.0]);

        let scalar_probe = probe_point_scalar(&data, "pressure", [0.5, 0.5, 0.5]).unwrap();
        assert_eq!(scalar_probe.source_association, Association::Point);
        assert_eq!(scalar_probe.source_dtype, VtkDtype::Float64);
        assert!((scalar_probe.interpolated_value - 135.0).abs() <= 1e-12);

        let corner_probe = probe_hex(&data, [0.0, 0.0, 0.0]).unwrap();
        assert!(
            (corner_probe.interpolated_point_scalar("pressure").unwrap() - 100.0).abs() <= 1e-12
        );
        assert!((corner_probe.cell_scalar("pressure").unwrap() - 135.0).abs() <= 1e-12);

        let interior_probe = probe_point_scalar(&data, "pressure", [0.25, 0.5, 0.75]).unwrap();
        assert!((interior_probe.interpolated_value - 142.5).abs() <= 1e-12);
    }

    #[test]
    fn rejects_unsupported_inputs_parameters_missing_fields_and_outside_probes() {
        let cube = f_cube();

        // Outside-domain probe
        assert!(matches!(
            probe_hex(&cube, [1.05, 0.5, 0.5]),
            Err(OperatorError::PointOutsideDomain { .. })
        ));
        assert!(matches!(
            probe_point_scalar(&cube, "pressure", [-0.01, 0.5, 0.5]),
            Err(OperatorError::PointOutsideDomain { .. })
        ));

        // Non-finite parameters and invalid bounds / normals
        assert_eq!(
            probe_hex(&cube, [f64::NAN, 0.5, 0.5]),
            Err(OperatorError::NonFiniteParameter { parameter: "point" })
        );
        assert_eq!(
            slice_hex(
                &cube,
                Plane {
                    normal: [0.0, 0.0, 0.0],
                    offset: 0.5,
                },
                "pressure",
            ),
            Err(OperatorError::ZeroPlaneNormal)
        );
        assert_eq!(
            contour_hex(&cube, "pressure", f64::INFINITY),
            Err(OperatorError::NonFiniteParameter {
                parameter: "isovalue"
            })
        );
        assert_eq!(
            threshold_cells(&cube, "pressure", 140.0, 130.0),
            Err(OperatorError::InvalidThresholdBounds {
                minimum: 140.0,
                maximum: 130.0,
            })
        );

        // Missing and non-scalar fields
        assert_eq!(
            slice_hex(
                &cube,
                Plane {
                    normal: [0.0, 0.0, 1.0],
                    offset: 0.5,
                },
                "missing",
            ),
            Err(OperatorError::MissingField {
                association: Association::Point,
                name: "missing".to_string(),
            })
        );
        assert_eq!(
            contour_hex(&cube, "grad_pressure", 10.0),
            Err(OperatorError::NonScalarField {
                association: Association::Point,
                name: "grad_pressure".to_string(),
                components: 3,
            })
        );
        assert_eq!(
            threshold_cells(&cube, "missing", 0.0, 1.0),
            Err(OperatorError::MissingField {
                association: Association::Cell,
                name: "missing".to_string(),
            })
        );

        // Unsupported cell type (single tetrahedron)
        let tetra = Dataset::new(
            1,
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ],
            CellBlock {
                types: vec![10].into(),
                offsets: vec![4].into(),
                connectivity: vec![0, 1, 2, 3].into(),
            },
            vec![],
        )
        .unwrap();
        assert_eq!(
            extract_hex_surface(&tetra),
            Err(OperatorError::UnsupportedCellType {
                cell_index: 0,
                cell_type: 10,
            })
        );

        // Unsupported skewed hexahedron shape
        let skewed = Dataset::new(
            1,
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.2, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 1.0],
                [1.0, 1.0, 1.0],
                [0.0, 1.0, 1.0],
            ],
            CellBlock {
                types: vec![12].into(),
                offsets: vec![8].into(),
                connectivity: vec![0, 1, 2, 3, 4, 5, 6, 7].into(),
            },
            vec![],
        )
        .unwrap();
        assert!(matches!(
            extract_hex_surface(&skewed),
            Err(OperatorError::UnsupportedHexahedronShape { .. })
        ));

        // Non-linear point field rejected by exact planar contour
        let nonlinear = Dataset::new(
            1,
            cube.points.to_vec(),
            cube.cells.clone(),
            vec![
                Field {
                    name: "xy".to_string(),
                    association: Association::Point,
                    components: 1,
                    values: NumericBuffer::F64(vec![0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0].into()),
                },
                Field {
                    name: "const_p".to_string(),
                    association: Association::Point,
                    components: 1,
                    values: NumericBuffer::F64(vec![42.0; 8].into()),
                },
            ],
        )
        .unwrap();
        assert!(matches!(
            contour_hex(&nonlinear, "xy", 0.5),
            Err(OperatorError::UnsupportedNonLinearField { .. })
        ));
        assert_eq!(
            contour_hex(&nonlinear, "const_p", 42.0),
            Err(OperatorError::DegenerateConstantField {
                name: "const_p".to_string()
            })
        );

        // Multi-cell dataset rejected by single-hex operators, handled by cell threshold with NaN reporting
        let two_cells = Dataset::new(
            1,
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
            ],
            CellBlock {
                types: vec![5, 5].into(),
                offsets: vec![3, 6].into(),
                connectivity: vec![0, 1, 2, 1, 3, 2].into(),
            },
            vec![Field {
                name: "p".to_string(),
                association: Association::Cell,
                components: 1,
                values: NumericBuffer::F64(vec![10.0, f64::NAN].into()),
            }],
        )
        .unwrap();
        assert_eq!(
            extract_hex_surface(&two_cells),
            Err(OperatorError::UnsupportedCellType {
                cell_index: 0,
                cell_type: 5,
            })
        );
        let empty_mesh = Dataset::new(
            1,
            vec![],
            CellBlock {
                types: vec![].into(),
                offsets: vec![].into(),
                connectivity: vec![].into(),
            },
            vec![],
        )
        .unwrap();
        assert_eq!(
            extract_hex_surface(&empty_mesh),
            Err(OperatorError::UnsupportedCellCount {
                actual: 0,
                expected: 1,
            })
        );
        let th = threshold_cells(&two_cells, "p", 5.0, 15.0).unwrap();
        assert_eq!(th.selected_cell_indices, vec![0]);
        assert_eq!(th.selected_values, vec![10.0]);
        assert_eq!(th.skipped_non_finite, 1);

        // Non-finite plane parameters and non-finite point field value
        assert_eq!(
            slice_hex(
                &cube,
                Plane {
                    normal: [0.0, 0.0, 1.0],
                    offset: f64::NAN,
                },
                "pressure",
            ),
            Err(OperatorError::NonFiniteParameter {
                parameter: "plane.offset",
            })
        );
        let nan_point_field = Dataset::new(
            1,
            cube.points.to_vec(),
            cube.cells.clone(),
            vec![Field {
                name: "pressure".to_string(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::F64(
                    vec![100.0, f64::NAN, 130.0, 120.0, 140.0, 150.0, 170.0, 160.0].into(),
                ),
            }],
        )
        .unwrap();
        assert_eq!(
            probe_point_scalar(&nan_point_field, "pressure", [0.5, 0.5, 0.5]),
            Err(OperatorError::NonFiniteFieldValue {
                association: Association::Point,
                name: "pressure".to_string(),
                index: 1,
            })
        );
    }
}

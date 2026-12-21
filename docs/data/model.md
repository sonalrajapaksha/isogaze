# Canonical data model

[Master §4](../archive/paraview-alternative-master-spec.md) · DAT-01

| Entity | Required contents and invariants |
| --- | --- |
| Dataset version | Stable identity, source generation, data kind, schema, frames, hierarchy, read-only metadata and time accessor. Consumers hold immutable handles. |
| Topology | Cell types, offsets and connectivity or structured extents and axes. Validate monotonically increasing offsets, shapes, cardinality, final offset, index domain and overflow before use. |
| Geometry | Implicit or explicit coordinates, native precision and transform metadata. Moving points can vary independently of topology. Camera-relative drawing never changes analytical coordinates. |
| Field | Stable field ID, name, association (point/cell/face/field/block), scalar/vector/tensor/categorical shape, component order, storage dtype, units or explicit unknown, validity mask and original metadata. |
| Partition | Local and optional source/global IDs, ownership/ghost classifications, topology version, block membership and neighbor/halo declarations. Unknown ownership is visible and exact reducers requiring ownership must reject ambiguity. |
| Time | Ordered sample index and physical coordinates when known, associated topology/geometry generations, completeness and origin. A filename ordinal is not a physical time. |
| Chunk | Immutable typed buffer(s), owning lease, dataset version, selection and extent. Slice using checked 64-bit sizes and offsets. Copy only when required by format, process or incompatible lifetimes. |

P0 kinds include uniform/image, rectilinear and curvilinear grids, polydata, core unstructured triangles/quads/tetrahedra/hexahedra/wedges/pyramids with documented higher-order and polyhedral subsets, tables, point clouds, multiblock and partition collections. P1 adds first-class AMR levels and overlap semantics. P2 adds validated higher-order FEM, trajectories, graphs, molecular and geospatial records.

Use structure-of-arrays when appropriate and Arrow-compatible buffers for tabular exchange. Keep precise values, categorical identity, ghost flags and stable IDs through import, canonicalization and output. Reject an unsupported cell/association explicitly when skipping it would invalidate a declared result. Test round trips, 64-bit identifier handling, invalid connectivity, ragged shape, stale versions and changing topology.

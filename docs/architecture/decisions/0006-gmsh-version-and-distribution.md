# ADR 0006. gmsh version and distribution

Accepted for work package 07A on 22 December 2026 from Docker runs on arm64, with an emulated amd64 run. Covers MESH-01.

## Decision

Use gmsh 4.15.2 with OpenCASCADE 7.9.3 from this image:

`dolfinx/dev-env@sha256:26cba2e85b7899e2938ff67fcc725a61a1c08ecb7d64455a223ea002f8de4436`

Install it with `docker pull` and that reference. The connector checks the local image by digest, disables pulls, and checks the gmsh and OpenCASCADE versions in the container before it opens the geometry. It runs the image that matches the host, Linux arm64 or amd64. gmsh reports `4.15.2-git`. Changing the pin requires rerunning the connector tests and updating the support matrix.

gmsh runs through its Python API with one thread. The [ADR 0005](0005-solver-versions-and-distribution.md) container policy applies without changes.

## Candidates

Sizes are compressed registry sizes. Only the selected image was pulled and run, in both architectures. The others were judged from registry metadata.

| Image | gmsh | Architectures | Size | Finding |
| --- | --- | --- | ---: | --- |
| `dolfinx/dev-env` v0.12.0 | 4.15.2, OpenCASCADE 7.9.3 with CAF | arm64, amd64 | 866 MB arm64, 888 MB amd64 | Selected. Carries BuildKit provenance |
| `dolfinx/dolfinx` v0.12.0 | Same build environment | arm64, amd64 | 1,036 MB arm64, 1,065 MB amd64 | Larger, no attestation entry found |
| `ghcr.io/fenics/test-env` v0.12.0 | Same build environment | arm64, amd64 | 1,014 MB arm64 | Larger |
| `dolfinx/dev-env` v0.11.0 | 4.15.2 | arm64, amd64 | Not recorded | Distribution OpenCASCADE, no CAF flag |
| `trophime/gmsh` | 4.13.1 | amd64 | 871 MB | Older, no arm64 |
| `onelab/ci` | Not inspected | amd64 | 2.9 GB | CI image, no arm64 |
| `giucalio99/mk-gmsh` | Not inspected | amd64 | 2.1 GB | No arm64 |
| `thisistheplace/gmsh` | 2022 image | arm64 | Not recorded | Old, no amd64 |

The image is 3.6 GB on disk because it is a full build environment. An Isogaze image with only gmsh would be smaller, but it would need a registry, a build pipeline and a redistribution review.

gmsh 5.0.0 was released on 18 December 2026 with a new default mesher and incompatible API changes. No published image with it was found.

## Provenance and licence

The provenance attestation names GitHub Actions run 48771955824 of `FEniCS/dolfinx` at revision `84d6a6bc998f30c04913718bbe09ca9d20424605` and `docker/Dockerfile.test-env`. That file builds gmsh from tag `gmsh_4_15_2` and OpenCASCADE from `V7_9_3`. The attestation was read. Its signature was not verified.

gmsh is licensed under GPL version 2 or later with a linking exception, and OpenCASCADE under LGPL 2.1 with an exception. Isogaze runs gmsh as a separate process and exchanges files with it. It neither links nor bundles it. Redistribution would need its own licence review.

## Consequences

- The amd64 variant passes the gmsh conformance tests under emulation on arm64. It has not run on an amd64 host. The same request gives a different mesh on each architecture, and the first amd64 reference cantilever failed the scaled Jacobian limit. The mesher settings have changed since. [Evidence](../../product/phase-07-status.md#gmsh-on-amd64)
- The 256 MiB container limit bounds the mesh size. [Measured capacity](../../product/phase-07-status.md#capacity)
- gmsh 4.15.2 does not expose STEP face names, so STEP regions come from typed selections. [Region assignment](../../pipeline/connectors.md#regions)

# ADR 0011. Geometry service

Accepted for Phase 13 on 25 December 2026 from runs on macOS arm64. Covers GEO-01 and GEO-03.

## Decision

Run OpenCASCADE and build123d as Python packages inside the pinned gmsh image from [ADR 0006](0006-gmsh-version-and-distribution.md). Keep the packages in the [engine store](../../pipeline/engine-store.md) and mount them read-only. Use the container policy of [ADR 0005](0005-solver-versions-and-distribution.md) without changes.

| Package | Version | Reason |
| --- | --- | --- |
| `cadquery-ocp-novtk` | 7.9.3.1.1 | It has a wheel for Python 3.14, which the image uses, on arm64 and amd64. It wraps OpenCASCADE 7.9.3, the version that gmsh uses, so both read a file in the same way. It is the build without VTK that build123d itself asks for |
| `build123d` | 0.12.0 | The last version for OpenCASCADE 7.9. Later versions need 8.0 |

The other packages are the dependencies of build123d. NumPy, SciPy, Pillow, fontTools, pyparsing, Pygments and packaging come from the image, whose digest pins them.

## Alternatives

| Alternative | Reason against it |
| --- | --- |
| `cadquery-ocp` with VTK | It adds VTK, and nothing here draws with it |
| build123d 0.15.0 with OpenCASCADE 8.0 | Another kernel version than gmsh. The same file could get other faces in the service and in the mesh |
| The Python interface of gmsh | It does not give colours, tolerances, the assembly tree or the history of a change |
| A Rust or C++ binding in the main process | A fault of the kernel on an untrusted file would stop Isogaze |
| An Isogaze image | It needs a registry and a redistribution review |

## Packages

The catalog lists 51 wheels for each architecture with their address and SHA-256. The recipe unpacks them without a network, compiles the Python files and builds one part as a test. Packages without machine code go into one archive, because thousands of small files are slow to read through Docker Desktop. The recipe leaves out the test folders and the 86 MB of preview pictures in `threejs-materials`.

The receipt lists the checksum of each file. Isogaze accepts only a receipt that names the pinned wheels and the pinned image. The checksums are compared inside the container by the Python of the image, before a package is loaded.

The packages state permissive licences, except `certifi`, which is under MPL 2.0. The OpenCASCADE wheel also contains compiled libraries with other terms: OpenCASCADE under LGPL 2.1 with an exception, and image libraries such as FreeImage, LibRaw and JBIG-KIT, whose licences include LGPL and GPL terms. Isogaze runs all of this as a separate process, exchanges files with it, and does not distribute it. Redistribution would need its own licence review, as for gmsh. The licence files of the wheels are in the `licenses` folder of the installation.

## Consequences

- The amd64 packages are pinned but were not built or run.
- The service needs 1 GiB of memory, four times the default of a solve.
- A change of the image or of a package needs a new run of the tests in [geometry.md](../../pipeline/geometry.md#evidence).

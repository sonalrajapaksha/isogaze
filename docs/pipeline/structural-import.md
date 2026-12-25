# Inspecting and solving structure decks

Run `isogaze import part.inp` or `isogaze import part.cdb` for a review. The report gives source lines, keywords, parameters, associated records, changes and refusals. Array positions in the report are independent of mesh labels. A label remains the integer in the source. The legacy material subcommand delegates to the same reader. The agent tool `model_import` accepts the deck as text, the format (`abaqus_inp` or `ansys_cdb`) and optional units. It reads no path from the deck.

A review without units cannot produce a solver case. An engineer who knows that the source uses millimetres, newtons, tonnes and seconds can run

```sh
isogaze import part.inp --units mm-n-s --out reviewed
isogaze solve reviewed/case.json --mesh reviewed/mesh.import.json
```

For metres, newtons, kilograms and seconds use `--units si`. The millimetre system converts coordinates by 0.001, stiffness and pressure by 10⁶, density by 10¹² and leaves time and force unchanged. Native case fields use SI. The geometry inventory and keyword data keep source units. For a direct run use `isogaze import part.inp --units mm-n-s --solve`. A refused input has no runnable case. Export requires a fresh directory. On loading the imported mesh the reader parses the bounded numerical input again and rebuilds the mesh. It never passes source text to the engine.

A supported analysis uses a single homogeneous isotropic elastic solid with complete quadratic connectivity and fixed translations on whole exterior faces. Nodal labels can be sparse. A request for a changed element integration rule, a custom material, a coupled constraint or contact law is a reason to stop. The report retains the original pairs, surfaces and interaction data. Flatten assemblies with their transformations already applied, or use a native case that explicitly models each interaction. Static equal nodal forces can become a face resultant only if the integrated nodal shares are identical. A frequency request retains a specified fourth data field as the requested selective mass scaling time in seconds. A user reviewing the natural modes should compare with the unscaled analysis before using the modes for design. Output cards are reported separately from model physics.

CDB inspection decodes fixed-width node records, element connectivity including continuation lines, material IDs, components and scalar material properties. A standalone structural modal deck needs explicit SOLID187 identification, isotropic properties, complete component supports, a mode count and a solve command. A mesh-only archive gives no information about how supports, contacts or loads should be reconstructed. Macros, APDL substitution, auxiliary files and nonlinear history are never executed.

A deck is limited to 16 MiB, two million lines, 64 KiB per record and 100,000 commands. Generated sets are bounded per set and in aggregate. Includes have zero depth. A missing include is never silently treated as an empty part. Supply the expanded numerical data in a regular file.

## Running B27

Use `isogaze import path/to/folder --units mm-n-s --solve` only if the specified unit system is known for the models being solved. The folder runner processes immediate .inp and .cdb children in sorted order. Keep other cases in their own folder. Each original reference may be supplied as a sibling file with the suffix `.reference.json` replacing the deck extension. Its `outputs` object maps native output names to reference scalars. The report counts missing references and solver failures against the in-range denominator. It also records a per-file inventory and the consequences of unsupported commands. The visible scope and thresholds are in `fixtures/b27/scope.md`.

The ten modal values for the visible beam are the cycles-per-time column of the [CalculiX 2.23 test archive](https://www.dhondt.de/ccx_2.23.test.tar.bz2). The reference JSON records the source, licence, archive hash and length, member name, length and hash. The test deck and the numerical reference are distinct files. The visible archive checksum log uses the original CRLF bytes for the three affected CDB decks.

## Reviewing a conversion

`deck.cards` is the source inventory. Every entry has a line, command, header, data rows, a status and an explanation. The imported status covers information kept as typed data or source records for review. The changed status calls out translated controls or altered output sampling. The unsupported status describes a modelling consequence. Always use the top-level solve admission flag and the refusal list together with this inventory. Statements that invoke files, processes or parameter substitution remain inert. Named sets, section assignments, surfaces, ties, contact laws, loads, prescribed degrees of freedom, step order and output selections remain available in the inventory even when the deck is refused.

Use `deck.geometry` for connectivity, memberships, labels and coordinates in the declared source system. The original node order and labels are carried in the review. Native connectivity is renumbered by sorted labels. A solid pressure side can be supplied explicitly or by one named element surface. The converter keeps the face direction and pressure sign, rejects interior faces, and checks that supported regions contain exactly the selected nodes. The supported CDB route is deliberately limited to a single ten-node structural tetrahedron formulation with one material and a complete modal block. Variable coordinate systems, contacts and macro-controlled analyses must be reviewed before translation. Outputs requested only as file records stay visible as a change of reporting. Custom results are never replaced with a sample answer.

`--solve` uses the ordinary solver subprocess on freshly generated typed input. The child has a fixed command and argument structure. Its input comes from a private temporary folder. The original solver program, filenames in the deck and input commands never become process arguments. The folder command counts a completed solve separately from a verified one. Read `verification_verdict` and the underlying report even when the numerical match passes. The exit code for a failed single-case verification is preserved.

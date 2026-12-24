# Threat model and data governance

[Master §12](../archive/paraview-alternative-master-spec.md) · SEC-01, SEC-02, REL-01, OPS-01

Protect simulation inputs, project integrity, credentials, analytical correctness and app availability. Treat imported files, archive contents, links, collections, metadata, plugins, worker messages and assistant inputs as untrusted at their boundaries.

| Boundary | Defensive requirements | Verification |
| --- | --- | --- |
| Local ingest and project open | Bound decode, sizes, recursion and allocation. Check path containment, integer conversions and references. Disable unsafe external document resolution and script execution. Isolate vetted native parsers. | Rejected malformed and oversized fixtures, property tests and reader fuzzing; safe-open and crash containment. |
| Files, output and caches | Read-only source access by default. Authorize writable destinations, bind caches to validated source/version/method, protect credentials with OS keychain, ensure atomic committed outputs. | Supply stale cache and changed inputs, interrupt export and exercises for cross-project data boundaries. |
| Telemetry and support | Offline core analysis. Telemetry opt-in, exclude raw datasets, prompts, paths and secrets by default. Use rotating logs and reviewed support exports. | Verify no connection needed for offline workflow and inspect retained/exported data. |
| Worker and protocol | Use established authenticated transport, SSH host verification and scoped identities. Authorize project/session/action, approve roots, verify data integrity and audit remote events. | Reject invalid identities, authorization failures, expiry and revoked access. Run upgrade, fault and version compatibility tests. |
| Agent tools | Treat model output, file contents and solver logs as untrusted. Parse every tool input at the boundary. Enforce project scope for roots, tools, budgets and approval after symlink resolution. Confine adapter file opens to readable roots and trusted runtime paths. Grant writes only in private staging and deny network use. Refuse by default if confinement is unavailable and journal explicit fallback approval. No shell or script execution. Journal every call. Design changes go through engineer-approved proposals. See [agent interface](../agent/interface.md). | B17 adversarial suite: path escapes, indirect adapter reads, symlinked parents, out-of-scope tools, oversized requests, budget overruns and injected instructions. Zero unapproved design writes. |
| External solvers and meshers | Run only pinned versions under the supervisor in scoped working directories with memory, disk and wall-time budgets. Apply the supervised filesystem policy to solver connectors as they land. Generate inputs from validated case documents. Never interpret log text as commands. | Cancel and kill descendants, refuse unpinned versions, contain disk-filling and hung runs, check outputs stay inside the working directory. |
| Geometry service | Treat a CAD file as untrusted input to a native library, and a build123d source as untrusted code. Read it only in a container with no network, a read-only file system, no capabilities and limits for memory, disk, processes and time. Limit file size, bodies, faces, edges and assembly depth. Compare every package file with its recorded checksum before loading it. Read the output with size limits and refuse a document with unknown fields or ids. Run a source in its own process and measure only the STEP file that it leaves. Make only changes that match a reviewed one. The command line accepts a repair or a stated unit only after an engineer types a code at a terminal. See [geometry service](../pipeline/geometry.md). | Damaged files, false sizes and units, missing, changed and added package files, a decision on another change, and a result beyond the declared deviation. Sources that open a file or a connection, start a program, never end or fill the memory. A repair and a stated unit without a terminal. |
| Extensions | Trust manifests, sandbox isolation, explicit permissions and quotas. Validate graph changes and authority independently of plugin output. | Unapproved actions fail safely. Show approved scopes and prove core workflows work with all optional services disabled. |
| Build and distribution | Pin dependencies, inventory licenses, scan and generate SBOM, isolate signing, review unsafe/FFI, protect installer/update integrity. | Reproducible provenance, signed candidate verification and rollback exercise for each supported OS. |

## Mesh quality overrides

An override lets an engineer solve a mesh that fails its limits. An agent must not be able to create or use one.

| Route | Defense |
| --- | --- |
| MCP tool or argument | No tool records an override, and `solve_run` never reads one. Unknown arguments are refused |
| Field in a project, mesh request or case file | Unknown fields are refused |
| Override file written through MCP | The records are outside the project. If their directory is inside a writable root of the agent scope, `isogaze run` refuses to use them |
| File from another account | The file and its directory must belong to the user and not be writable by group or others. A linked file is refused |
| `isogaze accept-mesh` in a script | The command needs an interactive terminal and the typed start of the mesh digest |

These defenses cover an agent that acts through MCP. An agent with a shell under the engineer's account can open a terminal or write the record itself, and Isogaze cannot tell the two apart. Run such an agent under another account.

## Design proposals

An agent proposes design changes, and only an engineer applies them. [What approval protects against](../agent/proposals.md#what-approval-protects-against)

| Route | Defense |
| --- | --- |
| MCP tool or argument | No tool approves, rejects, recovers or resolves a proposal. Unknown arguments are refused |
| Tool output written over a design input or proposal record | Destinations that match, hold or are inside one are refused after link resolution, ignoring letter case and Unicode form |
| Old or repeated proposal | Approval compares the digest of every design input and accepts only a pending proposal |
| Record changed after review | Approval compares the stored record with the reviewed one |
| Instructions in a rationale or design file | Shown as escaped text and never followed |
| `isogaze proposal approve` in a script | The command needs an interactive terminal and a typed code |

An agent also proposes requirements, assumptions and claims, and only an engineer confirms them. It cannot raise a capability level, because the evidence is compiled into Isogaze. It cannot state a value or a margin, because Isogaze reads both from the stored result. A draft with a `confirmed` field is refused. [Product model](../pipeline/product-model.md)

An agent with a shell under the engineer's account can bypass all of these. Run it under another account that cannot write to the project directory.

## Drafts of a part

An agent writes the source of a part and solves it in a [draft](../pipeline/parametric-parts.md#the-draft-folder). The source is untrusted code.

| Route | Defense |
| --- | --- |
| Source that opens a file or a connection, starts a program, never ends or fills the memory | The geometry service refuses it with the feature and the line, and its container has no network, no writable system files and fixed limits |
| Source that hides a path behind `..` or a link, or opens a file while Isogaze reads its shape and regions | The path is resolved before the check, and the check stays on until the process ends. The process may write only its own result |
| Draft folder, draft or file in it that is a link | Every part tool refuses it. The draft folder must also lie in the permitted roots. Reading a draft takes no lock and removes nothing. Only a permitted change removes unfinished work, under the lock |
| Source that names a face like a load or a support | The load case comes from the draft record, and each load needs a face at its recorded place. The part cannot name or move one |
| Change with a field for a load, a limit, a budget or an approval | Unknown fields are refused |
| Easier requirement or a changed design during a draft | The draft keeps the first requirements and stops when the project differs from them |
| Tool output written over a draft record | Every name that starts with the name of the project file is refused as a destination |
| Finish without a result, or with one that fails | Refused. A finished draft is only a proposal, and the engineer decides |

Two limits stay open:

- The checks on a source run in the same Python process as the source. They give a clear refusal, but code that changes the interpreter itself can get around them. The container is the boundary. A second process reads and measures the shape, and it takes the names of the regions as plain data. A separate exporter process would close this gap.
- A draft is checked for links before it is used. A program under the engineer's account that swaps a folder for a link between the check and the use is not stopped. No agent tool can make a link.

Define data retention, enterprise audit access and privacy obligations before exposing hosted capabilities. Review distributor rights on optional adapters and fixture permissions before publication. Document incident reporting and readiness gates in [release engineering](../delivery/release.md).

Collection readers cap each PVD or VTM XML record at 256 KiB before the
parser can grow its buffer. This limit applies to a single tag or text
record, so manifests may still contain many ordinary records.

The binary VTU and legacy VTK file readers check declared tuple counts,
byte ranges, offsets and compressed block lengths against the input
before reserving memory. XML metadata, temporary buffers, compressed
block counts and decoded block sizes have separate bounds. The decoder
rejects a block that ends early or expands past its declared length.
Payloads are read in chunks and cancellation is checked during indexing,
decoding and fingerprinting. The in-memory reader keeps its smaller
limits for input from plugins and partition workers. The confined VTK
worker keeps its own output and process limits.

The CalculiX FRD file reader bounds line lengths, steps, fields and
components. It verifies record counts and sizes the decoded arrays before
allocating geometry or result arrays. A second pass loads the arrays within
those sizes. Both passes check cancellation.

The binary STL and PLY file readers verify that the declared geometry fits
the file before memory admission. PLY also bounds its header and checks
each face count and index while decoding.

Opening a project can retain automation metadata for a later save. It
does not invoke a user script, macro, or installed plugin. The agent cannot
install or enable plugins, and its export destinations remain subject to
the writable roots in the project scope.

A local partition worker keeps a pipe to its coordinator. A closed pipe
ends the worker. On Unix, closing the partition output channel also ends a
worker that sends results through a transport. The explicit plugin command
holds a control pipe to its supervisor. If the command exits, the supervisor
cancels the plugin and terminates its process group.

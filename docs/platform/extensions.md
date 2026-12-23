# Extensions, collaboration and specialist domains

[Master §§8–10, 14](../archive/paraview-alternative-master-spec.md) · API-02, EXP-02 · [Master §3](../../Master-Spec.md)

| Area | Required behavior | Acceptance evidence |
| --- | --- | --- |
| P1 extension ABI | Versioned reader/writer/filter/view schemas, precision and determinism claims, dependencies, permissions and trust provenance. Review service/WASM/C ABI choice; isolate native and untrusted work. | Reject mismatched or overprivileged plugin, supervise failure and unload/restart, exercise conformance and pinned versions. Verify extensions never alter core behavior unexpectedly. |
| P1 collaborative review | Reusable templates, immutable revisions, report/snapshot sharing, compare supported state and remote enterprise access/audit. | Reopen shareable snapshot with original provenance, verify access and version mismatch handling and test concurrent revision conflicts. |
| P1 connector and check extensions | Third-party solver connectors, verification checks and operators use the [connector contract](../pipeline/connectors.md) and the extension ABI, with declared permissions and pinned versions. | Pass the connector conformance suite and the check defect corpus before installation is allowed. |
| P2 collaboration and web | Authenticated sessions or restricted exported scenes with equivalent authorization, optimistic concurrency and consistent versioning. | Exercise loss of access, version conflicts, disconnect and stale views, and scope leakage tests. |
| P2 domain packs | Validated AMR/high-order, particle/graph, geospatial, molecular, volume and earth-science workflows with defined semantics for each modality. | Publish precise format/operator subsets, cross-domain references and known limits. Non-clinical research coverage carries no clinical qualification. |
| P2 ecosystem | Distributed plugin conformance and optional XR where justified. | Run conformance under distributed faults. |

Use the same support and verification evidence for compatibility backends, first-party and installed extensions. Do not scope public commitments before the [decision gates](../architecture/decisions/README.md).

The agent interface is a P0 capability, specified in [Agent tool interface and permissions](../agent/interface.md). It replaces the optional assistant (AI-01).

Python automation and desktop macro recording use the [local scripting interface](scripting.md).

## Explicit local plugins

Install a native executable with `isogaze plugin install MANIFEST.json`.
Installation copies the manifest and executable into the user's Isogaze plugin
registry. The executable is a sibling of the manifest and has a plain name
without an extension. Enable the installed name explicitly with
`isogaze plugin enable NAME`. Approval binds the installed bytes. Run the
plugin via `isogaze plugin run NAME INPUT OUTPUT [PARAMETERS.json]`, or revoke
approval with `isogaze plugin disable NAME`. Opening a source or project
never invokes plugins. The agent tool interface has no plugin commands.

A manifest declares `version` (1), `name`, `executable`, `kind` (`reader` or
`filter`), `memory_mib` (16–1024), `timeout_ms` (10–60,000) and a
`parameters` map. The supported parameter types are `boolean`, `integer`,
`number` and `string`. Each declared parameter is required, and extra keys
are refused. A filter accepts a VTU input, and a reader accepts an explicitly
named source. Both receive one JSON request on stdin with `version`,
`kind`, absolute `input` and `output` paths, and typed `parameters`. A
successful process exits zero and writes its result as VTU to the private
output path. Isogaze validates the result and commits the requested export.

Plugins require ADR 0004 confinement with a grant for the selected input,
the installed executable, system runtime files and private writable staging.
Isogaze supervises process-group memory, caps each staging file at 16 MiB and
stops workers at the declared wall time. Platforms without filesystem
confinement refuse plugin execution.

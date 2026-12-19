# Extensions, collaboration and specialist domains

[Master §§8–10, 14](../../ParaView-Alternative-Master-Spec.md) · API-02, AI-01, EXP-02

| Area | Required behavior | Acceptance evidence |
| --- | --- | --- |
| P1 extension ABI | Versioned reader/writer/filter/view schemas, precision and determinism claims, dependencies, permissions and trust provenance. Review service/WASM/C ABI choice; isolate native and untrusted work. | Reject mismatched or overprivileged plugin, supervise failure and unload/restart, exercise conformance and pinned versions. Verify extensions never alter core behavior unexpectedly. |
| P1 collaborative review | Reusable templates, immutable revisions, report/snapshot sharing, compare supported state and remote enterprise access/audit. | Reopen shareable snapshot with original provenance, verify access and version mismatch handling and test concurrent revision conflicts. |
| P1 optional assistant | Propose typed graph changes with cost and a diff. Ground answers in actual outputs and provenance. Ask before expensive execution or external data transmission. Scope raw data permission; default external inputs to schema/metadata. Provide local/BYOK options where approved, and an audit trail. | Detect untrusted imported text, reject invalid tools and graph mutations, verify permission and undo flows. Verify equivalent manual workflows offline with AI disabled. |
| P2 collaboration and web | Authenticated sessions or restricted exported scenes with equivalent authorization, optimistic concurrency and consistent versioning. | Exercise loss of access, version conflicts, disconnect and stale views, and scope leakage tests. |
| P2 domain packs | Validated AMR/high-order, particle/graph, geospatial, molecular, volume and earth-science workflows with defined semantics for each modality. | Publish precise format/operator subsets, cross-domain references and known limits. Non-clinical research coverage carries no clinical qualification. |
| P2 ecosystem | Distributed plugin conformance, optional XR and optional scoped agent/MCP automation where justified. | Run conformance under distributed faults and verify least-privilege tooling, approval and safe failure for automation. |

Use the same support and verification evidence for compatibility backends, first-party and installed extensions. Do not scope public commitments before the [decision gates](../architecture/decisions/README.md).

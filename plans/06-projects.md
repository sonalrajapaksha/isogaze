# Phase 06 — Projects, migration and exact automation

Requires Phase 05. Use [persistence](../docs/projects/persistence.md) and [automation and exports](../docs/projects/automation-and-export.md).

1. Version and validate manifest, journal and migrations. Implement relink, safe-open, conflict flow, backups and autosave; test changed sources and crashes mid-write.
2. Implement limited .pvsm migration with per-node coverage and inert placeholders. Demonstrate supported and unsupported mappings from pinned fixtures.
3. Finish CLI and basic Python behavior against the shared service. Validate equivalent graph methods, outputs, stderr/stdout and signal handling.
4. Complete P0 exact simulation/table, figures and animation outputs, cancellation, destination protection and provenance.

Exit with portable restored workflows and passing B11 recovery subset, B09 export cancellation, B06 exact-frame completeness and B14 using matched CLI/Python/GUI recipes. Preserve previous manifests and data during migration rollback.

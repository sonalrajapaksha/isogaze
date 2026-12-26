# Licence proposal for Isogaze

[Third-party notices](third-party-notices.md) · [Delivery and release](release.md) · [ADR 0005](../architecture/decisions/0005-solver-versions-and-distribution.md)

**Status: Proposal awaiting owner decision and legal review.** All workspace crates currently declare `license = "UNLICENSED"` in `Cargo.toml`. No licence file has been committed; selecting and publishing the licence is the project owner's decision.

## 1. Architectural facts that shape the choice

1. **Zero mandatory copyleft in compiled Rust binaries.** All 414 crates in `Cargo.lock` are available under permissive licences (`MIT`, `Apache-2.0`, `BSD`, `Zlib`, `Unlicense`, `ISC`, `BSL-1.0`, `Unicode-3.0`), plus `epaint_default_fonts` (`OFL-1.1` and `Ubuntu-font-1.0`). Because no GPL or LGPL library is linked into `isogaze` or `isogaze-desktop`, Isogaze's own source code is not forced onto GPL by its Rust dependencies.
2. **Copyleft engines cross an OS process and file boundary only.** CalculiX (GPL-2.0), Code_Aster (GPL-3.0 / CECILL-C), OpenFOAM (GPL-3.0+), Elmer (GPL-2.0+ / LGPL-2.1+), and Gmsh (GPL-2.0+) run as separate executables in containers or the local engine store, communicating solely via standard text/mesh files and JSON receipts. Under standard FSF/GPL interpretation ("mere aggregation" / separate programs communicating at arms length), invoking an external GPL solver by file exchange does not make the caller a derivative work—provided Isogaze does not link its libraries or share private in-process data structures.
3. **Bundling versus user-installed engines.**
   - **Fetch/install on demand (current `engine_store.py` and Docker pull model):** Isogaze ships only recipes, checksums, and connectors. Users fetch upstream binaries or build from cached upstream archives locally. Isogaze avoids redistributing GPL binaries altogether.
   - **Bundled installer (convenience release):** If Isogaze ships an all-in-one installer containing CalculiX, Code_Aster, OpenFOAM, Elmer, Gmsh, or OpenCASCADE binaries, Isogaze becomes a distributor of those binaries and must satisfy every upstream obligation: ship verbatim licences and notices, preserve unmodified copyright headers, and host exact corresponding source tarballs (already pinned in `engines/catalog.json`) alongside the release for at least three years (GPL-2/3 §3 / §6) and provide relinkable libraries/source for LGPL-2.1 and MPL-2.0 components.
4. **Commercial solver bridges (Ansys, Abaqus).** Bridges to commercial solvers and proprietary result-file readers (`.rst`, `.odb`) must stay outside open-source distribution unless covered by a vendor SDK agreement or clean-room public exchange format. No commercial reader or bridge is included in Phase 14.

## 2. Licence options for Isogaze itself

| Option | Summary | Pros | Risks / Tradeoffs |
| --- | --- | --- | --- |
| **Option A: Apache-2.0 (permissive)** | Standard permissive open source with explicit patent grant. | Lowest friction for enterprise adoption, internal engineering teams, and commercial plugins; compatible with GPL-3.0 engines if ever combined; matches `build123d` and `rmcp`. | Competitors can take Isogaze proprietary without contributing improvements back. |
| **Option B: AGPL-3.0 + commercial dual licence** | Strong copyleft (including hosted SaaS use) with paid commercial licences available from the owner. | Protects against hosted cloud clones while keeping local open engineering free; supports a commercial business model if contributors sign a CLA. | Friction with conservative corporate legal teams; requires CLA/DCO governance for outside contributors. |
| **Option C: Proprietary / Source-available (e.g., BSL-1.1 or custom commercial)** | Keep Isogaze closed or source-available while keeping engines strictly process-isolated and user-fetched. | Full commercial control over the desktop workbench, agent orchestration, and verification engine. | Cannot bundle GPL engines without strict source-offer compliance for the engine payloads; slower community contribution. |

## 3. Recommended baseline actions (for owner confirmation)

1. **Choose the project licence** (Option A, B, or C) with qualified legal counsel before making the repository permanently public or distributing installers.
2. **Keep engine separation strict:** never link GPL/LGPL solver libraries into Rust crates; keep `engines/catalog.json` as the single source of pinned upstream archives so corresponding source is always reproducible if bundling is chosen later.
3. **Audit fallback fonts before binary release:** confirm whether `epaint_default_fonts` (`Ubuntu-font-1.0` + `OFL-1.1`) fits the chosen distribution model, or switch to purely `OFL-1.1` / OS-native system fonts (Isogaze already loads native OS fonts first via `FontSet`).
4. **Commercial solver bridge gate:** keep commercial solver bridges and `.rst`/`.odb` readers blocked until vendor terms and legal review are explicitly signed off.
5. **Update `Cargo.toml` and root `LICENSE`:** once the owner chooses, replace `license = "UNLICENSED"` in workspace manifests, commit the root `LICENSE` file, and include `docs/delivery/third-party-notices.md` in release bundles.

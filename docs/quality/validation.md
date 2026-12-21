# Scientific validation and fixture plan

[Master §§5, 12–13](../archive/paraview-alternative-master-spec.md) · SCI-02, REL-03

Each fixture record supplies ID, generator or origin and rights, version/seed, checksum, geometry/grids, associations, expected numerical or discrete terms, tested methods and quality, and allowed storage and sharing. Keep deterministic small cases in pull-request CI. Generate scale cases or fetch vetted licensed archives by explicit request under known disk and runtime budgets. Publish size/checksum manifests and use protected storage for private pilot data.

| Fixture set | Construction and oracle | Initial phase |
| --- | --- | --- |
| F-CUBE | Unit cube, plane cuts and linear/constant fields. Analytic volume/area, field and gradients. Test orientations and precision. | 02 |
| F-MESH | Synthetic unstructured, structured and polydata, large IDs, degenerate and concave cells. Predeclared supported and rejected forms plus exact connectivity. | 02 |
| F-BLOCKS | 900/30k/160k hierarchies with fixed-total-byte and growing datasets. Verify stable identity, browsing/paging and no excluded decoding. | 03 |
| F-TIME | 100/1,000-step generator, irregular times, missing fields, changing topology and matching-topology variant. Independent weighted and sample statistics plus separate-pass counters. | 05 |
| F-FOAM | Producer-pinned reconstructed case and selected decomposed cases including static/moving mesh, patch and binary/compressed variants. Verify with solver outputs and controlled generated data; scale archive in B04. | 04 |
| F-FEA | VTK and Exodus sets, point/cell data and known deformation/stress. Compare analytic or solver-reference terms and validate exports. | 04 |
| F-RESILIENCE | Controlled resource refusal, incomplete writes, corrupt inputs, disk-full, device/worker loss, stale revisions and moved inputs. Assert isolation and durable recovery. | 04–07 |
| F-COMPAT | Per-variant reader/writer round trips with pinned third-party reader and explicit preservation assertions. | 07 |
| F-REMOTE / F-CLUSTER | WAN simulation plus real worker; partition/halo and distributed reductions with serial truth at multiple rank counts. | 08 / 10 |
| F-IN-SITU / F-DOMAINS | Replay captured frames and independently validated cross-domain datasets, with explicit schemas and rights. | 11 |

Before numerical execution, record output variables, units, associations, atol/rtol or a suitable norm, scale, mask/NaN rules and expected topology/IDs. Compare analytic first where possible. Record exact library versions and use independently implemented formulas or solver/VTK references as appropriate. Keep a review entry for differences in algorithms and measured error. A failed exact comparison cannot be waived merely because two renderings look alike.

Use parser fuzzing, properties for translation/permutation/partition invariance where valid, tolerant GPU image comparisons, and deterministic headless end-to-end tests. Track crashes, data loss, stale commits and false precision as release blockers. Preserve reports and log fixture/software identity, benchmark hardware, failed trials and device limitations.

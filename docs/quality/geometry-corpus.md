# B29 geometry corpus

The inherited STEP inventory contains 210 parts and 60 assemblies from public repositories. The manifest labels all 270 as real upstream files and zero as generated locally. This describes provenance. Upstream test pieces can themselves be synthetic. Licence labels refer to the recorded upstream sources. Review file-specific terms before redistribution.

The original split used seed 20261225. The frozen manifests are authoritative. They contain 270 distinct SHA-256 values. Only 140 parts and 40 assemblies are visible. The coordinator alone runs the reserved third at final evaluation.

From the repository root, run the following with the pinned Gmsh Docker image available.

```sh
python3 fixtures/geometry-corpus/fetch.py --verify-only
python3 fixtures/geometry-corpus/fetch.py /tmp/visible-step
cargo run --bin isogaze -- b29 /tmp/visible-step --offset 0 --limit 5 --wall-time 30 --out /tmp/b29-000.json
```

Increase the offset by five per batch. The 24 bundled originals occupy 6,088,517 bytes. Each visible manifest entry records its source revision, path, licence, size and digest. The fetcher verifies cached copies and downloads.

The initial minimum scaled Jacobian is 0.05 and maximum aspect ratio is 50. Relative deviations allow 2% in volume and 5% in surface area. The target is 95% passing. Inspect individual failure reasons and the groups by cause and owner even when the command exits below target.

## Region changes

The separate seeded bracket study uses 100 generated edits and reserves 33 before matching. Each case contains before.json, after.json and change.json. Construction identifies the underside, web top and cylindrical bore independently in each model. A deleted bore has empty truth. Imported cases pass through STEP and have no feature history. The parametric cases record construction origins. The visible cases live in phase13-handoff/changes.

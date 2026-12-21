# Numerical correctness contract

[Master §5](../archive/paraview-alternative-master-spec.md) · SCI-01, SCI-02

An exact result uses a validated method at the requested input resolution and within predeclared numerical tolerance. Provenance records versions, backend, effective precision, associations, source coverage, parameters, warnings and quality. A display approximation must carry separate provenance and cannot satisfy exact demands.

- Default numerical computation to float64 unless the declared policy requests a different validated precision. Preserve source arrays and identity. If the requested precision or method is unavailable, use a validated equivalent backend or report unsupported.
- Declare units, coordinate frame, association, component order, interpolation, weighting and denominator. Treat unknown units explicitly. For mixed units, require valid conversion or fail the affected operation.
- Define valid, missing, NaN and Inf behavior per method and report counts. Preserve distinctions when interoperable output permits them. Mask invalid samples visibly in plots and export.
- Specify geometry orientation, tolerance, degeneracy and supported cell types before evaluating. Use ownership to count physical cells once. Include halo rules and stable IDs for partitioned data, and record geometry/topology changes over time.
- Distinguish sample-based and physical-time-weighted statistics. Show interval, endpoint behavior, irregular spacing, skipped data and normalization when applicable. Use stable summation and mergeable variance.
- Define determinism for each backend. Exact equality applies to identifiers, discrete schema and topology where appropriate. Scientific floating-point comparisons use declared atol/rtol or geometry-aware norms. Consider the master’s 1e-10 relative guideline only for well-conditioned simple float64 algebra.

The operator registry must bind each method to analytic cases, independent comparisons, adversarial geometry and predeclared limits. Review differences in convention, inputs and numerical method before accepting or rejecting a discrepancy. Publish validation reports with reproducible inputs and software versions.

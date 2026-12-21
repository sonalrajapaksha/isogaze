# Phase 06 verification corpus

The version 1 corpus contains original synthetic data with no random seed
and four reproduced tip displacement values from the pinned CalculiX 2.23
image. These small fixtures are stored and shared with the repository.
`SHA256SUMS` records the exact input decks, results and synthetic records.

`verification.jsonl` contains one clean case and six single-defect cases per
solver. Clean flow uses a Hagen–Poiseuille oracle with unit radius, pressure
drop, dynamic viscosity, length and density. Clean FEA uses an
Euler–Bernoulli oracle with unit beam length and transverse force magnitude,
and flexural rigidity of 100 N·m². Its signed deflection is −1/300 m. Fields
use explicit point or cell association and SI units. The B16 test declares
thresholds independently of the generated samples and requires each named
defect to fail its associated check.

`calculix-beam.inp` defines a 1 m long solid cantilever with a 0.1 m square
cross section, Young's modulus of 200 GPa, and a downward 100 N tip load. The
generator averages the z displacement of the four tip nodes from
`calculix-tip.dat`. The acceptance threshold declared for this mesh before
capture was 10⁻¹⁰ m plus 5% of the analytic deflection magnitude. This fixture
validates the reference comparison with a real solver value. It does not
supply real full-mesh or convergence measurements for B16.

Generate the synthetic corpus and derived records with
`python3 tools/generate_phase06_verification.py`. Add `--capture-calculix`
to regenerate the retained tip displacement file with Docker. Use
`--check` to check all files against the generator and run
`cargo test -p isogaze-verify --test b16 --locked -- --nocapture`.

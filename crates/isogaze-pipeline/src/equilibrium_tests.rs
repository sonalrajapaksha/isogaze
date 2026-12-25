use crate::{
    Case, CaseDocument, Docker, EquationSolver, Evidence, Physics, PreparedCase, SolveError,
    SolveLimits, SolveResult, Template, calculix, general::GeneralCase, geometry::Vector,
    prepared::Setup, solid::SolidSetup, test_meshes, verification,
};
use isogaze_core::{
    Association, CellBlock, Dataset, Field, NumericBuffer, graph::CancellationToken,
};
use isogaze_verify::{ReportCheck, Verdict, VerificationInputs, VerificationReport};
use std::{fmt::Write, path::Path};

fn structured() -> PreparedCase {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase06/cantilever.json");
    PreparedCase::structured(Case::read(&path).unwrap()).unwrap()
}

fn external() -> PreparedCase {
    let root = tempfile::tempdir().unwrap();
    let mesh = test_meshes::template_beam_mesh(root.path());
    let document = CaseDocument::parse(Template::LinearCantilever.document().as_bytes()).unwrap();
    PreparedCase::new(document, Some(&mesh), &Default::default()).unwrap()
}

fn solid(case: &PreparedCase) -> &SolidSetup {
    match &case.setup {
        Setup::Solid(setup) => setup,
        Setup::Flow(_) | Setup::General(_) => panic!("expected a solid case"),
    }
}

fn solve(case: &PreparedCase) -> Option<SolveResult> {
    let token = CancellationToken::default();
    let docker = match Docker::local().and_then(|docker| {
        docker.discover(case.solver(), &token)?;
        Ok(docker)
    }) {
        Ok(docker) => docker,
        Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
            isogaze_test_support::skip(format!("equilibrium residual: {error}"));
            return None;
        }
        Err(error) => panic!("{error}"),
    };
    let staging = tempfile::tempdir().unwrap();
    let case = case.clone().admit().unwrap();
    Some(
        docker
            .solve(
                &case.case().stage().unwrap(),
                &case,
                staging.path(),
                SolveLimits::default(),
                &token,
                |_| {},
            )
            .unwrap()
            .verify(&case)
            .unwrap(),
    )
}

fn check<'a>(checks: &'a [ReportCheck], id: &str) -> &'a ReportCheck {
    checks.iter().find(|check| check.id == id).unwrap()
}

fn value(check: &ReportCheck, quantity: &str) -> f64 {
    check
        .outcome
        .evidence
        .iter()
        .find(|evidence| evidence.quantity == quantity)
        .and_then(|evidence| evidence.value)
        .unwrap()
}

#[test]
fn a_direct_solve_passes_and_an_under_converged_solve_fails() {
    for (name, mut case) in [("version 1", structured()), ("version 2", external())] {
        for (solver, expected) in [
            (None, Verdict::Pass),
            (Some(EquationSolver::Iterative), Verdict::Fail),
        ] {
            if solver.is_some() {
                let Setup::Solid(setup) = &mut case.setup else {
                    unreachable!()
                };
                setup.equation_solver = solver;
            }
            let Some(result) = solve(&case) else {
                return;
            };
            let checks = &result.verification_report.checks;
            let convergence = check(checks, "fea.convergence");
            let balance = check(checks, "fea.force-balance");
            println!(
                "{name} {solver:?}: residual {:.3e} N, maximum {:.3e} N, rounding {:.3e} N, {} free, {:?}; net {:.3e} N, {:?}; report {:?}",
                value(convergence, "equilibrium_residual_norm"),
                value(convergence, "maximum_nodal_residual"),
                value(convergence, "output_rounding_norm"),
                value(convergence, "free_degrees_of_freedom"),
                convergence.outcome.verdict,
                value(balance, "net_force_norm"),
                balance.outcome.verdict,
                result.verification_report.verdict,
            );
            assert_eq!(convergence.outcome.verdict, expected);
            assert_eq!(result.verification_report.verdict, expected);
        }
    }
}

#[test]
fn a_refined_iterative_solve_agrees_with_the_direct_solve() {
    let root = tempfile::tempdir().unwrap();
    let mesh = test_meshes::template_beam_mesh(root.path());
    compare_solvers(general_beam(), &mesh);
}

#[test]
fn a_refined_iterative_solve_is_in_equilibrium_under_pressure_on_a_curved_face() {
    let root = tempfile::tempdir().unwrap();
    let mesh = test_meshes::template_beam_mesh(root.path());
    let mut in_nodes = false;
    let domed = std::fs::read_to_string(&mesh)
        .unwrap()
        .lines()
        .map(|line| {
            if line.starts_with('*') {
                in_nodes = line.starts_with("*NODE");
            } else if in_nodes {
                let mut words = line.split(", ");
                let node = words.next().unwrap();
                let [x, y, z]: [f64; 3] =
                    std::array::from_fn(|_| words.next().unwrap().parse().unwrap());
                let domed = x * (1. - 20. * (y * y + z * z));
                return format!("{node}, {domed}, {y}, {z}\n");
            }
            format!("{line}\n")
        })
        .collect::<String>();
    std::fs::write(&mesh, domed).unwrap();
    let mut pushed = serde_json::to_value(general_beam()).unwrap();
    pushed["outputs"][0]
        .as_object_mut()
        .unwrap()
        .remove("expected");
    let pushed = pushed.to_string().replace(
        r#""condition":"surface_force","force_n":[0.0,0.0,-100.0]"#,
        r#""condition":"pressure","pressure_pa":10000000.0"#,
    );
    assert!(pushed.contains("pressure_pa") && !pushed.contains("expected"));
    let CaseDocument::General(case) = CaseDocument::parse(pushed.as_bytes()).unwrap() else {
        unreachable!()
    };
    compare_solvers(case, &mesh);
}

fn general_beam() -> GeneralCase {
    CaseDocument::parse(Template::LinearCantilever.document().as_bytes())
        .unwrap()
        .to_general()
        .unwrap()
        .case
}

fn compare_solvers(direct: GeneralCase, mesh: &Path) {
    let iterative = direct.clone().with_iterative_solver().unwrap();
    let mut displacements = Vec::new();
    for case in [direct, iterative] {
        let case = PreparedCase::new(CaseDocument::General(case), Some(mesh), &Default::default())
            .unwrap();
        let Some(result) = solve(&case) else { return };
        let report = &result.verification_report;
        assert!(
            report
                .checks
                .iter()
                .all(|check| check.outcome.verdict != Verdict::Fail),
            "{report:?}"
        );
        let refined = report
            .checks
            .iter()
            .any(|check| check.id == "statics.node-equilibrium");
        assert_eq!(refined, displacements.len() == 1);
        displacements.push(
            serde_json::to_value(&result.solution.evidence).unwrap()["maximum_displacement_m"]
                .as_f64()
                .unwrap(),
        );
    }
    let [direct, iterative] = displacements[..] else {
        unreachable!()
    };
    assert!(
        (iterative - direct).abs() < 1e-5 * direct,
        "{direct} {iterative}"
    );
}

fn equilibrium_forces(setup: &SolidSetup) -> Vec<Vector> {
    let mut forces = vec![[0.; 3]; setup.points.len()];
    let mut total = [0.; 3];
    for (&node, load) in &setup.loads {
        forces[node] = *load;
        for axis in 0..3 {
            total[axis] += load[axis];
        }
    }
    let root = setup.supports[0].nodes[0];
    forces[root] = total.map(|component| -component);
    forces
}

fn printed(forces: &[Vector]) -> String {
    let mut text = "\n forces (fx,fy,fz) for set _NODES and time  0.1000000E+01\n\n".to_owned();
    for (index, force) in forces.iter().enumerate() {
        write!(text, "{:10}", index + 1).unwrap();
        for component in force {
            let written = format!("{component:.6e}");
            let (mantissa, exponent) = written.split_once('e').unwrap();
            let exponent: i32 = exponent.parse().unwrap();
            let sign = if exponent < 0 { '-' } else { '+' };
            write!(text, " {mantissa:>9}E{sign}{:02}", exponent.abs()).unwrap();
        }
        text.push('\n');
    }
    text
}

fn report(case: &PreparedCase, forces: &[Vector]) -> (VerificationReport, f64) {
    let setup = solid(case);
    let work = tempfile::tempdir().unwrap();
    std::fs::write(work.path().join("beam.dat"), printed(forces)).unwrap();
    let residual = calculix::read_equilibrium_residual(setup, work.path()).unwrap();
    let field = |name: &str, components: usize, values: Vec<f64>| Field {
        name: name.into(),
        association: Association::Point,
        components,
        values: NumericBuffer::F64(values.into()),
    };
    let points = setup.points.len();
    let empty = CellBlock {
        types: Vec::new().into(),
        offsets: Vec::new().into(),
        connectivity: Vec::new().into(),
    };
    let dataset = Dataset::new(
        1,
        setup.points.clone(),
        empty,
        vec![
            field("displacement_m", 3, vec![0.; points * 3]),
            field("stress_pa", 6, vec![0.; points * 6]),
            field(
                "nodal_force_n",
                3,
                forces.iter().flatten().copied().collect(),
            ),
        ],
    )
    .unwrap();
    let inputs = calculix::verification_inputs(
        setup,
        &dataset,
        "Static analysis was selected\nJob finished",
        &Evidence::Cantilever {
            tip_displacement_m: 0.,
            root_stress_pa: 0.,
            root_reaction_n: [0.; 3],
        },
        Some(residual),
    )
    .unwrap();
    let report = verification::report(
        case,
        case.solver().version(),
        verification::thresholds(case),
        VerificationInputs::CalculixLinearCantilever(inputs),
        verification::ResultSources::single("0".repeat(64)).identity(1),
    )
    .unwrap();
    (report, residual.norm_n)
}

fn verdicts(case: &PreparedCase, forces: &[Vector]) -> (Verdict, Verdict, f64) {
    let (report, norm_n) = report(case, forces);
    (
        check(&report.checks, "fea.convergence").outcome.verdict,
        check(&report.checks, "fea.force-balance").outcome.verdict,
        norm_n,
    )
}

#[test]
fn perturbed_nodal_forces_fail_even_when_they_cancel_in_the_net_balance() {
    for case in [structured(), external()] {
        let setup = solid(&case);
        let balanced = equilibrium_forces(setup);
        let root = setup.supports[0].nodes[0];
        let loaded = *setup.loads.keys().next_back().unwrap();
        let free = (0..setup.points.len())
            .find(|node| !setup.loads.contains_key(node) && !setup.supports[0].nodes.contains(node))
            .unwrap();
        let (convergence, balance, norm) = verdicts(&case, &balanced);
        assert_eq!((convergence, balance), (Verdict::Pass, Verdict::Pass));
        assert!(norm < 1e-5, "{norm}");

        let mut cancelling = balanced.clone();
        cancelling[free][1] += 0.05;
        cancelling[loaded][1] -= 0.05;
        let (convergence, balance, norm) = verdicts(&case, &cancelling);
        assert_eq!((convergence, balance), (Verdict::Fail, Verdict::Pass));
        assert!((norm - 0.05 * 2_f64.sqrt()).abs() < 1e-6, "{norm}");

        for node in [free, loaded] {
            let mut transferred = balanced.clone();
            transferred[node][2] += 0.05;
            transferred[root][2] -= 0.05;
            let (convergence, balance, norm) = verdicts(&case, &transferred);
            assert_eq!((convergence, balance), (Verdict::Fail, Verdict::Fail));
            assert!((norm - 0.05).abs() < 1e-5, "{norm}");
        }
    }
}

#[test]
fn only_constrained_axes_are_excluded() {
    let mut case = structured();
    let Setup::Solid(setup) = &mut case.setup else {
        unreachable!()
    };
    setup.supports[0].axes = [true, false, true];
    let held = setup.supports[0].nodes[4];
    let mut forces = equilibrium_forces(setup);
    forces[held][0] += 7.;
    let quiet = verdicts(&case, &forces).2;
    assert!(quiet < 1e-5, "{quiet}");
    forces[held][1] += 0.5;
    let norm = verdicts(&case, &forces).2;
    assert!((norm - 0.5).abs() < 1e-6, "{norm}");
}

#[test]
fn incomplete_printed_forces_are_refused() {
    let case = structured();
    let setup = solid(&case);
    let text = printed(&equilibrium_forces(setup));
    let work = tempfile::tempdir().unwrap();
    let file = work.path().join("beam.dat");
    assert!(calculix::read_equilibrium_residual(setup, work.path()).is_err());
    let last = text.trim_end().rfind('\n').unwrap();
    for broken in [
        String::new(),
        text[..last].to_owned(),
        text.repeat(2),
        text.replacen("0.000000E+00", "         NaN", 1),
        text.replacen("0.000000E+00", "************", 1),
        text.replacen("         1", "         2", 1),
    ] {
        std::fs::write(&file, broken).unwrap();
        assert!(calculix::read_equilibrium_residual(setup, work.path()).is_err());
    }
    let exponent = text.replacen("0.000000E+00", "1.000000-101", 1);
    std::fs::write(&file, exponent).unwrap();
    calculix::read_equilibrium_residual(setup, work.path()).unwrap();
}

const LOADS_N: [f64; 8] = [1e-9, 1e-6, 5e-5, 1., 100., 1e3, 1e6, 1e9];

fn loaded(force_n: f64) -> [PreparedCase; 2] {
    let CaseDocument::Structured(mut case) = structured().document else {
        unreachable!()
    };
    let Physics::Cantilever { tip_force_n, .. } = &mut case.physics else {
        unreachable!()
    };
    *tip_force_n = force_n;
    let root = tempfile::tempdir().unwrap();
    let mesh = test_meshes::template_beam_mesh(root.path());
    let document = Template::LinearCantilever
        .document()
        .replace("-100.0", &format!("{:e}", -force_n));
    let document = CaseDocument::parse(document.as_bytes()).unwrap();
    [
        PreparedCase::structured(case).unwrap(),
        PreparedCase::new(document, Some(&mesh), &Default::default()).unwrap(),
    ]
}

#[test]
fn a_zero_result_fails_and_an_equilibrium_passes_at_every_load() {
    for force_n in LOADS_N {
        for case in loaded(force_n) {
            let setup = solid(&case);
            let still = vec![[0.; 3]; setup.points.len()];
            let (convergence, balance, _) = verdicts(&case, &still);
            assert_eq!(
                (convergence, balance),
                (Verdict::Fail, Verdict::Fail),
                "zero result for {force_n} N"
            );
            let (convergence, balance, norm) = verdicts(&case, &equilibrium_forces(setup));
            assert_eq!(
                (convergence, balance),
                (Verdict::Pass, Verdict::Pass),
                "equilibrium at {force_n} N leaves {norm} N"
            );
        }
    }
}

#[test]
fn real_solves_pass_at_micronewton_and_kilonewton_loads() {
    for force_n in [1e-6, 1e3] {
        for case in loaded(force_n) {
            let Some(result) = solve(&case) else {
                return;
            };
            let report = &result.verification_report;
            let convergence = check(&report.checks, "fea.convergence");
            let balance = check(&report.checks, "fea.force-balance");
            println!(
                "{force_n:e} N: residual {:.3e} N, rounding {:.3e} N, limit {:.3e} N; net {:.3e} N, limit {:.3e} N",
                value(convergence, "equilibrium_residual_norm"),
                value(convergence, "output_rounding_norm"),
                value(convergence, "allowed_residual_norm"),
                value(balance, "net_force_norm"),
                value(balance, "allowed_net_force_norm"),
            );
            assert_eq!(report.verdict, Verdict::Pass, "{force_n} N");
        }
    }
}

#[test]
fn the_reference_load_keeps_its_limits_and_the_report_shows_them() {
    for (force_n, residual_n, net_n) in [(100., 0.001, 0.0101), (5e3, 0.05, 0.505)] {
        for case in loaded(force_n) {
            let checks = report(&case, &equilibrium_forces(solid(&case))).0.checks;
            for (id, quantity, version, limit) in [
                ("fea.convergence", "allowed_residual_norm", 3, residual_n),
                ("fea.force-balance", "allowed_net_force_norm", 2, net_n),
            ] {
                let check = check(&checks, id);
                assert_eq!(check.version, version);
                assert!((value(check, quantity) / limit - 1.).abs() < 1e-12);
            }
        }
    }
}

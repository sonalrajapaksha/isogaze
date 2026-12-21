use isogaze_core::operators::balance::{patch_mass_balance, sum_nodal_forces, surface_integral};

const ATOL: f64 = 1e-12;

fn agrees(actual: f64, expected: f64) {
    assert!((actual - expected).abs() <= ATOL, "{actual} != {expected}");
}

#[test]
fn integrates_signed_surface_flux_density_by_face_area() {
    let unit_patch = [(0.25, -2.0), (0.75, -2.0)];
    agrees(surface_integral(unit_patch).unwrap(), -2.0);
    assert_eq!(surface_integral([(0.0, 2.0)]), None);
    assert_eq!(surface_integral([(1.0, f64::INFINITY)]), None);
}

#[test]
fn reduces_signed_patch_fluxes_and_preserves_small_imbalance() {
    let balance = patch_mass_balance([-1e16, 0.25, 1e16]).unwrap();
    agrees(balance.inward, 1e16);
    agrees(balance.outward, 1e16);
    agrees(balance.net_outward, 0.25);
    assert_eq!(patch_mass_balance([]), None);
    assert_eq!(patch_mass_balance([f64::NAN]), None);
}

#[test]
fn sums_force_components_with_cancellation() {
    let total =
        sum_nodal_forces([[1e16, -2.0, 4.0], [1.0, 3.0, 0.0], [-1e16, -1.0, -1.0]]).unwrap();
    for (actual, expected) in total.into_iter().zip([1.0, 0.0, 3.0]) {
        agrees(actual, expected);
    }
    assert_eq!(sum_nodal_forces([[0.0, f64::NAN, 0.0]]), None);
    assert_eq!(sum_nodal_forces([]), None);
}

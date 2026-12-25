use super::SolidModel;
use crate::{
    calculix::{write_mesh, write_set},
    general::{
        CreepLaw, Hardening, HyperelasticLaw, HyperfoamLaw, Material, MaterialOrientation, Plastic,
        RateDependentLaw,
    },
};
use std::fmt::Write;

pub(crate) fn write_model_with_materials(
    model: &SolidModel,
    include_density: bool,
    umat_material_name: Option<&str>,
    stress_unit_pa: f64,
) -> String {
    let mut deck = String::new();
    write_mesh(&mut deck, &model.mesh.points, &model.mesh.elements);
    for (index, (case_body, body)) in model.case.bodies().iter().zip(&model.bodies).enumerate() {
        write_set(
            &mut deck,
            &format!("*ELSET,ELSET=SECTION{index}"),
            &body.elements,
        );
        let mat_name = umat_material_name
            .map(str::to_owned)
            .unwrap_or_else(|| format!("MATERIAL{index}"));
        writeln!(deck, "*MATERIAL,NAME={mat_name}").unwrap();
        let mut material = body.material.clone();
        if stress_unit_pa != 1. {
            if let Some(elastic) = &mut material.elastic {
                elastic.young_modulus_pa /= stress_unit_pa;
            }
            if let Some(CreepLaw::Norton {
                coefficient_a,
                stress_exponent_n,
                ..
            }) = &mut material.creep
            {
                *coefficient_a *= stress_unit_pa.powf(*stress_exponent_n);
            }
        }
        write_material_cards(&mut deck, &material, include_density);
        if let Some(ori) = case_body.orientation {
            write_orientation(&mut deck, index, ori);
            writeln!(
                deck,
                "*SOLID SECTION,ELSET=SECTION{index},MATERIAL={mat_name},ORIENTATION=ORI{index}"
            )
            .unwrap();
        } else {
            writeln!(
                deck,
                "*SOLID SECTION,ELSET=SECTION{index},MATERIAL={mat_name}"
            )
            .unwrap();
        }
    }
    deck
}

fn write_orientation(deck: &mut String, index: usize, ori: MaterialOrientation) {
    writeln!(
        deck,
        "*ORIENTATION,NAME=ORI{index}\n{:.10e},{:.10e},{:.10e},{:.10e},{:.10e},{:.10e}",
        ori.axis_1[0], ori.axis_1[1], ori.axis_1[2], ori.axis_2[0], ori.axis_2[1], ori.axis_2[2]
    )
    .unwrap();
}

pub(crate) fn write_material_cards(deck: &mut String, material: &Material, include_density: bool) {
    if let Some(law) = material.elastic {
        writeln!(
            deck,
            "*ELASTIC\n{:.10e},{:.10e}",
            law.young_modulus_pa, law.poisson_ratio
        )
        .unwrap();
    }
    if let Some(table) = &material.elastic_temperature {
        deck.push_str("*ELASTIC\n");
        for row in table {
            writeln!(
                deck,
                "{:.10e},{:.10e},{:.10e}",
                row.young_modulus_pa, row.poisson_ratio, row.temperature_k
            )
            .unwrap();
        }
    }
    if let Some(law) = material.orthotropic {
        writeln!(
            deck,
            "*ELASTIC,TYPE=ENGINEERING CONSTANTS\n{:.10e},{:.10e},{:.10e},{:.10e},{:.10e},{:.10e},{:.10e},{:.10e}\n{:.10e}",
            law.e1_pa,
            law.e2_pa,
            law.e3_pa,
            law.nu12,
            law.nu13,
            law.nu23,
            law.g12_pa,
            law.g13_pa,
            law.g23_pa
        )
        .unwrap();
    }
    if let Some(law) = material.anisotropic {
        let d = law.stiffness_pa;
        writeln!(
            deck,
            "*ELASTIC,TYPE=ANISO\n{:.10e},{:.10e},{:.10e},{:.10e},{:.10e},{:.10e},{:.10e},{:.10e}\n{:.10e},{:.10e},{:.10e},{:.10e},{:.10e},{:.10e},{:.10e},{:.10e}\n{:.10e},{:.10e},{:.10e},{:.10e},{:.10e}",
            d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7],
            d[8], d[9], d[10], d[11], d[12], d[13], d[14], d[15],
            d[16], d[17], d[18], d[19], d[20]
        )
        .unwrap();
    }
    if let Some(plastic) = &material.plastic {
        write_plastic_cards(deck, plastic);
    }
    if let Some(creep) = material.creep {
        match creep {
            CreepLaw::Norton {
                coefficient_a,
                stress_exponent_n,
                time_exponent_m,
            } => {
                writeln!(
                    deck,
                    "*CREEP,LAW=NORTON\n{coefficient_a:.10e},{stress_exponent_n:.10e},{time_exponent_m:.10e}"
                )
                .unwrap();
            }
        }
    }
    if let Some(rate) = material.rate_dependent {
        match rate {
            RateDependentLaw::PowerLaw {
                multiplier_d,
                exponent_p,
            } => {
                writeln!(
                    deck,
                    "*RATE DEPENDENT,TYPE=POWER LAW\n{multiplier_d:.10e},{exponent_p:.10e}"
                )
                .unwrap();
            }
        }
    }
    if let Some(hyper) = &material.hyperelastic {
        write_hyperelastic_cards(deck, hyper);
    }
    if let Some(foam) = &material.hyperfoam {
        write_hyperfoam_cards(deck, foam);
    }
    if let Some(user) = &material.user_law {
        write_user_material_cards(deck, &user.constants, user.state_variables);
    }
    if let Some(density) = material.density_kg_m3.filter(|_| include_density) {
        writeln!(deck, "*DENSITY\n{density:.10e}").unwrap();
    }
}

pub(crate) fn write_plastic_cards(deck: &mut String, law: &Plastic) {
    deck.push_str(match law.hardening {
        Hardening::Isotropic => "*PLASTIC\n",
        Hardening::Kinematic => "*PLASTIC,HARDENING=KINEMATIC\n",
        Hardening::Combined => "*PLASTIC,HARDENING=COMBINED\n",
    });
    for point in &law.curve {
        if let Some(t) = point.temperature_k {
            writeln!(
                deck,
                "{:.10e},{:.10e},{:.10e}",
                point.true_stress_pa, point.plastic_strain, t
            )
            .unwrap();
        } else {
            writeln!(
                deck,
                "{:.10e},{:.10e}",
                point.true_stress_pa, point.plastic_strain
            )
            .unwrap();
        }
    }
    if let Some(cyclic) = &law.cyclic_hardening {
        deck.push_str("*CYCLIC HARDENING\n");
        for point in cyclic {
            if let Some(t) = point.temperature_k {
                writeln!(
                    deck,
                    "{:.10e},{:.10e},{:.10e}",
                    point.true_stress_pa, point.plastic_strain, t
                )
                .unwrap();
            } else {
                writeln!(
                    deck,
                    "{:.10e},{:.10e}",
                    point.true_stress_pa, point.plastic_strain
                )
                .unwrap();
            }
        }
    }
}

fn write_hyperelastic_cards(deck: &mut String, law: &HyperelasticLaw) {
    match law {
        HyperelasticLaw::NeoHooke { c10_pa, d1_per_pa } => {
            writeln!(
                deck,
                "*HYPERELASTIC,NEO HOOKE\n{c10_pa:.10e},{d1_per_pa:.10e}"
            )
            .unwrap();
        }
        HyperelasticLaw::MooneyRivlin {
            c10_pa,
            c01_pa,
            d1_per_pa,
        } => {
            writeln!(
                deck,
                "*HYPERELASTIC,MOONEY-RIVLIN\n{c10_pa:.10e},{c01_pa:.10e},{d1_per_pa:.10e}"
            )
            .unwrap();
        }
        HyperelasticLaw::Yeoh {
            c10_pa,
            c20_pa,
            c30_pa,
            d1_per_pa,
            d2_per_pa,
            d3_per_pa,
        } => {
            writeln!(
                deck,
                "*HYPERELASTIC,YEOH\n{c10_pa:.10e},{c20_pa:.10e},{c30_pa:.10e},{d1_per_pa:.10e},{d2_per_pa:.10e},{d3_per_pa:.10e}"
            )
            .unwrap();
        }
        HyperelasticLaw::Ogden { terms } => {
            writeln!(deck, "*HYPERELASTIC,OGDEN,N={}", terms.len()).unwrap();
            let mut values = Vec::with_capacity(terms.len() * 3);
            for term in terms {
                values.push(term.mu_pa);
                values.push(term.alpha);
            }
            for term in terms {
                values.push(term.d_per_pa);
            }
            write_csv_chunks(deck, &values, 8);
        }
        HyperelasticLaw::ArrudaBoyce {
            mu_pa,
            lambda_m,
            d_per_pa,
        } => {
            writeln!(
                deck,
                "*HYPERELASTIC,ARRUDA-BOYCE\n{mu_pa:.10e},{lambda_m:.10e},{d_per_pa:.10e}"
            )
            .unwrap();
        }
    }
}

fn write_hyperfoam_cards(deck: &mut String, law: &HyperfoamLaw) {
    let pair;
    let terms = if let [term] = law.terms.as_slice() {
        let mut half = *term;
        half.mu_pa *= 0.5;
        pair = [half, half];
        &pair[..]
    } else {
        law.terms.as_slice()
    };
    writeln!(deck, "*HYPERFOAM,N={}", terms.len()).unwrap();
    let mut values = Vec::with_capacity(terms.len() * 3);
    for term in terms {
        values.push(term.mu_pa);
        values.push(term.alpha);
    }
    for term in terms {
        values.push(term.beta / (1. + 2. * term.beta));
    }
    write_csv_chunks(deck, &values, 8);
}

fn write_user_material_cards(deck: &mut String, constants: &[f64], state_variables: u32) {
    writeln!(deck, "*USER MATERIAL,CONSTANTS={}", constants.len()).unwrap();
    write_csv_chunks(deck, constants, 8);
    if state_variables > 0 {
        writeln!(deck, "*DEPVAR\n{state_variables}").unwrap();
    }
}

fn write_csv_chunks(deck: &mut String, values: &[f64], per_line: usize) {
    for chunk in values.chunks(per_line) {
        let line: Vec<String> = chunk.iter().map(|v| format!("{v:.10e}")).collect();
        writeln!(deck, "{}", line.join(",")).unwrap();
    }
}

pub fn hyperelastic_uniaxial_true_stress(law: &HyperelasticLaw, lambda: f64) -> f64 {
    let i1 = lambda * lambda + 2. / lambda;
    match law {
        HyperelasticLaw::NeoHooke { c10_pa, .. } => 2. * c10_pa * (lambda * lambda - 1. / lambda),
        HyperelasticLaw::MooneyRivlin { c10_pa, c01_pa, .. } => {
            2. * (c10_pa + c01_pa / lambda) * (lambda * lambda - 1. / lambda)
        }
        HyperelasticLaw::Yeoh {
            c10_pa,
            c20_pa,
            c30_pa,
            ..
        } => {
            let dw = c10_pa + 2. * c20_pa * (i1 - 3.) + 3. * c30_pa * (i1 - 3.).powi(2);
            2. * (lambda * lambda - 1. / lambda) * dw
        }
        HyperelasticLaw::Ogden { terms } => terms
            .iter()
            .map(|t| {
                if t.alpha.abs() < 1e-12 {
                    0.
                } else {
                    (2. * t.mu_pa / t.alpha) * (lambda.powf(t.alpha) - lambda.powf(-0.5 * t.alpha))
                }
            })
            .sum(),
        HyperelasticLaw::ArrudaBoyce {
            mu_pa, lambda_m, ..
        } => {
            let lm2 = lambda_m * lambda_m;
            let dw = mu_pa
                * (0.5
                    + 2. * i1 / (20. * lm2)
                    + 3. * 11. * i1 * i1 / (1050. * lm2 * lm2)
                    + 4. * 19. * i1.powi(3) / (7000. * lm2.powi(3))
                    + 5. * 519. * i1.powi(4) / (673_750. * lm2.powi(4)));
            2. * (lambda * lambda - 1. / lambda) * dw
        }
    }
}

pub fn hyperelastic_biaxial_true_stress(law: &HyperelasticLaw, lambda: f64) -> f64 {
    let i1 = 2. * lambda * lambda + lambda.powi(-4);
    match law {
        HyperelasticLaw::NeoHooke { c10_pa, .. } => {
            2. * c10_pa * (lambda * lambda - lambda.powi(-4))
        }
        HyperelasticLaw::MooneyRivlin { c10_pa, c01_pa, .. } => {
            2. * (c10_pa + c01_pa * lambda * lambda) * (lambda * lambda - lambda.powi(-4))
        }
        HyperelasticLaw::Yeoh {
            c10_pa,
            c20_pa,
            c30_pa,
            ..
        } => {
            let dw = c10_pa + 2. * c20_pa * (i1 - 3.) + 3. * c30_pa * (i1 - 3.).powi(2);
            2. * (lambda * lambda - lambda.powi(-4)) * dw
        }
        HyperelasticLaw::Ogden { terms } => terms
            .iter()
            .map(|t| {
                if t.alpha.abs() < 1e-12 {
                    0.
                } else {
                    (2. * t.mu_pa / t.alpha) * (lambda.powf(t.alpha) - lambda.powf(-2. * t.alpha))
                }
            })
            .sum(),
        HyperelasticLaw::ArrudaBoyce {
            mu_pa, lambda_m, ..
        } => {
            let lm2 = lambda_m * lambda_m;
            let dw = mu_pa
                * (0.5
                    + 2. * i1 / (20. * lm2)
                    + 3. * 11. * i1 * i1 / (1050. * lm2 * lm2)
                    + 4. * 19. * i1.powi(3) / (7000. * lm2.powi(3))
                    + 5. * 519. * i1.powi(4) / (673_750. * lm2.powi(4)));
            2. * (lambda * lambda - lambda.powi(-4)) * dw
        }
    }
}

pub fn hyperelastic_planar_shear_true_stress(law: &HyperelasticLaw, lambda: f64) -> f64 {
    let i1 = lambda * lambda + 1. + lambda.powi(-2);
    match law {
        HyperelasticLaw::NeoHooke { c10_pa, .. } => {
            2. * c10_pa * (lambda * lambda - lambda.powi(-2))
        }
        HyperelasticLaw::MooneyRivlin { c10_pa, c01_pa, .. } => {
            2. * (c10_pa + c01_pa) * (lambda * lambda - lambda.powi(-2))
        }
        HyperelasticLaw::Yeoh {
            c10_pa,
            c20_pa,
            c30_pa,
            ..
        } => {
            let dw = c10_pa + 2. * c20_pa * (i1 - 3.) + 3. * c30_pa * (i1 - 3.).powi(2);
            2. * (lambda * lambda - lambda.powi(-2)) * dw
        }
        HyperelasticLaw::Ogden { terms } => terms
            .iter()
            .map(|t| {
                if t.alpha.abs() < 1e-12 {
                    0.
                } else {
                    (2. * t.mu_pa / t.alpha) * (lambda.powf(t.alpha) - lambda.powf(-t.alpha))
                }
            })
            .sum(),
        HyperelasticLaw::ArrudaBoyce {
            mu_pa, lambda_m, ..
        } => {
            let lm2 = lambda_m * lambda_m;
            let dw = mu_pa
                * (0.5
                    + 2. * i1 / (20. * lm2)
                    + 3. * 11. * i1 * i1 / (1050. * lm2 * lm2)
                    + 4. * 19. * i1.powi(3) / (7000. * lm2.powi(3))
                    + 5. * 519. * i1.powi(4) / (673_750. * lm2.powi(4)));
            2. * (lambda * lambda - lambda.powi(-2)) * dw
        }
    }
}

pub fn check_hyperelastic_drucker_stability(
    law: &HyperelasticLaw,
    stretch_range: [f64; 2],
) -> (bool, String) {
    let lo = stretch_range[0].max(0.2);
    let hi = stretch_range[1].max(lo + 0.05);
    let steps = 40;
    type StressPath = fn(&HyperelasticLaw, f64) -> f64;
    let modes: [(&str, StressPath); 3] = [
        ("uniaxial", hyperelastic_uniaxial_true_stress),
        ("equibiaxial", hyperelastic_biaxial_true_stress),
        ("planar shear", hyperelastic_planar_shear_true_stress),
    ];
    for (label, eval) in modes {
        let mut prev_s = eval(law, lo);
        for i in 1..=steps {
            let lam = lo + (hi - lo) * (i as f64 / steps as f64);
            let s = eval(law, lam);
            if !s.is_finite() || s < prev_s - 1e-6 * prev_s.abs().max(1.) {
                return (
                    false,
                    format!(
                        "Hyperelastic law fails Drucker stability in {label} deformation near stretch {lam:.3}."
                    ),
                );
            }
            prev_s = s;
        }
    }
    (
        true,
        format!(
            "Hyperelastic law satisfies Drucker stability across [{lo:.2}, {hi:.2}] in uniaxial, equibiaxial and planar shear."
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RegionName;
    use crate::general::{
        AnisotropicElastic, Elastic, ElasticTemperaturePoint, HyperfoamTerm, OgdenTerm,
        OrthotropicElastic, PronyTerm, UserLawSource, UserMaterialLaw, ViscoelasticLaw, YieldPoint,
    };

    fn empty_material() -> Material {
        Material {
            name: RegionName::new("name", "m").unwrap(),
            density_kg_m3: None,
            elastic: None,
            plastic: None,
            thermal: None,
            expansion: None,
            fluid: None,
            fatigue: None,
            origin: None,
            elastic_temperature: None,
            orthotropic: None,
            anisotropic: None,
            creep: None,
            rate_dependent: None,
            hyperelastic: None,
            hyperfoam: None,
            viscoelastic: None,
            user_law: None,
        }
    }

    #[test]
    fn writes_all_calculix_material_law_cards() {
        let mut m = empty_material();
        m.elastic_temperature = Some(vec![
            ElasticTemperaturePoint {
                temperature_k: 293.,
                young_modulus_pa: 2.1e11,
                poisson_ratio: 0.3,
            },
            ElasticTemperaturePoint {
                temperature_k: 593.,
                young_modulus_pa: 1.5e11,
                poisson_ratio: 0.31,
            },
        ]);
        let mut s = String::new();
        write_material_cards(&mut s, &m, false);
        assert!(s.contains("*ELASTIC\n2.1000000000e11,3.0000000000e-1,2.9300000000e2"));

        let mut ortho = empty_material();
        ortho.orthotropic = Some(OrthotropicElastic {
            e1_pa: 1.4e11,
            e2_pa: 1e10,
            e3_pa: 1e10,
            nu12: 0.3,
            nu13: 0.3,
            nu23: 0.4,
            g12_pa: 5e9,
            g13_pa: 5e9,
            g23_pa: 3.5e9,
        });
        s.clear();
        write_material_cards(&mut s, &ortho, false);
        assert!(s.contains("*ELASTIC,TYPE=ENGINEERING CONSTANTS"));

        let mut aniso = empty_material();
        aniso.anisotropic = Some(AnisotropicElastic {
            stiffness_pa: [1e11; 21],
        });
        s.clear();
        write_material_cards(&mut s, &aniso, false);
        assert!(s.contains("*ELASTIC,TYPE=ANISO"));

        let mut comb = empty_material();
        comb.elastic = Some(Elastic {
            young_modulus_pa: 2e11,
            poisson_ratio: 0.3,
        });
        comb.plastic = Some(Plastic {
            hardening: Hardening::Combined,
            curve: vec![YieldPoint {
                plastic_strain: 0.,
                true_stress_pa: 2e8,
                temperature_k: None,
            }],
            cyclic_hardening: Some(vec![YieldPoint {
                plastic_strain: 0.,
                true_stress_pa: 2e8,
                temperature_k: None,
            }]),
        });
        comb.rate_dependent = Some(RateDependentLaw::PowerLaw {
            multiplier_d: 40.,
            exponent_p: 5.,
        });
        s.clear();
        write_material_cards(&mut s, &comb, false);
        assert!(s.contains("*PLASTIC,HARDENING=COMBINED"));
        assert!(s.contains("*CYCLIC HARDENING"));
        assert!(s.contains("*RATE DEPENDENT,TYPE=POWER LAW"));

        let mut ogden = empty_material();
        ogden.hyperelastic = Some(HyperelasticLaw::Ogden {
            terms: vec![OgdenTerm {
                mu_pa: 1e6,
                alpha: 2.,
                d_per_pa: 2e-8,
            }],
        });
        s.clear();
        write_material_cards(&mut s, &ogden, false);
        assert!(s.contains("*HYPERELASTIC,OGDEN,N=1"));

        let mut foam = empty_material();
        foam.hyperfoam = Some(HyperfoamLaw {
            terms: vec![HyperfoamTerm {
                mu_pa: 5e5,
                alpha: 2.,
                beta: 0.25,
            }],
        });
        s.clear();
        write_material_cards(&mut s, &foam, false);
        assert!(s.contains("*HYPERFOAM,N=2"));
        assert!(s.contains("1.6666666667e-1"));

        let mut visco = empty_material();
        visco.elastic = Some(Elastic {
            young_modulus_pa: 1e9,
            poisson_ratio: 0.3,
        });
        visco.viscoelastic = Some(ViscoelasticLaw {
            prony: vec![PronyTerm {
                shear_ratio_g: 0.99,
                bulk_ratio_k: 0.,
                relaxation_time_s: 10.,
            }],
        });
        s.clear();
        write_material_cards(&mut s, &visco, false);
        assert!(!s.contains("*CREEP"));

        let mut user = empty_material();
        user.user_law = Some(UserMaterialLaw {
            name: RegionName::new("name", "custom").unwrap(),
            source: UserLawSource::CalculixUmat {
                code: "void umat_() {}".into(),
            },
            constants: vec![2e11, 0.3],
            state_variables: 4,
        });
        s.clear();
        write_material_cards(&mut s, &user, false);
        assert!(s.contains("*USER MATERIAL,CONSTANTS=2"));
        assert!(s.contains("*DEPVAR\n4"));
    }

    #[test]
    fn drucker_stability_catches_unstable_yeoh_and_passes_stable_laws() {
        let stable = HyperelasticLaw::NeoHooke {
            c10_pa: 5e5,
            d1_per_pa: 2e-8,
        };
        assert!(check_hyperelastic_drucker_stability(&stable, [0.5, 2.5]).0);

        let unstable = HyperelasticLaw::Yeoh {
            c10_pa: 4e5,
            c20_pa: -5e5,
            c30_pa: 0.,
            d1_per_pa: 2e-8,
            d2_per_pa: 0.,
            d3_per_pa: 0.,
        };
        assert!(!check_hyperelastic_drucker_stability(&unstable, [0.5, 2.5]).0);
    }
}

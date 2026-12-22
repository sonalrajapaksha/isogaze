use isogaze_verify::{CfdInputs, FeaInputs, SolverLogSummary};

pub fn cfd() -> CfdInputs {
    CfdInputs {
        residual_history: Default::default(),
        exempt_residuals: Default::default(),
        monitor_history: Default::default(),
        mesh: None,
        patch_fluxes: Vec::new(),
        expected_patches: Vec::new(),
        fields: Vec::new(),
        reference: None,
        reference_quantity: None,
        reference_section: None,
        accuracy: None,
    }
}

pub fn fea() -> FeaInputs {
    FeaInputs {
        solver: SolverLogSummary { converged: None },
        equilibrium_residual: None,
        mesh: None,
        reactions: Vec::new(),
        applied_loads: Vec::new(),
        load_regions: Vec::new(),
        constraint_regions: Vec::new(),
        rigid_body_modes_constrained: None,
        beam_length_m: 1.0,
        fields: Vec::new(),
        reference: None,
        reference_beam: None,
        accuracy: None,
        root_stress_pa: Some(6e6),
    }
}

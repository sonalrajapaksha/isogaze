#[derive(Clone, Debug, PartialEq)]
pub struct FlowOpening {
    pub name: String,
    pub area_m2: f64,
    pub mean_pressure_pa: f64,
    pub outward_flow_m3_s: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BoundaryFlow {
    pub inlet: FlowOpening,
    pub outlet: FlowOpening,
    pub pressure_drop_pa: f64,
    pub net_outward_flow_m3_s: Option<f64>,
    pub relative_imbalance: Option<f64>,
}

pub fn boundary_flow(mut inlet: FlowOpening, mut outlet: FlowOpening) -> Option<BoundaryFlow> {
    let valid = |opening: &FlowOpening| {
        !opening.name.trim().is_empty()
            && opening.area_m2.is_finite()
            && opening.area_m2 > 0.0
            && opening.mean_pressure_pa.is_finite()
    };
    if !valid(&inlet) || !valid(&outlet) || inlet.name == outlet.name {
        return None;
    }
    let pressure_drop_pa = inlet.mean_pressure_pa - outlet.mean_pressure_pa;
    if !pressure_drop_pa.is_finite() {
        return None;
    }
    inlet.outward_flow_m3_s = inlet.outward_flow_m3_s.filter(|q| q.is_finite());
    outlet.outward_flow_m3_s = outlet.outward_flow_m3_s.filter(|q| q.is_finite());
    let flows = inlet.outward_flow_m3_s.zip(outlet.outward_flow_m3_s);
    let net_outward_flow_m3_s = flows.map(|(a, b)| a + b).filter(|q| q.is_finite());
    let relative_imbalance = flows.and_then(|(a, b)| {
        let scale = a.abs().max(b.abs());
        (scale > 0.0).then(|| (a / scale + b / scale).abs())
    });
    Some(BoundaryFlow {
        inlet,
        outlet,
        pressure_drop_pa,
        net_outward_flow_m3_s,
        relative_imbalance,
    })
}

use crate::shape::{Element, Functions};
use std::sync::OnceLock;

const LINE: [(f64, f64); 4] = [
    (0.069_431_844_202_973_71, 0.173_927_422_568_726_92),
    (0.330_009_478_207_571_86, 0.326_072_577_431_273_07),
    (0.669_990_521_792_428_1, 0.326_072_577_431_273_07),
    (0.930_568_155_797_026_2, 0.173_927_422_568_726_92),
];
const TRIANGLE_PAIRS: [(f64, f64); 2] = [
    (0.249_286_745_170_910_42, 0.116_786_275_726_379_36),
    (0.063_089_014_491_502_22, 0.050_844_906_370_206_81),
];
const TRIANGLE_REST: ([f64; 2], f64) = (
    [0.053_145_049_844_816_94, 0.310_352_451_033_784_4],
    0.082_851_075_618_373_57,
);
const TETRAHEDRON_CORNERS: [(f64, f64); 2] = [
    (0.310_885_919_263_300_6, 0.112_687_925_718_015_85),
    (0.092_735_250_310_891_22, 0.073_493_043_116_361_94),
];
const TETRAHEDRON_EDGES: (f64, f64) = (0.045_503_704_125_649_64, 0.042_546_020_777_081_46);

type Rule = Vec<(Functions, f64)>;

pub(super) fn rule(element: &'static Element) -> &'static Rule {
    static RULES: [OnceLock<Rule>; 30] = [const { OnceLock::new() }; 30];
    RULES[usize::from(element.cell_type)].get_or_init(|| {
        places(element)
            .into_iter()
            .map(|(at, weight)| (element.functions(at), weight))
            .collect()
    })
}

fn places(element: &Element) -> Vec<([f64; 3], f64)> {
    let line = || LINE.into_iter();
    match (element.dimension, element.corners) {
        (1, _) => line().map(|(r, w)| ([r, 0.0, 0.0], w)).collect(),
        (2, 3) => triangle()
            .into_iter()
            .map(|([r, s], w)| ([r, s, 0.0], w))
            .collect(),
        (2, _) => line()
            .flat_map(|(r, u)| line().map(move |(s, v)| ([r, s, 0.0], u * v)))
            .collect(),
        (_, 4) => tetrahedron(),
        (_, 6) => triangle()
            .into_iter()
            .flat_map(|([r, s], u)| line().map(move |(t, v)| ([r, s, t], u * v)))
            .collect(),
        _ => line()
            .flat_map(|(r, u)| {
                line().flat_map(move |(s, v)| line().map(move |(t, w)| ([r, s, t], u * v * w)))
            })
            .collect(),
    }
}

fn triangle() -> Vec<([f64; 2], f64)> {
    let mut places = Vec::with_capacity(12);
    for (a, weight) in TRIANGLE_PAIRS {
        let b = 1.0 - 2.0 * a;
        places.extend([[a, a], [a, b], [b, a]].map(|at| (at, 0.5 * weight)));
    }
    let ([a, b], weight) = TRIANGLE_REST;
    let c = 1.0 - a - b;
    places.extend([[a, b], [b, a], [a, c], [c, a], [b, c], [c, b]].map(|at| (at, 0.5 * weight)));
    places
}

fn tetrahedron() -> Vec<([f64; 3], f64)> {
    let mut places = Vec::with_capacity(14);
    for (a, weight) in TETRAHEDRON_CORNERS {
        let b = 1.0 - 3.0 * a;
        places.extend([[a, a, a], [b, a, a], [a, b, a], [a, a, b]].map(|at| (at, weight / 6.0)));
    }
    let (a, weight) = TETRAHEDRON_EDGES;
    let b = 0.5 - a;
    places.extend(
        [
            [a, a, b],
            [a, b, a],
            [b, a, a],
            [a, b, b],
            [b, a, b],
            [b, b, a],
        ]
        .map(|at| (at, weight / 6.0)),
    );
    places
}

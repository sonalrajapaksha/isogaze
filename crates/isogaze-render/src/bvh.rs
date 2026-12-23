use isogaze_core::graph::CancellationToken;

const LEAF: usize = 4;
const BINS: usize = 12;
const DEEPEST: usize = 60;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Bounds {
    low: [f32; 3],
    high: [f32; 3],
}

impl Bounds {
    const EMPTY: Self = Self {
        low: [f32::INFINITY; 3],
        high: [f32::NEG_INFINITY; 3],
    };

    pub(crate) fn of(points: &[[f32; 3]]) -> Self {
        points.iter().fold(Self::EMPTY, |bounds, &point| {
            bounds.with(Self {
                low: point,
                high: point,
            })
        })
    }

    fn with(self, other: Self) -> Self {
        Self {
            low: std::array::from_fn(|axis| self.low[axis].min(other.low[axis])),
            high: std::array::from_fn(|axis| self.high[axis].max(other.high[axis])),
        }
    }

    fn center(&self) -> [f32; 3] {
        std::array::from_fn(|axis| 0.5 * (self.low[axis] + self.high[axis]))
    }

    fn area(&self) -> f32 {
        let [x, y, z] = std::array::from_fn(|axis| (self.high[axis] - self.low[axis]).max(0.0));
        x * y + y * z + z * x
    }

    fn entry(&self, ray: &Ray, limit: f32) -> f32 {
        let mut near = 0.0_f32;
        let mut far = limit;
        for axis in 0..3 {
            let a = (self.low[axis] - ray.origin[axis]) * ray.inverse[axis];
            let b = (self.high[axis] - ray.origin[axis]) * ray.inverse[axis];
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
        if near <= far * 1.000_001 {
            near
        } else {
            f32::INFINITY
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Ray {
    pub(crate) origin: [f32; 3],
    pub(crate) direction: [f32; 3],
    inverse: [f32; 3],
}

impl Ray {
    pub(crate) fn new(origin: [f32; 3], direction: [f32; 3]) -> Self {
        Self {
            origin,
            direction,
            inverse: direction.map(|part| {
                1.0 / if part.abs() < 1e-12 {
                    1e-12_f32.copysign(part)
                } else {
                    part
                }
            }),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Node {
    bounds: Bounds,
    first: u32,
    count: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct Bvh {
    nodes: Vec<Node>,
    items: Vec<u32>,
}

impl Bvh {
    pub(crate) const BYTES_PER_ITEM: u64 = 48;

    pub(crate) fn build(
        bounds: impl Fn(usize) -> Bounds,
        count: usize,
        cancellation: &CancellationToken,
    ) -> Option<Self> {
        let mut items: Vec<u32> = (0..count as u32).collect();
        let mut nodes = vec![Node {
            bounds: Bounds::EMPTY,
            first: 0,
            count: count as u32,
        }];
        let mut waiting = vec![(0_usize, 0_usize)];
        while let Some((index, depth)) = waiting.pop() {
            if cancellation.is_cancelled() {
                return None;
            }
            let first = nodes[index].first as usize;
            let part = &mut items[first..first + nodes[index].count as usize];
            let mut whole = Bounds::EMPTY;
            let mut centers = Bounds::EMPTY;
            for &item in part.iter() {
                let item = bounds(item as usize);
                whole = whole.with(item);
                centers = centers.with(Bounds::of(&[item.center()]));
            }
            nodes[index].bounds = whole;
            if part.len() <= LEAF || depth >= DEEPEST {
                continue;
            }
            let Some(middle) = split(part, &bounds, &whole, &centers) else {
                continue;
            };
            let left = nodes.len();
            for (first, count) in [(first, middle), (first + middle, part.len() - middle)] {
                nodes.push(Node {
                    bounds: Bounds::EMPTY,
                    first: first as u32,
                    count: count as u32,
                });
            }
            nodes[index].first = left as u32;
            nodes[index].count = 0;
            waiting.extend([(left, depth + 1), (left + 1, depth + 1)]);
        }
        Some(Self { nodes, items })
    }

    pub(crate) fn visit(&self, ray: &Ray, limit: f32, mut test: impl FnMut(u32, f32) -> f32) {
        let mut limit = limit;
        let mut waiting = [(0_u32, 0.0_f32); DEEPEST + 4];
        let mut left = 1;
        waiting[0] = (0, self.nodes[0].bounds.entry(ray, limit));
        while left > 0 {
            left -= 1;
            let (index, entry) = waiting[left];
            if entry > limit || entry == f32::INFINITY {
                continue;
            }
            let node = &self.nodes[index as usize];
            if node.count > 0 {
                let first = node.first as usize;
                for &item in &self.items[first..first + node.count as usize] {
                    limit = test(item, limit);
                }
            } else if node.first > 0 {
                let children = [node.first, node.first + 1]
                    .map(|child| (child, self.nodes[child as usize].bounds.entry(ray, limit)));
                let far = usize::from(children[1].1 >= children[0].1);
                waiting[left] = children[far];
                waiting[left + 1] = children[1 - far];
                left += 2;
            }
        }
    }
}

fn split(
    items: &mut [u32],
    bounds: &impl Fn(usize) -> Bounds,
    whole: &Bounds,
    centers: &Bounds,
) -> Option<usize> {
    let extent: [f32; 3] = std::array::from_fn(|axis| centers.high[axis] - centers.low[axis]);
    let axis = (0..3).max_by(|&a, &b| extent[a].total_cmp(&extent[b]))?;
    if extent[axis] <= 0.0 {
        return None;
    }
    let scale = BINS as f32 / extent[axis];
    let bin_of = |item: &Bounds| {
        (((item.center()[axis] - centers.low[axis]) * scale) as usize).min(BINS - 1)
    };
    let mut bins = [(Bounds::EMPTY, 0_usize); BINS];
    for &item in items.iter() {
        let item = bounds(item as usize);
        let bin = &mut bins[bin_of(&item)];
        *bin = (bin.0.with(item), bin.1 + 1);
    }
    let sweep = |order: &mut dyn Iterator<Item = usize>| {
        let mut cost = [0.0_f32; BINS];
        let mut sum = (Bounds::EMPTY, 0);
        for bin in order {
            sum = (sum.0.with(bins[bin].0), sum.1 + bins[bin].1);
            cost[bin] = if sum.1 == 0 {
                0.0
            } else {
                sum.0.area() * sum.1 as f32
            };
        }
        cost
    };
    let before = sweep(&mut (0..BINS));
    let after = sweep(&mut (0..BINS).rev());
    let best = (1..BINS)
        .min_by(|&a, &b| (before[a - 1] + after[a]).total_cmp(&(before[b - 1] + after[b])))?;
    if items.len() <= 4 * LEAF
        && before[best - 1] + after[best] >= whole.area() * (items.len() as f32 - 1.0)
    {
        return None;
    }
    let mut middle = 0;
    for index in 0..items.len() {
        if bin_of(&bounds(items[index] as usize)) < best {
            items.swap(index, middle);
            middle += 1;
        }
    }
    if middle == 0 || middle == items.len() {
        let half = items.len() / 2;
        items.select_nth_unstable_by(half, |&a, &b| {
            let at = |item: u32| bounds(item as usize).center()[axis];
            at(a).total_cmp(&at(b))
        });
        return Some(half);
    }
    Some(middle)
}

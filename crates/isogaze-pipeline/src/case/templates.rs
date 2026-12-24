#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Template {
    LaminarPipe,
    LinearCantilever,
}

impl Template {
    pub const ALL: [Self; 2] = [Self::LaminarPipe, Self::LinearCantilever];

    pub const fn name(self) -> &'static str {
        match self {
            Self::LaminarPipe => "laminar-pipe",
            Self::LinearCantilever => "linear-cantilever",
        }
    }

    pub const fn capability(self) -> &'static str {
        match self {
            Self::LaminarPipe => "laminar-duct-flow",
            Self::LinearCantilever => "linear-static-solid",
        }
    }

    pub const fn document(self) -> &'static str {
        match self {
            Self::LaminarPipe => include_str!("../../templates/laminar-pipe.json"),
            Self::LinearCantilever => include_str!("../../templates/linear-cantilever.json"),
        }
    }
}

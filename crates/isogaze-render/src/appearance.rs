pub const LIGHT_VIEWPORT: [u8; 4] = [0xc8, 0xca, 0xcd, 0xff];
pub const DARK_VIEWPORT: [u8; 4] = [0x52, 0x55, 0x5a, 0xff];

#[derive(Clone, Copy)]
pub struct PanelColors {
    pub panel: [u8; 3],
    pub ink: [u8; 3],
    pub secondary: [u8; 3],
    pub divider: [u8; 3],
}

pub const LIGHT_PANEL: PanelColors = PanelColors {
    panel: [0xf5; 3],
    ink: [0x1a; 3],
    secondary: [0x52; 3],
    divider: [0xd4; 3],
};

pub const DARK_PANEL: PanelColors = PanelColors {
    panel: [0x22; 3],
    ink: [0xf0; 3],
    secondary: [0xa8; 3],
    divider: [0x38; 3],
};

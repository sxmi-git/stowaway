//! Colours, and the sets of them: light and dark, of slate and of frosted glass.

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Colour {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Colour {
    pub const NONE: Colour = Colour { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
    pub const WHITE: Colour = Colour::hex(0xffffff);

    pub const fn hex(n: u32) -> Colour {
        Colour { r: ((n >> 16) & 255) as f32 / 255.0, g: ((n >> 8) & 255) as f32 / 255.0, b: (n & 255) as f32 / 255.0, a: 1.0 }
    }

    /// The same colour, see-through.
    pub fn a(self, a: f32) -> Colour {
        Colour { a: self.a * a, ..self }
    }

    /// Part of the way to another colour.
    pub fn mix(self, to: Colour, by: f32) -> Colour {
        let part = |from: f32, to: f32| from + (to - from) * by;
        Colour { r: part(self.r, to.r), g: part(self.g, to.g), b: part(self.b, to.b), a: part(self.a, to.a) }
    }

    /// As it is written down in pictures: blue, green, red and how solid.
    pub fn bytes(self) -> [u8; 4] {
        let part = |v: f32| (v * self.a * 255.0 + 0.5) as u8;
        [part(self.b), part(self.g), part(self.r), part(1.0)]
    }

    /// Darker below 1, lighter above it.
    pub fn shade(self, by: f32) -> Colour {
        let part = |c: f32| if by < 1.0 { c * by } else { c + (1.0 - c) * (by - 1.0) };
        Colour { r: part(self.r), g: part(self.g), b: part(self.b), a: self.a }
    }
}

/// Colours come from slate and what grows or forms on it: lichen for safe, sand
/// for your call, iron for leave alone.
#[derive(Clone, Copy, PartialEq)]
pub struct Slate {
    pub dark: bool,
    /// Panes of frosted glass in place of slate. What is behind them shines
    /// through, so their colours are see-through.
    pub glass: bool,
    /// What lies over the page: boxes, menus and cards.
    pub sheet: Colour,
    pub ground: Colour,
    pub panel: Colour,
    pub raised: Colour,
    pub edge: Colour,
    /// Where light catches the top of a panel.
    pub lip: Colour,
    pub ink: Colour,
    pub soft: Colour,
    pub press: Colour,
    pub press_ink: Colour,
    pub safe: Colour,
    pub yours: Colour,
    pub keep: Colour,
    pub unknown: Colour,
    /// For buttons that delete, and for folders. These stay as they are when
    /// somebody chooses other colours for the stack.
    pub risk: Colour,
    pub folder: Colour,
    /// For what was deleted and is still shown.
    pub gone: Colour,
    /// For tags.
    pub hues: [Colour; 6],
    /// The shadow close to a panel and the one around it.
    pub shade: [Colour; 2],
}

pub const LIGHT: Slate = Slate {
    dark: false,
    glass: false,
    sheet: Colour::hex(0xf9fafb),
    ground: Colour::hex(0xdadfe4),
    panel: Colour::hex(0xedf0f2),
    raised: Colour::hex(0xf9fafb),
    edge: Colour::hex(0xc3cbd2),
    lip: Colour::hex(0xffffff),
    ink: Colour::hex(0x1f272e),
    soft: Colour::hex(0x55626d),
    press: Colour::hex(0x38536a),
    press_ink: Colour::hex(0xffffff),
    safe: Colour::hex(0x74a388),
    yours: Colour::hex(0xbba57a),
    keep: Colour::hex(0xb27a6f),
    unknown: Colour::hex(0x8597a6),
    risk: Colour::hex(0xb27a6f),
    folder: Colour::hex(0xbba57a),
    gone: Colour::hex(0xb23a2e),
    hues: [
        Colour::hex(0x5b87ad),
        Colour::hex(0x5f9a78),
        Colour::hex(0xb3924f),
        Colour::hex(0x8f76a8),
        Colour::hex(0xb06f62),
        Colour::hex(0x4f9696),
    ],
    shade: [see_through(0x1e2d3c, 0.12), see_through(0x1e2d3c, 0.09)],
};

pub const DARK: Slate = Slate {
    dark: true,
    glass: false,
    sheet: Colour::hex(0x303943),
    ground: Colour::hex(0x1d2329),
    panel: Colour::hex(0x262d35),
    raised: Colour::hex(0x303943),
    edge: Colour::hex(0x3a454f),
    lip: Colour::hex(0x3b4650),
    ink: Colour::hex(0xe8ecef),
    soft: Colour::hex(0x9fadb8),
    press: Colour::hex(0xa7c0d3),
    press_ink: Colour::hex(0x18212a),
    safe: Colour::hex(0x83b598),
    yours: Colour::hex(0xb9a57c),
    keep: Colour::hex(0xb97f73),
    unknown: Colour::hex(0x7f93a4),
    risk: Colour::hex(0xb97f73),
    folder: Colour::hex(0xb9a57c),
    gone: Colour::hex(0xee7f70),
    hues: [
        Colour::hex(0x84b0d6),
        Colour::hex(0x86c4a0),
        Colour::hex(0xd8b973),
        Colour::hex(0xb9a0d3),
        Colour::hex(0xdc9688),
        Colour::hex(0x7cc4c4),
    ],
    shade: [see_through(0x000000, 0.25), see_through(0x000000, 0.2)],
};

/// The ground is for where nothing can shine through.
pub const GLASS_LIGHT: Slate = Slate {
    glass: true,
    sheet: see_through(0xffffff, 0.8),
    ground: Colour::hex(0xe4e8eb),
    panel: see_through(0xffffff, 0.56),
    raised: see_through(0x000000, 0.06),
    edge: see_through(0x000000, 0.1),
    lip: see_through(0xffffff, 0.85),
    ink: see_through(0x000000, 0.88),
    soft: see_through(0x000000, 0.66),
    press: Colour::hex(0x22282e),
    press_ink: Colour::hex(0xffffff),
    shade: [Colour::NONE, Colour::NONE],
    ..LIGHT
};

pub const GLASS_DARK: Slate = Slate {
    glass: true,
    sheet: see_through(0x39434e, 0.66),
    ground: Colour::hex(0x24282d),
    panel: see_through(0x000000, 0.44),
    raised: see_through(0xffffff, 0.11),
    edge: see_through(0xffffff, 0.1),
    lip: see_through(0xffffff, 0.2),
    ink: see_through(0xffffff, 0.95),
    soft: see_through(0xffffff, 0.74),
    press: Colour::hex(0xe9edf1),
    press_ink: Colour::hex(0x15191d),
    shade: [Colour::NONE, Colour::NONE],
    ..DARK
};

/// How much of the ground there is in front of what is behind the window, so
/// that everything can be read whatever that is.
pub const TINT: f32 = 0.3;

const fn see_through(n: u32, a: f32) -> Colour {
    let Colour { r, g, b, .. } = Colour::hex(n);
    Colour { r, g, b, a }
}

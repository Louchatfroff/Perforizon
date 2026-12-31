//! PvP and HUD options (`docs/pvp.md`): a custom crosshair, block outline, hit colour and HUD
//! widgets (`pvp_hud`). Kept in
//! `horizon-extras.txt` with the other extras ([`crate::extras::Extras::pvp`]) and shown on
//! Horizon Settings > PvP & HUD. Every option is off by default, so the game looks like
//! vanilla until the player changes one.
/// What the renderer reads of these options each frame (`gfx::Frame::look`), through the look.
pub use horizon_hooks::look::Frame;
use horizon_hooks::look::Look;

mod assist;
mod particle_types;
mod ported;
mod risk;
pub use assist::{Assist, Trail, TrailKind, Trails, View, ping_colour, toggle_status};
pub use particle_types::ParticleTypes;
pub use ported::{Eat, Held, Moved, Places, Ported};
pub use risk::{Asked, Risks};

/// Colours the PvP options pick from. `Inverted` is vanilla's crosshair blend: the colour
/// under it, inverted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    Inverted,
    White,
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Magenta,
    Black,
}
impl Colour {
    pub const ALL: [Colour; 10] = [
        Colour::Inverted,
        Colour::White,
        Colour::Red,
        Colour::Orange,
        Colour::Yellow,
        Colour::Green,
        Colour::Cyan,
        Colour::Blue,
        Colour::Magenta,
        Colour::Black,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Colour::Inverted => "inverted",
            Colour::White => "white",
            Colour::Red => "red",
            Colour::Orange => "orange",
            Colour::Yellow => "yellow",
            Colour::Green => "green",
            Colour::Cyan => "cyan",
            Colour::Blue => "blue",
            Colour::Magenta => "magenta",
            Colour::Black => "black",
        }
    }
    fn english(self) -> &'static str {
        match self {
            Colour::Inverted => "Inverted",
            Colour::White => "White",
            Colour::Red => "Red",
            Colour::Orange => "Orange",
            Colour::Yellow => "Yellow",
            Colour::Green => "Green",
            Colour::Cyan => "Cyan",
            Colour::Blue => "Blue",
            Colour::Magenta => "Magenta",
            Colour::Black => "Black",
        }
    }
    /// The name in the current language.
    pub fn label(self) -> String {
        crate::lang::get_or(
            &format!("horizon.pvp.colour.{}", self.name()),
            self.english(),
        )
    }
    /// Opaque ARGB; white for `Inverted` (the blend makes it the inverse).
    pub fn argb(self) -> u32 {
        match self {
            Colour::Inverted | Colour::White => 0xFFFF_FFFF,
            Colour::Red => 0xFFFF_0000,
            Colour::Orange => 0xFFFF_A020,
            Colour::Yellow => 0xFFFF_FF40,
            Colour::Green => 0xFF40_FF40,
            Colour::Cyan => 0xFF40_FFFF,
            Colour::Blue => 0xFF40_80FF,
            Colour::Magenta => 0xFFFF_40FF,
            Colour::Black => 0xFF00_0000,
        }
    }
    fn parse(s: &str) -> Option<Colour> {
        Self::ALL.into_iter().find(|c| c.name() == s)
    }
    fn step(self, back: bool) -> Colour {
        step(&Self::ALL, self, back)
    }
    /// The next solid colour (`Inverted` left out).
    fn step_solid(self, back: bool) -> Colour {
        step(&Self::ALL[1..], self, back)
    }
    /// The colour at `percent` opacity, as ARGB.
    pub fn with_opacity(self, percent: u8) -> u32 {
        self.argb() & 0x00FF_FFFF | alpha(percent) << 24
    }
}
/// `percent` of 255, rounded.
fn alpha(percent: u8) -> u32 {
    (u32::from(percent.min(100)) * 255 + 50) / 100
}

/// The next (or previous) value of `all` after `v`, wrapping.
fn step<T: Copy + PartialEq>(all: &[T], v: T, back: bool) -> T {
    let i = all.iter().position(|&x| x == v).unwrap_or(0);
    let n = all.len();
    all[if back { (i + n - 1) % n } else { (i + 1) % n }]
}
/// `v` one step up or down within `lo..=hi`, wrapping.
fn step_num(v: u8, lo: u8, hi: u8, back: bool) -> u8 {
    step_by(v, (lo, hi), 1, back)
}
/// `v` `by` up or down within `lo..=hi`, wrapping.
fn step_by(v: u8, (lo, hi): (u8, u8), by: u8, back: bool) -> u8 {
    match (back, v) {
        (false, v) if v >= hi => lo,
        (false, v) => (v + by).min(hi),
        (true, v) if v <= lo => hi,
        (true, v) => v.saturating_sub(by).max(lo),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Four arms, as vanilla's.
    Cross,
    /// No arm above.
    T,
    /// Four diagonal arms.
    X,
    Circle,
    Square,
    /// Only the dot.
    Dot,
}
impl Shape {
    pub const ALL: [Shape; 6] = [
        Shape::Cross,
        Shape::T,
        Shape::X,
        Shape::Circle,
        Shape::Square,
        Shape::Dot,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Shape::Cross => "cross",
            Shape::T => "t",
            Shape::X => "x",
            Shape::Circle => "circle",
            Shape::Square => "square",
            Shape::Dot => "dot",
        }
    }
    fn english(self) -> &'static str {
        match self {
            Shape::Cross => "Cross",
            Shape::T => "T",
            Shape::X => "X",
            Shape::Circle => "Circle",
            Shape::Square => "Square",
            Shape::Dot => "Dot",
        }
    }
    pub fn label(self) -> String {
        crate::lang::get_or(
            &format!("horizon.pvp.shape.{}", self.name()),
            self.english(),
        )
    }
    fn parse(s: &str) -> Option<Shape> {
        Self::ALL.into_iter().find(|c| c.name() == s)
    }
}

/// A time of day this player's view can stay at (`ViewTime::day_time` in vanilla's ticks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewTime {
    Morning,
    Noon,
    Sunset,
    Midnight,
}
impl ViewTime {
    pub const ALL: [ViewTime; 4] = [
        ViewTime::Morning,
        ViewTime::Noon,
        ViewTime::Sunset,
        ViewTime::Midnight,
    ];
    pub fn name(self) -> &'static str {
        match self {
            ViewTime::Morning => "morning",
            ViewTime::Noon => "noon",
            ViewTime::Sunset => "sunset",
            ViewTime::Midnight => "midnight",
        }
    }
    fn english(self) -> &'static str {
        match self {
            ViewTime::Morning => "Morning",
            ViewTime::Noon => "Noon",
            ViewTime::Sunset => "Sunset",
            ViewTime::Midnight => "Midnight",
        }
    }
    /// The time of day it shows, as `/time set` takes it.
    pub fn day_time(self) -> i64 {
        match self {
            ViewTime::Morning => 1000,
            ViewTime::Noon => 6000,
            ViewTime::Sunset => 12500,
            ViewTime::Midnight => 18000,
        }
    }
    pub fn label(self) -> String {
        crate::lang::get_or(&format!("horizon.pvp.time.{}", self.name()), self.english())
    }
    fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == s)
    }
}
/// The weather this player's view can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewWeather {
    Clear,
    Rain,
    Thunder,
}
impl ViewWeather {
    pub const ALL: [ViewWeather; 3] = [ViewWeather::Clear, ViewWeather::Rain, ViewWeather::Thunder];
    pub fn name(self) -> &'static str {
        match self {
            ViewWeather::Clear => "clear",
            ViewWeather::Rain => "rain",
            ViewWeather::Thunder => "thunder",
        }
    }
    fn english(self) -> &'static str {
        match self {
            ViewWeather::Clear => "Clear",
            ViewWeather::Rain => "Rain",
            ViewWeather::Thunder => "Thunder",
        }
    }
    /// `Level.getRainLevel` and `getThunderLevel` as `/weather` leaves them.
    pub fn levels(self) -> (f32, f32) {
        match self {
            ViewWeather::Clear => (0.0, 0.0),
            ViewWeather::Rain => (1.0, 0.0),
            ViewWeather::Thunder => (1.0, 1.0),
        }
    }
    pub fn label(self) -> String {
        crate::lang::get_or(
            &format!("horizon.pvp.weather.{}", self.name()),
            self.english(),
        )
    }
    fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == s)
    }
}
/// The crosshair's look. Its defaults draw vanilla's: a 15-pixel cross, one pixel thick,
/// inverting what is under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crosshair {
    /// Off: vanilla's crosshair sprite (a resource pack's included).
    pub custom: bool,
    pub shape: Shape,
    /// Arm length in GUI pixels (the circle's and square's radius past the gap).
    pub size: u8,
    pub gap: u8,
    pub thickness: u8,
    pub colour: Colour,
    /// A one-pixel black rim around every part.
    pub outline: bool,
    /// A dot in the middle.
    pub dot: bool,
    /// The colour while the crosshair is over a living entity; `None` keeps `colour`.
    pub hover: Option<Colour>,
}
pub const SIZES: (u8, u8) = (1, 12);
pub const GAPS: (u8, u8) = (0, 8);
pub const THICKNESSES: (u8, u8) = (1, 4);
impl Default for Crosshair {
    fn default() -> Self {
        Self {
            custom: false,
            shape: Shape::Cross,
            size: 7,
            gap: 0,
            thickness: 1,
            colour: Colour::Inverted,
            outline: false,
            dot: false,
            hover: None,
        }
    }
}

/// The crosshair's pixels on a 64x64 grid centred on bit 32 of row 32 (the middle pixel of
/// vanilla's 15x15 sprite): bit `x` of row `y` is the pixel `x - 32`, `y - 32` from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mask(pub [u64; 64]);
pub const MASK_CENTRE: i32 = 32;
impl Mask {
    fn set(&mut self, x: i32, y: i32) {
        let (gx, gy) = (x + MASK_CENTRE, y + MASK_CENTRE);
        if (0..64).contains(&gx) && (0..64).contains(&gy) {
            self.0[gy as usize] |= 1 << gx;
        }
    }
    fn rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.set(x, y);
            }
        }
    }
    pub fn get(&self, x: i32, y: i32) -> bool {
        let (gx, gy) = (x + MASK_CENTRE, y + MASK_CENTRE);
        (0..64).contains(&gx) && (0..64).contains(&gy) && self.0[gy as usize] >> gx & 1 == 1
    }
    /// The pixels around this mask's (eight neighbours) that are not in it.
    pub fn rim(&self) -> Mask {
        let mut grown = [0u64; 64];
        for (y, &row) in self.0.iter().enumerate() {
            let spread = row | row << 1 | row >> 1;
            for dy in [y.wrapping_sub(1), y, y + 1] {
                if let Some(g) = grown.get_mut(dy) {
                    *g |= spread;
                }
            }
        }
        for (g, &row) in grown.iter_mut().zip(&self.0) {
            *g &= !row;
        }
        Mask(grown)
    }
    /// Each row's runs of set pixels as (x0, y, x1) offsets from the centre, `x1` exclusive.
    pub fn runs(&self) -> impl Iterator<Item = (i32, i32, i32)> + '_ {
        self.0.iter().enumerate().flat_map(|(y, &row)| {
            let mut bits = row;
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let start = bits.trailing_zeros();
                let len = (bits >> start).trailing_ones();
                bits &= !((((1u128 << len) - 1) as u64) << start);
                let y = y as i32 - MASK_CENTRE;
                let x0 = start as i32 - MASK_CENTRE;
                Some((x0, y, x0 + len as i32))
            })
        })
    }
}
impl Crosshair {
    /// The pixels of the shape and its dot.
    pub fn mask(&self) -> Mask {
        let mut m = Mask([0; 64]);
        let t = i32::from(self.thickness.clamp(THICKNESSES.0, THICKNESSES.1));
        // A thickness band centred on the middle pixel (the extra pixel of an even one
        // below and right).
        let (lo, hi) = (-(t - 1) / 2, -(t - 1) / 2 + t - 1);
        let size = i32::from(self.size.clamp(SIZES.0, SIZES.1));
        let gap = i32::from(self.gap.min(GAPS.1));
        let (near, far) = (hi + 1 + gap, hi + gap + size);
        let (near_neg, far_neg) = (lo - 1 - gap, lo - gap - size);
        match self.shape {
            Shape::Cross | Shape::T => {
                m.rect(near, lo, far, hi);
                m.rect(far_neg, lo, near_neg, hi);
                m.rect(lo, near, hi, far);
                if self.shape == Shape::Cross {
                    m.rect(lo, far_neg, hi, near_neg);
                }
                if gap == 0 {
                    m.rect(lo, lo, hi, hi);
                }
            }
            Shape::X => {
                for d in gap + 1..=gap + size {
                    for (sx, sy) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
                        let (x, y) = (sx * d, sy * d);
                        m.rect(x + lo, y + lo, x + hi, y + hi);
                    }
                }
                if gap == 0 {
                    m.rect(lo, lo, hi, hi);
                }
            }
            Shape::Circle | Shape::Square => {
                let outer = gap + size;
                let inner = outer - t;
                for y in -outer..=outer {
                    for x in -outer..=outer {
                        let inside = |r: i32| match self.shape {
                            Shape::Circle => {
                                let d = ((x * x + y * y) as f32).sqrt();
                                d <= r as f32 + 0.5
                            }
                            _ => x.abs().max(y.abs()) <= r,
                        };
                        if inside(outer) && !inside(inner) {
                            m.set(x, y);
                        }
                    }
                }
            }
            Shape::Dot => {}
        }
        if self.dot || self.shape == Shape::Dot {
            m.rect(lo, lo, hi, hi);
        }
        m
    }
}

/// The crosshair's draw list, cached: rebuilt only when its settings change.
#[derive(Default)]
pub struct CrosshairCache {
    key: Option<Crosshair>,
    shape: Vec<(i32, i32, i32)>,
    rim: Vec<(i32, i32, i32)>,
}
impl CrosshairCache {
    /// The shape's runs and its outline's (empty without one), as [`Mask::runs`].
    pub fn runs(&mut self, c: &Crosshair) -> (&[(i32, i32, i32)], &[(i32, i32, i32)]) {
        if self.key != Some(*c) {
            let mask = c.mask();
            self.shape.clear();
            self.shape.extend(mask.runs());
            self.rim.clear();
            if c.outline {
                self.rim.extend(mask.rim().runs());
            }
            self.key = Some(*c);
        }
        (&self.shape, &self.rim)
    }
}

/// The block outline (`LevelRenderer.submitBlockOutline`). Off, vanilla's: black at 40%, or the
/// accessibility option's high contrast one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outline {
    pub custom: bool,
    /// A solid colour, at `opacity` percent.
    pub colour: Colour,
    pub opacity: u8,
    /// Times vanilla's width (`Window.getAppropriateLineWidth`).
    pub thickness: u8,
    /// The block's faces tinted with this colour, lightly.
    pub fill: Option<Colour>,
}
pub const OPACITIES: (u8, u8) = (10, 100);
pub const OUTLINE_THICKNESSES: (u8, u8) = (1, 4);
/// How much the fill covers the block's faces, in percent.
pub const FILL_OPACITY: u8 = 25;
impl Default for Outline {
    fn default() -> Self {
        Self {
            custom: false,
            colour: Colour::Black,
            opacity: 40,
            thickness: 1,
            fill: None,
        }
    }
}
impl Outline {
    /// The stroke's ARGB and its width as a multiple of vanilla's; none for vanilla's.
    pub fn stroke(&self) -> Option<(u32, f32)> {
        self.custom.then(|| {
            (
                self.colour.with_opacity(self.opacity),
                f32::from(self.thickness),
            )
        })
    }
    /// The fill's ARGB, when there is one.
    pub fn fill(&self) -> Option<u32> {
        self.fill
            .filter(|_| self.custom)
            .map(|c| c.with_opacity(FILL_OPACITY))
    }
}
/// The tint a hurt entity flashes (`OverlayTexture`'s red rows). Off, vanilla's: red over 30%.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub custom: bool,
    pub colour: Colour,
    /// How much of the colour covers the entity, in percent.
    pub opacity: u8,
}
pub const HIT_OPACITIES: (u8, u8) = (0, 100);
impl Default for Hit {
    fn default() -> Self {
        Self {
            custom: false,
            colour: Colour::Red,
            opacity: 30,
        }
    }
}
impl Hit {
    /// The overlay texel as RGBA bytes in a little-endian u32 (WGSL's `unpack4x8unorm`), its alpha
    /// what of the entity's own colour stays (`entity.fsh` mixes by it); 0 for vanilla's texel.
    pub fn texel(&self) -> u32 {
        if !self.custom {
            return 0;
        }
        let [_, r, g, b] = self.colour.argb().to_be_bytes();
        u32::from_le_bytes([r, g, b, (255 - alpha(self.opacity)) as u8])
    }
}

impl Pvp {
    /// What the engine reads of these options (`horizon_hooks::look`): all it draws differently.
    /// Sets PvP & HUD's fields of `look`, the others' stay.
    pub fn apply(&self, look: &mut Look) {
        let (c, t) = (self.combat, self.tweaks);
        look.legacy_pose = c.legacy;
        look.hide_attack_indicator = c.legacy && !c.indicator;
        look.mute_attack_sounds = c.legacy && c.sounds;
        look.hide_attack_particles = c.legacy;
        look.frame.outline = self.outline.stroke();
        look.frame.hurt_texel = if self.hit.custom {
            self.hit.texel()
        } else {
            self.ported.hurt_texel()
        };
        look.frame.glint = t.glint_texel();
        look.shield_size = t.shield_size;
        look.totem_scale = if self.assist.hide_totem {
            0.0
        } else {
            f32::from(t.totem_size) / 100.0
        };
        look.fire_lower = f32::from(t.fire_lower) / 100.0;
        look.clear_lava = t.clear_lava;
        look.clear_water = t.clear_water;
        look.chat.timestamps = self.chat.timestamps;
        look.chat.compact = self.chat.compact;
        look.chat.copy = self.chat.copy;
        look.chat.search = self.chat.search;
        look.hide_effect_icons = self.hud.effects;
        look.overlays.hide_scoreboard = self.assist.hide_scoreboard;
        look.overlays.hide_scores = self.assist.hide_scores;
        look.overlays.hide_titles = self.assist.hide_titles;
        look.overlays.small_titles = self.assist.small_titles;
        look.overlays.hide_boss_bars = self.assist.hide_boss_bars;
        look.overlays.small_boss_bars = self.assist.small_boss_bars;
        look.overlays.tab_ping = self.assist.tab_ping;
        look.time_of_day = t.time.map(ViewTime::day_time);
        look.weather = t.weather.map(ViewWeather::levels);
        self.ported.apply(look);
    }
    /// [`Pvp::apply`] on vanilla's look.
    pub fn look(&self) -> Look {
        let mut look = Look::default();
        self.apply(&mut look);
        look
    }
}

/// The HUD widgets (`pvp_hud`), each in a corner of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hud {
    /// The armour worn, head first, with each piece's durability.
    pub armour: bool,
    pub armour_corner: Corner,
    pub armour_percent: bool,
    /// The active effects: icon, name and level, time left. They replace vanilla's icons.
    pub effects: bool,
    pub effects_corner: Corner,
    /// How many of the held item the inventory holds (arrows with a bow or crossbow).
    pub held: bool,
    pub held_corner: Corner,
    /// The latency the server reports for this player (the tab list's bars), in multiplayer.
    pub ping: bool,
    pub ping_corner: Corner,
    /// The block position and the direction faced, as F3 shows them; hidden when F3 is
    /// reduced (`reducedDebugInfo`).
    pub coords: bool,
    pub coords_corner: Corner,
    /// The server's address, in multiplayer.
    pub server: bool,
    pub server_corner: Corner,
    /// Hits in a row the server confirmed, until this player is hurt or 3 seconds pass.
    pub combo: bool,
    pub combo_corner: Corner,
    /// Frames drawn in the last second.
    pub fps: bool,
    pub fps_corner: Corner,
    /// Left and right clicks in the last second.
    pub cps: bool,
    pub cps_corner: Corner,
    /// The movement keys, mouse buttons and jump, lit while held, with clicks per second.
    pub keys: bool,
    pub keys_corner: Corner,
    /// The computer's local time.
    pub clock: bool,
    pub clock_corner: Corner,
    /// How far the last hit landed from the eyes, for 3 seconds; it only measures.
    pub reach: bool,
    pub reach_corner: Corner,
    /// Horizontal speed in blocks per second.
    pub speed: bool,
    pub speed_corner: Corner,
    pub items: bool,
    pub items_corner: Corner,
    pub toggles: bool,
    pub toggles_corner: Corner,
    pub saturation: bool,
    pub saturation_corner: Corner,
    pub cooldowns: bool,
    pub cooldowns_corner: Corner,
    pub session: bool,
    pub session_corner: Corner,
    pub stopwatch: bool,
    pub stopwatch_corner: Corner,
    pub compass: bool,
    pub compass_corner: Corner,
    pub packs: bool,
    pub packs_corner: Corner,
    /// A dark box behind each widget.
    pub background: bool,
    /// The boxes' opacity, in percent.
    pub opacity: u8,
    /// The widgets' text colour (durability keeps its own).
    pub text: Colour,
    /// A shadow under the widgets' text, as vanilla's HUD text has.
    pub shadow: bool,
}
impl Hud {
    /// Whether any widget is on: with none, the HUD draws nothing and reads nothing.
    pub fn any(&self) -> bool {
        [
            self.armour,
            self.effects,
            self.held,
            self.ping,
            self.coords,
            self.server,
            self.combo,
            self.fps,
            self.cps,
            self.keys,
            self.clock,
            self.reach,
            self.speed,
            self.items,
            self.toggles,
            self.saturation,
            self.cooldowns,
            self.session,
            self.stopwatch,
            self.compass,
            self.packs,
        ]
        .contains(&true)
    }
}
impl Default for Hud {
    fn default() -> Self {
        Self {
            armour: false,
            armour_corner: Corner::BottomRight,
            armour_percent: false,
            effects: false,
            effects_corner: Corner::TopRight,
            held: false,
            held_corner: Corner::BottomRight,
            ping: false,
            ping_corner: Corner::TopLeft,
            coords: false,
            coords_corner: Corner::TopLeft,
            server: false,
            server_corner: Corner::TopLeft,
            combo: false,
            combo_corner: Corner::TopLeft,
            fps: false,
            fps_corner: Corner::TopLeft,
            cps: false,
            cps_corner: Corner::TopLeft,
            keys: false,
            keys_corner: Corner::BottomLeft,
            clock: false,
            clock_corner: Corner::TopRight,
            reach: false,
            reach_corner: Corner::TopLeft,
            speed: false,
            speed_corner: Corner::TopLeft,
            items: false,
            items_corner: Corner::BottomRight,
            toggles: false,
            toggles_corner: Corner::TopLeft,
            saturation: false,
            saturation_corner: Corner::BottomRight,
            cooldowns: false,
            cooldowns_corner: Corner::BottomRight,
            session: false,
            session_corner: Corner::TopRight,
            stopwatch: false,
            stopwatch_corner: Corner::TopRight,
            compass: false,
            compass_corner: Corner::TopLeft,
            packs: false,
            packs_corner: Corner::TopLeft,
            background: true,
            opacity: HUD_OPACITY,
            text: Colour::White,
            shadow: true,
        }
    }
}
pub use crate::extras::Corner;
/// The widgets' boxes at first: the extras' 0x78 alpha, 47%.
pub const HUD_OPACITY: u8 = 47;
pub const HUD_OPACITIES: (u8, u8) = (0, 100);
impl Hud {
    /// The boxes' colour, ARGB.
    pub fn background_argb(&self) -> u32 {
        alpha(self.opacity) << 24
    }
}
/// The value of the view options while they follow the world.
fn world_label() -> String {
    crate::lang::get_or("horizon.pvp.view.world", "World's")
}
fn corner_label(c: Corner) -> String {
    crate::lang::get_or(&format!("horizon.pvp.corner.{}", c.name()), c.label())
}

/// Smaller changes to what vanilla shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tweaks {
    /// Enchantment levels as numbers in tooltips ("Sharpness 5").
    pub numeric_enchants: bool,
    /// How far down the first-person fire overlay moves, in percent of its height (0: vanilla).
    pub fire_lower: u8,
    /// The first-person shield's size, in percent (100: vanilla).
    pub shield_size: u8,
    /// The totem animation's size, in percent (100: vanilla).
    pub totem_size: u8,
    pub hit_particles: u8,
    /// The enchantment glint's colour; `None` is vanilla's purple.
    pub glint: Option<Colour>,
    /// Water fog as after 30 seconds under water (vanilla's clearest), from the first moment.
    pub clear_water: bool,
    /// Lava fog as with Fire Resistance (vanilla's clearest), without the effect.
    pub clear_lava: bool,
    /// 1.8.9's sneak camera: the eye height jumps instead of easing halfway.
    pub sneak_snap: bool,
    /// 1.8.9's crouch pose: the legs rise and the head drops only a little
    /// instead of the body and arms sinking (see `mobs::anim::crouch_offsets`).
    pub legacy_crouch_pose: bool,
    /// The time of day this player sees, `None` for the world's. Never sent to the server.
    pub time: Option<ViewTime>,
    /// The weather this player sees, `None` for the world's. Never sent to the server.
    pub weather: Option<ViewWeather>,
}
impl Default for Tweaks {
    fn default() -> Self {
        Self {
            numeric_enchants: false,
            fire_lower: 0,
            shield_size: 100,
            totem_size: 100,
            hit_particles: 1,
            glint: None,
            clear_water: false,
            clear_lava: false,
            sneak_snap: false,
            legacy_crouch_pose: false,
            time: None,
            weather: None,
        }
    }
}
pub const FIRE_LOWER: (u8, u8) = (0, 80);
pub const SHIELD_SIZES: (u8, u8) = (50, 100);
pub const TOTEM_SIZES: (u8, u8) = (25, 100);
pub const HIT_PARTICLES: (u8, u8) = (1, 4);
impl Tweaks {
    /// `colour` as the glint shaders read it: `0` for vanilla's, else `0xFF` alpha over RGB in
    /// little-endian bytes (`unpack4x8unorm`'s order).
    pub fn glint_texel(&self) -> u32 {
        self.glint.map_or(0, |c| {
            let [_, r, g, b] = c.argb().to_be_bytes();
            u32::from_le_bytes([r, g, b, 255])
        })
    }
}

/// Chat options.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChatOptions {
    /// The local time before each message.
    pub timestamps: bool,
    /// A message repeated in a row shows once with its count.
    pub compact: bool,
    /// A click on a message (where it has no click action) copies it.
    pub copy: bool,
    /// Ctrl+F in the chat searches the chat's messages.
    pub search: bool,
}

/// Combat feel (`docs/pvp.md`): how fights look. Legacy draws them as 1.8.9 did; what the
/// game sends to a server never changes, so a vanilla server and its anticheat see 26.3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Combat {
    /// Legacy (1.8.9) instead of Modern.
    pub legacy: bool,
    /// Keep the attack indicator under Legacy (1.8.9 had none).
    pub indicator: bool,
    /// Under Legacy, silence the attack sounds 1.9 added (1.8.9 played none on a hit).
    pub sounds: bool,
    /// The worlds this game hosts (single player and LAN) fight by 1.8.9's rules: no attack
    /// cooldown, no sweep, 1.8 weapon damage, effects, enchantments and critical hits
    /// (`horizon_client::legacy_combat`). Never used as a client of a server.
    pub rules: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pvp {
    pub crosshair: Crosshair,
    pub outline: Outline,
    pub hit: Hit,
    pub hud: Hud,
    pub tweaks: Tweaks,
    pub chat: ChatOptions,
    /// Where each HUD widget sits and its size.
    pub layout: crate::pvp_hud::Layout,
    /// The key that opens the HUD editor from the game (unbound at first).
    pub editor_key: String,
    pub stopwatch_key: String,
    pub combat: Combat,
    pub assist: Assist,
    pub ported: Ported,
    pub particle_types: ParticleTypes,
}
/// The HUD editor key's name for the controls (`Extras::set_key`).
pub const HUD_EDITOR_KEY: &str = "horizon.hud_editor";
pub const STOPWATCH_KEY: &str = "horizon.stopwatch";
impl Default for Pvp {
    fn default() -> Self {
        Self {
            crosshair: Crosshair::default(),
            outline: Outline::default(),
            hit: Hit::default(),
            hud: Hud::default(),
            tweaks: Tweaks::default(),
            chat: ChatOptions::default(),
            layout: crate::pvp_hud::Layout::default(),
            editor_key: "key.keyboard.unknown".into(),
            stopwatch_key: "key.keyboard.unknown".into(),
            combat: Combat::default(),
            assist: Assist::default(),
            ported: Ported::default(),
            particle_types: ParticleTypes::default(),
        }
    }
}
fn flag(value: &str, d: bool) -> bool {
    match value {
        "true" => true,
        "false" => false,
        _ => d,
    }
}
fn num(value: &str, (lo, hi): (u8, u8), d: u8) -> u8 {
    value.parse::<u8>().map_or(d, |v| v.clamp(lo, hi))
}
impl Pvp {
    /// One `key:value` line of `horizon-extras.txt`; false when the key isn't a PvP one.
    pub fn parse_line(&mut self, key: &str, value: &str) -> bool {
        let c = &mut self.crosshair;
        let (o, h, u) = (&mut self.outline, &mut self.hit, &mut self.hud);
        let t = &mut self.tweaks;
        if let Some(&(opt, _)) = assist::KEYS.iter().find(|(_, k)| *k == key) {
            if let Some(v) = self.assist.get_mut(opt) {
                *v = flag(value, *v);
            }
            return true;
        }
        if self.ported.parse(key, value) || self.particle_types.parse(key, value) {
            return true;
        }
        match key {
            "hudItems" => u.items = flag(value, u.items),
            "hudItemsCorner" => u.items_corner = Corner::parse(value, u.items_corner),
            "hudToggles" => u.toggles = flag(value, u.toggles),
            "hudTogglesCorner" => u.toggles_corner = Corner::parse(value, u.toggles_corner),
            "hudSaturation" => u.saturation = flag(value, u.saturation),
            "hudSaturationCorner" => {
                u.saturation_corner = Corner::parse(value, u.saturation_corner)
            }
            "hudCooldowns" => u.cooldowns = flag(value, u.cooldowns),
            "hudCooldownsCorner" => u.cooldowns_corner = Corner::parse(value, u.cooldowns_corner),
            "hudSession" => u.session = flag(value, u.session),
            "hudSessionCorner" => u.session_corner = Corner::parse(value, u.session_corner),
            "hudStopwatch" => u.stopwatch = flag(value, u.stopwatch),
            "hudStopwatchCorner" => u.stopwatch_corner = Corner::parse(value, u.stopwatch_corner),
            "hudCompass" => u.compass = flag(value, u.compass),
            "hudCompassCorner" => u.compass_corner = Corner::parse(value, u.compass_corner),
            "hudPacks" => u.packs = flag(value, u.packs),
            "hudPacksCorner" => u.packs_corner = Corner::parse(value, u.packs_corner),
            "hudStopwatchKey" if value.starts_with("key.") => self.stopwatch_key = value.to_owned(),
            "hitParticles" => t.hit_particles = num(value, HIT_PARTICLES, t.hit_particles),
            "crosshair" => c.custom = flag(value, c.custom),
            "crosshairShape" => c.shape = Shape::parse(value).unwrap_or(c.shape),
            "crosshairSize" => c.size = num(value, SIZES, c.size),
            "crosshairGap" => c.gap = num(value, GAPS, c.gap),
            "crosshairThickness" => c.thickness = num(value, THICKNESSES, c.thickness),
            "crosshairColour" => c.colour = Colour::parse(value).unwrap_or(c.colour),
            "crosshairOutline" => c.outline = flag(value, c.outline),
            "crosshairDot" => c.dot = flag(value, c.dot),
            "crosshairHover" => {
                c.hover = match value {
                    "off" => None,
                    v => Colour::parse(v).or(c.hover),
                }
            }
            "outline" => o.custom = flag(value, o.custom),
            "outlineColour" => o.colour = Colour::parse(value).unwrap_or(o.colour),
            "outlineOpacity" => o.opacity = num(value, OPACITIES, o.opacity),
            "outlineThickness" => o.thickness = num(value, OUTLINE_THICKNESSES, o.thickness),
            "outlineFill" => {
                o.fill = match value {
                    "off" => None,
                    v => Colour::parse(v).or(o.fill),
                }
            }
            "hit" => h.custom = flag(value, h.custom),
            "hitColour" => h.colour = Colour::parse(value).unwrap_or(h.colour),
            "hitOpacity" => h.opacity = num(value, HIT_OPACITIES, h.opacity),
            "hudArmour" => u.armour = flag(value, u.armour),
            "hudArmourCorner" => u.armour_corner = Corner::parse(value, u.armour_corner),
            "hudArmourPercent" => u.armour_percent = flag(value, u.armour_percent),
            "hudEffects" => u.effects = flag(value, u.effects),
            "hudEffectsCorner" => u.effects_corner = Corner::parse(value, u.effects_corner),
            "hudHeld" => u.held = flag(value, u.held),
            "hudHeldCorner" => u.held_corner = Corner::parse(value, u.held_corner),
            "hudBackground" => u.background = flag(value, u.background),
            "hudOpacity" => u.opacity = num(value, HUD_OPACITIES, u.opacity),
            "hudTextColour" => {
                u.text = Colour::parse(value)
                    .filter(|c| *c != Colour::Inverted)
                    .unwrap_or(u.text)
            }
            "hudShadow" => u.shadow = flag(value, u.shadow),
            "hudPlace" => self.layout.parse(value),
            "hudEditorKey" if value.starts_with("key.") => self.editor_key = value.to_owned(),
            "hudPing" => u.ping = flag(value, u.ping),
            "hudPingCorner" => u.ping_corner = Corner::parse(value, u.ping_corner),
            "hudCoords" => u.coords = flag(value, u.coords),
            "hudCoordsCorner" => u.coords_corner = Corner::parse(value, u.coords_corner),
            "hudServer" => u.server = flag(value, u.server),
            "hudServerCorner" => u.server_corner = Corner::parse(value, u.server_corner),
            "hudCombo" => u.combo = flag(value, u.combo),
            "hudComboCorner" => u.combo_corner = Corner::parse(value, u.combo_corner),
            "hudFps" => u.fps = flag(value, u.fps),
            "hudFpsCorner" => u.fps_corner = Corner::parse(value, u.fps_corner),
            "hudCps" => u.cps = flag(value, u.cps),
            "hudCpsCorner" => u.cps_corner = Corner::parse(value, u.cps_corner),
            "hudKeys" => u.keys = flag(value, u.keys),
            "hudKeysCorner" => u.keys_corner = Corner::parse(value, u.keys_corner),
            "hudClock" => u.clock = flag(value, u.clock),
            "hudClockCorner" => u.clock_corner = Corner::parse(value, u.clock_corner),
            "hudReach" => u.reach = flag(value, u.reach),
            "hudReachCorner" => u.reach_corner = Corner::parse(value, u.reach_corner),
            "hudSpeed" => u.speed = flag(value, u.speed),
            "hudSpeedCorner" => u.speed_corner = Corner::parse(value, u.speed_corner),
            "numericEnchants" => t.numeric_enchants = flag(value, t.numeric_enchants),
            "lowFire" => t.fire_lower = num(value, FIRE_LOWER, t.fire_lower),
            "shieldSize" => t.shield_size = num(value, SHIELD_SIZES, t.shield_size),
            "totemSize" => t.totem_size = num(value, TOTEM_SIZES, t.totem_size),
            "glintColour" => {
                t.glint = match value {
                    "off" => None,
                    v => Colour::parse(v).or(t.glint),
                }
            }
            "clearWater" => t.clear_water = flag(value, t.clear_water),
            "clearLava" => t.clear_lava = flag(value, t.clear_lava),
            "sneakSnap" => t.sneak_snap = flag(value, t.sneak_snap),
            "legacyCrouchPose" => t.legacy_crouch_pose = flag(value, t.legacy_crouch_pose),
            "chatTimestamps" => self.chat.timestamps = flag(value, self.chat.timestamps),
            "chatCompact" => self.chat.compact = flag(value, self.chat.compact),
            "chatCopy" => self.chat.copy = flag(value, self.chat.copy),
            "chatSearch" => self.chat.search = flag(value, self.chat.search),
            "combatFeel" => match value {
                "legacy" => self.combat.legacy = true,
                "modern" => self.combat.legacy = false,
                _ => {}
            },
            "combatIndicator" => self.combat.indicator = flag(value, self.combat.indicator),
            "combatSounds" => self.combat.sounds = flag(value, self.combat.sounds),
            "combatRules" => self.combat.rules = flag(value, self.combat.rules),
            "viewTime" => {
                t.time = match value {
                    "off" => None,
                    v => ViewTime::parse(v).or(t.time),
                }
            }
            "viewWeather" => {
                t.weather = match value {
                    "off" => None,
                    v => ViewWeather::parse(v).or(t.weather),
                }
            }
            _ => return false,
        }
        true
    }
    /// The PvP lines of `horizon-extras.txt`.
    pub fn serialize(&self, out: &mut String) {
        use std::fmt::Write;
        let c = &self.crosshair;
        let _ = write!(
            out,
            "crosshair:{}\ncrosshairShape:{}\ncrosshairSize:{}\ncrosshairGap:{}\ncrosshairThickness:{}\ncrosshairColour:{}\ncrosshairOutline:{}\ncrosshairDot:{}\ncrosshairHover:{}\n",
            c.custom,
            c.shape.name(),
            c.size,
            c.gap,
            c.thickness,
            c.colour.name(),
            c.outline,
            c.dot,
            c.hover.map_or("off", Colour::name),
        );
        let (o, h) = (&self.outline, &self.hit);
        let _ = write!(
            out,
            "outline:{}\noutlineColour:{}\noutlineOpacity:{}\noutlineThickness:{}\noutlineFill:{}\nhit:{}\nhitColour:{}\nhitOpacity:{}\n",
            o.custom,
            o.colour.name(),
            o.opacity,
            o.thickness,
            o.fill.map_or("off", Colour::name),
            h.custom,
            h.colour.name(),
            h.opacity,
        );
        let u = &self.hud;
        let _ = write!(
            out,
            "hudArmour:{}\nhudArmourCorner:{}\nhudArmourPercent:{}\nhudEffects:{}\nhudEffectsCorner:{}\nhudHeld:{}\nhudHeldCorner:{}\nhudBackground:{}\n",
            u.armour,
            u.armour_corner.name(),
            u.armour_percent,
            u.effects,
            u.effects_corner.name(),
            u.held,
            u.held_corner.name(),
            u.background,
        );
        let _ = write!(
            out,
            "hudPing:{}\nhudPingCorner:{}\nhudCoords:{}\nhudCoordsCorner:{}\nhudServer:{}\nhudServerCorner:{}\nhudCombo:{}\nhudComboCorner:{}\n",
            u.ping,
            u.ping_corner.name(),
            u.coords,
            u.coords_corner.name(),
            u.server,
            u.server_corner.name(),
            u.combo,
            u.combo_corner.name(),
        );
        let _ = write!(
            out,
            "hudFps:{}\nhudFpsCorner:{}\nhudCps:{}\nhudCpsCorner:{}\nhudKeys:{}\nhudKeysCorner:{}\n",
            u.fps,
            u.fps_corner.name(),
            u.cps,
            u.cps_corner.name(),
            u.keys,
            u.keys_corner.name(),
        );
        let _ = write!(
            out,
            "hudClock:{}\nhudClockCorner:{}\nhudReach:{}\nhudReachCorner:{}\nhudSpeed:{}\nhudSpeedCorner:{}\n",
            u.clock,
            u.clock_corner.name(),
            u.reach,
            u.reach_corner.name(),
            u.speed,
            u.speed_corner.name(),
        );
        let _ = write!(
            out,
            "hudOpacity:{}\nhudTextColour:{}\nhudShadow:{}\n",
            u.opacity,
            u.text.name(),
            u.shadow,
        );
        let _ = write!(
            out,
            "hudItems:{}\nhudItemsCorner:{}\nhudToggles:{}\nhudTogglesCorner:{}\n",
            u.items,
            u.items_corner.name(),
            u.toggles,
            u.toggles_corner.name(),
        );
        for (name, on, corner) in [
            ("Saturation", u.saturation, u.saturation_corner),
            ("Cooldowns", u.cooldowns, u.cooldowns_corner),
            ("Session", u.session, u.session_corner),
            ("Stopwatch", u.stopwatch, u.stopwatch_corner),
            ("Compass", u.compass, u.compass_corner),
            ("Packs", u.packs, u.packs_corner),
        ] {
            let _ = write!(out, "hud{name}:{on}\nhud{name}Corner:{}\n", corner.name());
        }
        for (opt, key) in assist::KEYS {
            let _ = writeln!(out, "{key}:{}", self.assist.get(opt) == Some(true));
        }
        self.layout.serialize(out);
        let _ = writeln!(out, "hudEditorKey:{}", self.editor_key);
        let _ = writeln!(out, "hudStopwatchKey:{}", self.stopwatch_key);
        let t = &self.tweaks;
        let _ = writeln!(out, "hitParticles:{}", t.hit_particles);
        let _ = write!(
            out,
            "numericEnchants:{}\nlowFire:{}\nshieldSize:{}\ntotemSize:{}\nglintColour:{}\nclearWater:{}\nclearLava:{}\nsneakSnap:{}\nlegacyCrouchPose:{}\n",
            t.numeric_enchants,
            t.fire_lower,
            t.shield_size,
            t.totem_size,
            t.glint.map_or("off", Colour::name),
            t.clear_water,
            t.clear_lava,
            t.sneak_snap,
            t.legacy_crouch_pose,
        );
        let _ = write!(
            out,
            "viewTime:{}\nviewWeather:{}\n",
            t.time.map_or("off", ViewTime::name),
            t.weather.map_or("off", ViewWeather::name),
        );
        let c = &self.chat;
        let _ = write!(
            out,
            "chatTimestamps:{}\nchatCompact:{}\nchatCopy:{}\nchatSearch:{}\n",
            c.timestamps, c.compact, c.copy, c.search,
        );
        let c = &self.combat;
        let feel = if c.legacy { "legacy" } else { "modern" };
        let _ = write!(
            out,
            "combatFeel:{feel}\ncombatIndicator:{}\ncombatSounds:{}\ncombatRules:{}\n",
            c.indicator, c.sounds, c.rules
        );
        self.ported.serialize(out);
        self.particle_types.serialize(out);
    }

    pub fn particles(&self) -> Option<crate::particles::tuning::Tuning> {
        use crate::particles::tuning::Tuning;
        let tuning = self.ported.particles();
        let Some(types) = self.particle_types.tunes.clone() else {
            return tuning;
        };
        Some(Tuning {
            types: Some(types),
            replace_colour: self.ported.particle_replace_colour != 0,
            ..tuning.unwrap_or(Tuning::NEUTRAL)
        })
    }
}

/// The official mods the PvP preset turns on when they are installed: the FPS counter and the
/// keystrokes with clicks per second.
pub const PRESET_MODS: [&str; 2] = ["fps_overlay", "keystrokes"];
/// Fire overlay's place under the PvP preset (percent of its height down).
const PRESET_FIRE_LOWER: u8 = 40;
/// The PvP preset: the custom crosshair, the armour and effects widgets, vanilla's toggle sprint
/// and toggle sneak, lower fire, and the FPS and keystrokes mods when installed. It only turns
/// things on; each keeps its own settings, so it can be undone option by option.
pub fn apply_preset(s: &mut crate::settings::Settings) {
    let p = &mut s.extras.pvp;
    p.crosshair.custom = true;
    p.hud.armour = true;
    p.hud.effects = true;
    if p.tweaks.fire_lower == 0 {
        p.tweaks.fire_lower = PRESET_FIRE_LOWER;
    }
    s.toggle_sprint = true;
    s.toggle_crouch = true;
    for id in PRESET_MODS {
        s.mods.turn_on(id);
    }
}

/// The options of the PvP & HUD page: each one's id (its language keys are `horizon.pvp.<id>`
/// and `horizon.pvp.<id>.tooltip`), English caption and description (en_us.json has the same
/// text; a test keeps them equal).
macro_rules! opts {
    ($($name:ident, $id:literal, $caption:literal, $description:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Opt { $($name),* }
        impl Opt {
            pub const ALL: &'static [Opt] = &[$(Opt::$name),*];
            pub fn caption_key(self) -> &'static str {
                match self { $(Opt::$name => concat!("horizon.pvp", ".", $id)),* }
            }
            pub fn description_key(self) -> &'static str {
                match self { $(Opt::$name => concat!("horizon.pvp", ".", $id, ".tooltip")),* }
            }
            pub fn caption(self) -> &'static str {
                match self { $(Opt::$name => $caption),* }
            }
            pub fn description(self) -> &'static str {
                match self { $(Opt::$name => $description),* }
            }
        }
    };
}
opts! {
    Crosshair, "crosshair", "Custom crosshair",
        "Draws your own crosshair instead of vanilla's. Its first settings look like vanilla's.";
    CrosshairShape, "crosshair_shape", "Shape", "A cross, a T, an X, a circle, a square or only a dot.";
    CrosshairSize, "crosshair_size", "Size", "The length of each arm, in GUI pixels.";
    CrosshairGap, "crosshair_gap", "Gap", "The empty space in the middle.";
    CrosshairThickness, "crosshair_thickness", "Thickness", "How wide each line is.";
    CrosshairColour, "crosshair_colour", "Colour",
        "Inverted shows the colour under it inverted, as vanilla's crosshair does.";
    CrosshairOutline, "crosshair_outline", "Outline", "A thin black edge, so it shows on any background.";
    CrosshairDot, "crosshair_dot", "Centre dot", "A dot in the middle of the crosshair.";
    CrosshairHover, "crosshair_hover", "Colour on entities",
        "Another colour while the crosshair is over a mob or a player you could hit, as vanilla's attack indicator knows it.";
    Outline, "outline", "Custom block outline", "Changes the outline around the block you look at.";
    OutlineColour, "outline_colour", "Colour", "The outline's colour. Black at 40% is vanilla's.";
    OutlineOpacity, "outline_opacity", "Opacity", "How solid the outline is.";
    OutlineThickness, "outline_thickness", "Thickness", "The outline's width, in times vanilla's.";
    OutlineFill, "outline_fill", "Fill", "Tints the faces of the block you look at, lightly.";
    Hit, "hit", "Custom hit colour",
        "Changes the colour mobs and players flash when they are hurt. Red at 30% is vanilla's.";
    HitColour, "hit_colour", "Colour", "The colour hurt mobs and players flash.";
    HitOpacity, "hit_opacity", "Opacity", "How much of the colour covers them.";
    HudArmour, "hud_armour", "Armour",
        "The armour you wear, head first, with how many uses each piece has left.";
    HudArmourCorner, "hud_armour_corner", "Armour corner", "Where the armour shows.";
    HudArmourPercent, "hud_armour_percent", "Durability in %",
        "Uses left as a percent of the piece's maximum instead of a number.";
    HudEffects, "hud_effects", "Effects",
        "Your effects with their names, levels and time left, in place of the icons at the top right.";
    HudEffectsCorner, "hud_effects_corner", "Effects corner", "Where the effects show.";
    HudHeld, "hud_held", "Held item count",
        "How many of the item in your hand your inventory holds; arrows with a bow or crossbow.";
    HudHeldCorner, "hud_held_corner", "Held count corner", "Where the count shows.";
    HudPing, "hud_ping", "Ping", "The latency the server reports for you, in milliseconds. Multiplayer only.";
    HudPingCorner, "hud_ping_corner", "Ping corner", "Where the ping shows.";
    HudCoords, "hud_coords", "Coordinates",
        "Your block position and the direction you face, as F3 shows them. Hidden when the world or server reduces F3.";
    HudCoordsCorner, "hud_coords_corner", "Coordinates corner", "Where the coordinates show.";
    HudServer, "hud_server", "Server address", "The address of the server you play on. Multiplayer only.";
    HudServerCorner, "hud_server_corner", "Server corner", "Where the address shows.";
    HudCombo, "hud_combo", "Combo counter",
        "Hits in a row the server confirmed, until you are hurt or 3 seconds pass without one.";
    HudComboCorner, "hud_combo_corner", "Combo corner", "Where the combo shows.";
    HudFps, "hud_fps", "FPS", "Frames drawn in the last second.";
    HudFpsCorner, "hud_fps_corner", "FPS corner", "Where the FPS shows.";
    HudCps, "hud_cps", "Clicks per second", "Your left and right clicks in the last second.";
    HudCpsCorner, "hud_cps_corner", "CPS corner", "Where the clicks per second show.";
    HudKeys, "hud_keys", "Keystrokes",
        "Your movement keys, mouse buttons and jump, lit while you hold them, with clicks per second.";
    HudKeysCorner, "hud_keys_corner", "Keystrokes corner", "Where the keystrokes show.";
    HudClock, "hud_clock", "Clock", "Your computer's time.";
    HudClockCorner, "hud_clock_corner", "Clock corner", "Where the clock shows.";
    HudReach, "hud_reach", "Reach",
        "How far from your eyes your last hit landed, for 3 seconds. It only measures: your reach stays vanilla's.";
    HudReachCorner, "hud_reach_corner", "Reach corner", "Where the reach shows.";
    HudSpeed, "hud_speed", "Speed", "How fast you move across the ground, in blocks per second.";
    HudSpeedCorner, "hud_speed_corner", "Speed corner", "Where the speed shows.";
    HudItems, "hud_items", "PvP item counter",
        "How many totems, ender pearls and End crystals you carry; red below two.";
    HudItemsCorner, "hud_items_corner", "Item counter corner", "Where the item counter shows.";
    HudToggles, "hud_toggles", "Sprint and sneak status",
        "Whether you sprint or sneak, and whether the key is toggled or held.";
    HudTogglesCorner, "hud_toggles_corner", "Status corner", "Where the status shows.";
    HudBackground, "hud_background", "Widget backgrounds", "A dark box behind each widget.";
    HudOpacity, "hud_opacity", "Background opacity", "How dark the boxes behind the widgets are.";
    HudTextColour, "hud_text_colour", "Text colour",
        "The widgets' text colour. Durability keeps its green to red.";
    HudShadow, "hud_shadow", "Text shadow", "A shadow under the widgets' text, as vanilla's HUD text has.";
    HudEditorKey, "hud_editor_key", "HUD editor key",
        "Opens the HUD editor from the game. Click, then press a key; Escape unbinds it.";
    NumericEnchants, "numeric_enchants", "Enchantment levels as numbers",
        "Tooltips and the enchanting table show Sharpness 5 instead of Sharpness V.";
    FireLower, "fire_lower", "Lower fire",
        "Moves the flames you see while burning down, so they cover less of the screen.";
    ShieldSize, "shield_size", "Shield size", "The size of the shield in your hand, in first person.";
    TotemSize, "totem_size", "Totem animation size",
        "The size of the totem that fills the screen when it saves you.";
    GlintColour, "glint_colour", "Enchantment glint colour",
        "The colour of the shimmer on enchanted items and armour. Off is vanilla's purple.";
    ClearWater, "clear_water", "Clear water",
        "Under water, see as far as vanilla lets you after 30 seconds there, from the start.";
    ClearLava, "clear_lava", "Clear lava",
        "In lava, see as far as vanilla's Fire Resistance lets you, without the effect.";
    SneakSnap, "sneak_snap", "Snap camera on sneak",
        "Sneaking moves your view down at once instead of easing, as in 1.8.9.";
    LegacyCrouchPose, "legacy_crouch_pose", "1.8 crouch pose",
        "In third person, a crouching model bends as in 1.8.9: the legs rise and the head drops only a little, instead of the body sinking.";
    ViewTime, "view_time", "Time of day",
        "The time of day you see: the sky and its light only. The world's time goes on and nothing is sent to the server.";
    ViewWeather, "view_weather", "Weather",
        "The weather you see: rain, its light and fog only. The world's weather goes on and nothing is sent to the server.";
    ChatTimestamps, "chat_timestamps", "Timestamps", "The time each message came in, before it.";
    ChatCompact, "chat_compact", "Compact chat",
        "A message repeated in a row shows once, with how many times it came: (x3).";
    ChatCopy, "chat_copy", "Copy on click",
        "Clicking a message in the open chat copies its text, unless the click does something else.";
    ChatSearch, "chat_search", "Chat search",
        "Ctrl+F in the open chat: what you type shows only the messages holding it. Enter or Ctrl+F again stops.";
    CombatFeel, "combat_feel", "Combat feel",
        "Legacy draws fights as 1.8.9 did: the item in your hand, its swing, eating, the bow and a sword held up while you hold use, without the dip after each hit or the attack indicator. Only the look: what you send a server stays the same.";
    CombatIndicator, "combat_indicator", "Attack indicator in Legacy",
        "Keeps the attack indicator under Legacy, which 1.8.9 didn't have.";
    CombatSounds, "combat_sounds", "1.8 hit sounds",
        "Under Legacy, leaves out the attack sounds 1.9 added (strong, weak, sweep, critical...). Hurt sounds stay.";
    CombatRules, "combat_rules", "1.8 combat in worlds you host",
        "Single player and the worlds you open to LAN fight by 1.8.9's rules: no attack cooldown or sweep, 1.8 weapon damage, Strength, Sharpness and critical hits. Servers you join keep their own rules.";
    HitPrediction, "hit_prediction", "Hit prediction",
        "A mob or player you hit flashes at once, before the server answers. If the server refuses the hit, the flash stops. Only what you see.";
    PredictionSound, "prediction_sound", "Predicted hit sound",
        "Plays the attack sound with the predicted flash and drops the server's copy.";
    CrystalOptimizer, "crystal_optimizer", "Crystal optimizer",
        "An End crystal you hit disappears at once. It comes back if the server keeps it. Warning: servers can treat this as a cheat and ban you.";
    AnchorOptimizer, "anchor_optimizer", "Anchor optimizer",
        "A charged respawn anchor you set off disappears at once. Warning: servers can treat this as a cheat and ban you.";
    ElytraOptimizer, "elytra_optimizer", "Elytra optimizer",
        "Gliding stops at once when you take the elytra off, before the server answers.";
    DamageFlash, "damage_flash", "Damage flash", "The screen flashes red when you are hurt.";
    ExplosionCountdown, "explosion_countdown", "TNT countdown", "The seconds left on lit TNT.";
    Hitboxes, "hitboxes", "Hitboxes",
        "Boxes around mobs, players and projectiles; the one you aim at turns red. Check your server's rules.";
    HitboxWalls, "hitbox_walls", "Hitboxes through walls",
        "Draws the boxes through walls, so you see players behind blocks. Warning: servers treat this as ESP, a cheat, and can ban you.";
    Trails, "trails", "Projectile trails", "A line behind arrows, ender pearls and potions.";
    HideExplosions, "hide_explosions", "Hide explosion particles", "No explosion clouds.";
    HideSmoke, "hide_smoke", "Hide smoke particles", "No smoke.";
    HidePotions, "hide_potions", "Hide potion particles", "No effect swirls or splashes.";
    HideTotem, "hide_totem", "Hide totem animation", "The totem that saves you doesn't fill the screen.";
    HudSaturation, "hud_saturation", "Saturation",
        "The hidden food reserve that heals you, as the server sends it. Not in Creative.";
    HudSaturationCorner, "hud_saturation_corner", "Saturation corner",
        "Where the saturation shows.";
    HudCooldowns, "hud_cooldowns", "Item cooldowns",
        "The seconds left before you can use each item you carry again, such as ender pearls.";
    HudCooldownsCorner, "hud_cooldowns_corner", "Cooldowns corner",
        "Where the cooldowns show.";
    HudSession, "hud_session", "Session time",
        "How long the game has been open.";
    HudSessionCorner, "hud_session_corner", "Session corner",
        "Where the session time shows.";
    HudStopwatch, "hud_stopwatch", "Stopwatch",
        "A stopwatch. Its key starts it, stops it, then sets it back to zero.";
    HudStopwatchCorner, "hud_stopwatch_corner", "Stopwatch corner",
        "Where the stopwatch shows.";
    HudCompass, "hud_compass", "Compass",
        "A band with the directions around the one you face. Hidden when the world or server reduces F3.";
    HudCompassCorner, "hud_compass_corner", "Compass corner",
        "Where the compass shows.";
    HudPacks, "hud_packs", "Resource packs",
        "The resource packs you turned on, the topmost first.";
    HudPacksCorner, "hud_packs_corner", "Packs corner",
        "Where the resource packs show.";
    HudStopwatchKey, "hud_stopwatch_key", "Stopwatch key",
        "Starts, stops, then clears the stopwatch. Click, then press a key; Escape unbinds it.";
    HitParticles, "hit_particles", "Critical and enchanted hit particles",
        "How many times more particles a critical or enchanted hit shows. 1x is vanilla's.";
    HideScoreboard, "hide_scoreboard", "Hide scoreboard",
        "The scoreboard at the right of the screen is not drawn.";
    HideScores, "hide_scores", "Hide scoreboard numbers",
        "Leaves out the red numbers at the right of the scoreboard. Other texts a server puts there stay.";
    HideTitles, "hide_titles", "Hide titles",
        "The big titles and subtitles in the middle of the screen are not drawn. The action bar stays.";
    SmallTitles, "small_titles", "Small titles",
        "Titles and subtitles at half size.";
    HideBossBars, "hide_boss_bars", "Hide boss bars",
        "The boss bars at the top of the screen are not drawn.";
    SmallBossBars, "small_boss_bars", "Small boss bars",
        "Boss bars at half size.";
    TabPing, "tab_ping", "Ping numbers in the player list",
        "The player list shows each latency in milliseconds instead of bars.";
    HideLightning, "hide_lightning", "Hide lightning bolts",
        "Lightning bolts are not drawn. The flash of the sky and the thunder stay.";
    LightningColour, "lightning_colour", "Lightning colour",
        "The colour of lightning bolts. Off is vanilla's.";
    HideFishingLine, "hide_fishing_line", "Hide fishing lines",
        "The lines between rods and bobbers are not drawn.";
    FishingLineColour, "fishing_line_colour", "Fishing line colour",
        "The colour of fishing lines. Off is vanilla's black.";
    FishingLineWidth, "fishing_line_width", "Fishing line width",
        "The width of fishing lines. 100% is vanilla's.";
    HideBobber, "hide_bobber", "Hide bobbers",
        "No bobber is drawn, yours or another player's.";
    BobberColour, "bobber_colour", "Bobber colour",
        "A tint on bobbers. Off is vanilla's.";
    HideHookedBobber, "hide_hooked_bobber", "Hide a bobber hooked on you",
        "In first person, a bobber hooked on you is not drawn, and its line with it. This clears your view: check your server's rules.";
    BorderStillColour, "border_still_colour", "Border colour, still",
        "The colour of a world border that does not move. Off is vanilla's blue.";
    BorderStillOpacity, "border_still_opacity", "Border opacity, still",
        "Warning: at 0% the border is not drawn. Only the red edges of the screen then warn you.";
    BorderGrowingColour, "border_growing_colour", "Border colour, growing",
        "The colour of a world border that grows. Off is vanilla's green.";
    BorderGrowingOpacity, "border_growing_opacity", "Border opacity, growing",
        "Warning: at 0% the border is not drawn. Only the red edges of the screen then warn you.";
    BorderShrinkingColour, "border_shrinking_colour", "Border colour, shrinking",
        "The colour of a world border that shrinks. Off is vanilla's red.";
    BorderShrinkingOpacity, "border_shrinking_opacity", "Border opacity, shrinking",
        "Warning: at 0% the border is not drawn. Only the red edges of the screen then warn you.";
    FireHeight, "fire_height", "Block fire height",
        "Flames on blocks are cut at this height of a block. 100% is vanilla's, 0% draws no fire on blocks. Warning: below 50%, servers can treat this as a cheat and ban you. The world is drawn again when you change it.";
    NoShading, "no_shading", "No shading",
        "All sides of blocks, fluids, entities and clouds have the same brightness. Light and shadow in corners stay.";
    HidePlants, "hide_plants", "Hide grass and plants",
        "Grass, ferns, bushes and seagrass are not drawn, near or far. You can still aim at them and break them. Warning: servers can treat this as a cheat and ban you. The world is drawn again when you change it.";
    ParticleShield, "particle_shield", "Particle shield",
        "Particles closer to your eyes than this many blocks are not drawn. 0 is vanilla's.";
    ParticleBright, "particle_bright", "Bright particles",
        "Particles ignore the light around them. Block particles keep it.";
    ParticleReplaceColour, "particle_replace_colour", "Replace particle colours",
        "The colours below replace the particle's own colour instead of tinting it.";
    HideOwnPotions, "hide_own_potions", "Hide my potion particles",
        "In first person, the particles of your own effects are not drawn, nor those of totems and hits on you. Other players still see them.";
    HideRunningParticles, "hide_running_particles", "Hide running particles",
        "The block particles under sprinting players and mobs are not drawn.";
    HideLandingParticles, "hide_landing_particles", "Hide landing particles",
        "The block particles of a hard landing are not drawn.";
    RunningParticlesOf, "running_particles_of", "Hide running particles of",
        "With visible ones only, invisible runners keep their particles, as in vanilla.";
    AlwaysCritical, "always_critical", "Always show critical particles",
        "Your hits show critical particles, critical or not. They then no longer tell you if a hit was critical.";
    AlwaysEnchanted, "always_enchanted", "Always show enchanted hit particles",
        "Your hits show enchanted hit particles, with or without an enchantment. They then no longer tell you if an enchantment worked.";
    HitEffectsOn, "hit_effects_on", "Show these particles on",
        "Every hit, only things already hurt since you joined, or only hits that the server confirms as damage.";
    HitsAmount, "hits_particle_amount", "Hit particles: amount",
        "The share of hit particles that is drawn. 100% is vanilla's.";
    HitsSize, "hits_particle_size", "Hit particles: size",
        "The size of hit particles. 100% is vanilla's.";
    HitsColour, "hits_particle_colour", "Hit particles: colour",
        "A tint on hit particles. Off is vanilla's.";
    HitsFade, "hits_particle_fade", "Hit particles: fade from",
        "From this part of their life, hit particles fade out. 100% is vanilla's.";
    PotionsAmount, "potions_particle_amount", "Potion particles: amount",
        "The share of potion particles that is drawn. 100% is vanilla's.";
    PotionsSize, "potions_particle_size", "Potion particles: size",
        "The size of potion particles. 100% is vanilla's.";
    PotionsColour, "potions_particle_colour", "Potion particles: colour",
        "A tint on potion particles. Off is vanilla's.";
    PotionsFade, "potions_particle_fade", "Potion particles: fade from",
        "From this part of their life, potion particles fade out. 100% is vanilla's.";
    ExplosionsAmount, "explosions_particle_amount", "Explosion particles: amount",
        "The share of explosion particles that is drawn. 100% is vanilla's.";
    ExplosionsSize, "explosions_particle_size", "Explosion particles: size",
        "The size of explosion particles. 100% is vanilla's.";
    ExplosionsColour, "explosions_particle_colour", "Explosion particles: colour",
        "A tint on explosion particles. Off is vanilla's.";
    ExplosionsFade, "explosions_particle_fade", "Explosion particles: fade from",
        "From this part of their life, explosion particles fade out. 100% is vanilla's.";
    SmokeAmount, "smoke_particle_amount", "Smoke particles: amount",
        "The share of smoke particles that is drawn. 100% is vanilla's.";
    SmokeSize, "smoke_particle_size", "Smoke particles: size",
        "The size of smoke particles. 100% is vanilla's.";
    SmokeColour, "smoke_particle_colour", "Smoke particles: colour",
        "A tint on smoke particles. Off is vanilla's.";
    SmokeFade, "smoke_particle_fade", "Smoke particles: fade from",
        "From this part of their life, smoke particles fade out. 100% is vanilla's.";
    BlocksAmount, "blocks_particle_amount", "Block particles: amount",
        "The share of block particles that is drawn. 100% is vanilla's.";
    BlocksSize, "blocks_particle_size", "Block particles: size",
        "The size of block particles. 100% is vanilla's. They cannot be bigger, because they would show more than vanilla does.";
    BlocksColour, "blocks_particle_colour", "Block particles: colour",
        "A tint on block particles. Off is vanilla's.";
    BlocksFade, "blocks_particle_fade", "Block particles: fade from",
        "From this part of their life, block particles fade out. 100% is vanilla's.";
    OtherAmount, "other_particle_amount", "Other particles: amount",
        "The share of all other particles that is drawn. 100% is vanilla's.";
    OtherSize, "other_particle_size", "Other particles: size",
        "The size of all other particles. 100% is vanilla's.";
    OtherColour, "other_particle_colour", "Other particles: colour",
        "A tint on all other particles. Off is vanilla's.";
    OtherFade, "other_particle_fade", "Other particles: fade from",
        "From this part of their life, all other particles fade out. 100% is vanilla's.";
    TypePicked, "type_picked", "Particle type",
        "The options below change this type only. They add to the options of its group.";
    TypeHide, "type_hide", "Hide this type",
        "Particles of this type are not added.";
    TypeAmount, "type_amount", "Amount",
        "How many particles of this type there are. Block particles stop at 100%.";
    TypeSize, "type_size", "Size",
        "The size of this type. Block particles stop at 100%.";
    TypeColour, "type_colour", "Colour",
        "Off keeps the colour of the group, or vanilla's.";
    TypeReplace, "type_replace", "Colour mode",
        "Tint multiplies the colour of the particle. Replace puts your colour in its place.";
    TypeOpacity, "type_opacity", "Opacity",
        "How opaque this type is. 100% is vanilla's.";
    TypeBlend, "type_blend", "Blend mode",
        "How this type mixes with the picture behind it. Block particles stay normal.";
    TypeFade, "type_fade", "Fade from",
        "From this part of its life, this type fades out. 100% is vanilla's.";
    HeldSize, "held_size", "Held item size",
        "The size of the item in your hand, in first person. 100% is vanilla's.";
    HeldSide, "held_side", "Held item position, sideways",
        "In blocks. Positive is away from the middle of the screen. 0 is vanilla's.";
    HeldHeight, "held_height", "Held item position, height",
        "In blocks. Positive is up. 0 is vanilla's.";
    HeldDepth, "held_depth", "Held item position, depth",
        "In blocks. Positive is toward you. 0 is vanilla's.";
    HeldPitch, "held_pitch", "Held item tilt",
        "Turns the held item forward or back. 0° is vanilla's.";
    HeldYaw, "held_yaw", "Held item turn",
        "Turns the held item left or right. 0° is vanilla's.";
    HeldRoll, "held_roll", "Held item roll",
        "Rolls the held item on its side. 0° is vanilla's.";
    SwingSpeed, "swing_speed", "Swing speed shown",
        "How fast your arm is drawn swinging. The time between two hits does not change. 100% is vanilla's.";
    SwingIgnoresHaste, "swing_ignores_haste", "Same swing with Haste",
        "Haste and Conduit Power do not change how fast your arm is drawn swinging.";
    SwingIgnoresFatigue, "swing_ignores_fatigue", "Same swing with Mining Fatigue",
        "Mining Fatigue does not change how fast your arm is drawn swinging.";
    SwingStays, "swing_stays", "No swing movement",
        "The held item does not move across the screen when you swing.";
    SwingKeepsAngle, "swing_keeps_angle", "No swing rotation",
        "The held item does not turn when you swing.";
    HandStays, "hand_stays", "No hand sway",
        "Your hands follow your view at once when you turn.";
    UseSwing, "use_swing", "Swing while you use an item",
        "Your arm is drawn swinging when you hold attack on a block while you eat, drink, block or draw a bow. It breaks no block and sends nothing.";
    MissSwing, "miss_swing", "Swing after a missed hit",
        "Your arm is drawn swinging for the clicks that Minecraft ignores after a missed hit. They still do nothing.";
    RedArmour, "red_armour", "Red armour when hurt",
        "Armour turns red with its wearer. Its enchantment glint is hidden for that moment.";
    HeartsBlinkHurt, "hearts_blink_hurt", "Hearts blink only when hurt",
        "Your hearts blink when you lose health, not when you gain it.";
    OutlineAlways, "outline_always", "Block outline in all game modes",
        "The block you look at has its outline in Adventure and Spectator too.";
    BackwardsWalk, "backwards_walk", "Old backwards walk",
        "The bodies of players who walk backwards turn to the side, as in old versions.";
    OldBlockArm, "old_block_arm", "Old block arm",
        "In third person, the arm that blocks with an item other than a shield has its old pose.";
    SteadyBowArms, "steady_bow_arms", "Steady bow arms",
        "In third person, the arms that draw a bow follow the head only: they do not sway, swing or lower.";
    OldItemPlace, "old_item_place", "Old item position",
        "In first person, flat items, bows and swords that block have their 1.7 position. A resource pack that sets its own position keeps it.";
    LunarItems, "lunar_items", "Client item position",
        "In first person, swords, potions, rods, bows and thin blocks have the position that Lunar Client gives them. It replaces the old item position.";
    LunarBlock, "lunar_block", "Client sword block",
        "In first person, a sword that blocks has the position that Lunar Client gives it.";
    OldThinBlocks, "old_thin_blocks", "Old thin block position",
        "Carpets, trapdoors, pressure plates, snow and daylight detectors have their old position in the hand.";
    OldHeads, "old_heads", "Old head position",
        "In first person, heads and skulls have their old position in the hand.";
    RodVersion, "rod_version", "Fishing rod version",
        "The position of the rod, its cast look and its line are those of this version.";
    OldThirdPlace, "old_third_place", "Old item position in third person",
        "Held items have their 1.7 position on other players and on you.";
    OldMobPlace, "old_mob_place", "Old item position on mobs",
        "The old third person position is used for mobs too.";
    SwordBlockSide, "sword_block_side", "Sword block: sideways",
        "Sideways, in blocks. 0 is vanilla's.";
    SwordBlockHeight, "sword_block_height", "Sword block: height",
        "Up, in blocks. 0 is vanilla's.";
    SwordBlockDepth, "sword_block_depth", "Sword block: depth",
        "Toward you, in blocks. 0 is vanilla's.";
    SwordBlockPitch, "sword_block_pitch", "Sword block: tilt",
        "In degrees. 0 is vanilla's.";
    SwordBlockYaw, "sword_block_yaw", "Sword block: turn",
        "In degrees. 0 is vanilla's.";
    SwordBlockRoll, "sword_block_roll", "Sword block: roll",
        "In degrees. 0 is vanilla's.";
    SwordBlockSize, "sword_block_size", "Sword block: size",
        "100% is vanilla's.";
    EatSide, "eat_side", "Food and drink: sideways",
        "Sideways, in blocks. 0 is vanilla's.";
    EatHeight, "eat_height", "Food and drink: height",
        "Up, in blocks. 0 is vanilla's.";
    EatDepth, "eat_depth", "Food and drink: depth",
        "Toward you, in blocks. 0 is vanilla's.";
    EatPitch, "eat_pitch", "Food and drink: tilt",
        "In degrees. 0 is vanilla's.";
    EatYaw, "eat_yaw", "Food and drink: turn",
        "In degrees. 0 is vanilla's.";
    EatRoll, "eat_roll", "Food and drink: roll",
        "In degrees. 0 is vanilla's.";
    EatSize, "eat_size", "Food and drink: size",
        "100% is vanilla's.";
    EatBob, "eat_bob", "Food and drink: up and down",
        "How much the item moves while you eat or drink. 100% is vanilla's.";
    EatSpeed, "eat_speed", "Food and drink: raise speed",
        "How fast the item comes to the mouth. The time to eat does not change. 100% is vanilla's.";
    EatBeside, "eat_beside", "Food and drink stay to the side",
        "The item does not go to the middle of the screen.";
    SwingSide, "swing_side", "Swing movement, sideways",
        "How far the item moves to the side when you swing. 100% is vanilla's.";
    SwingHeight, "swing_height", "Swing movement, height",
        "How far the item moves up and down when you swing. 100% is vanilla's.";
    SwingDepth, "swing_depth", "Swing movement, depth",
        "How far the item moves forward when you swing. 100% is vanilla's.";
    HandFollows, "hand_follows", "Empty hand follows the item settings",
        "The size and the position of the held item apply to the empty hand too.";
    EquipVersion, "equip_version", "Item switch animation",
        "How the hand goes down and up when the held item changes.";
    EquipSpeed, "equip_speed", "Item switch speed",
        "How fast the hand goes down and up. 100% is vanilla's.";
    EquipFull, "equip_full", "Hand stays up after a hit",
        "The held item does not go down while the attack recharges.";
    OldUseDip, "old_use_dip", "No hand drop when you use an item",
        "The hand does not go down when you use an item, except on a block in Creative.";
    BoatItems, "boat_items", "Items stay visible in a boat",
        "Your hands do not go down while you row.";
    AlwaysUseSwing, "always_use_swing", "Swing while you use an item, without a block",
        "Your arm is drawn swinging while you hold attack and use an item, even if no block is in reach.";
    OffHandUseSwing, "off_hand_use_swing", "Off hand swings too while you use an item",
        "The swing during use is drawn for an item in your off hand too.";
    HideThrowSwing, "hide_throw_swing", "No swing for thrown items and buckets",
        "The swing is still sent. Only its picture is hidden on your screen.";
    HideEntitySwing, "hide_entity_swing", "No swing when you use an entity",
        "The swing is still sent. Only its picture is hidden on your screen.";
    OneUse, "one_use", "Item use follows the use key",
        "The held item stops its use movement as soon as you release the key or open a screen.";
    Drops, "drops", "Dropped flat items",
        "How flat items on the ground are drawn. Blocks do not change.";
    DropsTilt, "drops_tilt", "Dropped flat items tilt to the camera",
        "Items that face the camera also follow it up and down.";
    FlatFrames, "flat_frames", "Flat items in item frames",
        "Flat items in frames have no thickness.";
    FlatNoGlint, "flat_no_glint", "No glint on flat items",
        "Flat dropped items and flat framed items show no enchantment glint.";
    DroppedSide, "dropped_side", "Dropped items: sideways",
        "Sideways, in blocks. 0 is vanilla's.";
    DroppedHeight, "dropped_height", "Dropped items: height",
        "Up, in blocks. 0 is vanilla's.";
    DroppedDepth, "dropped_depth", "Dropped items: depth",
        "Toward you, in blocks. 0 is vanilla's.";
    DroppedPitch, "dropped_pitch", "Dropped items: tilt",
        "In degrees. 0 is vanilla's.";
    DroppedYaw, "dropped_yaw", "Dropped items: turn",
        "In degrees. 0 is vanilla's.";
    DroppedRoll, "dropped_roll", "Dropped items: roll",
        "In degrees. 0 is vanilla's.";
    DroppedSize, "dropped_size", "Dropped items: size",
        "100% is vanilla's.";
    ThrownSide, "thrown_side", "Thrown items: sideways",
        "Sideways, in blocks. 0 is vanilla's.";
    ThrownHeight, "thrown_height", "Thrown items: height",
        "Up, in blocks. 0 is vanilla's.";
    ThrownDepth, "thrown_depth", "Thrown items: depth",
        "Toward you, in blocks. 0 is vanilla's.";
    ThrownPitch, "thrown_pitch", "Thrown items: tilt",
        "In degrees. 0 is vanilla's.";
    ThrownYaw, "thrown_yaw", "Thrown items: turn",
        "In degrees. 0 is vanilla's.";
    ThrownRoll, "thrown_roll", "Thrown items: roll",
        "In degrees. 0 is vanilla's.";
    ThrownSize, "thrown_size", "Thrown items: size",
        "100% is vanilla's.";
    FireballSide, "fireball_side", "Fireballs: sideways",
        "Sideways, in blocks. 0 is vanilla's.";
    FireballHeight, "fireball_height", "Fireballs: height",
        "Up, in blocks. 0 is vanilla's.";
    FireballDepth, "fireball_depth", "Fireballs: depth",
        "Toward you, in blocks. 0 is vanilla's.";
    FireballPitch, "fireball_pitch", "Fireballs: tilt",
        "In degrees. 0 is vanilla's.";
    FireballYaw, "fireball_yaw", "Fireballs: turn",
        "In degrees. 0 is vanilla's.";
    FireballRoll, "fireball_roll", "Fireballs: roll",
        "In degrees. 0 is vanilla's.";
    FireballSize, "fireball_size", "Fireballs: size",
        "100% is vanilla's.";
    ThrownEarly, "thrown_early", "Thrown items show at once",
        "Thrown potions near the camera are drawn from the first tick.";
    EggSnow, "egg_snow", "Eggs break as snowballs",
        "A broken egg shows snowball particles.";
    PickupFeet, "pickup_feet", "Items you pick up go to the feet",
        "Items fly to the feet, not to the middle of the body.";
    PickupHeight, "pickup_height", "Pick up height",
        "Moves the end of the pick up movement, in blocks. 0 is vanilla's.";
    NoPickup, "no_pickup", "No pick up animation",
        "Items disappear at once when they are picked up.";
    OldItemGlint, "old_item_glint", "Old glint speed in menus",
        "The glint of items in menus moves as in 1.8.";
    FullGlint, "full_glint", "Full glint speed and strength",
        "The glint has its full speed and strength, whatever the accessibility settings say.";
    PotionGlint, "potion_glint", "Glint on potions",
        "Potions that have an effect show the enchantment glint, as before 1.19.4.";
    OldDurability, "old_durability", "Old durability bar colours",
        "The bar goes from green to red as in 1.8, on a dark background.";
    OldRarity, "old_rarity", "Old rarity colours",
        "Names of golden apples, end crystals, nether stars, elytra, dragon heads and tridents have their old colour.";
    ThirdCrosshair, "third_crosshair", "Crosshair in third person",
        "The crosshair stays in third person.";
    CrosshairShift, "crosshair_shift", "Old crosshair position",
        "The crosshair is one pixel lower and to the right, as in old versions.";
    F3Crosshair, "f3_crosshair", "Crosshair with F3",
        "The crosshair shown while the debug screen is open.";
    F3NoBack, "f3_no_back", "No background behind F3 text",
        "The text of the debug screen has no background.";
    F3Shadow, "f3_shadow", "Shadow on F3 text",
        "The text of the debug screen has a shadow.";
    OldTab, "old_tab", "Player list style",
        "The list shown while you hold the player list key.";
    OldEffects, "old_effects", "Effects beside the inventory",
        "Where and how wide the status effects are drawn.";
    OldTooltip, "old_tooltip", "Old tooltip style",
        "Tooltips have their old dark background and purple border.";
    OldSlotHover, "old_slot_hover", "Old slot highlight",
        "The slot under the cursor has a flat white highlight.";
    OldButtonText, "old_button_text", "Old button text colours",
        "The text of a button turns yellow under the cursor.";
    ListEdges, "list_edges", "Shaded list edges",
        "Lists in menus have a dark shade at the top and at the bottom.";
    OldChatPlace, "old_chat_place", "Old chat position",
        "The chat is 12 pixels lower.";
    SneakVersion, "sneak_version", "Sneak movement of the camera",
        "How the camera goes down and up when you sneak. 1.7 also uses the old crouch pose.";
    LongRise, "long_rise", "Old rise after a sneak",
        "The camera rises with the old movement. It has no effect with the 1.8 sneak movement.";
    SneakFeet, "sneak_feet", "Feet stay on the ground",
        "In third person, your body is not drawn lower than the ground when you sneak.";
    FallTilt, "fall_tilt", "View tilts when you fall",
        "With view bobbing, the view tilts while you go up or down in the air.";
    HurtTilt, "hurt_tilt", "Old damage tilt",
        "The view always tilts to the same side when you are hurt.";
    LateHurtTilt, "late_hurt_tilt", "Damage tilt starts later",
        "The damage tilt starts one tick later.";
    HeadSnap, "head_snap", "Heads turn at once",
        "The heads of other players and mobs turn without smooth movement.";
    DeadLimbs, "dead_limbs", "Dead limbs keep moving",
        "The arms and legs of a dead body finish their walk.";
    ThinArmPlace, "thin_arm_place", "Old position of thin arms",
        "Arms of 3 pixels are half a pixel lower.";
    LockedBlockArm, "locked_block_arm", "Blocking arm ignores the head",
        "The arm that blocks does not follow the head.";
    WavyArms, "wavy_arms", "Wavy arms",
        "Arms swing wide while walking, as in the first versions.";
    MirrorSwing, "mirror_swing", "Left arm swings as the right one",
        "A swing of the left arm is the mirror image of the right one.";
    OldCape, "old_cape", "Old cape movement",
        "The cape moves as in 1.12.";
    CapeFreeLean, "cape_free_lean", "Cape without lean limit",
        "The cape can rise above the back at high speed.";
    CapeNoSwing, "cape_no_swing", "Cape does not turn with a swing",
        "The cape does not turn with the body when the arm swings.";
    CapeOnBack, "cape_on_back", "Cape stays on the back",
        "The cape does not move out over a chestplate.";
    CapeSneak, "cape_sneak", "Old cape position while sneaking",
        "The cape is 2 pixels lower on a player who sneaks.";
    RedCape, "red_cape", "Red cape when hurt",
        "The cape turns red with its wearer.";
    RedHand, "red_hand", "Red hand when hurt",
        "Your empty hand turns red when you are hurt.";
    HurtStyle, "hurt_style", "Old hurt colour",
        "The red of hurt bodies. A custom hit colour has priority.";
    VoidFog, "void_fog", "Fog near the void",
        "Dark places near height 0 have thick fog and grey dust. No fog in creative or spectator mode, and none when Horizon's fog is off.";
    OldVoidLevel, "old_void_level", "Void starts at height 0",
        "The fog becomes black near height 0, not at the bottom of the world.";
    DarkFog, "dark_fog", "Fog follows the light",
        "The fog becomes darker where you stand in the dark.";
    OldWaterFog, "old_water_fog", "Old water fog colour",
        "Water fog is dark blue in all biomes. Respiration makes it lighter.";
    OldWaterOverlay, "old_water_overlay", "Stronger water on the screen",
        "The water texture on the screen is five times stronger.";
    BlueVoid, "blue_void", "Blue sky below the horizon",
        "A dark blue disc is below you when you are above the horizon.";
    PlanarSky, "planar_sky", "Old sky fog",
        "The fog of the sky follows the direction of the view.";
    NearSky, "near_sky", "No sky at short distance",
        "The sky is not drawn when the render distance is less than 4 chunks.";
    LowClouds, "low_clouds", "Clouds at height 128",
        "Clouds are at their old height.";
    NearClouds, "near_clouds", "Clouds end with the terrain",
        "Clouds disappear in the fog at the render distance.";
    OldLightSides, "old_light_sides", "Old light on models",
        "Models in the Nether and in screens get light from the same sides as in the Overworld.";
    OldFlames, "old_flames", "Old flame size on players",
        "The flames on a player do not change size with the pose.";
    HighFlames, "high_flames", "Higher flames on your body",
        "The flames on your own body are higher, as in the old versions.";
    HideSleeper, "hide_sleeper", "Hide your body in bed",
        "Your own model is not drawn while you sleep.";
    UpsideDown, "upside_down", "Upside down models",
        "Draws models as if their name were Dinnerbone. Hit zones do not change.";
    OldCracks, "old_cracks", "Old cracks while you mine",
        "Cracks on your block start one stage later. The mining time does not change.";
    SmoothParticles, "smooth_particles", "Particle images on time",
        "Particles change image between ticks.";
    BlendPotions, "blend_potions", "Potion particles in one colour",
        "The particles of all effects of a body have one mixed colour.";
    HighStrike, "high_strike", "Centred strikethrough",
        "The strikethrough line is half a pixel higher.";
    QuietIndicator, "quiet_indicator", "No empty attack indicator",
        "The attack indicator below the crosshair is hidden while its bar is empty.";
    OldSplash, "old_splash", "Old splash text position",
        "The yellow text of the title screen is nearer to the logo.";
    TitleAfterServer, "title_after_server", "Title screen after a server",
        "When you leave a server, the title screen opens, not the server list.";
    ServerBobber, "server_bobber", "Let the server hide the bobber",
        "A server that supports Overflow Animations can hide the bobber hooked on you in first person.";
}
/// The PvP & HUD page: headers (language keys) and options.
pub fn rows() -> Vec<Result<Opt, &'static str>> {
    use Opt::*;
    let mut rows = vec![Err("horizon.pvp.header.crosshair")];
    rows.extend(
        [
            Crosshair,
            CrosshairShape,
            CrosshairSize,
            CrosshairGap,
            CrosshairThickness,
            CrosshairColour,
            CrosshairOutline,
            CrosshairDot,
            CrosshairHover,
        ]
        .map(Ok),
    );
    rows.push(Err("horizon.pvp.header.outline"));
    rows.extend(
        [
            Outline,
            OutlineColour,
            OutlineOpacity,
            OutlineThickness,
            OutlineFill,
        ]
        .map(Ok),
    );
    rows.push(Err("horizon.pvp.header.hit"));
    rows.extend([Hit, HitColour, HitOpacity].map(Ok));
    rows.push(Err("horizon.pvp.header.hud"));
    rows.extend(
        [
            HudArmour,
            HudArmourCorner,
            HudArmourPercent,
            HudEffects,
            HudEffectsCorner,
            HudHeld,
            HudHeldCorner,
            HudPing,
            HudPingCorner,
            HudCoords,
            HudCoordsCorner,
            HudServer,
            HudServerCorner,
            HudCombo,
            HudComboCorner,
            HudFps,
            HudFpsCorner,
            HudCps,
            HudCpsCorner,
            HudKeys,
            HudKeysCorner,
            HudClock,
            HudClockCorner,
            HudReach,
            HudReachCorner,
            HudSpeed,
            HudSpeedCorner,
            HudItems,
            HudItemsCorner,
            HudToggles,
            HudTogglesCorner,
            HudSaturation,
            HudSaturationCorner,
            HudCooldowns,
            HudCooldownsCorner,
            HudSession,
            HudSessionCorner,
            HudStopwatch,
            HudStopwatchCorner,
            HudStopwatchKey,
            HudCompass,
            HudCompassCorner,
            HudPacks,
            HudPacksCorner,
            HudBackground,
            HudOpacity,
            HudTextColour,
            HudShadow,
            HudEditorKey,
        ]
        .map(Ok),
    );
    rows.push(Err("horizon.pvp.header.items"));
    rows.push(Ok(NumericEnchants));
    rows.push(Ok(GlintColour));
    rows.push(Err("horizon.pvp.header.visual"));
    rows.extend(
        [
            FireLower,
            ShieldSize,
            TotemSize,
            ClearWater,
            ClearLava,
            SneakSnap,
            LegacyCrouchPose,
            HitParticles,
        ]
        .map(Ok),
    );
    rows.push(Err("horizon.pvp.header.view"));
    rows.extend([ViewTime, ViewWeather].map(Ok));
    rows.push(Err("horizon.pvp.header.chat"));
    rows.extend([ChatTimestamps, ChatCompact, ChatCopy, ChatSearch].map(Ok));
    rows.push(Err("horizon.pvp.header.combat"));
    rows.extend([CombatFeel, CombatIndicator, CombatSounds, CombatRules].map(Ok));
    rows.push(Err("horizon.pvp.header.assist"));
    let (assists, screen) = assist::KEYS.split_at(14);
    rows.extend(assists.iter().map(|&(opt, _)| Ok(opt)));
    rows.push(Err("horizon.pvp.header.screen"));
    rows.extend(screen.iter().map(|&(opt, _)| Ok(opt)));
    for (header, opts) in ported::ROWS {
        rows.push(Err(header));
        rows.extend(opts.iter().copied().map(Ok));
    }
    rows
}
impl Opt {
    /// The switch this option belongs to.
    pub fn parent(self) -> Option<Opt> {
        use Opt::*;
        if ported::kind(self).is_some() || particle_types::has(self) {
            return None;
        }
        if Assist::default().get(self).is_some() {
            return match self {
                PredictionSound => Some(HitPrediction),
                HitboxWalls => Some(Hitboxes),
                _ => None,
            };
        }
        match self {
            Crosshair | Outline | Hit => None,
            HudItems | HudToggles => None,
            HudItemsCorner => Some(HudItems),
            HudTogglesCorner => Some(HudToggles),
            HudSaturation | HudCooldowns | HudSession | HudStopwatch | HudCompass | HudPacks
            | HitParticles => None,
            HudSaturationCorner => Some(HudSaturation),
            HudCooldownsCorner => Some(HudCooldowns),
            HudSessionCorner => Some(HudSession),
            HudStopwatchCorner | HudStopwatchKey => Some(HudStopwatch),
            HudCompassCorner => Some(HudCompass),
            HudPacksCorner => Some(HudPacks),
            OutlineColour | OutlineOpacity | OutlineThickness | OutlineFill => Some(Outline),
            HitColour | HitOpacity => Some(Hit),
            HudArmour | HudEffects | HudHeld | HudPing | HudCoords | HudServer | HudCombo
            | HudFps | HudCps | HudKeys | HudClock | HudReach | HudSpeed | HudBackground
            | HudTextColour | HudShadow | HudEditorKey | NumericEnchants => None,
            HudOpacity => Some(HudBackground),
            HudFpsCorner => Some(HudFps),
            HudCpsCorner => Some(HudCps),
            HudKeysCorner => Some(HudKeys),
            HudClockCorner => Some(HudClock),
            HudReachCorner => Some(HudReach),
            HudSpeedCorner => Some(HudSpeed),
            FireLower | ShieldSize | TotemSize | GlintColour | ClearWater | ClearLava
            | SneakSnap | LegacyCrouchPose => None,
            ViewTime | ViewWeather => None,
            ChatTimestamps | ChatCompact | ChatCopy | ChatSearch => None,
            CombatFeel | CombatIndicator | CombatSounds | CombatRules => None,
            HudPingCorner => Some(HudPing),
            HudCoordsCorner => Some(HudCoords),
            HudServerCorner => Some(HudServer),
            HudComboCorner => Some(HudCombo),
            HudArmourCorner | HudArmourPercent => Some(HudArmour),
            HudEffectsCorner => Some(HudEffects),
            HudHeldCorner => Some(HudHeld),
            _ => Some(Crosshair),
        }
    }
    pub fn switch(self, p: &Pvp) -> Option<bool> {
        let c = &p.crosshair;
        if let Some(on) = p.assist.get(self) {
            return Some(on);
        }
        if ported::kind(self).is_some() {
            return p.ported.switch(self);
        }
        if particle_types::has(self) {
            return p.particle_types.switch(self);
        }
        Some(match self {
            Opt::HudItems => p.hud.items,
            Opt::HudToggles => p.hud.toggles,
            Opt::HudSaturation => p.hud.saturation,
            Opt::HudCooldowns => p.hud.cooldowns,
            Opt::HudSession => p.hud.session,
            Opt::HudStopwatch => p.hud.stopwatch,
            Opt::HudCompass => p.hud.compass,
            Opt::HudPacks => p.hud.packs,
            Opt::Crosshair => c.custom,
            Opt::CrosshairOutline => c.outline,
            Opt::CrosshairDot => c.dot,
            Opt::Outline => p.outline.custom,
            Opt::Hit => p.hit.custom,
            Opt::HudArmour => p.hud.armour,
            Opt::HudArmourPercent => p.hud.armour_percent,
            Opt::HudEffects => p.hud.effects,
            Opt::HudHeld => p.hud.held,
            Opt::HudBackground => p.hud.background,
            Opt::HudShadow => p.hud.shadow,
            Opt::HudPing => p.hud.ping,
            Opt::HudCoords => p.hud.coords,
            Opt::HudServer => p.hud.server,
            Opt::HudCombo => p.hud.combo,
            Opt::HudFps => p.hud.fps,
            Opt::HudCps => p.hud.cps,
            Opt::HudKeys => p.hud.keys,
            Opt::HudClock => p.hud.clock,
            Opt::HudReach => p.hud.reach,
            Opt::HudSpeed => p.hud.speed,
            Opt::NumericEnchants => p.tweaks.numeric_enchants,
            Opt::ClearWater => p.tweaks.clear_water,
            Opt::ClearLava => p.tweaks.clear_lava,
            Opt::SneakSnap => p.tweaks.sneak_snap,
            Opt::LegacyCrouchPose => p.tweaks.legacy_crouch_pose,
            Opt::ChatTimestamps => p.chat.timestamps,
            Opt::ChatCompact => p.chat.compact,
            Opt::ChatCopy => p.chat.copy,
            Opt::ChatSearch => p.chat.search,
            Opt::CombatIndicator => p.combat.indicator,
            Opt::CombatSounds => p.combat.sounds,
            Opt::CombatRules => p.combat.rules,
            _ => return None,
        })
    }
    /// The value its button shows, for the options that aren't switches.
    pub fn value(self, p: &Pvp) -> Option<String> {
        let c = &p.crosshair;
        if ported::kind(self).is_some() {
            return p.ported.value(self);
        }
        if particle_types::has(self) {
            return p.particle_types.value(self);
        }
        Some(match self {
            Opt::CrosshairShape => c.shape.label(),
            Opt::CrosshairSize => c.size.to_string(),
            Opt::CrosshairGap => c.gap.to_string(),
            Opt::CrosshairThickness => c.thickness.to_string(),
            Opt::CrosshairColour => c.colour.label(),
            Opt::CrosshairHover => match c.hover {
                Some(colour) => colour.label(),
                None => crate::lang::get_or("Off", "Off"),
            },
            Opt::OutlineColour => p.outline.colour.label(),
            Opt::OutlineOpacity => format!("{}%", p.outline.opacity),
            Opt::OutlineThickness => format!("{}x", p.outline.thickness),
            Opt::OutlineFill => match p.outline.fill {
                Some(colour) => colour.label(),
                None => crate::lang::get_or("Off", "Off"),
            },
            Opt::HitColour => p.hit.colour.label(),
            Opt::HitOpacity => format!("{}%", p.hit.opacity),
            Opt::HudArmourCorner => corner_label(p.hud.armour_corner),
            Opt::HudEffectsCorner => corner_label(p.hud.effects_corner),
            Opt::HudHeldCorner => corner_label(p.hud.held_corner),
            Opt::HudPingCorner => corner_label(p.hud.ping_corner),
            Opt::HudCoordsCorner => corner_label(p.hud.coords_corner),
            Opt::HudServerCorner => corner_label(p.hud.server_corner),
            Opt::HudComboCorner => corner_label(p.hud.combo_corner),
            Opt::HudFpsCorner => corner_label(p.hud.fps_corner),
            Opt::HudCpsCorner => corner_label(p.hud.cps_corner),
            Opt::HudKeysCorner => corner_label(p.hud.keys_corner),
            Opt::HudClockCorner => corner_label(p.hud.clock_corner),
            Opt::HudReachCorner => corner_label(p.hud.reach_corner),
            Opt::HudSpeedCorner => corner_label(p.hud.speed_corner),
            Opt::HudItemsCorner => corner_label(p.hud.items_corner),
            Opt::HudTogglesCorner => corner_label(p.hud.toggles_corner),
            Opt::HudSaturationCorner => corner_label(p.hud.saturation_corner),
            Opt::HudCooldownsCorner => corner_label(p.hud.cooldowns_corner),
            Opt::HudSessionCorner => corner_label(p.hud.session_corner),
            Opt::HudStopwatchCorner => corner_label(p.hud.stopwatch_corner),
            Opt::HudCompassCorner => corner_label(p.hud.compass_corner),
            Opt::HudPacksCorner => corner_label(p.hud.packs_corner),
            Opt::HudStopwatchKey => crate::keybinds::display_name(&p.stopwatch_key).plain(),
            Opt::HitParticles => format!("{}x", p.tweaks.hit_particles),
            Opt::HudOpacity => format!("{}%", p.hud.opacity),
            Opt::HudTextColour => p.hud.text.label(),
            Opt::HudEditorKey => crate::keybinds::display_name(&p.editor_key).plain(),
            Opt::FireLower => match p.tweaks.fire_lower {
                0 => crate::lang::get_or("Off", "Off"),
                v => format!("{v}%"),
            },
            Opt::ShieldSize => format!("{}%", p.tweaks.shield_size),
            Opt::TotemSize => format!("{}%", p.tweaks.totem_size),
            Opt::GlintColour => match p.tweaks.glint {
                Some(colour) => colour.label(),
                None => crate::lang::get_or("Off", "Off"),
            },
            Opt::CombatFeel => match p.combat.legacy {
                true => crate::lang::get_or("horizon.pvp.combat_feel.legacy", "Legacy (1.8.9)"),
                false => crate::lang::get_or("horizon.pvp.combat_feel.modern", "Modern"),
            },
            Opt::ViewTime => p.tweaks.time.map_or_else(world_label, ViewTime::label),
            Opt::ViewWeather => p
                .tweaks
                .weather
                .map_or_else(world_label, ViewWeather::label),
            _ => return None,
        })
    }
    /// A click; `back` (right button, wheel up) goes the other way.
    pub fn cycle(self, p: &mut Pvp, back: bool) {
        if let Some(v) = p.assist.get_mut(self) {
            *v = !*v;
            return;
        }
        if p.ported.cycle(self, back) {
            return;
        }
        if particle_types::has(self) {
            p.particle_types.cycle(self, back);
            return;
        }
        let c = &mut p.crosshair;
        let (o, h, u) = (&mut p.outline, &mut p.hit, &mut p.hud);
        let t = &mut p.tweaks;
        let corner = |c: Corner| step(&Corner::ALL, c, back);
        // Off, then every solid colour.
        let solid_or_off = |v: Option<Colour>| {
            let all = [None]
                .into_iter()
                .chain(Colour::ALL[1..].iter().copied().map(Some));
            step(&all.collect::<Vec<_>>(), v, back)
        };
        match self {
            Opt::Crosshair => c.custom = !c.custom,
            Opt::CrosshairShape => c.shape = step(&Shape::ALL, c.shape, back),
            Opt::CrosshairSize => c.size = step_num(c.size, SIZES.0, SIZES.1, back),
            Opt::CrosshairGap => c.gap = step_num(c.gap, GAPS.0, GAPS.1, back),
            Opt::CrosshairThickness => {
                c.thickness = step_num(c.thickness, THICKNESSES.0, THICKNESSES.1, back)
            }
            Opt::CrosshairColour => c.colour = c.colour.step(back),
            Opt::CrosshairOutline => c.outline = !c.outline,
            Opt::CrosshairDot => c.dot = !c.dot,
            Opt::CrosshairHover => {
                // Off, then every colour.
                let all: Vec<Option<Colour>> = std::iter::once(None)
                    .chain(Colour::ALL.into_iter().map(Some))
                    .collect();
                c.hover = step(&all, c.hover, back);
            }
            Opt::Outline => o.custom = !o.custom,
            Opt::OutlineColour => o.colour = o.colour.step_solid(back),
            Opt::OutlineOpacity => o.opacity = step_by(o.opacity, OPACITIES, 10, back),
            Opt::OutlineThickness => {
                o.thickness = step_by(o.thickness, OUTLINE_THICKNESSES, 1, back)
            }
            Opt::OutlineFill => o.fill = solid_or_off(o.fill),
            Opt::Hit => h.custom = !h.custom,
            Opt::HitColour => h.colour = h.colour.step_solid(back),
            Opt::HitOpacity => h.opacity = step_by(h.opacity, HIT_OPACITIES, 10, back),
            Opt::HudArmour => u.armour = !u.armour,
            Opt::HudArmourCorner => u.armour_corner = corner(u.armour_corner),
            Opt::HudArmourPercent => u.armour_percent = !u.armour_percent,
            Opt::HudEffects => u.effects = !u.effects,
            Opt::HudEffectsCorner => u.effects_corner = corner(u.effects_corner),
            Opt::HudHeld => u.held = !u.held,
            Opt::HudHeldCorner => u.held_corner = corner(u.held_corner),
            Opt::HudBackground => u.background = !u.background,
            Opt::HudOpacity => u.opacity = step_by(u.opacity, HUD_OPACITIES, 10, back),
            Opt::HudTextColour => u.text = u.text.step_solid(back),
            Opt::HudShadow => u.shadow = !u.shadow,
            // Bound through the controls' key capture (`Item::key_name`).
            Opt::HudEditorKey | Opt::HudStopwatchKey => {}
            Opt::HitParticles => t.hit_particles = step_by(t.hit_particles, HIT_PARTICLES, 1, back),
            Opt::HudPing => u.ping = !u.ping,
            Opt::HudPingCorner => u.ping_corner = corner(u.ping_corner),
            Opt::HudCoords => u.coords = !u.coords,
            Opt::HudCoordsCorner => u.coords_corner = corner(u.coords_corner),
            Opt::HudServer => u.server = !u.server,
            Opt::HudServerCorner => u.server_corner = corner(u.server_corner),
            Opt::HudCombo => u.combo = !u.combo,
            Opt::HudComboCorner => u.combo_corner = corner(u.combo_corner),
            Opt::HudFps => u.fps = !u.fps,
            Opt::HudFpsCorner => u.fps_corner = corner(u.fps_corner),
            Opt::HudCps => u.cps = !u.cps,
            Opt::HudCpsCorner => u.cps_corner = corner(u.cps_corner),
            Opt::HudKeys => u.keys = !u.keys,
            Opt::HudKeysCorner => u.keys_corner = corner(u.keys_corner),
            Opt::HudClock => u.clock = !u.clock,
            Opt::HudClockCorner => u.clock_corner = corner(u.clock_corner),
            Opt::HudReach => u.reach = !u.reach,
            Opt::HudReachCorner => u.reach_corner = corner(u.reach_corner),
            Opt::HudSpeed => u.speed = !u.speed,
            Opt::HudSpeedCorner => u.speed_corner = corner(u.speed_corner),
            Opt::HudItems => u.items = !u.items,
            Opt::HudItemsCorner => u.items_corner = corner(u.items_corner),
            Opt::HudToggles => u.toggles = !u.toggles,
            Opt::HudTogglesCorner => u.toggles_corner = corner(u.toggles_corner),
            Opt::HudSaturation => u.saturation = !u.saturation,
            Opt::HudSaturationCorner => u.saturation_corner = corner(u.saturation_corner),
            Opt::HudCooldowns => u.cooldowns = !u.cooldowns,
            Opt::HudCooldownsCorner => u.cooldowns_corner = corner(u.cooldowns_corner),
            Opt::HudSession => u.session = !u.session,
            Opt::HudSessionCorner => u.session_corner = corner(u.session_corner),
            Opt::HudStopwatch => u.stopwatch = !u.stopwatch,
            Opt::HudStopwatchCorner => u.stopwatch_corner = corner(u.stopwatch_corner),
            Opt::HudCompass => u.compass = !u.compass,
            Opt::HudCompassCorner => u.compass_corner = corner(u.compass_corner),
            Opt::HudPacks => u.packs = !u.packs,
            Opt::HudPacksCorner => u.packs_corner = corner(u.packs_corner),
            Opt::NumericEnchants => p.tweaks.numeric_enchants = !p.tweaks.numeric_enchants,
            Opt::FireLower => t.fire_lower = step_by(t.fire_lower, FIRE_LOWER, 10, back),
            Opt::ShieldSize => t.shield_size = step_by(t.shield_size, SHIELD_SIZES, 10, back),
            Opt::TotemSize => t.totem_size = step_by(t.totem_size, TOTEM_SIZES, 25, back),
            Opt::GlintColour => t.glint = solid_or_off(t.glint),
            Opt::ClearWater => t.clear_water = !t.clear_water,
            Opt::ClearLava => t.clear_lava = !t.clear_lava,
            Opt::SneakSnap => t.sneak_snap = !t.sneak_snap,
            Opt::LegacyCrouchPose => t.legacy_crouch_pose = !t.legacy_crouch_pose,
            Opt::ViewTime => {
                let all: Vec<_> = std::iter::once(None)
                    .chain(ViewTime::ALL.map(Some))
                    .collect();
                t.time = step(&all, t.time, back);
            }
            Opt::ChatTimestamps => p.chat.timestamps = !p.chat.timestamps,
            Opt::ChatCompact => p.chat.compact = !p.chat.compact,
            Opt::ChatCopy => p.chat.copy = !p.chat.copy,
            Opt::ChatSearch => p.chat.search = !p.chat.search,
            Opt::CombatFeel => p.combat.legacy = !p.combat.legacy,
            Opt::CombatIndicator => p.combat.indicator = !p.combat.indicator,
            Opt::CombatSounds => p.combat.sounds = !p.combat.sounds,
            Opt::CombatRules => p.combat.rules = !p.combat.rules,
            Opt::ViewWeather => {
                let all: Vec<_> = std::iter::once(None)
                    .chain(ViewWeather::ALL.map(Some))
                    .collect();
                t.weather = step(&all, t.weather, back);
            }
            Opt::HitPrediction
            | Opt::PredictionSound
            | Opt::CrystalOptimizer
            | Opt::AnchorOptimizer
            | Opt::ElytraOptimizer
            | Opt::DamageFlash
            | Opt::ExplosionCountdown
            | Opt::Hitboxes
            | Opt::HitboxWalls
            | Opt::Trails
            | Opt::HideExplosions
            | Opt::HideSmoke
            | Opt::HidePotions
            | Opt::HideTotem
            | Opt::HideScoreboard
            | Opt::HideScores
            | Opt::HideTitles
            | Opt::SmallTitles
            | Opt::HideBossBars
            | Opt::SmallBossBars
            | Opt::TabPing => {}
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;

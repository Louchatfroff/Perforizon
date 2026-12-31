use crate::glass::{from_oklab, mix_oklab, oklab};



const HUES: usize = 24;
const GREY: usize = HUES;
const LEVELS: usize = 8;
const MOST_PIXELS: usize = 4096;
const GREY_CHROMA: f32 = 0.04;
const DARKEST: f32 = 0.18;
const LIGHTEST: f32 = 0.96;
const REAL_COLOUR: f32 = 0.02;
const APART: usize = HUES / 8;
const SECOND: f32 = 0.2;



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Swatch {
    pub accent: u32,
    pub tint: u32,
    pub background: u32,
}

impl Swatch {
    pub fn of(accent: u32) -> Self {
        Self {
            accent,
            tint: accent,
            background: accent,
        }
    }

    pub fn fade(self, to: Self, part: f32) -> Self {
        if part <= 0. || self == to {
            return self;
        }
        if part >= 1. {
            return to;
        }
        Self {
            accent: mix_oklab(to.accent, self.accent, part),
            tint: mix_oklab(to.tint, self.tint, part),
            background: mix_oklab(to.background, self.background, part),
        }
    }



    pub fn from_cover(rgba: &[u8]) -> Option<Self> {
        let stride = (rgba.len() / 4).div_ceil(MOST_PIXELS).max(1);
        let mut cells = [[Cell::default(); LEVELS]; HUES + 1];
        let mut seen = 0.;
        for pixel in rgba.chunks_exact(4).step_by(stride) {
            if pixel[3] < 128 {
                continue;
            }
            let lab = oklab(u32::from_be_bytes([0, pixel[0], pixel[1], pixel[2]]));
            let vivid = lab[1].hypot(lab[2]) >= GREY_CHROMA
                && (DARKEST..=LIGHTEST).contains(&lab[0]);
            let hue = if vivid {
                let turn = lab[2].atan2(lab[1]).rem_euclid(std::f32::consts::TAU);
                (turn / std::f32::consts::TAU * HUES as f32) as usize % HUES
            } else {
                GREY
            };
            let level = ((lab[0].max(0.) * LEVELS as f32) as usize).min(LEVELS - 1);
            cells[hue][level].add(lab);
            seen += 1.;
        }
        if seen == 0. {
            return None;
        }



        let background = largest(cells.iter().flatten(), |c| c.count).colour();
        let coloured: f32 = cells[..HUES].iter().flatten().map(|c| c.count).sum();
        if coloured < seen * REAL_COLOUR {
            return Some(Self {
                accent: largest(&cells[GREY], |c| c.count * c.lightness()).colour(),
                tint: background,
                background,
            });
        }



        let strength: [f32; HUES] =
            std::array::from_fn(|hue| cells[hue].iter().map(Cell::strength).sum());
        let score = |hue: usize| {
            strength[hue]
                + (strength[(hue + 1) % HUES] + strength[(hue + HUES - 1) % HUES]) / 2.
        };
        let apart = |a: usize, b: usize| {
            let steps = a.abs_diff(b);
            steps.min(HUES - steps)
        };
        let best = |from: Option<usize>| {
            (0..HUES)
                .filter(|&hue| strength[hue] > 0. && from.is_none_or(|f| apart(hue, f) >= APART))
                .fold(None, |best: Option<usize>, hue| match best {
                    Some(b) if score(b) >= score(hue) => Some(b),
                    _ => Some(hue),
                })
        };
        let first = best(None)?;
        let accent = largest(&cells[first], Cell::strength).colour();
        let tint = best(Some(first))
            .filter(|&hue| score(hue) >= score(first) * SECOND)
            .map_or(accent, |hue| largest(&cells[hue], Cell::strength).colour());
        Some(Self {
            accent,
            tint,
            background,
        })
    }
}



#[derive(Clone, Copy, Default)]
struct Cell {
    count: f32,
    lab: [f32; 3],
}

impl Cell {
    fn add(&mut self, lab: [f32; 3]) {
        self.count += 1.;
        for (sum, value) in self.lab.iter_mut().zip(lab) {
            *sum += value;
        }
    }

    fn strength(&self) -> f32 {
        self.lab[1].hypot(self.lab[2])
    }

    fn lightness(&self) -> f32 {
        self.lab[0] / self.count.max(1.)
    }

    fn colour(&self) -> u32 {
        from_oklab(self.lab.map(|sum| sum / self.count.max(1.)))
    }
}

fn largest<'a>(cells: impl IntoIterator<Item = &'a Cell>, by: impl Fn(&Cell) -> f32) -> Cell {
    cells.into_iter().fold(Cell::default(), |best, cell| {
        if by(cell) > by(&best) {
            *cell
        } else {
            best
        }
    })
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass::oklch;

    fn picture(parts: &[(u32, usize)]) -> Vec<u8> {
        parts
            .iter()
            .flat_map(|&(c, count)| {
                std::iter::repeat_n([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255], count)
            })
            .flatten()
            .collect()
    }

    fn near(a: u32, b: u32) -> bool {
        let (a, b) = (oklab(a), oklab(b));
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.02)
    }



    #[test]
    fn a_small_real_colour_wins_over_black_and_white() {
        let cover = picture(&[(0x000000, 2000), (0xffffff, 1500), (0xd03040, 300)]);
        let swatch = Swatch::from_cover(&cover).unwrap();
        assert!(near(swatch.accent, 0xd03040), "{:06x}", swatch.accent);
        assert!(near(swatch.tint, 0xd03040));
        assert_eq!(swatch.background, 0x000000);
        assert_eq!(Swatch::from_cover(&cover), Some(swatch));
    }



    #[test]
    fn a_second_hue_gives_the_tint() {
        let cover = picture(&[(0xe07020, 2000), (0x2060c0, 1500)]);
        let swatch = Swatch::from_cover(&cover).unwrap();
        assert!(near(swatch.accent, 0xe07020), "{:06x}", swatch.accent);
        assert!(near(swatch.tint, 0x2060c0), "{:06x}", swatch.tint);
    }



    #[test]
    fn a_grey_cover_stays_grey_and_an_empty_one_has_no_colours() {
        let swatch = Swatch::from_cover(&picture(&[(0x202020, 900), (0xb0b0b0, 900)])).unwrap();
        assert!(near(swatch.accent, 0xb0b0b0), "{:06x}", swatch.accent);
        assert!(oklch(swatch.accent)[1] < 0.01);
        assert_eq!(Swatch::from_cover(&[]), None);
        assert_eq!(Swatch::from_cover(&[200, 10, 10, 0]), None);
    }



    #[test]
    fn a_fade_keeps_its_ends_and_passes_between_them() {
        let (from, to) = (Swatch::of(0x204080), Swatch::of(0xf0c060));
        assert_eq!(from.fade(to, 0.), from);
        assert_eq!(from.fade(to, 1.), to);
        let l = |s: Swatch| oklab(s.accent)[0];
        let mut last = l(from);
        for step in 1..=10 {
            let next = l(from.fade(to, step as f32 / 10.));
            assert!(next > last);
            last = next;
        }
    }
}

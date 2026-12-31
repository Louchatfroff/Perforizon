//! Horizon's mark (`docs/media/brand/mark-dark.svg`) on the text grid, for an inline text sprite.

/// The mark's name in the HUD atlas.
pub const SPRITE: &str = "horizon:gui/mark";
const PNG: &[u8] = include_bytes!("../../horizon-client/assets/horizon/textures/gui/mark.png");

pub const LOGO: &str = "perforizon:gui/logo";
const LOGO_PNG: &[u8] =
    include_bytes!("../../horizon-client/assets/horizon/textures/gui/perforizon.png");

/// The marks as the HUD atlas takes images.
pub fn images() -> impl Iterator<Item = (String, u32, u32, Vec<u8>)> {
    [(SPRITE, PNG), (LOGO, LOGO_PNG)]
        .into_iter()
        .map(|(name, png)| {
            let (width, height, rgba) = crate::hud::decode_bytes(png).expect("the mark is PNG");
            (name.to_owned(), width, height, rgba)
        })
}

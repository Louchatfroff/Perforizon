use super::Game;
use std::hash::{Hash, Hasher};

impl Game<'_> {
    pub(super) fn next_text_frame(&self) {
        let config = &self.settings.horizon;
        let mut screen = horizon_core::fast_hash::FxHasher::default();
        std::mem::discriminant(&self.screen).hash(&mut screen);
        self.title.is_some().hash(&mut screen);
        self.gui.atlas.font.next_text_frame(
            config.tekst,
            config.tekst_string_quads,
            screen.finish(),
        );
    }
}

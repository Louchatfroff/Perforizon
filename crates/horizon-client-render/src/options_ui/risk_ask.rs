use super::*;
use crate::{confirm_screen::Confirm, font::Font, pvp::Risks};

impl OptionsUi {
    pub(super) fn asking(&self) -> bool {
        self.resource_error.is_none() && !self.asked.is_empty()
    }

    pub(super) fn blocked(&self) -> bool {
        self.resource_error.is_some() || !self.asked.is_empty()
    }

    pub(super) fn hold_risks(&mut self, s: &mut Settings, before: Risks) {
        self.asked = s.extras.pvp.hold_risks(before);
        self.ask_focus = None;
        if !self.asked.is_empty() {
            self.relayout();
        }
    }

    fn ask(&self, font: &Font, size: (f32, f32)) -> Option<(Text, Text, Confirm)> {
        let opt = self.asked.first()?.opt;
        let caption = crate::lang::get_or(opt.caption_key(), opt.caption());
        let title = Text::translate("horizon.pvp.risk.title", &[Text::literal(caption)]);
        let message = Text::literal(opt.risk_text()?);
        let mut confirm = Confirm::new(font, size, &title, &message);
        confirm.focus = self.ask_focus;
        confirm.declare_no();
        Some((title, message, confirm))
    }

    pub(super) fn answer(&mut self, s: &mut Settings, yes: bool) -> Vec<Event> {
        self.ask_focus = None;
        let asked = self.asked.remove(0);
        self.relayout();
        if !yes {
            return vec![Event::ButtonClick];
        }
        s.extras.pvp.accept_risk(asked);
        vec![Event::ButtonClick, Event::Changed]
    }



    pub(super) fn click_ask(
        &mut self,
        s: &mut Settings,
        atlas: &HudAtlas,
        cursor: (f32, f32),
        size: (f32, f32),
    ) -> Vec<Event> {
        let answer = self
            .ask(&atlas.font, size)
            .and_then(|(_, _, confirm)| confirm.answer_at(cursor));
        answer.map_or_else(Vec::new, |yes| self.answer(s, yes))
    }

    pub(super) fn key_ask(
        &mut self,
        s: &mut Settings,
        atlas: &HudAtlas,
        key: winit::keyboard::KeyCode,
        shift: bool,
    ) -> Vec<Event> {
        use winit::keyboard::KeyCode as K;
        let Some((_, _, mut confirm)) = self.ask(&atlas.font, self.size) else {
            return Vec::new();
        };
        match key {
            K::Escape => return self.answer(s, false),
            K::Enter | K::NumpadEnter | K::Space => {
                if let Some(yes) = confirm.answer() {
                    return self.answer(s, yes);
                }
            }
            K::Tab => confirm.tab(shift),
            K::ArrowLeft => confirm.arrow(true),
            K::ArrowRight => confirm.arrow(false),
            _ => {}
        }
        self.ask_focus = confirm.focus;
        Vec::new()
    }



    pub(super) fn draw_ask(&self, batch: &mut HudBatch, atlas: &HudAtlas, cursor: (f32, f32)) {
        let size = (batch.width, batch.height);
        let Some((title, message, confirm)) = self.ask(&atlas.font, size) else {
            return;
        };
        crate::widgets::begin_screen(|| {
            crate::widgets::ScreenInfo::new(
                "options/risk",
                crate::widgets::join_for_narration(&[
                    title.plain().as_str(),
                    message.plain().as_str(),
                ]),
            )
        });
        let labels = [&tr("horizon.pvp.risk.accept"), &tr("gui.cancel")];
        let [yes, no] = confirm.buttons;
        let (left, right) = confirm.lines.iter().fold(
            (yes.0, no.0 + 150.0),
            |(left, right), (line, x, _)| {
                (left.min(*x), right.max(x + atlas.font.width_text(line)))
            },
        );
        let top = confirm.lines[0].2;
        let plate = [
            left - 10.0,
            top - 10.0,
            right - left + 20.0,
            yes.1 + 20.0 - top + 20.0,
        ];
        crate::graphics_style::dark_plate(batch, atlas, plate);
        confirm.draw(batch, atlas, cursor, labels);
    }
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        extras::Item,
        pvp::Opt as PvpOpt,
        pvp_ui::PvpRow,
        settings_shell::{Shell, Target},
    };
    use winit::keyboard::KeyCode;

    const SIZE: (f32, f32) = (854.0, 480.0);

    fn click(ui: &mut OptionsUi, s: &mut Settings, at: (f32, f32)) -> Vec<Event> {
        let atlas = crate::hud::test_atlas();
        ui.click(s, &atlas, at.0, at.1, SIZE, [854, 480], false, false)
    }

    fn press_crystal(ui: &mut OptionsUi, s: &mut Settings) {
        let row = PvpRow::Item(Item::Pvp(PvpOpt::CrystalOptimizer));
        let shell: &mut Shell<_> = &mut ui.pvp;
        shell.show("horizon.pvp.header.assist");
        shell.set_focus(Some(Target::Row(row)));
        let at = shell.point_at(s, SIZE, row);
        click(ui, s, at);
    }

    #[test]
    fn a_risk_turns_on_only_after_a_yes() {
        let mut s = Settings::default();
        let mut ui = OptionsUi::default();
        ui.open_at(true, Page::Pvp);
        ui.size = SIZE;
        let atlas = crate::hud::test_atlas();

        press_crystal(&mut ui, &mut s);
        assert!(ui.asking() && !s.extras.pvp.assist.crystal);
        ui.key(&mut s, &atlas, KeyCode::Enter, None);
        assert!(ui.asking());
        ui.key(&mut s, &atlas, KeyCode::Escape, None);
        assert!(!ui.asking() && !s.extras.pvp.assist.crystal);
        assert_eq!(ui.page(), Page::Pvp);

        press_crystal(&mut ui, &mut s);
        let (x, y) = ui.ask(&atlas.font, SIZE).unwrap().2.buttons[0];
        let events = click(&mut ui, &mut s, (x + 1.0, y + 1.0));
        assert!(events.contains(&Event::Changed));
        assert!(!ui.asking() && s.extras.pvp.assist.crystal);

        press_crystal(&mut ui, &mut s);
        assert!(!ui.asking() && !s.extras.pvp.assist.crystal);
    }
}

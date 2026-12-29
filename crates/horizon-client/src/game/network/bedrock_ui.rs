use super::{
    Game,
    bedrock::{Summary, diag_text},
};
use horizon_bedrock::events::LogLevel;
use horizon_client::{
    font::Font,
    hud::{HudBatch, rgba},
    text::Text,
    ui,
};

const HEADER: f32 = 33.0;
const FOOTER: f32 = 33.0;
const ROW: f32 = 11.0;
const LOG_LINES: usize = 100;

struct Row {
    text: Text,
    color: u32,
    indent: f32,
}

fn done_rect(w: f32, h: f32) -> (f32, f32) {
    (((w - 200.0) / 2.0).floor(), h - FOOTER + 6.0)
}

impl Game<'_> {
    pub(super) fn bedrock_line(&self) -> Text {
        match self.bedrock.summary() {
            Summary::Off => Text::translate("horizon.bedrock.state.off", &[]),
            Summary::Waiting => Text::translate("horizon.bedrock.state.waiting", &[]),
            Summary::Starting => Text::translate("horizon.bedrock.state.starting", &[]),
            Summary::Running(n) => Text::tr("horizon.bedrock.state.running", &[&n]),
            Summary::Degraded(why) => Text::tr("horizon.bedrock.state.degraded", &[&why]),
            Summary::Failed(why) => Text::tr("horizon.bedrock.state.failed", &[&why]),
        }
    }

    fn bedrock_rows(&self, font: &Font, width: f32) -> Vec<Row> {
        let white = u32::MAX;
        let gray = rgba(170, 170, 170, 255);
        let yellow = rgba(255, 255, 85, 255);
        let red = rgba(255, 85, 85, 255);
        let mut rows = Vec::new();
        let mut add = |text: String, color: u32, indent: f32| {
            for (line, _) in font.split_lines(&Text::literal(text), width - indent) {
                rows.push(Row {
                    text: line,
                    color,
                    indent,
                });
            }
        };
        add(self.bedrock_line().plain(), white, 0.0);
        add(
            Text::translate("horizon.bedrock.privacy", &[]).plain(),
            gray,
            0.0,
        );
        let Some(bridge) = self.bedrock.bridge() else {
            return rows;
        };
        if let Some(prompt) = bridge.status().xbox_sign_in {
            add(
                Text::tr("horizon.bedrock.sign_in", &[&prompt.url, &prompt.code]).plain(),
                yellow,
                0.0,
            );
        }
        let diagnoses = bridge.diagnose();
        add(
            Text::translate("horizon.bedrock.diag.heading", &[]).plain(),
            white,
            0.0,
        );
        if diagnoses.is_empty() {
            add(
                Text::translate("horizon.bedrock.diag.none", &[]).plain(),
                gray,
                8.0,
            );
        }
        for d in &diagnoses {
            add(diag_text(d, "title"), yellow, 8.0);
            add(diag_text(d, "explanation"), white, 16.0);
            add(diag_text(d, "fix"), gray, 16.0);
        }
        add(
            Text::translate("horizon.bedrock.log.heading", &[]).plain(),
            white,
            0.0,
        );
        for entry in bridge.log(LOG_LINES) {
            let time = chrono::DateTime::from_timestamp_millis(entry.ts_ms as i64)
                .map(|t| {
                    t.with_timezone(&chrono::Local)
                        .format("%H:%M:%S")
                        .to_string()
                })
                .unwrap_or_default();
            let color = match entry.level {
                LogLevel::Error => red,
                LogLevel::Warn => yellow,
                _ => gray,
            };
            add(
                format!("{time} {:?}: {}", entry.source, entry.message),
                color,
                8.0,
            );
        }
        rows
    }

    pub(super) fn draw_bedrock_view(&self, batch: &mut HudBatch) {
        horizon_client::widgets::begin_screen(|| {
            horizon_client::widgets::ScreenInfo::new(
                "bedrock_friends",
                super::screen_info::tr("horizon.bedrock.diag.title", &[]),
            )
        });
        let atlas = &self.gui.atlas;
        let (w, h) = (batch.width, batch.height);
        ui::menu_background(batch, atlas, 0.0, 0.0, w, h, true);
        self.draw_screen_phase(batch, horizon_client::screen_draw::RenderPhase::Background);
        ui::list_background(batch, atlas, HEADER, h - FOOTER, true);
        let title = Text::translate("horizon.bedrock.diag.title", &[]);
        let tw = atlas.font.width_text(&title);
        batch.text_styled(
            atlas,
            &title,
            ((w - tw) / 2.0).floor(),
            12.0,
            u32::MAX,
            true,
        );
        let width = (w - 40.0).min(420.0);
        let left = ((w - width) / 2.0).floor();
        let rows = self.bedrock_rows(&atlas.font, width);
        let visible = h - HEADER - FOOTER;
        let limit = (rows.len() as f32 * ROW + 8.0 - visible).max(0.0);
        let scroll = self.bedrock.diag_scroll.get().clamp(0.0, limit);
        self.bedrock.diag_scroll.set(scroll);
        let first = batch.vertices.len();
        for (i, row) in rows.iter().enumerate() {
            let y = HEADER + 4.0 + i as f32 * ROW - scroll;
            if y + ROW < HEADER || y > h - FOOTER {
                continue;
            }
            batch.text_styled(atlas, &row.text, left + row.indent, y, row.color, true);
        }
        batch.clip_since(first, 0.0, HEADER, w, h - FOOTER);
        ui::separators(batch, atlas, HEADER, h - FOOTER, true);
        let (dx, dy) = done_rect(w, h);
        let hover = ui::hovered(self.cursor.pixel(), dx, dy, 200.0, 20.0);
        ui::action_button(
            batch,
            atlas,
            horizon_client::widgets::Action::Done,
            dx,
            dy,
            200.0,
            20.0,
            &Text::translate("gui.done", &[]),
            true,
            hover,
        );
        self.draw_screen_phase(batch, horizon_client::screen_draw::RenderPhase::Foreground);
    }

    pub(super) fn bedrock_view_done_hit(&self) -> bool {
        let (w, h) = self.gui_size();
        let (dx, dy) = done_rect(w, h);
        ui::hovered(self.cursor.input(), dx, dy, 200.0, 20.0)
    }
}

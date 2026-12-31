use horizon_hooks::pages::{self as added, Act};

use crate::{
    extras::Item,
    extras_ui::{self, act, added_shell_row, group_named, item_row, pages, steps},
    graphics::{LowLatencyMode, RawInputHandlerMode},
    graphics_ui, lang,
    options_ui::{Event, Link, Page},
    pad_glyph::Glyphs,
    pvp::{self, Opt},
    settings::Settings,
    settings_shell::{self as shell, Group, Output, Row, Screen, Sheet, Value},
};

const TITLE: &str = "horizon.pages.center";
const CULLING: graphics_ui::Item = graphics_ui::Item::Horizon(graphics_ui::H::EntityCulling);
const HUD: [Opt; 4] = [Opt::HudFps, Opt::HudCps, Opt::HudKeys, Opt::HudArmour];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Quick,
    Visual,
    Pvp,
    Network,
    Interface,
    Added(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CenterRow {
    Item(Item),
    Culling,
    Latency,
    LowLatency,
    FrameWarp,
    RawInput,
    RawInputHandler,
    EventThread,
    AsyncLogger,
    HudEditor,
    PvpPreset,
    Bedrock,
    Ngrok,
    Open(Page),
    Added(usize, usize),
}

#[derive(Default)]
pub(crate) struct CenterScreen {
    pub(crate) in_world: bool,
    pub(crate) split_guest: bool,
    pub(crate) framebuffer: [i32; 2],
    pub(crate) output: crate::gfx::EffectiveOutput,
    pub(crate) glyphs: Glyphs,
    pub(crate) links: Option<[Link; 2]>,
    sliding: Option<(usize, usize)>,
}

fn sections() -> impl Iterator<Item = (usize, &'static dyn added::Page)> {
    let pages = pages().iter().copied().enumerate();
    pages.filter(|(_, page)| page.place() == added::Place::Center)
}

fn open(page: Page, key: &'static str) -> Row<CenterRow> {
    let about = crate::options_ui::pages::horizon_page_tooltip(page);
    Row::new(CenterRow::Open(page), lang::get(key), Value::Press)
        .about(about.map(lang::get).unwrap_or_default())
}

fn link(id: CenterRow, name: &str, about: &str, state: Option<Link>) -> Row<CenterRow> {
    let shown = match state.unwrap_or(Link::Off) {
        Link::Off => "horizon.center.link.off",
        Link::Waiting => "horizon.center.link.waiting",
        Link::Starting => "horizon.center.link.starting",
        Link::On => "horizon.center.link.on",
        Link::Problem => "horizon.center.link.problem",
    };
    let about = match state {
        Some(Link::Problem) => "horizon.center.link.problem.tooltip",
        _ => about,
    };
    let why = state
        .is_none()
        .then(|| lang::get("horizon.center.link.no_world"));
    Row::new(id, lang::get(name), Value::Choice(lang::get(shown)))
        .about(lang::get(about))
        .blocked(why)
}

fn item(item: Item, s: &Settings) -> Row<CenterRow> {
    item_row(CenterRow::Item(item), item, s)
}

impl Screen for CenterScreen {
    type Page = Tab;
    type Row = CenterRow;
    fn title(&self) -> &'static str {
        TITLE
    }
    fn note_lines(&self) -> usize {
        extras_ui::NOTE_LINES
    }
    fn stamp(&self, s: &Settings) -> u64 {
        let mut rows = Vec::new();
        for (_, page) in sections() {
            page.rows(&mut rows);
        }
        shell::stamp_of(&(
            (&s.extras, &s.horizon, &s.controller, s.fullbright_held),
            (self.in_world, self.split_guest, self.output, self.glyphs),
            self.links,
            rows,
        ))
    }
    fn sheets(&self, s: &Settings) -> Vec<Sheet<Tab, CenterRow>> {
        let sheet = |tab, name: &'static str, about: &str, rows| {
            let groups = vec![Group { name, rows }];
            Sheet::new(tab, lang::get(name), lang::get(about), groups)
        };
        let mut quick = Vec::new();
        if !s.fullbright_held {
            quick.push(item(Item::Fullbright, s));
        }
        quick.extend([
            item(Item::DynamicLights, s),
            graphics_ui::item_row(CenterRow::Culling, CULLING, s, &self.output),
            Row::new(
                CenterRow::Latency,
                lang::get("horizon.center.latency"),
                Value::Switch(s.horizon.latency_hud),
            )
            .about(lang::get("horizon.center.latency.tooltip")),
            Row::new(
                CenterRow::LowLatency,
                lang::get("horizon.center.low_latency"),
                Value::Choice(lang::get(match s.horizon.low_latency {
                    LowLatencyMode::Off => "horizon.center.low_latency.off",
                    LowLatencyMode::Queue => "horizon.center.low_latency.queue",
                    LowLatencyMode::On => "horizon.center.low_latency.on",
                    LowLatencyMode::Boost => "horizon.center.low_latency.boost",
                })),
            )
            .about(lang::get("horizon.center.low_latency.tooltip")),
            Row::new(
                CenterRow::FrameWarp,
                lang::get("horizon.center.frame_warp"),
                Value::Switch(s.horizon.frame_warp),
            )
            .about(lang::get("horizon.center.frame_warp.tooltip")),
        ]);
        if cfg!(windows) {
            quick.push(
                Row::new(
                    CenterRow::RawInput,
                    lang::get("horizon.center.raw_input"),
                    Value::Switch(s.horizon.buffered_raw_input),
                )
                .about(lang::get("horizon.center.raw_input.tooltip"))
                .blocked(
                    (s.horizon.raw_input_handler != RawInputHandlerMode::Off)
                        .then(|| lang::get("horizon.center.raw_input.replaced")),
                ),
            );
            quick.push(
                Row::new(
                    CenterRow::RawInputHandler,
                    lang::get("horizon.center.raw_input_handler"),
                    Value::Choice(lang::get(match s.horizon.raw_input_handler {
                        RawInputHandlerMode::Off => "horizon.center.raw_input_handler.off",
                        RawInputHandlerMode::NoLegacy => {
                            "horizon.center.raw_input_handler.nolegacy"
                        }
                        RawInputHandlerMode::Unoptimized => {
                            "horizon.center.raw_input_handler.unoptimized"
                        }
                    })),
                )
                .about(lang::get("horizon.center.raw_input_handler.tooltip")),
            );
        }
        if crate::event_thread::SUPPORTED {
            quick.push(
                Row::new(
                    CenterRow::EventThread,
                    lang::get("horizon.center.event_thread"),
                    Value::Switch(s.horizon.event_thread),
                )
                .about(lang::get("horizon.center.event_thread.tooltip")),
            );
        }
        quick.push(
            Row::new(
                CenterRow::AsyncLogger,
                lang::get("horizon.center.async_logger"),
                Value::Switch(s.horizon.async_logger),
            )
            .about(lang::get("horizon.center.async_logger.tooltip")),
        );
        let visual = vec![
            open(Page::Graphics, "options.video"),
            open(Page::GraphicsBenchmark, graphics_ui::Page::Benchmark.name())
                .about(lang::get(graphics_ui::Page::Benchmark.about()))
                .blocked(
                    self.in_world
                        .then(|| lang::get("horizon.center.benchmark.in_world")),
                ),
            open(Page::ShaderPacks, "horizon.pages.shader_packs"),
        ];
        let press =
            |id, name, about| Row::new(id, lang::get(name), Value::Press).about(lang::get(about));
        let mut hud = vec![
            press(
                CenterRow::HudEditor,
                "horizon.pvp.editor",
                "horizon.pvp.editor.tooltip",
            )
            .live(self.in_world),
            press(
                CenterRow::PvpPreset,
                "horizon.pvp.preset",
                "horizon.pvp.preset.tooltip",
            ),
        ];
        hud.extend(HUD.map(|opt| item(Item::Pvp(opt), s)));
        hud.push(open(Page::Pvp, "horizon.pages.open.pvp"));
        let network = vec![
            link(
                CenterRow::Bedrock,
                "horizon.bedrock.button",
                "horizon.center.bedrock.tooltip",
                self.links.map(|l| l[0]),
            ),
            link(
                CenterRow::Ngrok,
                "horizon.ngrok.button",
                "horizon.center.ngrok.tooltip",
                self.links.map(|l| l[1]),
            ),
        ];
        let mut interface = vec![
            item(Item::CardMenus, s),
            item(Item::ThemeStyle, s),
            item(Item::ThemeColours, s),
        ];
        if !self.split_guest {
            interface.push(open(Page::Packs, "options.resourcepack"));
        }
        interface.extend([
            open(Page::Skin, "options.skinCustomisation"),
            open(Page::Mods, "horizon.pages.open.mods"),
            open(Page::Extras, "horizon.pages.open.extras"),
        ]);
        let mut sheets = vec![
            sheet(
                Tab::Quick,
                "horizon.center.quick",
                "horizon.center.quick.tooltip",
                quick,
            ),
            sheet(
                Tab::Visual,
                "horizon.center.visual",
                "horizon.center.visual.tooltip",
                visual,
            ),
            sheet(
                Tab::Pvp,
                "horizon.pages.pvp",
                "horizon.pages.pvp.tooltip",
                hud,
            ),
            sheet(
                Tab::Network,
                "horizon.center.network",
                "horizon.center.network.tooltip",
                network,
            ),
        ];
        for (at, page) in sections() {
            let mut groups = Vec::new();
            let mut name = page.title();
            let mut rows = Vec::new();
            page.rows(&mut rows);
            for (r, row) in rows.into_iter().enumerate() {
                if let added::Row::Heading(key) = row {
                    name = key;
                    continue;
                }
                let id = CenterRow::Added(at, r);
                let rows = added_shell_row(id, r, row, s, page, self.glyphs);
                group_named(&mut groups, name).rows.extend(rows);
            }
            if !groups.is_empty() {
                let title = lang::get(page.title());
                sheets.push(Sheet::new(Tab::Added(at), title, String::new(), groups));
            }
        }
        sheets.push(sheet(
            Tab::Interface,
            "horizon.center.interface",
            "horizon.center.interface.tooltip",
            interface,
        ));
        sheets
    }
    fn press(&mut self, s: &mut Settings, row: CenterRow, back: bool) -> Vec<Output> {
        match row {
            CenterRow::Item(item) => item.cycle(&mut s.extras, back),
            CenterRow::Culling => CULLING.cycle(s, back, self.framebuffer, &self.output),
            CenterRow::Latency => s.horizon.latency_hud = !s.horizon.latency_hud,
            CenterRow::LowLatency => {
                let all = LowLatencyMode::ALL;
                let at = all.iter().position(|m| *m == s.horizon.low_latency);
                let step = if back { all.len() - 1 } else { 1 };
                s.horizon.low_latency = all[(at.unwrap_or(0) + step) % all.len()];
            }
            CenterRow::FrameWarp => s.horizon.frame_warp = !s.horizon.frame_warp,
            CenterRow::RawInput => {
                s.horizon.buffered_raw_input = !s.horizon.buffered_raw_input;
            }
            CenterRow::RawInputHandler => {
                let all = RawInputHandlerMode::ALL;
                let at = all.iter().position(|m| *m == s.horizon.raw_input_handler);
                let step = if back { all.len() - 1 } else { 1 };
                s.horizon.raw_input_handler = all[(at.unwrap_or(0) + step) % all.len()];
            }
            CenterRow::EventThread => s.horizon.event_thread = !s.horizon.event_thread,
            CenterRow::AsyncLogger => s.horizon.async_logger = !s.horizon.async_logger,
            CenterRow::PvpPreset => pvp::apply_preset(s),
            CenterRow::HudEditor => return vec![Output::Event(Event::HudEditor)],
            CenterRow::Bedrock => return vec![Output::Event(Event::BedrockToggle)],
            CenterRow::Ngrok => return vec![Output::Event(Event::NgrokToggle)],
            CenterRow::Open(Page::ShaderPacks) => return graphics_ui::open_shader_packs(s),
            CenterRow::Open(page) => return vec![Output::Push(page)],
            CenterRow::Added(page, r) => {
                return act(page, r, if back { Act::PressBack } else { Act::Press });
            }
        }
        vec![Output::Event(Event::Changed)]
    }
    fn slide(&mut self, _s: &mut Settings, row: CenterRow, position: f32) {
        if let CenterRow::Added(page, r) = row {
            self.sliding = Some((page, r));
            act(page, r, Act::Slide(position));
        }
    }
    fn slider_released(&mut self) -> Vec<Output> {
        let released = self.sliding.take();
        released.map_or_else(Vec::new, |(page, r)| act(page, r, Act::Submit))
    }
    fn wheel_step(&mut self, s: &mut Settings, row: CenterRow, back: bool) -> Option<Vec<Output>> {
        let steps = match row {
            CenterRow::Item(_)
            | CenterRow::Culling
            | CenterRow::Latency
            | CenterRow::LowLatency
            | CenterRow::FrameWarp
            | CenterRow::RawInput
            | CenterRow::RawInputHandler
            | CenterRow::EventThread
            | CenterRow::AsyncLogger => true,
            CenterRow::Added(page, r) => steps(page, r),
            _ => false,
        };
        steps.then(|| self.press(s, row, back))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_shell::{Hosted, Shell};
    use std::sync::Mutex;

    const SIZES: [(f32, f32); 4] = [
        (320.0, 240.0),
        (427.0, 240.0),
        (480.0, 320.0),
        (960.0, 523.0),
    ];

    fn click(
        shell: &mut Shell<CenterScreen>,
        s: &mut Settings,
        size: (f32, f32),
        row: CenterRow,
    ) -> Vec<Output> {
        let at = shell.point_at(s, size, row);
        assert!(at.0 >= 0.0 && at.0 < size.0 && at.1 >= 0.0 && at.1 < size.1);
        shell.click(s, at, size, false, false, false)
    }

    #[test]
    fn quick_switches_change_their_settings_at_each_size() {
        for size in SIZES {
            let mut s = Settings::default();
            let mut shell = Shell::<CenterScreen>::default();
            for row in [
                CenterRow::Item(Item::Fullbright),
                CenterRow::Item(Item::DynamicLights),
                CenterRow::Culling,
                CenterRow::Latency,
                CenterRow::LowLatency,
                CenterRow::FrameWarp,
            ] {
                let before = (s.extras.clone(), s.horizon.clone());
                let outputs = click(&mut shell, &mut s, size, row);
                assert!(outputs.contains(&Output::Event(Event::Changed)), "{row:?}");
                assert!(before != (s.extras.clone(), s.horizon.clone()), "{row:?}");
            }
            assert!(s.extras.fullbright && s.horizon.latency_hud);
        }
    }

    #[test]
    fn links_open_their_pages_and_the_editor_needs_a_world() {
        let mut s = Settings::default();
        let mut shell = Shell::<CenterScreen>::default();
        shell.show(Tab::Interface);
        let skin = click(&mut shell, &mut s, SIZES[0], CenterRow::Open(Page::Skin));
        assert!(skin.contains(&Output::Push(Page::Skin)));
        shell.show(Tab::Pvp);
        assert!(click(&mut shell, &mut s, SIZES[0], CenterRow::HudEditor).is_empty());
        shell.screen.in_world = true;
        let editor = click(&mut shell, &mut s, SIZES[0], CenterRow::HudEditor);
        assert!(editor.contains(&Output::Event(Event::HudEditor)));
    }

    #[test]
    fn the_benchmark_opens_from_the_title_only() {
        let mut s = Settings::default();
        let mut shell = Shell::<CenterScreen>::default();
        shell.show(Tab::Visual);
        let row = CenterRow::Open(Page::GraphicsBenchmark);
        let opened = click(&mut shell, &mut s, SIZES[0], row);
        assert!(opened.contains(&Output::Push(Page::GraphicsBenchmark)));
        shell.screen.in_world = true;
        assert!(click(&mut shell, &mut s, SIZES[0], row).is_empty());
    }

    #[test]
    fn network_rows_need_an_own_world_and_ask_the_game_to_switch() {
        for size in SIZES {
            let mut s = Settings::default();
            let mut shell = Shell::<CenterScreen>::default();
            shell.show(Tab::Network);
            for (row, event) in [
                (CenterRow::Bedrock, Event::BedrockToggle),
                (CenterRow::Ngrok, Event::NgrokToggle),
            ] {
                shell.screen.links = None;
                assert!(click(&mut shell, &mut s, size, row).is_empty());
                shell.screen.links = Some([Link::Off, Link::Problem]);
                let outputs = click(&mut shell, &mut s, size, row);
                assert!(outputs.contains(&Output::Event(event)));
            }
        }
    }

    #[test]
    fn a_split_guest_gets_no_resource_packs() {
        let mut screen = CenterScreen::default();
        let packs = |screen: &CenterScreen| {
            let sheets = screen.sheets(&Settings::default());
            let mut rows = sheets.iter().flat_map(|s| &s.groups).flat_map(|g| &g.rows);
            rows.any(|r| r.id == CenterRow::Open(Page::Packs))
        };
        assert!(packs(&screen));
        screen.split_guest = true;
        assert!(!packs(&screen));
    }

    static ACTS: Mutex<Vec<Act>> = Mutex::new(Vec::new());
    struct Player;
    impl added::Page for Player {
        fn id(&self) -> &'static str {
            "test.player"
        }
        fn title(&self) -> &'static str {
            "test.player"
        }
        fn place(&self) -> added::Place {
            added::Place::Center
        }
        fn rows(&self, rows: &mut Vec<added::Row>) {
            rows.push(added::Row::Slider {
                label: "test.player.seek",
                value: 0.0,
                text: added::Label::Value("0:00".into()),
            });
        }
        fn act(&self, _: usize, act: Act) {
            ACTS.lock().unwrap().push(act);
        }
    }

    #[test]
    fn a_registered_slider_is_submitted_once_when_let_go() {
        crate::options_ui::pages::set_test_pages(Some(&[&Player]));
        let mut s = Settings::default();
        let mut screen = CenterScreen::default();
        let sheets = screen.sheets(&s);
        assert!(sheets.iter().any(|sheet| sheet.id == Tab::Added(0)));
        let row = CenterRow::Added(0, 0);
        screen.slide(&mut s, row, 0.25);
        screen.slide(&mut s, row, 0.5);
        screen.slider_released();
        screen.slider_released();
        let mut ui = crate::options_ui::OptionsUi::default();
        ui.open_at(true, Page::Center);
        ui.center.screen.slide(&mut s, row, 0.75);
        ui.back(&mut s);
        crate::options_ui::pages::set_test_pages(None);
        let acts = std::mem::take(&mut *ACTS.lock().unwrap());
        assert_eq!(
            acts,
            [
                Act::Slide(0.25),
                Act::Slide(0.5),
                Act::Submit,
                Act::Slide(0.75),
                Act::Submit
            ]
        );
    }
}

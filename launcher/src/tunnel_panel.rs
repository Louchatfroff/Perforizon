use super::servers_page::Field;
use super::*;
use horizon_launcher::servers::{self, Status};
use serde_json::Value;
use std::path::PathBuf;

const NGROK_TOKEN_URL: &str = "https://dashboard.ngrok.com/get-started/your-authtoken";
const NGROK_DOWNLOAD_URL: &str = "https://ngrok.com/download";

pub(super) enum Event {
    Token(PathBuf, bool),
    Saved(PathBuf, Result<(), String>),
    Cleared(PathBuf, Result<(), String>),
}

pub(super) struct Tunnel {
    dir: Option<PathBuf>,
    token_saved: Option<bool>,
    reading: bool,
    busy: bool,
    message: Option<Result<String, String>>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
}

impl Tunnel {
    pub(super) fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            dir: None,
            token_saved: None,
            reading: false,
            busy: false,
            message: None,
            tx,
            rx,
        }
    }
}

impl Launcher {
    pub(super) fn tunnel_tick(&mut self, showing: bool) -> bool {
        let mut changed = false;
        while let Ok(event) = self.tunnel.rx.try_recv() {
            changed = true;
            let tunnel = &mut self.tunnel;
            match event {
                Event::Token(dir, saved) => {
                    if tunnel.dir.as_ref() == Some(&dir) {
                        tunnel.reading = false;
                        tunnel.token_saved = Some(saved);
                    }
                }
                Event::Saved(dir, result) => {
                    if tunnel.dir.as_ref() == Some(&dir) {
                        tunnel.busy = false;
                        match result {
                            Ok(()) => {
                                tunnel.token_saved = Some(true);
                                tunnel.message = Some(Ok(tr("Token saved.").to_string()));
                            }
                            Err(e) => tunnel.message = Some(Err(e)),
                        }
                    }
                }
                Event::Cleared(dir, result) => {
                    if tunnel.dir.as_ref() == Some(&dir) {
                        tunnel.busy = false;
                        match result {
                            Ok(()) => {
                                tunnel.token_saved = Some(false);
                                tunnel.message = Some(Ok(tr(
                                    "Token forgotten. Delete it in the ngrok dashboard too if you will not use it again.",
                                )
                                .to_string()));
                            }
                            Err(e) => tunnel.message = Some(Err(e)),
                        }
                    }
                }
            }
        }
        if showing {
            let open = self.servers.open.clone();
            let tunnel = &mut self.tunnel;
            if tunnel.dir != open {
                tunnel.dir = open;
                tunnel.token_saved = None;
                tunnel.reading = false;
                tunnel.busy = false;
                tunnel.message = None;
            }
            if let (Some(dir), None, false) =
                (tunnel.dir.clone(), tunnel.token_saved, tunnel.reading)
            {
                tunnel.reading = true;
                let tx = tunnel.tx.clone();
                std::thread::spawn(move || {
                    let saved = servers::ngrok_token_status(&dir);
                    let _ = tx.send(Event::Token(dir, saved));
                });
            }
        }
        changed
    }

    pub(super) fn save_ngrok_token(&mut self) {
        let token = self.servers.value(Field::NgrokToken).trim().to_string();
        let Some(dir) = self
            .tunnel
            .dir
            .clone()
            .or_else(|| self.servers.open.clone())
        else {
            return;
        };
        if self.tunnel.busy {
            return;
        }
        if !servers::valid_ngrok_token(&token) {
            self.tunnel.message = Some(Err(tr(
                "That is not an ngrok token. Copy it again from the ngrok dashboard.",
            )
            .to_string()));
            return;
        }
        self.servers.text(Field::NgrokToken).set(String::new());
        self.tunnel.busy = true;
        self.tunnel.message = None;
        let tx = self.tunnel.tx.clone();
        std::thread::spawn(move || {
            let result = servers::ngrok_token_set(&dir, &token);
            let _ = tx.send(Event::Saved(dir, result));
        });
    }

    fn forget_ngrok_token(&mut self) {
        let Some(dir) = self.tunnel.dir.clone() else {
            return;
        };
        if self.tunnel.busy {
            return;
        }
        self.tunnel.busy = true;
        self.tunnel.message = None;
        let tx = self.tunnel.tx.clone();
        std::thread::spawn(move || {
            let result = servers::ngrok_token_clear(&dir);
            let _ = tx.send(Event::Cleared(dir, result));
        });
    }

    fn pending_start(&self, status: &Status, key: &str, wanted: Option<bool>, now: bool) -> bool {
        !status.running()
            || self.servers.restart_needed.contains(key)
            || wanted.is_some_and(|w| w != now)
    }

    pub(super) fn ngrok_panel(&mut self, status: &Status, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let enabled = self
            .servers
            .setting("ngrok", "enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let info = status.ngrok.clone();
        let pending = self.pending_start(
            status,
            "ngrok.enabled",
            info.as_ref().map(|n| n.wanted),
            enabled,
        );
        let line = |s: String| text(theme::CAPTION).text_color(t.muted).child(s);
        let link = |id: &'static str, label: &'static str, url: &'static str| {
            button(id, label, Kind::Ghost, &t).on_click(move |_, _, cx| cx.open_url(url))
        };
        let toggle = switch("ngrok-enabled", enabled, &t).on_click(cx.listener(
            move |this, _: &ClickEvent, _, cx| {
                this.set_setting("ngrok.enabled", (!enabled).to_string());
                cx.notify();
            },
        ));
        let mut panel = plate(&t)
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(20.))
            .child(caps(tr("Friends over the internet · ngrok")).text_color(t.muted))
            .child(
                self.toggle_row(
                    "ngrok tunnel",
                    if enabled {
                        tr("On: the server opens a public address.")
                    } else {
                        tr("Off: no public address.")
                    }
                    .into(),
                    toggle,
                ),
            );
        if pending {
            panel = panel.child(line(tr("Used from the next start.").into()));
        }
        match self.tunnel.token_saved {
            Some(true) => {
                let forget = button("ngrok-forget", "Forget token", Kind::Ghost, &t);
                let forget = if self.tunnel.busy {
                    disabled(forget)
                } else {
                    forget.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.forget_ngrok_token();
                        cx.notify();
                    }))
                };
                panel = panel.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(div().flex_none().size(px(6.)).bg(t.success))
                        .child(
                            text(theme::UI)
                                .text_color(t.ink)
                                .child(tr("ngrok token saved.")),
                        )
                        .child(forget),
                );
            }
            Some(false) => {
                let save = button("ngrok-token-save", "Save", Kind::Secondary, &t).bg(t.plate);
                let save = if self.tunnel.busy {
                    disabled(save)
                } else {
                    save.on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.save_ngrok_token();
                        cx.notify();
                    }))
                };
                panel = panel
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(self.field(Field::NgrokToken, "ngrok token", 300., cx))
                            .child(save)
                            .child(link("ngrok-get-token", "Get a token", NGROK_TOKEN_URL)),
                    )
                    .child(line(
                        tr("The token stays on this computer, in the server's secret store. Horizon sends it only to ngrok.")
                            .into(),
                    ));
            }
            None => {}
        }
        match &self.tunnel.message {
            Some(Ok(m)) => {
                panel = panel.child(text(theme::CAPTION).text_color(t.ink_soft).child(m.clone()))
            }
            Some(Err(e)) => {
                panel = panel.child(text(theme::CAPTION).text_color(t.danger).child(e.clone()))
            }
            None => {}
        }
        let Some(info) = info else {
            return panel;
        };
        if info.wanted && !info.exe_found {
            return panel
                .child(text(theme::UI).text_color(t.danger).child(tr(
                    "ngrok was not found on this computer. Install it, then restart the server.",
                )))
                .child(div().flex().child(link(
                    "ngrok-download",
                    "Get ngrok",
                    NGROK_DOWNLOAD_URL,
                )));
        }
        match info.phase.as_str() {
            "starting" => {
                panel = panel.child(line(tr("Starting…").into()));
            }
            "online" => {
                if let Some(address) = info.address.clone() {
                    panel = panel
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .child(
                                    text(theme::TITLE)
                                        .font_family(theme::MONO)
                                        .text_color(t.ink)
                                        .child(address.clone()),
                                )
                                .child(self.copy_button(
                                    "ngrok-copy",
                                    address,
                                    Kind::Secondary,
                                    cx,
                                )),
                        )
                        .child(line(
                            tr("Friends type it in Multiplayer, Add Server.").into(),
                        ));
                }
            }
            "failed" => {
                let why = info
                    .error
                    .clone()
                    .unwrap_or_else(|| tr("The tunnel did not start.").to_string());
                panel = panel.child(text(theme::CAPTION).text_color(t.danger).child(why));
            }
            _ => {}
        }
        panel
    }

    pub(super) fn bedrock_panel(&mut self, status: &Status, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let enabled = self
            .servers
            .setting("bedrock", "friends")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let info = status.bedrock.clone();
        let pending = self.pending_start(
            status,
            "bedrock.friends",
            info.as_ref().map(|b| b.wanted),
            enabled,
        );
        let line = |s: String| text(theme::CAPTION).text_color(t.muted).child(s);
        let toggle = switch("bedrock-friends", enabled, &t).on_click(cx.listener(
            move |this, _: &ClickEvent, _, cx| {
                this.set_setting("bedrock.friends", (!enabled).to_string());
                cx.notify();
            },
        ));
        let mut panel = plate(&t)
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(20.))
            .child(caps(tr("Friends on Bedrock")).text_color(t.muted))
            .child(
                self.toggle_row(
                    "Bedrock friends",
                    if enabled {
                        tr("On: friends on Bedrock Edition can join.")
                    } else {
                        tr("Off: only Java Edition players can join.")
                    }
                    .into(),
                    toggle,
                ),
            );
        if pending {
            panel = panel.child(line(tr("Used from the next start.").into()));
        }
        let Some(info) = info.filter(|b| b.wanted) else {
            return panel;
        };
        panel = panel.child(line(
            tr("Bedrock players join on UDP port 19132 by default.").into(),
        ));
        let problem = |panel: Div, fallback: &str| {
            let why = info
                .error
                .clone()
                .unwrap_or_else(|| tr(fallback).to_string());
            panel.child(text(theme::CAPTION).text_color(t.danger).child(why))
        };
        panel = match info.state.as_str() {
            "running" => panel.child(text(theme::UI).text_color(t.ink).child(trf(
                "Running · {n} players",
                &[("n", &info.players.to_string())],
            ))),
            "failed" => problem(panel, "The Bedrock bridge did not start."),
            "degraded" => problem(panel, "The Bedrock bridge has a problem."),
            _ => panel.child(line(tr("Starting…").into())),
        };
        if let Some(sign_in) = info.sign_in.clone() {
            let url = sign_in.url.clone();
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .border_t_1()
                    .border_color(t.rule)
                    .pt(px(12.))
                    .child(
                        text(theme::UI)
                            .text_color(t.ink)
                            .child(tr("Sign in with Microsoft")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                text(theme::TITLE)
                                    .font_family(theme::MONO)
                                    .text_color(t.ink)
                                    .child(sign_in.code.clone()),
                            )
                            .child(self.copy_button(
                                "bedrock-code-copy",
                                sign_in.code,
                                Kind::Secondary,
                                cx,
                            )),
                    )
                    .child(
                        div().flex().child(
                            button("bedrock-sign-in", "Open sign-in page", Kind::Secondary, &t)
                                .bg(t.plate)
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        ),
                    ),
            );
        }
        panel
    }
}

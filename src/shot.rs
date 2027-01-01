//! Debug builds only: silent, off-screen app in a given state that saves a screenshot and quits.
//! BALKAN_RADIO_SHOT=out.png BALKAN_RADIO_STATE="current=Radio S1,playing,keys=F1" balkan-radio
use crate::app::{App, Overlay, Tab, UpdateState};
use crate::update::Update;
use crate::audio::PlayState;
use eframe::egui::{self, Event, Key, Modifiers, ViewportCommand};
use eframe::icon_data::IconDataExt;
use std::time::{Duration, Instant};

pub struct Shot {
    path: std::ffi::OsString,
    /// Pressed one per frame.
    keys: Vec<(Modifiers, Key)>,
    scroll: f32,
    pointer: Option<egui::Pos2>,
    frame: usize,
}

pub fn requested() -> bool {
    std::env::var_os("BALKAN_RADIO_SHOT").is_some()
}

pub fn app(ctx: &egui::Context) -> App {
    let mut app = App::new(ctx, None);
    app.toast = None;
    let path = std::env::var_os("BALKAN_RADIO_SHOT").unwrap_or_default();
    let mut shot = Shot {
        path,
        keys: vec![],
        scroll: 0.0,
        pointer: None,
        frame: 0,
    };
    let state = std::env::var("BALKAN_RADIO_STATE").unwrap_or_default();
    for word in state.split(',') {
        let (name, value) = word.split_once('=').unwrap_or((word, ""));
        match name {
            "current" => app.current = app.stations.iter().find(|s| s.name == value).cloned(),
            "playing" => app.state = PlayState::Playing,
            "title" => app.title = Some((value.into(), 0.0)),
            "region" => app.region = Some(value.into()),
            "query" => app.query = value.into(),
            "now" => app.player_open = true,
            "regions" => app.tab = Tab::Regions,
            "settings" => app.tab = Tab::Settings,
            "update" => {
                app.update = Some(Update::for_test("9.9.9"));
                app.overlay = Some(Overlay::Update);
                if let Ok(percent) = value.parse() {
                    app.update_state = UpdateState::Downloading(percent);
                }
            }
            "privacy" => app.overlay = Some(Overlay::Privacy),
            "timer" => app.sleep = Some(Instant::now() + Duration::from_secs(2700)),
            "toast" => {
                let text = app.l10n.t("msgStationsUpdateFailed").to_owned();
                app.toast = Some((text, Instant::now() + Duration::from_secs(60)));
            }
            "scroll" => shot.scroll = value.parse().unwrap_or(0.0),
            "pointer" => {
                shot.pointer = value
                    .split_once('x')
                    .and_then(|(x, y)| Some(egui::pos2(x.parse().ok()?, y.parse().ok()?)));
            }
            "keys" => {
                shot.keys = value
                    .split(' ')
                    .filter_map(|k| match k.strip_prefix("Ctrl+") {
                        Some(k) => Some((Modifiers::COMMAND | Modifiers::CTRL, Key::from_name(k)?)),
                        None => Some((Modifiers::NONE, Key::from_name(k)?)),
                    })
                    .collect();
            }
            _ => {}
        }
    }
    app.shot = Some(shot);
    app
}

impl Shot {
    pub fn input(&mut self, input: &mut egui::RawInput) {
        // Off-screen windows never have the focus, and the real mouse is somewhere else.
        input.focused = true;
        input
            .events
            .retain(|e| matches!(e, Event::Screenshot { .. }));
        input.events.extend(self.pointer.map(Event::PointerMoved));
        if let Some(&(modifiers, key)) = self.frame.checked_sub(3).and_then(|i| self.keys.get(i)) {
            input.modifiers = modifiers;
            input.events.push(Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            });
        }
        if self.frame == 4 && self.scroll != 0.0 {
            input
                .events
                .push(Event::PointerMoved(egui::pos2(500.0, 250.0)));
            input.events.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -self.scroll),
                modifiers: Modifiers::NONE,
            });
        }
    }

    pub fn tick(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        ctx.request_repaint();
        if self.frame == self.keys.len() + 40 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let [width, height] = image.size.map(|v| v as u32);
            let rgba = image.pixels.iter().flat_map(|c| c.to_array()).collect();
            let png = egui::IconData {
                rgba,
                width,
                height,
            }
            .to_png_bytes()
            .expect("encode");
            std::fs::write(&self.path, png).expect("write screenshot");
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

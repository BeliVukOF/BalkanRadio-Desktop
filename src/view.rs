//! Everything on screen. Views read `App` and push `Action`s; they never change state.
use crate::app::{card_id, region_id, search_id, Action, App, Overlay, Tab, UpdateState};
use crate::audio::PlayState;
use crate::draw::{self, Icon};
use crate::keys;
use crate::l10n::LANGUAGES;
use crate::stations::{Station, REGIONS};
use crate::theme::{self, Design, Theme, BLUE, CORAL, DESIGNS, INK, YELLOW};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, EventFilter, FontId, Id, Key, Painter, Rect, Response,
    RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2,
    WidgetInfo, WidgetType,
};
use std::time::{Duration, Instant};

type Out = Vec<Action>;

const SLEEP_CHOICES: [u64; 7] = [5, 10, 15, 30, 45, 60, 90];
/// Space between the window edge and the content.
const EDGE: f32 = 24.0;

fn tooltip(label: &str, key: &str) -> String {
    if key.is_empty() {
        label.to_owned()
    } else {
        format!("{label} ({key})")
    }
}

/// Clickable area with a name for screen readers and a tooltip that names the shortcut.
fn hit(ui: &Ui, rect: Rect, id: Id, label: &str, key: &str) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    if key.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip(label, key))
    }
}

/// 0..1 while the pointer is over the widget; 1.6 while it is pressed.
fn heat(ui: &Ui, resp: &Response) -> f32 {
    let hover = ui.ctx().animate_bool(resp.id.with("hover"), resp.hovered());
    if resp.is_pointer_button_down_on() {
        1.6
    } else {
        hover
    }
}

fn focus_ring(p: &Painter, resp: &Response, rect: Rect, radius: u8, color: Color32) {
    if resp.has_focus() {
        p.rect_stroke(rect, radius, theme::stroke(2.0, color), StrokeKind::Outside);
    }
}

/// Round icon button (square in Cyberpunk). `fill` makes it the solid play button.
struct IconButton<'a> {
    icon: Icon,
    label: &'a str,
    key: &'a str,
    color: Color32,
    fill: Option<[Color32; 2]>,
}

impl IconButton<'_> {
    fn show(&self, ui: &Ui, t: &Theme, rect: Rect, id: impl std::hash::Hash) -> bool {
        let resp = hit(ui, rect, ui.id().with(id), self.label, self.key);
        let resp = if self.key.is_empty() {
            resp.on_hover_text(self.label)
        } else {
            resp
        };
        let p = ui.painter();
        let heat = heat(ui, &resp);
        let side = rect.width();
        let radius = t.radius((side / 2.0) as u8);
        if let Some(fill) = self.fill {
            // Grows a little under the pointer and shrinks when pressed.
            let rect = rect.expand(if heat > 1.0 { -1.5 } else { heat * 1.5 });
            if t.is(Design::Cyber) {
                cut_corner(p, t, rect, fill[0]);
            } else {
                draw::gradient(p, rect, side, fill);
            }
            draw::icon(p, rect.center(), side * 0.52, self.icon, self.color);
        } else {
            p.rect_filled(rect, radius, self.color.gamma_multiply(heat * 0.14));
            draw::icon(p, rect.center(), side * 0.52, self.icon, self.color);
        }
        let ring = if self.fill.is_some() {
            rect.expand(3.0)
        } else {
            rect
        };
        let color = if self.fill.is_some() {
            ui.visuals().text_color()
        } else {
            self.color
        };
        focus_ring(p, &resp, ring, t.radius((ring.width() / 2.0) as u8), color);
        resp.clicked()
    }
}

/// Cyberpunk action block: bottom-right corner cut off.
fn cut_corner(p: &Painter, t: &Theme, rect: Rect, fill: Color32) {
    let cut = rect.width() * 0.24;
    let points = vec![
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom() - vec2(0.0, cut),
        rect.right_bottom() - vec2(cut, 0.0),
        rect.left_bottom(),
    ];
    let stroke = if t.dark {
        Stroke::NONE
    } else {
        theme::stroke(1.5, INK)
    };
    p.add(Shape::convex_polygon(points, fill, stroke));
}

/// Card background in the style of the design.
fn panel(p: &Painter, t: &Theme, rect: Rect, heat: f32) {
    let fill = t.surface.lerp_to_gamma(t.raised, heat.min(1.0));
    let stroke = match t.design {
        Design::Classic if t.dark => Stroke::NONE,
        Design::Abstract => Stroke::NONE,
        Design::Cyber if !t.dark => theme::stroke(1.5, t.outline),
        _ => theme::stroke(1.0, t.outline),
    };
    p.rect(rect, t.radius(18), fill, stroke, StrokeKind::Inside);
}

fn chip_width(ui: &Ui, t: &Theme, label: &str) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(t.caps(label), t.label(13.0), t.text);
    (galley.size().x + 30.0).ceil()
}

fn chip(ui: &Ui, t: &Theme, rect: Rect, id: Id, label: &str, selected: bool) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, label));
    if resp.gained_focus() {
        ui.scroll_to_rect(rect.expand(16.0), None);
    }
    let p = ui.painter();
    let heat = heat(ui, &resp);
    let radius = t.radius(if t.is(Design::Classic) { 10 } else { 16 });
    if selected {
        p.rect_filled(rect, radius, t.accent);
        if t.is(Design::Cyber) && !t.dark {
            p.rect_stroke(rect, 0.0, theme::stroke(1.5, t.outline), StrokeKind::Inside);
        }
    } else {
        let (fill, line) = match t.design {
            Design::Classic => (t.raised, Color32::TRANSPARENT),
            Design::Modern => (t.surface, t.outline),
            Design::Cyber => (t.surface, t.outline),
            Design::Abstract => (Color32::TRANSPARENT, t.text.gamma_multiply(0.45)),
        };
        p.rect(
            rect,
            radius,
            fill,
            theme::stroke(1.0, line),
            StrokeKind::Inside,
        );
        p.rect_filled(rect, radius, t.text.gamma_multiply(heat * 0.10));
    }
    let color = if selected { t.on_accent } else { t.text };
    draw::text(
        p,
        rect,
        Align2::CENTER_CENTER,
        &t.caps(label),
        t.label(13.0),
        color,
        0.0,
    );
    focus_ring(p, &resp, rect, radius, t.text);
    resp.clicked()
}

/// Chips that wrap. Returns the clicked one and the height used.
fn chips(
    ui: &Ui,
    t: &Theme,
    area: Rect,
    salt: &str,
    items: &[(String, bool)],
) -> (Option<usize>, f32) {
    const HEIGHT: f32 = 32.0;
    const GAP: f32 = 8.0;
    let (mut at, mut clicked) = (area.min, None);
    for (i, (label, selected)) in items.iter().enumerate() {
        let width = chip_width(ui, t, label).min(area.width());
        if at.x > area.left() && at.x + width > area.right() {
            at = pos2(area.left(), at.y + HEIGHT + GAP);
        }
        let rect = Rect::from_min_size(at, vec2(width, HEIGHT));
        if chip(ui, t, rect, Id::new((salt, i)), label, *selected) {
            clicked = Some(i);
        }
        at.x += width + GAP;
    }
    (clicked, at.y + HEIGHT - area.top())
}

/// Opacity of the percentage above the slider knob: full while the volume changes, then it fades.
fn volume_label(ui: &Ui, value: f32, held: bool) -> f32 {
    const HOLD: f64 = 0.8;
    const FADE: f64 = 0.35;
    // One id for both views, so opening the player does not look like a change.
    let id = egui::Id::new("volume-label");
    let now = ui.input(|i| i.time);
    let (shown, mut changed) = ui
        .data(|d| d.get_temp::<(f32, f64)>(id))
        .unwrap_or((value, f64::NEG_INFINITY));
    if held || value != shown {
        changed = now;
    }
    ui.data_mut(|d| d.insert_temp(id, (value, changed)));
    let over = now - changed - HOLD;
    if over < 0.0 {
        ui.ctx().request_repaint_after(Duration::from_secs_f64(-over));
        return 1.0;
    }
    // Power saving turns animations off: the number then just disappears.
    if over >= FADE || ui.style().animation_time == 0.0 {
        return 0.0;
    }
    ui.ctx().request_repaint_after(Duration::from_millis(33));
    (1.0 - over / FADE) as f32
}

/// Returns the new value while the user drags it, scrolls over it or presses the arrows.
fn slider(ui: &Ui, t: &Theme, rect: Rect, label: &str, value: f32, on_bar: bool) -> Option<f32> {
    let id = ui.id().with("volume");
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::slider(true, f64::from(value), label));
    let percent = format!("{:.0}%", value * 100.0);
    let opacity = volume_label(ui, value, resp.is_pointer_button_down_on());
    // The tooltip would cover the number.
    let resp = if opacity == 0.0 {
        resp.on_hover_text(format!("{} {percent}", tooltip(label, "+ / −")))
    } else {
        resp
    };
    let (track_color, fill) = if on_bar {
        (t.bar_text, t.bar_link)
    } else {
        (t.text, t.link)
    };
    let track = Rect::from_center_size(rect.center(), vec2(rect.width() - 12.0, 4.0));
    let x = egui::lerp(track.x_range(), value);
    let p = ui.painter();
    p.rect_filled(track, t.radius(2), track_color.gamma_multiply(0.25));
    p.rect_filled(track.with_max_x(x), t.radius(2), fill);
    let knob = pos2(x, track.center().y);
    let r = if resp.hovered() || resp.dragged() {
        7.0
    } else {
        6.0
    };
    if t.is(Design::Cyber) {
        p.rect_filled(Rect::from_center_size(knob, vec2(r, r * 2.4)), 0.0, fill);
    } else {
        p.circle_filled(knob, r, fill);
    }
    if opacity > 0.0 {
        p.text(
            knob - vec2(0.0, 11.0),
            Align2::CENTER_BOTTOM,
            percent,
            t.label(11.0),
            track_color.gamma_multiply(opacity),
        );
    }
    focus_ring(p, &resp, rect, t.radius(8), track_color);
    if resp.hovered() {
        // Touchpads send fractions of a notch, so they are collected until they make a whole one.
        let wheel = id.with("wheel");
        let notches = ui.data(|d| d.get_temp::<f32>(wheel)).unwrap_or(0.0)
            + ui.input(|i| {
                let lines = |e: &egui::Event| match e {
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta,
                        ..
                    } => delta.y,
                    _ => 0.0,
                };
                i.events.iter().map(lines).sum::<f32>()
            });
        ui.data_mut(|d| d.insert_temp(wheel, notches.fract()));
        if notches.trunc() != 0.0 {
            return Some(value + notches.trunc() * 0.01);
        }
    }
    if resp.has_focus() {
        let filter = EventFilter {
            horizontal_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
        let step = ui.input(|i| {
            f32::from(i.num_presses(Key::ArrowRight) as u8)
                - f32::from(i.num_presses(Key::ArrowLeft) as u8)
        });
        if step != 0.0 {
            return Some(value + step * 0.01);
        }
    }
    let at = resp
        .interact_pointer_pos()
        .filter(|_| resp.is_pointer_button_down_on())?;
    Some(((at.x - track.left()) / track.width()).clamp(0.0, 1.0))
}

/// Title of a view: glitch layers in Cyberpunk, tight bold elsewhere.
fn title(p: &Painter, t: &Theme, rect: Rect, text: &str, size: f32) -> Rect {
    if !t.is(Design::Cyber) {
        return draw::text(
            p,
            rect,
            Align2::LEFT_CENTER,
            text,
            theme::bold(size),
            t.text,
            0.0,
        );
    }
    let text = theme::upper(text);
    let layer = |shift: Vec2, color| {
        let rect = rect.translate(shift);
        draw::text(
            p,
            rect,
            Align2::LEFT_CENTER,
            &text,
            theme::bold(size * 0.92),
            color,
            0.5,
        )
    };
    if t.dark {
        layer(vec2(-2.0, 1.2), t.link);
        layer(vec2(2.0, -1.2), t.neon_b);
    } else {
        layer(vec2(2.5, 2.5), t.accent);
    }
    layer(Vec2::ZERO, t.text)
}

/// Small line above a title.
fn kicker(p: &Painter, t: &Theme, rect: Rect, text: &str) {
    let (text, font, color, spacing) = match t.design {
        Design::Cyber => (
            format!("// {}", theme::upper(text)),
            t.label(12.0),
            t.link,
            1.5,
        ),
        Design::Abstract => (theme::upper(text), t.label(11.0), t.muted, 2.0),
        _ => (text.to_owned(), t.small(13.0), t.muted, 0.0),
    };
    draw::text(p, rect, Align2::LEFT_CENTER, &text, font, color, spacing);
}

fn format_left(deadline: Instant) -> String {
    let secs = deadline.saturating_duration_since(Instant::now()).as_secs();
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

fn region_code(region: &str) -> &str {
    match region {
        "Albania" => "AL",
        "Bosnia" => "BA",
        "Bulgaria" => "BG",
        "Croatia" => "HR",
        "Greece" => "GR",
        "Macedonia" => "MK",
        "Montenegro" => "ME",
        "Serbia" => "RS",
        other => other,
    }
}

/// Up and Down scroll a page that has nothing focused; otherwise egui moves the focus.
fn scroll_keys(ui: &Ui) {
    if ui.memory(|m| m.focused()).is_none() {
        let down = ui.input(|i| i.num_presses(Key::ArrowDown) as f32);
        let up = ui.input(|i| i.num_presses(Key::ArrowUp) as f32);
        ui.scroll_with_delta(vec2(0.0, (up - down) * 72.0));
    }
}

fn child(ui: &mut Ui, rect: Rect, id: &str) -> Ui {
    let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(id));
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    ui
}

impl App {
    pub fn draw(&self, ctx: &egui::Context) -> Out {
        let mut out = vec![];
        let t = &self.theme;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let all = ui.max_rect();
                draw::backdrop(ui.painter(), t, all);
                let wide = all.width() >= 940.0;
                let show_bar = !self.player_open;
                let bar_height = if show_bar { 84.0 } else { 0.0 };
                // Modern floats its panels, the other designs dock them.
                let float = if t.is(Design::Modern) { 12.0 } else { 0.0 };
                let side = Rect::from_min_max(
                    all.min + Vec2::splat(float),
                    pos2(
                        all.left() + float + if wide { 228.0 } else { 68.0 },
                        all.bottom() - bar_height - float - if show_bar { float } else { 0.0 },
                    ),
                );
                let bar = Rect::from_min_max(
                    pos2(all.left() + float, all.bottom() - bar_height - float),
                    all.max - Vec2::splat(float),
                );
                let main = Rect::from_min_max(
                    pos2(side.right(), all.top()),
                    pos2(all.right(), if show_bar { bar.top() } else { all.bottom() }),
                );
                self.sidebar(&mut child(ui, side, "side"), side, wide, &mut out);
                let mut view = child(ui, main, "main");
                if self.player_open {
                    self.now_playing(&mut view, main, &mut out);
                } else {
                    match self.tab {
                        Tab::Stations | Tab::Favorites => {
                            self.stations_view(&mut view, main, &mut out)
                        }
                        Tab::Regions => self.regions_view(&mut view, main, &mut out),
                        Tab::Settings => self.settings_view(&mut view, main, &mut out),
                    }
                }
                if show_bar {
                    self.player_bar(&mut child(ui, bar, "bar"), bar, &mut out);
                }
                self.toast_view(
                    ui,
                    pos2(main.center().x, main.bottom() - 16.0),
                    main.width(),
                );
            });
        self.overlays(ctx, &mut out);
        out
    }

    fn sidebar(&self, ui: &mut Ui, rect: Rect, wide: bool, out: &mut Out) {
        let (t, l) = (&self.theme, &self.l10n);
        let p = ui.painter().clone();
        match t.design {
            Design::Modern => {
                p.rect(
                    rect,
                    24.0,
                    t.sidebar,
                    theme::stroke(1.0, t.outline),
                    StrokeKind::Inside,
                );
            }
            Design::Cyber => {
                p.rect_filled(rect, 0.0, t.sidebar);
                p.vline(
                    rect.right() - 0.5,
                    rect.y_range(),
                    theme::stroke(1.0, t.outline),
                );
            }
            _ => {
                p.rect_filled(rect, 0.0, t.sidebar);
            }
        }
        let mark = Rect::from_center_size(
            pos2(
                if wide {
                    rect.left() + 36.0
                } else {
                    rect.center().x
                },
                rect.top() + 40.0,
            ),
            Vec2::splat(30.0),
        );
        // Yellow on the light sidebars would vanish; those use the text accent.
        let dot = if t.dark || t.is(Design::Classic) {
            t.accent
        } else {
            t.heart
        };
        draw::brand_mark(&p, mark, dot, t.text);
        if wide {
            let name = Rect::from_min_max(
                pos2(mark.right() + 12.0, rect.top() + 16.0),
                pos2(rect.right() - 8.0, rect.top() + 64.0),
            );
            title(&p, t, name, l.t("appName"), 19.0);
        }
        let mut y = rect.top() + 80.0;
        for (tab, icon, key, shortcut) in [
            (Tab::Stations, Icon::Radio, "titleAllStations", "Ctrl+1"),
            (Tab::Regions, Icon::Globe, "menuAllRegions", "Ctrl+2"),
            (Tab::Favorites, Icon::Heart, "menuFavorites", "Ctrl+3"),
            (Tab::Settings, Icon::Gear, "titleSettings", "Ctrl+,"),
        ] {
            let item =
                Rect::from_min_size(pos2(rect.left() + 10.0, y), vec2(rect.width() - 20.0, 44.0));
            let selected = self.tab == tab && !self.player_open;
            if self.nav_item(ui, item, icon, l.t(key), shortcut, selected, wide) {
                out.push(Action::Go(tab));
            }
            y += 48.0;
        }
        let help = Rect::from_min_size(
            pos2(rect.left() + 10.0, rect.bottom() - 54.0),
            vec2(rect.width() - 20.0, 44.0),
        );
        if t.is(Design::Abstract) {
            let free = Rect::from_min_max(pos2(rect.left(), y + 12.0), help.right_top());
            if free.height() > 90.0 {
                let height = free.height().min(190.0);
                draw::bauhaus(
                    &p,
                    free.with_min_y(free.bottom() - height)
                        .with_max_x(rect.right()),
                );
            }
        }
        if self.nav_item(
            ui,
            help,
            Icon::Keyboard,
            l.t("titleShortcuts"),
            "F1",
            false,
            wide,
        ) {
            out.push(Action::Show(Overlay::Help));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn nav_item(
        &self,
        ui: &Ui,
        rect: Rect,
        icon: Icon,
        label: &str,
        key: &str,
        selected: bool,
        wide: bool,
    ) -> bool {
        let t = &self.theme;
        let resp = hit(ui, rect, Id::new(("nav", key)), label, key);
        let p = ui.painter();
        let radius = t.radius(if t.is(Design::Classic) { 12 } else { 22 });
        p.rect_filled(rect, radius, t.text.gamma_multiply(heat(ui, &resp) * 0.08));
        let mut color = if selected { t.link } else { t.muted };
        if selected {
            match t.design {
                Design::Classic => {
                    p.rect_filled(rect, radius, t.raised);
                    let tab = Rect::from_center_size(rect.left_center(), vec2(6.0, 22.0));
                    p.rect_filled(tab, 3.0, t.accent);
                }
                Design::Modern => {
                    let line = theme::stroke(1.2, t.link.gamma_multiply(0.8));
                    p.rect(rect, radius, t.surface, line, StrokeKind::Inside);
                }
                Design::Cyber => {
                    p.rect_filled(rect, 0.0, t.link.gamma_multiply(0.14));
                    p.rect_filled(rect.with_max_x(rect.left() + 3.0), 0.0, t.link);
                    color = t.text;
                }
                Design::Abstract => {
                    p.rect_filled(rect, radius, t.accent);
                    color = t.on_accent;
                }
            }
        }
        let center = if wide {
            pos2(rect.left() + 26.0, rect.center().y)
        } else {
            rect.center()
        };
        draw::icon(p, center, 21.0, icon, color);
        if wide {
            let area = rect
                .with_min_x(rect.left() + 48.0)
                .with_max_x(rect.right() - 2.0);
            let color = if selected { color } else { t.text };
            draw::text(
                p,
                area,
                Align2::LEFT_CENTER,
                &t.caps(label),
                t.label(if t.is(Design::Cyber) { 13.0 } else { 13.5 }),
                color,
                0.0,
            );
        }
        focus_ring(p, &resp, rect.shrink(1.0), radius, t.text);
        resp.clicked()
    }

    /// Kicker and title. Returns the area below.
    fn header(&self, ui: &Ui, rect: Rect, above: &str, name: &str, right: f32) -> Rect {
        let t = &self.theme;
        let p = ui.painter();
        let area = rect
            .shrink2(vec2(EDGE, 0.0))
            .with_max_x(rect.right() - EDGE - right);
        let top = rect.top() + 18.0;
        kicker(p, t, area.with_min_y(top).with_max_y(top + 18.0), above);
        title(
            p,
            t,
            area.with_min_y(top + 18.0).with_max_y(top + 56.0),
            name,
            28.0,
        );
        rect.with_min_y(top + 70.0)
    }

    fn stations_view(&self, ui: &mut Ui, rect: Rect, out: &mut Out) {
        let (t, l) = (&self.theme, &self.l10n);
        let list = self.visible();
        let favorites = self.tab == Tab::Favorites;
        let count = l.with("stationCount", "count", &list.len().to_string());
        let name = l.t(if favorites {
            "menuFavorites"
        } else {
            "titleAllStations"
        });
        let search = (rect.width() * 0.42).min(320.0);
        let mut body = self.header(ui, rect, &count, name, search + 16.0);
        let field = Rect::from_min_size(
            pos2(rect.right() - EDGE - search, rect.top() + 27.0),
            vec2(search, 42.0),
        );
        self.search_field(ui, field, out);
        if !favorites {
            let regions: Vec<_> = REGIONS.iter().filter(|r| self.region_enabled(r)).collect();
            let mut items = vec![(l.t("titleAllStations").to_owned(), self.region.is_none())];
            items.extend(
                regions
                    .iter()
                    .map(|r| (l.region(r).to_owned(), self.region.as_deref() == Some(**r))),
            );
            let area = body.shrink2(vec2(EDGE, 0.0));
            let (clicked, height) = chips(ui, t, area, "region-chip", &items);
            if let Some(i) = clicked {
                out.push(Action::Region(
                    i.checked_sub(1).map(|i| (*regions[i]).to_owned()),
                ));
            }
            body.min.y += height + 10.0;
        }
        if self.loading {
            if let Some(time) = self.clock() {
                let track = Rect::from_min_size(
                    pos2(body.left() + EDGE, body.top() - 4.0),
                    vec2(body.width() - 2.0 * EDGE, 2.0),
                );
                let x = track.left() + track.width() * (time as f32 * 0.8).fract();
                let dash = Rect::from_center_size(pos2(x, track.center().y), vec2(120.0, 2.0));
                ui.painter().rect_filled(dash.intersect(track), 1.0, t.link);
                self.moving.set(true);
            }
        }
        if list.is_empty() {
            let key = if favorites && self.query.is_empty() {
                "favoritesEmptyDesktop"
            } else {
                "noStationsFound"
            };
            let center = body.center() - vec2(0.0, 24.0);
            let icon = if favorites { Icon::Heart } else { Icon::Search };
            draw::icon(ui.painter(), center, 40.0, icon, t.muted);
            let text = ui.painter().layout(
                l.t(key).to_owned(),
                FontId::proportional(15.0),
                t.muted,
                body.width().min(460.0) - 2.0 * EDGE,
            );
            let at = center + vec2(-text.size().x / 2.0, 34.0);
            ui.painter().galley(at, text, t.muted);
            return;
        }

        // Card shape is part of the design: rows, glass cards, terminal lines or posters.
        let (min_width, height, gap) = match t.design {
            Design::Classic => (256.0, 76.0, 12.0),
            Design::Modern => (168.0, 178.0, 14.0),
            Design::Cyber => (300.0, 72.0, 16.0),
            Design::Abstract => (172.0, 176.0, 18.0),
        };
        let mut ui = child(ui, body, "list");
        ScrollArea::vertical()
            .auto_shrink(false)
            .id_salt((favorites, &self.region))
            .show(&mut ui, |ui| {
                let width = ui.available_width() - 2.0 * EDGE;
                let cols = (((width + gap) / (min_width + gap)) as usize).max(1);
                self.cols.set(cols);
                let card_width = (width - gap * (cols - 1) as f32) / cols as f32;
                let rows = list.len().div_ceil(cols) as f32;
                let size = vec2(width + 2.0 * EDGE, rows * (height + gap) + 20.0);
                let (_, area) = ui.allocate_space(size);
                for (i, station) in list.iter().enumerate() {
                    let cell = vec2((i % cols) as f32, (i / cols) as f32);
                    let min = area.min
                        + vec2(EDGE, 8.0)
                        + cell * (vec2(card_width, height) + Vec2::splat(gap));
                    let card = Rect::from_min_size(min, vec2(card_width, height));
                    self.card(ui, card, i, station, out);
                }
            });
    }

    fn search_field(&self, ui: &mut Ui, rect: Rect, out: &mut Out) {
        let (t, l) = (&self.theme, &self.l10n);
        let focused = ui.memory(|m| m.has_focus(search_id()));
        let radius = t.radius(if t.is(Design::Classic) { 12 } else { 21 });
        let line = if focused {
            theme::stroke(2.0, t.link)
        } else {
            theme::stroke(1.0, t.outline)
        };
        let fill = if t.is(Design::Abstract) {
            t.popup
        } else {
            t.surface
        };
        ui.painter()
            .rect(rect, radius, fill, line, StrokeKind::Inside);
        let icon = pos2(rect.left() + 22.0, rect.center().y);
        draw::icon(
            ui.painter(),
            icon,
            18.0,
            Icon::Search,
            if focused { t.link } else { t.muted },
        );
        let clear = !self.query.is_empty();
        let inner = Rect::from_min_max(
            rect.min + vec2(40.0, 2.0),
            rect.max - vec2(if clear { 42.0 } else { 14.0 }, 2.0),
        );
        let mut query = self.query.clone();
        let edit = TextEdit::singleline(&mut query)
            .id(search_id())
            .frame(false)
            .font(t.small(14.0))
            .vertical_align(egui::Align::Center)
            .margin(egui::Margin::ZERO)
            .hint_text(
                RichText::new(l.t("searchHint"))
                    .color(t.muted)
                    .font(t.small(14.0)),
            );
        let resp = ui.put(inner, edit);
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, l.t("searchHint")));
        resp.on_hover_text(tooltip(l.t("labelSearch"), "/"));
        if query != self.query {
            out.push(Action::Query(query));
        }
        if clear {
            let button = Rect::from_center_size(
                pos2(rect.right() - 22.0, rect.center().y),
                Vec2::splat(30.0),
            );
            let label = l.t("contentDescriptionClear");
            let close = IconButton {
                icon: Icon::Close,
                label,
                key: "Esc",
                color: t.muted,
                fill: None,
            };
            if close.show(ui, t, button, "clear") {
                out.push(Action::Query(String::new()));
                ui.memory_mut(|m| m.request_focus(search_id()));
            }
        }
    }

    fn card(&self, ui: &Ui, rect: Rect, index: usize, station: &Station, out: &mut Out) {
        let (t, l) = (&self.theme, &self.l10n);
        let url = &station.stream_url;
        let selected = self.selected.as_ref() == Some(url);
        let id = card_id(url);
        // One Tab stop for the whole list: only the selected card takes the focus.
        let sense = if selected {
            Sense::click()
        } else {
            Sense::CLICK
        };
        let resp = ui.interact(rect, id, sense);
        if selected {
            if self.scroll_to_selected {
                ui.scroll_to_rect(rect.expand(16.0), None);
            }
            if resp.has_focus() {
                // The list moves the selection itself.
                let filter = EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                };
                ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
            }
        }
        let current = self.current.as_ref().is_some_and(|s| &s.stream_url == url);
        let active = current && self.is_active();
        let favorite = self.is_favorite(url);
        let region = l.region(&station.region);
        resp.widget_info(|| {
            let text = format!("{}, {region}", station.name);
            WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, text)
        });
        if resp.clicked() {
            out.push(Action::Play(url.clone()));
        }

        let heart = match t.design {
            Design::Classic | Design::Cyber => {
                Rect::from_center_size(rect.right_center() - vec2(26.0, 0.0), Vec2::splat(36.0))
            }
            Design::Modern => {
                Rect::from_center_size(rect.right_top() + vec2(-24.0, 24.0), Vec2::splat(34.0))
            }
            Design::Abstract => {
                Rect::from_center_size(rect.right_bottom() - vec2(18.0, 28.0), Vec2::splat(34.0))
            }
        };
        let heart_sense = if selected {
            Sense::click()
        } else {
            Sense::CLICK
        };
        let heart_resp = ui.interact(heart, id.with("heart"), heart_sense);
        let label = l.t(if favorite {
            "contentDescriptionUnfavorite"
        } else {
            "contentDescriptionFavorite"
        });
        heart_resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        if heart_resp.clicked() {
            out.push(Action::Favorite(Some(url.clone())));
        }
        if !ui.is_rect_visible(rect.expand(8.0)) {
            return;
        }

        let heart_heat = heat(ui, &heart_resp);
        let heat = heat(ui, &resp).max(if heart_resp.hovered() { 1.0 } else { 0.0 });
        let p = ui.painter();
        let time = self.clock().filter(|_| self.state == PlayState::Playing);
        // Play on hover, moving bars on the station that plays.
        let badge = |center: Pos2, size: f32, color: Color32| {
            if active {
                let bars = Rect::from_center_size(center, vec2(size, size * 0.8));
                draw::equalizer(p, bars, 4, color, !t.is(Design::Cyber), time);
                self.moving.set(self.moving.get() || time.is_some());
            } else if heat > 0.0 {
                draw::icon(
                    p,
                    center,
                    size * 1.1,
                    Icon::Play,
                    color.gamma_multiply(heat.min(1.0)),
                );
            }
        };
        let name_color = if current { t.link } else { t.text };
        use egui::Pos2;
        match t.design {
            Design::Classic => {
                panel(p, t, rect, heat);
                let art = Rect::from_min_size(rect.min + vec2(12.0, 12.0), Vec2::splat(52.0));
                draw::artwork(
                    p,
                    t,
                    art,
                    &station.name,
                    &draw::monogram(&station.name),
                    false,
                );
                let text = Rect::from_min_max(
                    pos2(art.right() + 12.0, rect.top() + 16.0),
                    pos2(
                        heart.left() - if active || heat > 0.0 { 28.0 } else { 2.0 },
                        rect.bottom() - 16.0,
                    ),
                );
                self.two_lines(p, text, Align2::LEFT_CENTER, station, region, name_color);
                badge(pos2(heart.left() - 12.0, rect.center().y), 18.0, t.link);
            }
            Design::Modern => {
                panel(p, t, rect, heat);
                let center = pos2(rect.center().x, rect.top() + 62.0);
                let art = Rect::from_center_size(center, Vec2::splat(80.0 + 4.0 * heat.min(1.0)));
                draw::artwork(
                    p,
                    t,
                    art,
                    &station.name,
                    &draw::monogram(&station.name),
                    false,
                );
                let text = Rect::from_min_max(
                    pos2(rect.left() + 12.0, rect.top() + 118.0),
                    pos2(rect.right() - 12.0, rect.bottom() - 14.0),
                );
                self.two_lines(p, text, Align2::CENTER_CENTER, station, region, name_color);
                badge(rect.min + vec2(24.0, 24.0), 18.0, t.link);
            }
            Design::Cyber => {
                p.rect_filled(rect, 0.0, t.surface.gamma_multiply(0.55));
                p.rect_filled(rect, 0.0, t.link.gamma_multiply(heat * 0.10));
                let dash = theme::stroke(1.0, t.muted.gamma_multiply(0.55));
                p.extend(Shape::dashed_line(
                    &[rect.left_bottom(), rect.right_bottom()],
                    dash,
                    5.0,
                    5.0,
                ));
                let number = Rect::from_min_size(rect.min, vec2(34.0, rect.height()));
                let text = format!("{:02}", index + 1);
                draw::text(
                    p,
                    number,
                    Align2::CENTER_CENTER,
                    &text,
                    FontId::monospace(11.0),
                    t.muted,
                    0.0,
                );
                let art = Rect::from_min_size(rect.min + vec2(36.0, 13.0), Vec2::splat(46.0));
                draw::artwork(
                    p,
                    t,
                    art,
                    &station.name,
                    &draw::monogram(&station.name),
                    false,
                );
                let text = Rect::from_min_max(
                    pos2(art.right() + 14.0, rect.top() + 14.0),
                    pos2(
                        heart.left() - if active || heat > 0.0 { 28.0 } else { 2.0 },
                        rect.bottom() - 14.0,
                    ),
                );
                let region = format!("// {}", theme::upper(region));
                self.two_lines(p, text, Align2::LEFT_CENTER, station, &region, name_color);
                badge(pos2(heart.left() - 12.0, rect.center().y), 18.0, t.link);
                if active {
                    p.rect_filled(rect.with_max_x(rect.left() + 3.0), 0.0, t.neon_b);
                }
            }
            Design::Abstract => {
                let art = rect.with_max_y(rect.top() + 118.0);
                draw::poster(p, art, &station.name);
                draw::mask_corners(p, art, 20.0, t.backdrop[0]);
                if active || heat > 0.0 {
                    let center = art.right_bottom() - vec2(28.0, 28.0);
                    let alpha = if active { 1.0 } else { heat.min(1.0) };
                    p.circle_filled(center, 19.0, t.accent.gamma_multiply(alpha));
                    badge(center, 18.0, t.on_accent);
                }
                let text = Rect::from_min_max(
                    pos2(rect.left() + 2.0, art.bottom() + 8.0),
                    pos2(heart.left() - 2.0, rect.bottom() - 6.0),
                );
                self.two_lines(p, text, Align2::LEFT_CENTER, station, region, name_color);
            }
        }
        let (icon, color) = if favorite {
            (Icon::HeartFilled, t.heart)
        } else {
            (Icon::Heart, t.muted)
        };
        p.rect_filled(
            heart,
            t.radius(18),
            t.text.gamma_multiply(heart_heat * 0.12),
        );
        draw::icon(p, heart.center(), 19.0, icon, color);
        focus_ring(p, &heart_resp, heart, t.radius(18), t.text);
        if selected {
            let (radius, ring) = match t.design {
                Design::Classic | Design::Modern => (t.radius(18), rect),
                Design::Cyber => (0, rect),
                // Outside the poster, whose colours would hide a ring.
                Design::Abstract => (23, rect.with_max_y(rect.top() + 118.0).expand(5.0)),
            };
            // The keyboard focus is stronger than the plain selection.
            let line = if resp.has_focus() {
                theme::stroke(3.0, t.text)
            } else {
                theme::stroke(2.0, t.link)
            };
            p.rect_stroke(ring, radius, line, StrokeKind::Inside);
        }
        heart_resp.on_hover_text(tooltip(label, if selected { "F" } else { "" }));
    }

    fn two_lines(
        &self,
        p: &Painter,
        rect: Rect,
        align: Align2,
        station: &Station,
        below: &str,
        color: Color32,
    ) {
        let t = &self.theme;
        let middle = rect.center().y + 1.0;
        let font = theme::semibold(15.0);
        draw::text(
            p,
            rect.with_max_y(middle),
            align,
            &station.name,
            font,
            color,
            0.0,
        );
        draw::text(
            p,
            rect.with_min_y(middle),
            align,
            below,
            t.small(13.0),
            t.muted,
            0.0,
        );
    }

    fn regions_view(&self, ui: &mut Ui, rect: Rect, out: &mut Out) {
        let l = &self.l10n;
        let body = self.header(
            ui,
            rect,
            l.t("navHeaderSubtitle"),
            l.t("menuAllRegions"),
            0.0,
        );
        let mut ui = child(ui, body, "regions");
        ScrollArea::vertical()
            .auto_shrink(false)
            .show(&mut ui, |ui| {
                const GAP: f32 = 16.0;
                let width = ui.available_width() - 2.0 * EDGE;
                let cols = (((width + GAP) / (190.0 + GAP)) as usize).clamp(1, 4);
                let size = vec2((width - GAP * (cols - 1) as f32) / cols as f32, 132.0);
                let regions: Vec<_> = REGIONS.iter().filter(|r| self.region_enabled(r)).collect();
                let rows = regions.len().div_ceil(cols) as f32;
                let (_, area) = ui.allocate_space(vec2(width, rows * (size.y + GAP) + 16.0));
                for (i, region) in regions.into_iter().enumerate() {
                    let cell = vec2((i % cols) as f32, (i / cols) as f32);
                    let card = Rect::from_min_size(
                        area.min + vec2(EDGE, 8.0) + cell * (size + Vec2::splat(GAP)),
                        size,
                    );
                    if self.region_card(ui, card, region) {
                        out.push(Action::Region(Some((*region).to_owned())));
                    }
                }
            });
    }

    fn region_card(&self, ui: &Ui, rect: Rect, region: &str) -> bool {
        let (t, l) = (&self.theme, &self.l10n);
        let label = l.region(region);
        let count = self.stations.iter().filter(|s| s.region == region).count();
        let count = l.with("stationCount", "count", &count.to_string());
        let resp = hit(
            ui,
            rect,
            region_id(region),
            &format!("{label}, {count}"),
            "",
        );
        if resp.gained_focus() {
            ui.scroll_to_rect(rect.expand(16.0), None);
        }
        let p = ui.painter();
        let heat = heat(ui, &resp).min(1.0);
        let code = region_code(region);
        let inner = rect.shrink(18.0);
        let radius = t.radius(22);
        let (code_color, name_color, count_color) = match t.design {
            Design::Classic => {
                draw::gradient(p, rect, 22.0, t.tile(code));
                p.rect_filled(rect, radius, Color32::from_black_alpha((heat * 40.0) as u8));
                (Color32::WHITE, Color32::WHITE, Color32::WHITE)
            }
            Design::Modern => {
                panel(p, t, rect, heat);
                let orb =
                    Rect::from_center_size(rect.right_top() + vec2(-40.0, 40.0), Vec2::splat(44.0));
                draw::gradient(p, orb, 22.0, t.tile(code));
                (t.text, t.text, t.muted)
            }
            Design::Cyber => {
                let neon = t.neon(region);
                draw::frame_shadow(p, t, rect, neon, false);
                let fill = t.surface.lerp_to_gamma(t.raised, heat);
                p.rect(
                    rect,
                    0.0,
                    fill,
                    theme::stroke(1.5, neon),
                    StrokeKind::Inside,
                );
                (neon, t.text, t.muted)
            }
            Design::Abstract => {
                // Artwork above, a solid label strip below: text never sits on the shapes.
                draw::poster(p, rect.with_max_y(rect.bottom() - 52.0), region);
                let strip = rect.with_min_y(rect.bottom() - 52.0);
                p.rect_filled(strip, 0.0, t.surface.lerp_to_gamma(t.raised, heat));
                draw::mask_corners(p, rect, 22.0, t.backdrop[0]);
                (Color32::TRANSPARENT, t.text, t.muted)
            }
        };
        if !t.is(Design::Abstract) {
            let font = match t.design {
                Design::Classic => theme::serif(30.0),
                Design::Cyber => t.label(31.0),
                _ => theme::bold(30.0),
            };
            draw::text(p, inner, Align2::LEFT_TOP, code, font, code_color, 0.0);
        }
        let bottom = rect.bottom() - if t.is(Design::Abstract) { 8.0 } else { 14.0 };
        let name = Rect::from_min_max(
            pos2(inner.left(), bottom - 38.0),
            pos2(inner.right(), bottom - 17.0),
        );
        let below = Rect::from_min_max(
            pos2(inner.left(), bottom - 17.0),
            pos2(inner.right(), bottom),
        );
        draw::text(
            p,
            name,
            Align2::LEFT_CENTER,
            &t.caps(label),
            t.label(15.0),
            name_color,
            0.0,
        );
        draw::text(
            p,
            below,
            Align2::LEFT_CENTER,
            &count,
            t.small(12.0),
            count_color,
            0.0,
        );
        focus_ring(p, &resp, rect.expand(1.0), radius, t.text);
        resp.clicked()
    }

    /// Second line of the player: song title, or what the stream is doing.
    fn status(&self, station: &Station) -> String {
        let l = &self.l10n;
        let region = l.region(&station.region);
        match self.state {
            PlayState::Opening => l.t("stateOpening").to_owned(),
            PlayState::Buffering => l.t("stateBuffering").to_owned(),
            PlayState::Error => l.t("msgPlayError").to_owned(),
            PlayState::Paused => format!("{} · {region}", l.t("statePaused")),
            PlayState::Playing => match &self.title {
                Some((title, _)) => title.clone(),
                None => format!("{} · {region}", l.t("labelLive")),
            },
            PlayState::Stopped => region.to_owned(),
        }
    }

    fn song_clock(&self) -> Option<f64> {
        let since = self.title.as_ref().map_or(0.0, |(_, at)| *at);
        self.clock().map(|now| now - since)
    }

    /// Row of playback buttons centred on `center`; the gap is part of `sizes`' layout.
    #[allow(clippy::too_many_arguments)]
    fn transport(
        &self,
        ui: &Ui,
        center: egui::Pos2,
        small: f32,
        big: f32,
        gap: f32,
        color: Color32,
        out: &mut Out,
    ) {
        let (t, l) = (&self.theme, &self.l10n);
        let (play, play_label) = if self.is_active() {
            (Icon::Pause, l.t("contentDescriptionPause"))
        } else {
            (Icon::Play, l.t("contentDescriptionPlay"))
        };
        let stop = if self.prefs.stop_x {
            Icon::Close
        } else {
            Icon::Stop
        };
        let mut x = center.x - (big + 3.0 * small + 3.0 * gap) / 2.0;
        for (icon, label, key, side, action) in [
            (
                Icon::Previous,
                l.t("contentDescriptionPreviousStation"),
                "P",
                small,
                Action::Step(-1),
            ),
            (play, play_label, "Space", big, Action::PlayPause),
            (
                Icon::Next,
                l.t("contentDescriptionNextStation"),
                "N",
                small,
                Action::Step(1),
            ),
            (
                stop,
                l.t("contentDescriptionStop"),
                "S",
                small,
                Action::Stop,
            ),
        ] {
            let solid = action == Action::PlayPause;
            let rect = Rect::from_min_size(pos2(x, center.y - side / 2.0), Vec2::splat(side));
            let button = IconButton {
                icon,
                label,
                key,
                color: if solid { t.on_play } else { color },
                fill: solid.then_some(t.play),
            };
            if button.show(ui, t, rect, key) {
                out.push(action);
            }
            x += side + gap;
        }
    }

    fn favorite_button(&self, ui: &Ui, rect: Rect, station: &Station, on_bar: bool, out: &mut Out) {
        let (t, l) = (&self.theme, &self.l10n);
        let favorite = self.is_favorite(&station.stream_url);
        let filled = if on_bar && t.is(Design::Abstract) {
            t.bar_text
        } else {
            t.heart
        };
        let button = IconButton {
            icon: if favorite {
                Icon::HeartFilled
            } else {
                Icon::Heart
            },
            label: l.t(if favorite {
                "contentDescriptionUnfavorite"
            } else {
                "contentDescriptionFavorite"
            }),
            key: if on_bar { "" } else { "F" },
            color: if favorite {
                filled
            } else if on_bar {
                t.bar_text
            } else {
                t.text
            },
            fill: None,
        };
        if button.show(ui, t, rect, "favorite") {
            out.push(Action::Favorite(Some(station.stream_url.clone())));
        }
    }

    /// Moon button; shows the time left beside it when `rect` is wider than tall.
    fn sleep_button(&self, ui: &Ui, rect: Rect, color: Color32, active: Color32, out: &mut Out) {
        let (t, l) = (&self.theme, &self.l10n);
        let resp = hit(ui, rect, ui.id().with("sleep"), l.t("labelSleepTimer"), "T");
        let p = ui.painter();
        let radius = t.radius((rect.height() / 2.0) as u8);
        let color = if self.sleep.is_some() { active } else { color };
        p.rect_filled(rect, radius, color.gamma_multiply(heat(ui, &resp) * 0.14));
        let side = rect.height();
        let center = rect.left_center() + vec2(side / 2.0, 0.0);
        draw::icon(p, center, side * 0.52, Icon::Moon, color);
        if let Some(at) = self.sleep {
            let area = rect.with_min_x(rect.left() + side - 4.0);
            draw::text(
                p,
                area,
                Align2::LEFT_CENTER,
                &format_left(at),
                t.label(12.0),
                color,
                0.0,
            );
        }
        focus_ring(p, &resp, rect, radius, color);
        if resp.clicked() {
            out.push(Action::Show(Overlay::Sleep));
        }
    }

    fn volume(&self, ui: &Ui, rect: Rect, on_bar: bool, out: &mut Out) {
        let (t, l) = (&self.theme, &self.l10n);
        let side = rect.height();
        let silent = self.muted || self.prefs.volume == 0.0;
        let button = IconButton {
            icon: if silent { Icon::Muted } else { Icon::Volume },
            label: l.t(if self.muted {
                "actionUnmute"
            } else {
                "actionMute"
            }),
            key: "M",
            color: if on_bar { t.bar_text } else { t.text },
            fill: None,
        };
        if button.show(
            ui,
            t,
            Rect::from_min_size(rect.min, Vec2::splat(side)),
            "mute",
        ) {
            out.push(Action::Mute);
        }
        let value = if self.muted { 0.0 } else { self.prefs.volume };
        let track = rect.with_min_x(rect.left() + side + 4.0);
        if let Some(volume) = slider(ui, t, track, l.t("labelVolume"), value, on_bar) {
            out.push(Action::SetVolume(volume));
        }
    }

    fn player_bar(&self, ui: &mut Ui, rect: Rect, out: &mut Out) {
        let (t, l) = (&self.theme, &self.l10n);
        let p = ui.painter().clone();
        match t.design {
            Design::Modern => {
                p.rect(
                    rect,
                    24.0,
                    t.bar,
                    theme::stroke(1.0, t.outline),
                    StrokeKind::Inside,
                );
            }
            _ => {
                p.rect_filled(rect, 0.0, t.bar);
                let line = match t.design {
                    Design::Cyber => theme::stroke(2.0, t.link),
                    Design::Classic => theme::stroke(1.0, t.outline),
                    _ => Stroke::NONE,
                };
                p.hline(rect.x_range(), rect.top() + line.width / 2.0, line);
            }
        }
        let inner = rect.shrink2(vec2(16.0, 0.0));
        let y = rect.center().y;
        // Right to left: volume, sleep timer, favorite.
        let slider_width = if rect.width() > 900.0 { 120.0 } else { 76.0 };
        let volume = Rect::from_min_max(
            pos2(inner.right() - 40.0 - slider_width, y - 18.0),
            pos2(inner.right(), y + 18.0),
        );
        let sleep_width = match self.sleep {
            Some(at) if format_left(at).len() > 5 => 92.0,
            Some(_) => 76.0,
            None => 36.0,
        };
        let sleep = Rect::from_min_size(
            pos2(volume.left() - 4.0 - sleep_width, y - 18.0),
            vec2(sleep_width, 36.0),
        );
        let favorite = Rect::from_min_size(pos2(sleep.left() - 40.0, y - 18.0), Vec2::splat(36.0));
        const TRANSPORT: f32 = 48.0 + 3.0 * 36.0 + 3.0 * 8.0;
        let center = rect
            .center()
            .x
            .min(favorite.left() - 12.0 - TRANSPORT / 2.0);

        let info = Rect::from_min_max(
            pos2(inner.left(), y - 28.0),
            pos2(center - TRANSPORT / 2.0 - 16.0, y + 28.0),
        );
        if let Some(station) = &self.current {
            let label = format!("{}: {}", l.t("labelOpenPlayer"), station.name);
            let resp = hit(ui, info, Id::new("open-player"), &label, "");
            let resp = resp.on_hover_text(l.t("labelOpenPlayer"));
            if resp.clicked() {
                out.push(Action::OpenPlayer);
            }
            let art = Rect::from_min_size(info.min, Vec2::splat(56.0));
            draw::artwork(
                &p,
                t,
                art,
                &station.name,
                &draw::monogram(&station.name),
                false,
            );
            if t.is(Design::Abstract) {
                draw::mask_corners(&p, art, 14.0, t.bar);
            }
            let heat = heat(ui, &resp);
            if heat > 0.0 {
                // Chevron up: the artwork opens the player.
                let radius = match t.design {
                    Design::Cyber => 0,
                    Design::Modern => 28,
                    _ => 15,
                };
                p.rect_filled(
                    art,
                    radius,
                    Color32::from_black_alpha((heat.min(1.0) * 190.0) as u8),
                );
                let c = art.center();
                let up = [c + vec2(-9.0, 4.0), c + vec2(0.0, -5.0), c + vec2(9.0, 4.0)];
                p.line(
                    up.to_vec(),
                    theme::stroke(2.5, Color32::WHITE.gamma_multiply(heat.min(1.0))),
                );
            }
            focus_ring(&p, &resp, info.expand(4.0), t.radius(14), t.bar_text);

            let mut text = info.with_min_x(art.right() + 12.0);
            if self.state == PlayState::Playing && text.width() > 200.0 {
                let bars = Rect::from_min_max(
                    pos2(text.right() - 24.0, y - 9.0),
                    pos2(text.right(), y + 9.0),
                );
                draw::equalizer(&p, bars, 4, t.bar_link, !t.is(Design::Cyber), self.clock());
                self.moving.set(self.clock().is_some());
                text.max.x -= 34.0;
            }
            let name = text.with_min_y(y - 23.0).with_max_y(y + 1.0);
            draw::text(
                &p,
                name,
                Align2::LEFT_CENTER,
                &station.name,
                theme::semibold(15.0),
                t.bar_text,
                0.0,
            );
            let below = text.with_min_y(y + 1.0).with_max_y(y + 21.0);
            let song = self.state == PlayState::Playing;
            let color = if song { t.bar_link } else { t.bar_muted };
            let clock = self.song_clock().filter(|_| song && self.title.is_some());
            if draw::marquee(
                &p,
                below,
                &self.status(station),
                t.small(13.0),
                color,
                clock,
            ) {
                self.moving.set(true);
            }
            self.favorite_button(ui, favorite, station, true, out);
        } else {
            let text = l.t("nowPlayingDefault");
            draw::text(
                &p,
                info,
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(15.0),
                t.bar_muted,
                0.0,
            );
        }
        self.transport(ui, pos2(center, y), 36.0, 48.0, 8.0, t.bar_text, out);
        self.sleep_button(ui, sleep, t.bar_text, t.bar_link, out);
        self.volume(ui, volume, true, out);
    }

    fn now_playing(&self, ui: &mut Ui, rect: Rect, out: &mut Out) {
        let (t, l) = (&self.theme, &self.l10n);
        let Some(station) = &self.current else { return };
        let p = ui.painter().clone();
        let back = Rect::from_min_size(rect.min + vec2(EDGE - 8.0, 16.0), Vec2::splat(40.0));
        let label = l.t("contentDescriptionBack");
        let button = IconButton {
            icon: Icon::Down,
            label,
            key: "Esc",
            color: t.text,
            fill: None,
        };
        if button.show(ui, t, back, "back") {
            out.push(Action::Back);
        }
        let line = Rect::from_min_max(
            pos2(back.right() + 10.0, back.top()),
            pos2(rect.right() - EDGE, back.bottom()),
        );
        kicker(&p, t, line, l.t("labelNowPlaying"));

        let body = Rect::from_min_max(
            pos2(rect.left() + EDGE, back.bottom() + 12.0),
            rect.max - Vec2::splat(EDGE),
        );
        // Controls need 344; the artwork takes what is left, up to a limit.
        let gap = (body.width() * 0.06).clamp(24.0, 72.0);
        let side = (body.width() - gap - 352.0).min(body.height()).min(460.0);
        let info_width = (body.width() - gap - side).min(520.0);
        let left = body.center().x - (side + gap + info_width) / 2.0;
        let art = Rect::from_min_size(pos2(left, body.center().y - side / 2.0), Vec2::splat(side));
        let playing = self.state == PlayState::Playing;
        let clock = self.clock().filter(|_| playing);
        // The artwork breathes while audio plays.
        let pulse = clock.map_or(0.0, |time| {
            (time * 2.0).sin() as f32 * side * 0.008 - side * 0.008
        });
        self.moving.set(clock.is_some());
        if t.is(Design::Abstract) {
            // Shapes behind the poster, peeking out at two corners.
            let ground = draw::poster_colors(&station.name)[0];
            let other = |a, b| if ground == a { b } else { a };
            let art = art.shrink(side * 0.07);
            p.circle_filled(art.right_top(), side * 0.12, other(YELLOW, CORAL));
            p.rect_filled(
                Rect::from_center_size(art.left_bottom(), Vec2::splat(side * 0.14)),
                0.0,
                other(BLUE, CORAL),
            );
            draw::artwork(&p, t, art, &station.name, "", true);
        } else {
            let label = draw::monogram(&station.name);
            draw::artwork(&p, t, art.expand(pulse), &station.name, &label, true);
        }

        let info = Rect::from_min_size(
            pos2(art.right() + gap, body.center().y - 158.0),
            vec2(info_width, 316.0),
        );
        let row = |from: f32, height: f32| {
            Rect::from_min_size(info.min + vec2(0.0, from), vec2(info.width(), height))
        };
        // State badge.
        let (text, fill, ink) = match self.state {
            PlayState::Playing => (l.t("labelLive"), t.live, t.on_live),
            PlayState::Opening => (l.t("stateOpening"), t.raised, t.text),
            PlayState::Buffering => (l.t("stateBuffering"), t.raised, t.text),
            PlayState::Paused => (l.t("statePaused"), t.raised, t.text),
            PlayState::Error => (l.t("msgPlayError"), t.raised, t.text),
            PlayState::Stopped => (l.t("contentDescriptionStop"), t.raised, t.text),
        };
        if self.state != PlayState::Stopped {
            let galley = p.layout_no_wrap(text.to_owned(), t.label(12.0), ink);
            let badge = Rect::from_min_size(
                info.min,
                vec2((galley.size().x + 34.0).min(info.width()), 26.0),
            );
            p.rect_filled(badge, t.radius(13), fill);
            p.circle_filled(badge.left_center() + vec2(14.0, 0.0), 3.5, ink);
            let text_rect = badge.with_min_x(badge.left() + 24.0);
            draw::text(
                &p,
                text_rect,
                Align2::LEFT_CENTER,
                text,
                t.label(12.0),
                ink,
                0.0,
            );
        }
        title(
            &p,
            t,
            row(34.0, 46.0),
            &station.name,
            if info.width() > 420.0 { 36.0 } else { 28.0 },
        );
        let region = l.region(&station.region);
        draw::text(
            &p,
            row(82.0, 22.0),
            Align2::LEFT_CENTER,
            &t.caps(region),
            t.small(15.0),
            t.muted,
            0.0,
        );
        if let Some((song, _)) = self.title.as_ref().filter(|_| playing) {
            let clock = self.song_clock();
            draw::marquee(
                &p,
                row(108.0, 26.0),
                song,
                theme::semibold(16.0),
                t.link,
                clock,
            );
        }
        let bars = Rect::from_min_size(
            info.min + vec2(0.0, 146.0),
            vec2(info.width().min(220.0), 34.0),
        );
        draw::equalizer(&p, bars, 16, t.link, !t.is(Design::Cyber), clock);

        // Favorite, transport, sleep timer.
        let controls = row(200.0, 68.0);
        let y = controls.center().y;
        let (small, big, step) = (44.0, 68.0, 10.0);
        let heart = Rect::from_min_size(pos2(controls.left() - 8.0, y - 22.0), Vec2::splat(small));
        self.favorite_button(ui, heart, station, false, out);
        let transport = big + 3.0 * small + 3.0 * step;
        let center = pos2(heart.right() + step + transport / 2.0, y);
        self.transport(ui, center, small, big, step, t.text, out);
        let wide = if self.sleep.is_some() { 100.0 } else { small };
        let sleep_left = center.x + transport / 2.0 + step;
        // With the timer running, the label may not fit beside the buttons at the minimum size.
        let sleep_width = wide.min(rect.right() - 8.0 - sleep_left);
        let sleep = Rect::from_min_size(pos2(sleep_left, y - 22.0), vec2(sleep_width, small));
        self.sleep_button(ui, sleep, t.text, t.link, out);
        let volume = Rect::from_min_size(
            pos2(controls.left() - 8.0, info.bottom() - 36.0),
            vec2(260.0, 36.0),
        );
        self.volume(ui, volume, false, out);
    }

    fn toast_view(&self, ui: &Ui, bottom: egui::Pos2, width: f32) {
        let Some((text, _)) = &self.toast else { return };
        let t = &self.theme;
        let painter = ui
            .ctx()
            .layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::new("toast")));
        let galley = painter.layout(
            text.clone(),
            FontId::proportional(14.0),
            t.text,
            width - 2.0 * EDGE - 36.0,
        );
        let size = galley.size() + vec2(36.0, 22.0);
        let rect = Rect::from_center_size(bottom - vec2(0.0, size.y / 2.0), size);
        let line = theme::stroke(1.5, t.link);
        painter.rect(rect, t.radius(14), t.popup, line, StrokeKind::Inside);
        painter.galley(rect.min + vec2(18.0, 11.0), galley, t.text);
    }

    fn settings_view(&self, ui: &mut Ui, rect: Rect, out: &mut Out) {
        let l = &self.l10n;
        let body = self.header(ui, rect, l.t("appName"), l.t("titleSettings"), 0.0);
        let mut ui = child(ui, body, "settings");
        ScrollArea::vertical()
            .auto_shrink(false)
            .show(&mut ui, |ui| {
                if self.overlay.is_none() {
                    scroll_keys(ui);
                }
                let width = (ui.available_width() - 2.0 * EDGE).min(760.0);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.add_space(4.0);

                self.section(ui, width, l.t("titleDesign"));
                let cols = if width >= 620.0 { 4 } else { 2 };
                let tile = vec2((width - 12.0 * (cols - 1) as f32) / cols as f32, 112.0);
                let rows = DESIGNS.len().div_ceil(cols) as f32;
                let (_, area) = ui.allocate_space(vec2(width, rows * 124.0));
                for (i, design) in DESIGNS.into_iter().enumerate() {
                    let cell = vec2((i % cols) as f32, (i / cols) as f32);
                    let min = area.min + vec2(EDGE, 0.0) + cell * (tile + Vec2::splat(12.0));
                    if self.design_tile(ui, Rect::from_min_size(min, tile), design) {
                        out.push(Action::SetDesign(design));
                    }
                }

                self.section(ui, width, l.t("titleAppearance"));
                let modes = [
                    ("system", "themeSystem"),
                    ("light", "themeLight"),
                    ("dark", "themeDark"),
                ];
                let items =
                    modes.map(|(mode, key)| (l.t(key).to_owned(), self.prefs.theme_mode == mode));
                if let Some(i) = self.chip_block(ui, width, "mode", &items) {
                    out.push(Action::ThemeMode(modes[i].0));
                }

                self.section(ui, width, l.t("titleLanguage"));
                let names = [
                    "langEnglish",
                    "langSerbian",
                    "langBosnian",
                    "langCroatian",
                    "langMontenegrin",
                    "langMacedonian",
                    "langAlbanian",
                    "langBulgarian",
                    "langGreek",
                ];
                let codes: Vec<_> = std::iter::once("system").chain(LANGUAGES).collect();
                let items: Vec<_> = std::iter::once("languageSystem")
                    .chain(names)
                    .zip(&codes)
                    .map(|(key, code)| (l.t(key).to_owned(), self.prefs.language == *code))
                    .collect();
                if let Some(i) = self.chip_block(ui, width, "language", &items) {
                    out.push(Action::Language(codes[i]));
                }

                self.section(ui, width, l.t("titleEnabledRegions"));
                for (i, pair) in REGIONS.chunks(2).enumerate() {
                    let row = self.row_space(ui, width, 48.0, i == 0, i == REGIONS.len() / 2 - 1);
                    for (region, cell) in pair.iter().zip([
                        row.with_max_x(row.center().x),
                        row.with_min_x(row.center().x),
                    ]) {
                        let on = self.region_enabled(region);
                        if self.switch(ui, cell, ("region", *region), l.region(region), "", on) {
                            out.push(Action::RegionEnabled(region, !on));
                        }
                    }
                }

                self.section(ui, width, l.t("titlePerformance"));
                let prefs = &self.prefs;
                for (i, (label, about, on, action)) in [
                    (
                        "labelPowerSaving",
                        "descPowerSavingDesktop",
                        prefs.power_saving,
                        Action::PowerSaving as fn(bool) -> Action,
                    ),
                    (
                        "labelAutoOpenPlayer",
                        "descAutoOpenPlayer",
                        prefs.auto_open_player,
                        Action::AutoOpen,
                    ),
                    (
                        "labelStopButtonX",
                        "descStopButtonXDesktop",
                        prefs.stop_x,
                        Action::StopX,
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let row = self.row_space(ui, width, 62.0, i == 0, i == 2);
                    if self.switch(ui, row, label, l.t(label), l.t(about), on) {
                        out.push(action(!on));
                    }
                }

                self.section(ui, width, l.t("titleContent"));
                let row = self.row_space(ui, width, 62.0, true, true);
                let about = if self.loading {
                    l.t("stateOpening")
                } else {
                    l.t("descRefreshStations")
                };
                if self.link_row(ui, row, Icon::Refresh, l.t("labelRefreshStations"), about) {
                    out.push(Action::Refresh);
                }

                self.section(ui, width, l.t("titleUpdate"));
                let row = self.row_space(ui, width, 62.0, true, true);
                let about = match (&self.update_state, &self.update) {
                    (UpdateState::Checking, _) => l.t("stateOpening").to_owned(),
                    (UpdateState::Downloading(percent), _) => format!("{percent}%"),
                    (_, Some(update)) => {
                        l.with("updateAvailableBody", "versionName", &update.version)
                    }
                    _ => l.with("aboutVersion", "version", env!("CARGO_PKG_VERSION")),
                };
                let label = l.t("labelCheckForUpdate");
                if self.link_row(ui, row, Icon::Refresh, label, &about) {
                    out.push(Action::CheckUpdate);
                }

                self.section(ui, width, l.t("titleLegal"));
                for (i, (key, overlay)) in [
                    ("privacyPolicy", Overlay::Privacy),
                    ("termsOfService", Overlay::Terms),
                ]
                .into_iter()
                .enumerate()
                {
                    let row = self.row_space(ui, width, 48.0, i == 0, i == 1);
                    if self.link_row(ui, row, Icon::Right, l.t(key), "") {
                        out.push(Action::Show(overlay));
                    }
                }

                self.section(ui, width, l.t("titleAbout"));
                let row = self.row_space(ui, width, 62.0, true, true);
                let version = l.with("aboutVersion", "version", env!("CARGO_PKG_VERSION"));
                self.row_text(
                    ui,
                    row.shrink2(vec2(18.0, 0.0)),
                    l.t("navHeaderSubtitle"),
                    &version,
                );
                ui.add_space(EDGE);
            });
    }

    fn section(&self, ui: &mut Ui, width: f32, label: &str) {
        let (_, rect) = ui.allocate_space(vec2(width, 46.0));
        let t = &self.theme;
        let area = rect
            .translate(vec2(EDGE, 0.0))
            .with_min_y(rect.top() + 18.0);
        let (font, color) = (
            t.label(13.0),
            if t.is(Design::Cyber) { t.link } else { t.muted },
        );
        draw::text(
            ui.painter(),
            area,
            Align2::LEFT_CENTER,
            &t.caps(label),
            font,
            color,
            0.0,
        );
    }

    fn chip_block(
        &self,
        ui: &mut Ui,
        width: f32,
        salt: &str,
        items: &[(String, bool)],
    ) -> Option<usize> {
        let at = ui.cursor().min + vec2(EDGE, 0.0);
        let area = Rect::from_min_size(at, vec2(width, 0.0));
        let (clicked, height) = chips(ui, &self.theme, area, salt, items);
        ui.allocate_space(vec2(width, height));
        clicked
    }

    /// One row of a grouped card.
    fn row_space(&self, ui: &mut Ui, width: f32, height: f32, first: bool, last: bool) -> Rect {
        let (_, rect) = ui.allocate_space(vec2(width, height));
        let rect = rect
            .translate(vec2(EDGE, 0.0))
            .with_max_x(rect.left() + EDGE + width);
        let t = &self.theme;
        let r = t.radius(16);
        let corner = egui::CornerRadius {
            nw: if first { r } else { 0 },
            ne: if first { r } else { 0 },
            sw: if last { r } else { 0 },
            se: if last { r } else { 0 },
        };
        ui.painter().rect_filled(rect, corner, t.surface);
        if !first {
            let line = theme::stroke(1.0, t.text.gamma_multiply(0.12));
            ui.painter()
                .hline(rect.x_range().shrink(18.0), rect.top(), line);
        }
        rect
    }

    fn row_text(&self, ui: &Ui, rect: Rect, label: &str, about: &str) {
        let t = &self.theme;
        let p = ui.painter();
        let font = FontId::proportional(15.0);
        if about.is_empty() {
            draw::text(p, rect, Align2::LEFT_CENTER, label, font, t.text, 0.0);
        } else {
            let y = rect.center().y;
            let (top, below) = (
                rect.with_min_y(y - 21.0).with_max_y(y + 1.0),
                rect.with_min_y(y + 1.0).with_max_y(y + 20.0),
            );
            draw::text(p, top, Align2::LEFT_CENTER, label, font, t.text, 0.0);
            draw::text(
                p,
                below,
                Align2::LEFT_CENTER,
                about,
                FontId::proportional(13.0),
                t.muted,
                0.0,
            );
        }
    }

    fn switch(
        &self,
        ui: &Ui,
        rect: Rect,
        id: impl std::hash::Hash,
        label: &str,
        about: &str,
        on: bool,
    ) -> bool {
        let t = &self.theme;
        let resp = ui.interact(rect, Id::new(("switch", id)), Sense::click());
        resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, label));
        if resp.gained_focus() {
            ui.scroll_to_rect(rect.expand(16.0), None);
        }
        let p = ui.painter();
        p.rect_filled(
            rect,
            t.radius(16),
            t.text.gamma_multiply(heat(ui, &resp) * 0.05),
        );
        self.row_text(
            ui,
            rect.with_min_x(rect.left() + 18.0)
                .with_max_x(rect.right() - 70.0),
            label,
            about,
        );
        let track = Rect::from_center_size(rect.right_center() - vec2(38.0, 0.0), vec2(40.0, 22.0));
        let slide = ui.ctx().animate_bool(resp.id.with("on"), on);
        let off = t.muted;
        if on {
            p.rect_filled(track, t.radius(11), t.link);
        } else {
            p.rect_stroke(
                track,
                t.radius(11),
                theme::stroke(1.5, off),
                StrokeKind::Inside,
            );
        }
        let knob = pos2(track.left() + 11.0 + 18.0 * slide, track.center().y);
        let color = if on { t.popup } else { off };
        if t.is(Design::Cyber) {
            p.rect_filled(Rect::from_center_size(knob, Vec2::splat(12.0)), 0.0, color);
        } else {
            p.circle_filled(knob, if on { 7.5 } else { 6.0 }, color);
        }
        focus_ring(p, &resp, rect.shrink(3.0), t.radius(13), t.text);
        resp.clicked()
    }

    fn link_row(&self, ui: &Ui, rect: Rect, icon: Icon, label: &str, about: &str) -> bool {
        let t = &self.theme;
        let resp = hit(ui, rect, Id::new(("row", label)), label, "");
        if resp.gained_focus() {
            ui.scroll_to_rect(rect.expand(16.0), None);
        }
        let p = ui.painter();
        p.rect_filled(
            rect,
            t.radius(16),
            t.text.gamma_multiply(heat(ui, &resp) * 0.05),
        );
        self.row_text(
            ui,
            rect.with_min_x(rect.left() + 18.0)
                .with_max_x(rect.right() - 56.0),
            label,
            about,
        );
        draw::icon(
            p,
            rect.right_center() - vec2(28.0, 0.0),
            20.0,
            icon,
            t.muted,
        );
        focus_ring(p, &resp, rect.shrink(3.0), t.radius(13), t.text);
        resp.clicked()
    }

    /// Miniature of a design in its own colours and shapes.
    fn design_tile(&self, ui: &Ui, rect: Rect, design: Design) -> bool {
        let (t, l) = (&self.theme, &self.l10n);
        let selected = t.design == design;
        let label = l.t(design.name_key());
        let resp = ui.interact(rect, Id::new(("design", design.key())), Sense::click());
        resp.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, label)
        });
        if resp.gained_focus() {
            ui.scroll_to_rect(rect.expand(16.0), None);
        }
        let p = ui.painter();
        let own = Theme::new(design, t.dark);
        let radius = own.radius(16);
        p.rect_filled(rect, radius, own.backdrop[0]);
        if design == Design::Modern {
            draw::gradient(p, rect, 16.0, [own.backdrop[0], own.backdrop[1]]);
        }
        let art = |x: f32| Rect::from_min_size(rect.min + vec2(x, 16.0), Vec2::splat(40.0));
        for (x, name) in [(14.0, "Art FM"), (64.0, "Banovina")] {
            let art = art(x);
            draw::artwork(p, &own, art, name, &name[..1], false);
            if design == Design::Abstract {
                draw::mask_corners(p, art, 10.0, own.backdrop[0]);
            }
        }
        let name = rect
            .with_min_y(rect.bottom() - 42.0)
            .shrink2(vec2(14.0, 0.0));
        let name = name.with_max_x(name.right() - 22.0);
        draw::text(
            p,
            name,
            Align2::LEFT_CENTER,
            &own.caps(label),
            own.label(14.0),
            own.text,
            0.0,
        );
        if selected {
            draw::icon(
                p,
                rect.right_bottom() + vec2(-24.0, -21.0),
                18.0,
                Icon::Check,
                own.link,
            );
        }
        let (width, color) = if selected {
            (2.5, t.link)
        } else {
            (1.0 + heat(ui, &resp).min(1.0), t.muted.gamma_multiply(0.6))
        };
        p.rect_stroke(
            rect,
            radius,
            theme::stroke(width, color),
            StrokeKind::Inside,
        );
        focus_ring(p, &resp, rect.expand(1.0), radius, t.text);
        resp.clicked()
    }

    fn overlays(&self, ctx: &egui::Context, out: &mut Out) {
        let Some(overlay) = self.overlay else { return };
        let (t, l) = (&self.theme, &self.l10n);
        let screen = ctx.content_rect();
        let width = match overlay {
            Overlay::Help => 820.0,
            Overlay::Sleep | Overlay::Update => 420.0,
            Overlay::Privacy | Overlay::Terms => 620.0,
        };
        let width = f32::min(width, screen.width() - 80.0);
        let frame = egui::Frame::new()
            .fill(t.popup)
            .stroke(theme::stroke(
                if t.is(Design::Cyber) { 2.0 } else { 1.0 },
                t.outline,
            ))
            .corner_radius(t.radius(24))
            .inner_margin(24.0);
        let modal = egui::Modal::new(Id::new("overlay"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(width - 48.0);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let name = match overlay {
                    Overlay::Help => "titleShortcuts",
                    Overlay::Sleep => "labelSleepTimer",
                    Overlay::Privacy => "privacyPolicy",
                    Overlay::Terms => "termsOfService",
                    Overlay::Update => match self.update_state {
                        UpdateState::Downloading(_) => "updateDownloading",
                        UpdateState::Ready(_) => "msgUpdateInstalled",
                        _ => "updateAvailableTitle",
                    },
                };
                let (_, head) = ui.allocate_space(vec2(width - 48.0, 48.0));
                title(
                    ui.painter(),
                    t,
                    head.with_max_y(head.top() + 32.0),
                    l.t(name),
                    22.0,
                );
                let close =
                    Rect::from_min_size(head.right_top() - vec2(34.0, 2.0), Vec2::splat(36.0));
                let label = l.t("contentDescriptionBack");
                let button = IconButton {
                    icon: Icon::Close,
                    label,
                    key: "Esc",
                    color: t.text,
                    fill: None,
                };
                if button.show(ui, t, close, "close") {
                    out.push(Action::Show(overlay));
                }
                let height = screen.height() - 150.0;
                let scroll = ScrollArea::vertical()
                    .max_height(height)
                    .min_scrolled_height(height);
                scroll.show(ui, |ui| {
                    scroll_keys(ui);
                    match overlay {
                        Overlay::Help => self.help(ui),
                        Overlay::Sleep => self.sleep_sheet(ui, out),
                        Overlay::Update => self.update_sheet(ui, out),
                        Overlay::Privacy | Overlay::Terms => {
                            let body = if overlay == Overlay::Privacy {
                                "privacyBody"
                            } else {
                                "termsBody"
                            };
                            ui.label(
                                RichText::new(l.t(body))
                                    .font(FontId::proportional(15.0))
                                    .color(t.text),
                            );
                        }
                    }
                });
            });
        if modal.should_close() {
            out.push(Action::Show(overlay));
        }
    }

    fn help(&self, ui: &mut Ui) {
        let (t, l) = (&self.theme, &self.l10n);
        const ROW: f32 = 31.0;
        const HEAD: f32 = 34.0;
        const KEYS: f32 = 128.0;
        let width = ui.available_width();
        let height = |rows: usize| HEAD + rows as f32 * ROW;
        let [playback, navigation, view] = keys::HELP.map(|(_, rows)| height(rows.len()) + 10.0);
        // Two columns when the longest translations fit, else one that scrolls.
        let (column, places, total) = if width > 700.0 {
            let right = width / 2.0 + 14.0;
            let places = [Vec2::ZERO, vec2(right, 0.0), vec2(right, navigation)];
            (width - right, places, playback.max(navigation + view))
        } else {
            let places = [
                Vec2::ZERO,
                vec2(0.0, playback),
                vec2(0.0, playback + navigation),
            ];
            (width, places, playback + navigation + view)
        };
        let (_, area) = ui.allocate_space(vec2(width, total));
        for ((group, rows), at) in keys::HELP.iter().zip(places) {
            let origin = area.min + at;
            let p = ui.painter();
            let head = Rect::from_min_size(origin, vec2(column, 26.0));
            draw::text(
                p,
                head,
                Align2::LEFT_CENTER,
                &t.caps(l.t(group)),
                t.label(13.0),
                t.link,
                0.0,
            );
            for (i, (keys, label)) in rows.iter().enumerate() {
                let y = origin.y + HEAD + i as f32 * ROW;
                let cap = p.layout_no_wrap((*keys).to_owned(), FontId::monospace(12.0), t.text);
                let size = vec2(cap.size().x + 16.0, 24.0);
                let rect = Rect::from_min_size(pos2(origin.x, y), size);
                let line = theme::stroke(1.0, t.muted.gamma_multiply(0.6));
                p.rect(rect, t.radius(6), t.raised, line, StrokeKind::Inside);
                p.galley(rect.center() - cap.size() / 2.0, cap, t.text);
                // Segoe UI sits low in its line; level it with the key beside it.
                let text = Rect::from_min_max(
                    pos2(origin.x + KEYS, y - 2.0),
                    pos2(origin.x + column, y + 22.0),
                );
                draw::text(
                    p,
                    text,
                    Align2::LEFT_CENTER,
                    l.t(label),
                    FontId::proportional(14.0),
                    t.text,
                    0.0,
                );
            }
        }
    }

    fn update_sheet(&self, ui: &mut Ui, out: &mut Out) {
        let (t, l) = (&self.theme, &self.l10n);
        let Some(update) = &self.update else { return };
        let width = ui.available_width();
        ui.label(
            RichText::new(l.with("updateAvailableBody", "versionName", &update.version))
                .font(FontId::proportional(15.0))
                .color(t.text),
        );
        ui.add_space(18.0);
        if let UpdateState::Downloading(percent) = self.update_state {
            let (_, row) = ui.allocate_space(vec2(width, 32.0));
            let bar = Rect::from_center_size(
                row.center() - vec2(28.0, 0.0),
                vec2(row.width() - 56.0, 8.0),
            );
            let done = bar.with_max_x(bar.left() + bar.width() * f32::from(percent) / 100.0);
            let p = ui.painter();
            p.rect_filled(bar, t.radius(4), t.muted.gamma_multiply(0.35));
            p.rect_filled(done, t.radius(4), t.link);
            draw::text(
                p,
                row,
                Align2::RIGHT_CENTER,
                &format!("{percent}%"),
                FontId::proportional(14.0),
                t.text,
                0.0,
            );
            return;
        }
        let install = match self.update_state {
            UpdateState::Ready(_) => "updateInstall",
            _ => "updateNow",
        };
        let items = [
            (l.t(install).to_owned(), true),
            (l.t("updateLater").to_owned(), false),
        ];
        let area = Rect::from_min_size(ui.cursor().min, vec2(width, 0.0));
        let (clicked, height) = chips(ui, t, area, "update", &items);
        ui.allocate_space(vec2(width, height));
        match clicked {
            Some(0) => out.push(Action::InstallUpdate),
            Some(_) => out.push(Action::SkipUpdate),
            None => {}
        }
    }

    fn sleep_sheet(&self, ui: &mut Ui, out: &mut Out) {
        let (t, l) = (&self.theme, &self.l10n);
        let width = ui.available_width();
        if let Some(at) = self.sleep {
            let (_, rect) = ui.allocate_space(vec2(width, 52.0));
            let rect = rect.with_max_y(rect.top() + 40.0);
            draw::text(
                ui.painter(),
                rect,
                Align2::LEFT_CENTER,
                &format_left(at),
                theme::bold(30.0),
                t.link,
                0.0,
            );
        }
        let mut items = vec![(l.t("sleepOff").to_owned(), self.sleep.is_none())];
        items.extend(
            SLEEP_CHOICES.map(|m| (l.with("sleepMinutes", "minutes", &m.to_string()), false)),
        );
        let area = Rect::from_min_size(ui.cursor().min, vec2(width, 0.0));
        let (clicked, height) = chips(ui, t, area, "sleep", &items);
        ui.allocate_space(vec2(width, height + 16.0));
        if let Some(i) = clicked {
            out.push(Action::Sleep(i.checked_sub(1).map(|i| SLEEP_CHOICES[i])));
        }
        let (_, row) = ui.allocate_space(vec2(width, 48.0));
        ui.painter().rect_filled(row, t.radius(16), t.raised);
        if self.switch(
            ui,
            row,
            "sleep-close",
            l.t("sleepCloseApp"),
            "",
            self.sleep_close,
        ) {
            out.push(Action::SleepClose(!self.sleep_close));
        }
    }
}

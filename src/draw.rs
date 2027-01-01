//! Painter helpers: text, vector icons, station artwork and page backgrounds.
use crate::theme::{self, Design, Theme, BLUE, CORAL, CREAM, GREEN, INK, PINK, YELLOW};
use eframe::egui::{
    epaint::{
        tessellator::path::rounded_rectangle, CornerRadiusF32, PathShape, PathStroke, Shadow,
    },
    pos2,
    text::{LayoutJob, TextWrapping},
    vec2, Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind,
    TextFormat, Vec2,
};
use std::f32::consts::{PI, TAU};

/// One line of text inside `rect`, cut with an ellipsis. Returns the painted area.
pub fn text(
    p: &Painter,
    rect: Rect,
    align: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    spacing: f32,
) -> Rect {
    let format = TextFormat {
        font_id: font,
        color,
        extra_letter_spacing: spacing,
        ..Default::default()
    };
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.wrap = TextWrapping {
        max_width: rect.width(),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = p.layout_job(job);
    let at = align.align_size_within_rect(galley.size(), rect);
    p.galley(at.min, galley, color);
    at
}

/// A line that scrolls when it does not fit and `time` (seconds since it appeared) is given.
/// Returns whether it moves.
pub fn marquee(
    p: &Painter,
    rect: Rect,
    line: &str,
    font: FontId,
    color: Color32,
    time: Option<f64>,
) -> bool {
    const GAP: f32 = 36.0;
    const SPEED: f32 = 30.0;
    const WAIT: f32 = 2.0;
    let galley = p.layout_no_wrap(line.to_owned(), font.clone(), color);
    let Some(time) = time.filter(|_| galley.size().x > rect.width()) else {
        text(p, rect, Align2::LEFT_CENTER, line, font, color, 0.0);
        return false;
    };
    let period = galley.size().x + GAP;
    let shift = (time as f32 - WAIT).max(0.0) * SPEED % period;
    let p = p.with_clip_rect(p.clip_rect().intersect(rect));
    let at = pos2(rect.left() - shift, rect.center().y - galley.size().y / 2.0);
    p.galley(at, galley.clone(), color);
    p.galley(at + vec2(period, 0.0), galley, color);
    true
}

/// Rounded rectangle with a diagonal gradient. The mesh has hard edges, so a gradient
/// stroke on top smooths them.
pub fn gradient(p: &Painter, rect: Rect, radius: f32, [a, b]: [Color32; 2]) {
    let mix = move |at: Pos2| {
        let t = (at - rect.min) / rect.size();
        a.lerp_to_gamma(b, ((t.x + t.y) / 2.0).clamp(0.0, 1.0))
    };
    let mut points = vec![];
    let inner = rect.shrink(0.5);
    let radius = radius.min(inner.width() / 2.0).min(inner.height() / 2.0);
    rounded_rectangle(&mut points, inner, CornerRadiusF32::same(radius));
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), mix(rect.center()));
    for &point in &points {
        mesh.colored_vertex(point, mix(point));
    }
    let n = points.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, i + 1, (i + 1) % n + 1);
    }
    p.add(Shape::mesh(mesh));
    p.add(PathShape {
        points,
        closed: true,
        fill: Color32::TRANSPARENT,
        stroke: PathStroke::new_uv(1.0_f32, move |_, at| mix(at)),
    });
}

/// Page background of the whole window.
pub fn backdrop(p: &Painter, t: &Theme, rect: Rect) {
    let [a, b, c] = t.backdrop;
    let mut mesh = Mesh::default();
    for (at, color) in [
        (rect.left_top(), a),
        (rect.right_top(), b),
        (rect.left_bottom(), b),
        (rect.right_bottom(), c),
    ] {
        mesh.colored_vertex(at, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    p.add(Shape::mesh(mesh));
    if t.is(Design::Cyber) {
        let line = theme::stroke(1.0, t.link.gamma_multiply(if t.dark { 0.08 } else { 0.10 }));
        for i in 0..(rect.width() / 28.0) as u32 + 1 {
            p.vline(rect.left() + i as f32 * 28.0, rect.y_range(), line);
        }
        for i in 0..(rect.height() / 28.0) as u32 + 1 {
            p.hline(rect.x_range(), rect.top() + i as f32 * 28.0, line);
        }
    }
}

/// Bauhaus shapes that fill the free space of the Abstract sidebar.
pub fn bauhaus(p: &Painter, rect: Rect) {
    let p = p.with_clip_rect(rect);
    let r = rect.width().min(rect.height()) * 0.72;
    p.circle_filled(rect.left_bottom(), r, CORAL);
    p.circle_filled(rect.left_bottom(), r * 0.5, YELLOW);
    p.circle_filled(
        rect.left_bottom() + vec2(r * 1.05, -r * 0.72),
        r * 0.13,
        BLUE,
    );
}

/// Dot with two quarter arcs, measured from the shipped logo and scaled to fill `rect`.
pub fn brand_mark(p: &Painter, rect: Rect, dot: Color32, arcs: Color32) {
    let r = rect.width() / 6.6;
    let center = rect.left_bottom() + vec2(r, -r);
    p.circle_filled(center, r, dot);
    for radius in [2.87, 5.08] {
        let points = arc(center, r * radius, -PI / 2.0, 0.0);
        for end in [points[0], points[points.len() - 1]] {
            p.circle_filled(end, r / 2.0, arcs);
        }
        p.add(Shape::line(points, theme::stroke(r, arcs)));
    }
}

fn arc(center: Pos2, radius: f32, from: f32, to: f32) -> Vec<Pos2> {
    let n = (radius * (to - from).abs() / 2.0).clamp(8.0, 64.0) as usize;
    (0..=n)
        .map(|i| center + Vec2::angled(from + (to - from) * i as f32 / n as f32) * radius)
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Radio,
    Globe,
    Heart,
    HeartFilled,
    Gear,
    Search,
    Play,
    Pause,
    Stop,
    Close,
    Previous,
    Next,
    Moon,
    Volume,
    Muted,
    Down,
    Right,
    Check,
    Refresh,
    Keyboard,
}

/// Icons on a 24-unit grid.
pub fn icon(p: &Painter, center: Pos2, size: f32, icon: Icon, color: Color32) {
    let u = size / 24.0;
    let at = |x: f32, y: f32| center + vec2(x - 12.0, y - 12.0) * u;
    let stroke = theme::stroke((1.9 * u).max(1.4), color);
    let line = |points: &[(f32, f32)]| {
        p.add(Shape::line(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            stroke,
        ));
    };
    let fill = |points: &[(f32, f32)]| {
        let points = points.iter().map(|&(x, y)| at(x, y)).collect();
        // The stroke rounds the corners a little.
        p.add(Shape::convex_polygon(
            points,
            color,
            theme::stroke(1.5 * u, color),
        ));
    };
    let bar = |x: f32, y: f32, w: f32, h: f32, r: f32| {
        p.rect_filled(Rect::from_min_size(at(x, y), vec2(w, h) * u), r * u, color);
    };
    let sweep = |x: f32, y: f32, r: f32, from: f32, to: f32| {
        p.add(Shape::line(arc(at(x, y), r * u, from, to), stroke));
    };
    match icon {
        Icon::Radio => {
            p.rect_stroke(
                Rect::from_min_max(at(3.0, 8.5), at(21.0, 20.0)),
                2.5 * u,
                stroke,
                StrokeKind::Middle,
            );
            line(&[(7.0, 8.5), (17.5, 3.5)]);
            p.circle_stroke(at(8.2, 14.2), 2.5 * u, stroke);
            line(&[(14.0, 12.5), (18.0, 12.5)]);
            line(&[(14.0, 16.0), (18.0, 16.0)]);
        }
        Icon::Globe => {
            p.circle_stroke(at(12.0, 12.0), 9.0 * u, stroke);
            line(&[(3.0, 12.0), (21.0, 12.0)]);
            p.add(Shape::ellipse_stroke(
                at(12.0, 12.0),
                vec2(4.0, 9.0) * u,
                stroke,
            ));
        }
        Icon::Heart | Icon::HeartFilled => {
            // Starts at the bottom tip: every other point is visible from there, which the
            // fan that egui fills paths with needs.
            // Points crowd around the tip and the notch, where they would grow spikes.
            let points: Vec<_> = (0..48)
                .filter(|i| ![1, 2, 22, 23, 25, 26, 46, 47].contains(i))
                .map(|i| {
                    let a = PI + TAU * i as f32 / 48.0;
                    let y = 13.0 * a.cos()
                        - 5.0 * (2.0 * a).cos()
                        - 2.0 * (3.0 * a).cos()
                        - (4.0 * a).cos();
                    at(12.0 + 16.0 * a.sin().powi(3) * 0.58, 11.0 - y * 0.58)
                })
                .collect();
            if icon == Icon::HeartFilled {
                p.add(Shape::convex_polygon(points, color, Stroke::NONE));
            } else {
                // Two halves: one closed path would grow spikes at the tip and the notch.
                let notch = points.len() / 2;
                p.add(Shape::line(points[..=notch].to_vec(), stroke));
                p.add(Shape::line(
                    points[notch..]
                        .iter()
                        .chain([&points[0]])
                        .copied()
                        .collect(),
                    stroke,
                ));
                for end in [points[0], points[notch]] {
                    p.circle_filled(end, stroke.width / 2.0, color);
                }
            }
        }
        Icon::Gear => {
            let points = (0..32)
                .map(|i| {
                    let r = if i % 4 < 2 { 9.4 } else { 7.0 };
                    at(12.0, 12.0) + Vec2::angled(TAU * (i as f32 - 0.5) / 32.0) * r * u
                })
                .collect();
            p.add(Shape::closed_line(points, stroke));
            p.circle_stroke(at(12.0, 12.0), 2.8 * u, stroke);
        }
        Icon::Search => {
            p.circle_stroke(at(10.5, 10.5), 6.5 * u, stroke);
            line(&[(15.3, 15.3), (20.5, 20.5)]);
        }
        Icon::Play => fill(&[(7.5, 5.0), (19.0, 12.0), (7.5, 19.0)]),
        Icon::Pause => {
            bar(6.5, 5.0, 4.0, 14.0, 1.2);
            bar(13.5, 5.0, 4.0, 14.0, 1.2);
        }
        Icon::Stop => bar(6.0, 6.0, 12.0, 12.0, 2.0),
        Icon::Close => {
            line(&[(6.0, 6.0), (18.0, 18.0)]);
            line(&[(18.0, 6.0), (6.0, 18.0)]);
        }
        Icon::Previous => {
            fill(&[(18.0, 6.0), (18.0, 18.0), (9.0, 12.0)]);
            bar(5.5, 5.5, 2.4, 13.0, 1.0);
        }
        Icon::Next => {
            fill(&[(6.0, 6.0), (15.0, 12.0), (6.0, 18.0)]);
            bar(16.1, 5.5, 2.4, 13.0, 1.0);
        }
        Icon::Moon => {
            // Outer circle, then back along a second circle centred to its top right.
            let mut points = arc(at(11.5, 12.5), 8.5 * u, 0.12, 1.5 * PI - 0.12);
            let (from, to) = (points[0], points[points.len() - 1]);
            let c = at(16.2, 7.8);
            let (a, mut b) = ((to - c).angle(), (from - c).angle());
            if a < 0.0 && b > a {
                b -= TAU;
            }
            points.extend(arc(c, (to - c).length(), a, b));
            p.add(Shape::closed_line(points, stroke));
        }
        Icon::Volume | Icon::Muted => {
            fill(&[(3.5, 9.5), (7.0, 9.5), (7.0, 14.5), (3.5, 14.5)]);
            fill(&[(6.5, 9.5), (11.5, 5.5), (11.5, 18.5), (6.5, 14.5)]);
            if icon == Icon::Volume {
                sweep(11.5, 12.0, 4.2, -0.9, 0.9);
                sweep(11.5, 12.0, 8.0, -0.9, 0.9);
            } else {
                line(&[(15.0, 9.2), (20.6, 14.8)]);
                line(&[(20.6, 9.2), (15.0, 14.8)]);
            }
        }
        Icon::Down => line(&[(5.0, 9.0), (12.0, 16.0), (19.0, 9.0)]),
        Icon::Right => line(&[(9.0, 5.0), (16.0, 12.0), (9.0, 19.0)]),
        Icon::Check => line(&[(4.5, 12.5), (10.0, 18.0), (19.5, 7.0)]),
        Icon::Refresh => {
            sweep(12.0, 12.0, 7.5, -0.2 * PI, 1.45 * PI);
            fill(&[(13.5, 1.0), (13.5, 8.0), (18.0, 4.5)]);
        }
        Icon::Keyboard => {
            p.rect_stroke(
                Rect::from_min_max(at(2.5, 6.0), at(21.5, 18.5)),
                2.5 * u,
                stroke,
                StrokeKind::Middle,
            );
            for x in [6.5, 10.2, 13.8, 17.5] {
                p.circle_filled(at(x, 10.2), 1.2 * u, color);
            }
            line(&[(7.5, 14.7), (16.5, 14.7)]);
        }
    }
}

/// Bars that move while audio plays; `time` None keeps them still.
pub fn equalizer(
    p: &Painter,
    rect: Rect,
    bars: usize,
    color: Color32,
    round: bool,
    time: Option<f64>,
) {
    let step = rect.width() / bars as f32;
    for i in 0..bars {
        let phase = time.unwrap_or(0.0) as f32 * 6.5 + i as f32 * 1.9;
        let wave = 0.5 + 0.3 * phase.sin() + 0.2 * (phase * 1.7 + i as f32).sin();
        let h = rect.height() * (0.22 + 0.78 * wave.clamp(0.0, 1.0));
        let x = rect.left() + step * (i as f32 + 0.5);
        let w = (step * 0.62).max(2.0);
        let min = pos2(x - w / 2.0, rect.bottom() - h);
        let bar = Rect::from_min_size(min, vec2(w, h));
        p.rect_filled(bar, if round { w / 2.0 } else { 0.0 }, color);
    }
}

/// "Radio Dunav" -> "RD", "Rock" -> "RO".
pub fn monogram(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next().unwrap_or("•");
    match words.next().and_then(|w| w.chars().next()) {
        Some(second) => first.chars().take(1).chain([second]).collect::<String>(),
        None => first.chars().take(2).collect(),
    }
    .to_uppercase()
}

/// Station or region artwork, stable per name. `big` adds the detail of the player view.
pub fn artwork(p: &Painter, t: &Theme, rect: Rect, name: &str, label: &str, big: bool) {
    let side = rect.width();
    let center = rect.center();
    let rings = |color: Color32, radius: f32| {
        for i in 1..=4 {
            p.circle_stroke(center, radius * i as f32 / 4.5, theme::stroke(1.5, color));
        }
    };
    let letters = |size: f32, font: FontId, color: Color32| {
        let font = FontId::new(side * size, font.family);
        let galley = p.layout_no_wrap(label.to_owned(), font, color);
        p.galley(center - galley.size() / 2.0, galley, color);
    };
    match t.design {
        Design::Classic => {
            gradient(p, rect, if big { 36.0 } else { side * 0.28 }, t.tile(name));
            if big {
                rings(Color32::from_white_alpha(32), side * 0.5);
            }
            letters(
                if big { 0.24 } else { 0.34 },
                theme::serif(1.0),
                Color32::WHITE,
            );
        }
        Design::Modern if big => {
            p.rect(
                rect,
                40.0,
                t.surface,
                theme::stroke(1.0, t.outline),
                StrokeKind::Inside,
            );
            rings(t.text.gamma_multiply(0.14), side * 0.5);
            let orb = Rect::from_center_size(center, Vec2::splat(side * 0.42));
            gradient(p, orb, side, t.tile(name));
            letters(0.14, theme::bold(1.0), Color32::WHITE);
        }
        Design::Modern => {
            gradient(p, rect, side, t.tile(name));
            letters(0.32, theme::bold(1.0), Color32::WHITE);
        }
        Design::Cyber => {
            let neon = t.neon(name);
            frame_shadow(p, t, rect, neon, big);
            p.rect(
                rect,
                0.0,
                t.surface,
                theme::stroke(1.5, neon),
                StrokeKind::Inside,
            );
            if big {
                for i in 1..12 {
                    let y = rect.top() + side * i as f32 / 12.0;
                    p.hline(
                        rect.x_range(),
                        y,
                        theme::stroke(1.0, neon.gamma_multiply(0.14)),
                    );
                }
                rings(neon.gamma_multiply(0.35), side * 0.5);
                // Viewfinder corners.
                for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    let corner = center + vec2(sx, sy) * (side / 2.0 - 14.0);
                    let s = theme::stroke(3.0, neon);
                    p.line_segment([corner, corner - vec2(sx * side * 0.1, 0.0)], s);
                    p.line_segment([corner, corner - vec2(0.0, sy * side * 0.1)], s);
                }
            }
            letters(if big { 0.24 } else { 0.34 }, t.label(2.0), neon);
        }
        Design::Abstract => poster(p, rect, name),
    }
}

/// Glow on dark, hard offset shadow on light: the Cyberpunk depth cue.
pub fn frame_shadow(p: &Painter, t: &Theme, rect: Rect, neon: Color32, big: bool) {
    if t.dark {
        let blur = if big { 28 } else { 10 };
        let color = neon.gamma_multiply(0.32);
        p.add(
            Shadow {
                offset: [0, 0],
                blur,
                spread: 0,
                color,
            }
            .as_shape(rect, 0),
        );
    } else {
        p.rect_filled(
            rect.translate(Vec2::splat(if big { 8.0 } else { 3.0 })),
            0.0,
            INK,
        );
    }
}

/// Ground and two shape colours of a poster.
pub fn poster_colors(name: &str) -> [Color32; 3] {
    [
        [BLUE, YELLOW, CORAL],
        [CREAM, INK, CORAL],
        [GREEN, YELLOW, INK],
        [PINK, BLUE, YELLOW],
        [INK, CORAL, GREEN],
        [YELLOW, BLUE, INK],
        [BLUE, CREAM, CORAL],
        [CORAL, CREAM, INK],
    ][theme::hash(name) as usize / 6 % 8]
}

/// Flat Bauhaus composition: eight colourways times six motifs, centred and cropped by `rect`.
pub fn poster(p: &Painter, rect: Rect, name: &str) {
    let [bg, a, b] = poster_colors(name);
    let core = if [CREAM, YELLOW, PINK].contains(&bg) {
        INK
    } else {
        CREAM
    };
    let p = p.with_clip_rect(p.clip_rect().intersect(rect));
    let side = rect.width().max(rect.height());
    let art = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let at = |x: f32, y: f32| art.min + vec2(x, y) * side;
    let dot = |color, d: f32, x: f32, y: f32| {
        p.circle_filled(at(x + d / 2.0, y + d / 2.0), side * d / 2.0, color);
    };
    let ring = |color, d: f32, w: f32| {
        p.circle_stroke(
            art.center(),
            side * (d - w) / 2.0,
            theme::stroke(side * w, color),
        );
    };
    let poly = |color, points: &[(f32, f32)]| {
        let points = points.iter().map(|&(x, y)| at(x, y)).collect();
        p.add(Shape::convex_polygon(points, color, Stroke::NONE));
    };
    p.rect_filled(rect, 0.0, bg);
    match theme::hash(name) % 6 {
        0 => {
            ring(a, 0.74, 0.07);
            ring(b, 0.46, 0.07);
            dot(core, 0.18, 0.41, 0.41);
        }
        1 => {
            dot(a, 0.40, 0.30, 0.18);
            p.circle_filled(at(0.5, 1.02), side * 0.46, core);
            p.rect_filled(
                Rect::from_min_size(at(0.08, 0.22), vec2(0.16, 0.05) * side),
                0.0,
                b,
            );
        }
        2 => {
            dot(a, 0.24, 0.60, 0.20);
            poly(core, &[(0.42, 0.34), (0.92, 1.0), (-0.08, 1.0)]);
            dot(b, 0.10, 0.12, 0.28);
        }
        3 => {
            poly(a, &[(-0.1, 0.80), (0.80, -0.1), (1.05, 0.10), (0.10, 1.05)]);
            dot(b, 0.24, 0.62, 0.56);
        }
        4 => {
            p.circle_filled(at(0.0, 0.14), side * 0.56, a);
            p.circle_filled(at(1.0, 0.88), side * 0.42, b);
            dot(core, 0.12, 0.52, 0.34);
        }
        _ => {
            ring(a, 0.80, 0.10);
            ring(core, 0.52, 0.08);
            dot(b, 0.22, 0.39, 0.39);
        }
    }
}

/// Rounds what was painted in `rect` by covering its corners with the colour behind it.
pub fn mask_corners(p: &Painter, rect: Rect, radius: f32, behind: Color32) {
    let inner = rect.shrink(radius);
    for (corner, center, from) in [
        (rect.left_top(), inner.left_top(), PI),
        (rect.right_top(), inner.right_top(), 1.5 * PI),
        (rect.right_bottom(), inner.right_bottom(), 0.0),
        (rect.left_bottom(), inner.left_bottom(), 0.5 * PI),
    ] {
        let points = arc(center, radius, from, from + PI / 2.0);
        let mut mesh = Mesh::default();
        // Slightly past the corner, or a hairline of the artwork stays visible.
        mesh.colored_vertex(corner + (corner - center).normalized(), behind);
        for &point in &points {
            mesh.colored_vertex(point, behind);
        }
        for i in 1..points.len() as u32 {
            mesh.add_triangle(0, i, i + 1);
        }
        p.add(Shape::mesh(mesh));
        p.add(Shape::line(points, theme::stroke(1.0, behind)));
    }
}

#[cfg(test)]
mod tests {
    use super::monogram;

    #[test]
    fn monograms() {
        assert_eq!(monogram("Radio Dunav"), "RD");
        assert_eq!(monogram("Rock"), "RO");
        assert_eq!(monogram("šumadija  fm"), "ŠF");
        assert_eq!(monogram(""), "•");
    }
}

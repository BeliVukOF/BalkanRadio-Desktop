//! The four designs, each dark and light: colours, fonts and egui defaults.
use eframe::egui::{
    self, epaint::text::FontData, Color32, FontDefinitions, FontFamily, FontId, Stroke,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Design {
    Classic,
    Modern,
    Cyber,
    Abstract,
}

pub const DESIGNS: [Design; 4] = [
    Design::Classic,
    Design::Modern,
    Design::Cyber,
    Design::Abstract,
];

impl Design {
    /// Unknown values fall back to Classic, like the Android app.
    pub fn from_key(key: &str) -> Self {
        DESIGNS
            .into_iter()
            .find(|d| d.key() == key)
            .unwrap_or(Design::Classic)
    }
    pub fn key(self) -> &'static str {
        match self {
            Design::Classic => "classic",
            Design::Modern => "modern",
            Design::Cyber => "cyber",
            Design::Abstract => "abstract",
        }
    }
    pub fn name_key(self) -> &'static str {
        match self {
            Design::Classic => "designClassic",
            Design::Modern => "designModern",
            Design::Cyber => "designCyber",
            Design::Abstract => "designAbstract",
        }
    }
    pub fn next(self) -> Self {
        DESIGNS[(self as usize + 1) % DESIGNS.len()]
    }
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub const BLUE: Color32 = hex(0x2B4AF2);
pub const CORAL: Color32 = hex(0xF25B3B);
pub const YELLOW: Color32 = hex(0xF3B71C);
pub const CREAM: Color32 = hex(0xF2EDE2);
pub const INK: Color32 = hex(0x1E1E1E);
pub const PINK: Color32 = hex(0xF27DA0);
pub const GREEN: Color32 = hex(0x2FA36B);

/// Artwork gradients of Classic and Modern; white text passes 4.5:1 on both stops.
const TILES: [[u32; 2]; 8] = [
    [0x2F4BC7, 0x3D5AE0],
    [0x96461A, 0xB05519],
    [0x0F6B5C, 0x147565],
    [0xA81C63, 0xC22872],
    [0x6B21C9, 0x7E33E0],
    [0xA81F1F, 0xC22A2A],
    [0x1B4F9E, 0x2563B8],
    [0x0B5F69, 0x12747F],
];
const NEON_DARK: [u32; 6] = [0x22D3EE, 0xFF3DA6, 0xE8FF00, 0x3DFF7A, 0xFF8A2B, 0xB97AF9];
const NEON_LIGHT: [u32; 6] = [0x0E7490, 0xC2185B, 0x7D6200, 0x15803D, 0xC2410C, 0x7E22CE];

#[derive(Clone)]
pub struct Theme {
    pub design: Design,
    pub dark: bool,
    /// Top-left, middle and bottom-right of the page; equal stops draw a flat page.
    pub backdrop: [Color32; 3],
    pub sidebar: Color32,
    /// Cards. Translucent in Modern.
    pub surface: Color32,
    /// Hovered cards, unselected chips and fields.
    pub raised: Color32,
    /// Opaque background of dialogs, tooltips and toasts.
    pub popup: Color32,
    pub outline: Color32,
    pub text: Color32,
    pub muted: Color32,
    /// Fill of selected things.
    pub accent: Color32,
    pub on_accent: Color32,
    /// The accent when it is used for text and icons on a page or card.
    pub link: Color32,
    pub heart: Color32,
    pub live: Color32,
    pub on_live: Color32,
    pub bar: Color32,
    pub bar_text: Color32,
    pub bar_muted: Color32,
    pub bar_link: Color32,
    pub play: [Color32; 2],
    pub on_play: Color32,
    /// Second neon of Cyberpunk, used by the glitch title.
    pub neon_b: Color32,
}

impl Theme {
    pub fn new(design: Design, dark: bool) -> Self {
        let white = Color32::WHITE;
        let alpha = |c: Color32, a: f32| {
            Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a * 255.0) as u8)
        };
        match (design, dark) {
            (Design::Classic, true) => Self {
                design,
                dark,
                backdrop: [hex(0x0E0E11); 3],
                sidebar: hex(0x131317),
                surface: hex(0x1A1A1F),
                raised: hex(0x25252C),
                popup: hex(0x1F1F25),
                outline: hex(0x2C2C34),
                text: hex(0xF6F6F8),
                muted: hex(0xA6A6B0),
                accent: hex(0xFF6B35),
                on_accent: hex(0x160F0A),
                link: hex(0xFF7F50),
                heart: hex(0xFF6B35),
                live: hex(0xFF6B35),
                on_live: hex(0x160F0A),
                bar: hex(0x1A1A1F),
                bar_text: hex(0xF6F6F8),
                bar_muted: hex(0xA6A6B0),
                bar_link: hex(0xFF7F50),
                play: [hex(0xFF6B35); 2],
                on_play: hex(0x160F0A),
                neon_b: hex(0xFF6B35),
            },
            (Design::Classic, false) => Self {
                design,
                dark,
                backdrop: [hex(0xF6F5F7); 3],
                sidebar: hex(0xEDECF0),
                surface: white,
                raised: hex(0xE6E4EA),
                popup: white,
                outline: hex(0xDAD8E0),
                text: hex(0x14141A),
                muted: hex(0x5A5A65),
                accent: hex(0xC2410C),
                on_accent: white,
                link: hex(0xB23A0A),
                heart: hex(0xC2410C),
                live: hex(0xC2410C),
                on_live: white,
                bar: white,
                bar_text: hex(0x14141A),
                bar_muted: hex(0x5A5A65),
                bar_link: hex(0xB23A0A),
                play: [hex(0xC2410C); 2],
                on_play: white,
                neon_b: hex(0xC2410C),
            },
            (Design::Modern, true) => Self {
                design,
                dark,
                backdrop: [hex(0x0A1030), hex(0x241A4E), hex(0x0B3A3F)],
                sidebar: alpha(hex(0x0A1030), 0.35),
                surface: alpha(hex(0x1A2246), 0.55),
                raised: alpha(hex(0x2D3768), 0.70),
                popup: hex(0x1A2246),
                outline: alpha(white, 0.14),
                text: hex(0xF3F5FF),
                muted: hex(0xB4BBD6),
                accent: hex(0x3E5BD8),
                on_accent: white,
                link: hex(0x6BD8E8),
                heart: hex(0x6BD8E8),
                live: hex(0x2DD4BF),
                on_live: hex(0x04121A),
                bar: alpha(hex(0x1A2246), 0.72),
                bar_text: hex(0xF3F5FF),
                bar_muted: hex(0xB4BBD6),
                bar_link: hex(0x6BD8E8),
                play: [hex(0x127AA8), hex(0x3F35CC)],
                on_play: white,
                neon_b: hex(0x6B45D8),
            },
            (Design::Modern, false) => Self {
                design,
                dark,
                backdrop: [hex(0xC6D7F7), hex(0xE8E4F8), hex(0xCDEFF6)],
                sidebar: alpha(white, 0.35),
                surface: alpha(white, 0.62),
                raised: alpha(white, 0.88),
                popup: white,
                outline: alpha(hex(0x4B3FC8), 0.16),
                text: hex(0x0B1233),
                muted: hex(0x434D70),
                accent: hex(0x4B3FC8),
                on_accent: white,
                link: hex(0x4B3FC8),
                heart: hex(0x4B3FC8),
                live: hex(0x0F766E),
                on_live: white,
                bar: alpha(white, 0.78),
                bar_text: hex(0x0B1233),
                bar_muted: hex(0x434D70),
                bar_link: hex(0x4B3FC8),
                play: [hex(0x2D5FAA), hex(0x464DBC)],
                on_play: white,
                neon_b: hex(0x5B2BC0),
            },
            (Design::Cyber, true) => Self {
                design,
                dark,
                backdrop: [hex(0x08080F); 3],
                sidebar: hex(0x0B0B16),
                surface: hex(0x101020),
                raised: hex(0x1A1A33),
                popup: hex(0x101020),
                outline: hex(0x15606F),
                text: hex(0xF4F6FF),
                muted: hex(0x9AA0B5),
                accent: hex(0xE8FF00),
                on_accent: hex(0x08080F),
                link: hex(0x22D3EE),
                heart: hex(0xFF3DA6),
                live: hex(0xFF3DA6),
                on_live: hex(0x08080F),
                bar: hex(0x101020),
                bar_text: hex(0xF4F6FF),
                bar_muted: hex(0x9AA0B5),
                bar_link: hex(0xFF5DB5),
                play: [hex(0xE8FF00); 2],
                on_play: hex(0x08080F),
                neon_b: hex(0xFF3DA6),
            },
            (Design::Cyber, false) => Self {
                design,
                dark,
                backdrop: [hex(0xEFEDF5); 3],
                sidebar: hex(0xE6E3EF),
                surface: white,
                raised: hex(0xE0DCEC),
                popup: white,
                outline: hex(0x0B0B12),
                text: hex(0x0B0B12),
                muted: hex(0x555565),
                accent: hex(0xF2E600),
                on_accent: hex(0x0B0B12),
                link: hex(0x0B6577),
                heart: hex(0xC2185B),
                live: hex(0xC2185B),
                on_live: white,
                bar: white,
                bar_text: hex(0x0B0B12),
                bar_muted: hex(0x555565),
                bar_link: hex(0xB8144F),
                play: [hex(0xF2E600); 2],
                on_play: hex(0x0B0B12),
                neon_b: hex(0xC2185B),
            },
            (Design::Abstract, true) => Self {
                design,
                dark,
                backdrop: [hex(0x121212); 3],
                sidebar: hex(0x1A1A19),
                surface: hex(0x232322),
                raised: hex(0x31312F),
                popup: hex(0x232322),
                outline: hex(0x3D3C39),
                text: CREAM,
                muted: hex(0xB0AB9F),
                accent: YELLOW,
                on_accent: hex(0x141414),
                link: YELLOW,
                heart: CORAL,
                live: CORAL,
                on_live: hex(0x141414),
                bar: BLUE,
                bar_text: CREAM,
                bar_muted: hex(0xE4E3EE),
                bar_link: CREAM,
                play: [CREAM; 2],
                on_play: INK,
                neon_b: CORAL,
            },
            (Design::Abstract, false) => Self {
                design,
                dark,
                backdrop: [CREAM; 3],
                sidebar: hex(0xE6E0D2),
                surface: hex(0xE9E3D6),
                raised: hex(0xDAD3C2),
                popup: hex(0xFAF7F0),
                outline: hex(0xC4BCA9),
                text: hex(0x1C1B18),
                muted: hex(0x57534A),
                accent: YELLOW,
                on_accent: hex(0x141414),
                link: hex(0x2340D8),
                heart: hex(0xCF3F20),
                live: CORAL,
                on_live: hex(0x141414),
                bar: BLUE,
                bar_text: CREAM,
                bar_muted: hex(0xE4E3EE),
                bar_link: CREAM,
                play: [INK; 2],
                on_play: CREAM,
                neon_b: CORAL,
            },
        }
    }

    pub fn is(&self, design: Design) -> bool {
        self.design == design
    }

    /// Cyberpunk is sharp, every other design keeps the given radius.
    pub fn radius(&self, base: u8) -> u8 {
        if self.is(Design::Cyber) {
            0
        } else {
            base
        }
    }

    /// Labels, chips and kickers: monospace in Cyberpunk.
    pub fn label(&self, size: f32) -> FontId {
        if self.is(Design::Cyber) {
            FontId::new(size - 1.0, FontFamily::Name("mono-bold".into()))
        } else {
            semibold(size)
        }
    }

    /// Secondary text.
    pub fn small(&self, size: f32) -> FontId {
        if self.is(Design::Cyber) {
            FontId::monospace(size - 1.0)
        } else {
            FontId::proportional(size)
        }
    }

    /// Cyberpunk sets its labels in capitals.
    pub fn caps(&self, text: &str) -> String {
        if self.is(Design::Cyber) {
            upper(text)
        } else {
            text.to_owned()
        }
    }

    pub fn tile(&self, seed: &str) -> [Color32; 2] {
        TILES[hash(seed) as usize % TILES.len()].map(hex)
    }

    pub fn neon(&self, seed: &str) -> Color32 {
        let list = if self.dark { &NEON_DARK } else { &NEON_LIGHT };
        hex(list[hash(seed) as usize % list.len()])
    }

    /// Everything egui draws by itself: tooltips, scroll bars, text cursor and selection.
    pub fn apply(&self, ctx: &egui::Context, animate: bool) {
        let mut style = egui::Style {
            visuals: if self.dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            },
            animation_time: if animate { 0.12 } else { 0.0 },
            ..Default::default()
        };
        let radius = self.radius(10);
        let v = &mut style.visuals;
        v.override_text_color = Some(self.text);
        v.window_fill = self.popup;
        v.panel_fill = self.backdrop[0];
        v.window_stroke = stroke(1.0, self.outline);
        v.window_corner_radius = radius.into();
        v.menu_corner_radius = radius.into();
        v.extreme_bg_color = Color32::TRANSPARENT;
        v.text_cursor.stroke = stroke(2.0, self.link);
        v.selection.bg_fill = self.link.gamma_multiply(0.35);
        v.selection.stroke = stroke(1.0, self.text);
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
        ] {
            w.bg_fill = self.muted;
            w.corner_radius = self.radius(4).into();
        }
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        ctx.set_style(style);
    }
}

/// `Stroke::new` with the width fixed to f32, which literals otherwise only fall back to.
pub fn stroke(width: f32, color: Color32) -> Stroke {
    Stroke { width, color }
}

/// Capitals; Greek drops its accents there.
pub fn upper(text: &str) -> String {
    text.chars()
        .flat_map(char::to_uppercase)
        .map(|c| match c {
            'Ά' => 'Α',
            'Έ' => 'Ε',
            'Ή' => 'Η',
            'Ί' => 'Ι',
            'Ό' => 'Ο',
            'Ύ' => 'Υ',
            'Ώ' => 'Ω',
            _ => c,
        })
        .collect()
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn serif(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("serif".into()))
}

/// Same hash as the Flutter app, so a station keeps its colour on both.
pub fn hash(value: &str) -> u32 {
    value.encode_utf16().fold(0u32, |h, unit| {
        h.wrapping_mul(31).wrapping_add(unit.into()) & 0x7fff_ffff
    })
}

/// Segoe UI, Consolas and Georgia from Windows, with egui's own fonts behind them.
pub fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let dir = std::env::var_os("SystemRoot")
        .map_or_else(|| "C:\\Windows".into(), std::path::PathBuf::from)
        .join("Fonts");
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (family, file) in [
        (FontFamily::Proportional, "segoeui.ttf"),
        (FontFamily::Name("semibold".into()), "seguisb.ttf"),
        (FontFamily::Name("bold".into()), "segoeuib.ttf"),
        (FontFamily::Name("serif".into()), "georgiab.ttf"),
        (FontFamily::Monospace, "consola.ttf"),
        (FontFamily::Name("mono-bold".into()), "consolab.ttf"),
    ] {
        let list = fonts
            .families
            .entry(family)
            .or_insert_with(|| fallback.clone());
        if let Ok(bytes) = std::fs::read(dir.join(file)) {
            let mut data = FontData::from_owned(bytes);
            if file.starts_with("consola") {
                // Consolas sits high in its line next to icons and Segoe UI.
                data.tweak.y_offset_factor = 0.16;
            }
            fonts.font_data.insert(file.into(), Arc::new(data));
            list.insert(0, file.into());
        }
    }
    fonts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color32) -> f32 {
        let f = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }
    fn contrast(a: Color32, b: Color32) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    /// `over` is premultiplied, as Color32 always is.
    fn blend(under: Color32, over: Color32) -> Color32 {
        under.blend(over)
    }

    #[test]
    fn every_text_pair_is_readable_in_all_palettes() {
        let mut bad = vec![];
        for design in DESIGNS {
            for dark in [true, false] {
                let t = Theme::new(design, dark);
                let mut check = |what: &str, fg: Color32, bg: Color32, min: f32| {
                    let c = contrast(fg, bg);
                    if c < min {
                        bad.push(format!("{design:?} dark={dark} {what}: {c:.2} < {min}"));
                    }
                };
                for page in t.backdrop {
                    for (name, layer) in [
                        ("page", Color32::TRANSPARENT),
                        ("sidebar", t.sidebar),
                        ("surface", t.surface),
                        ("raised", t.raised),
                        ("popup", t.popup),
                    ] {
                        let bg = blend(page, layer);
                        check(&format!("text on {name}"), t.text, bg, 4.5);
                        check(&format!("muted on {name}"), t.muted, bg, 4.5);
                        check(&format!("link on {name}"), t.link, bg, 4.5);
                        check(&format!("heart on {name}"), t.heart, bg, 3.0);
                    }
                    let bar = blend(page, t.bar);
                    check("bar text", t.bar_text, bar, 4.5);
                    check("bar muted", t.bar_muted, bar, 4.5);
                    check("bar link", t.bar_link, bar, 4.5);
                }
                check("on accent", t.on_accent, t.accent, 4.5);
                check("on live", t.on_live, t.live, 4.5);
                check("on play", t.on_play, t.play[0], 4.5);
                check("on play end", t.on_play, t.play[1], 4.5);
            }
        }
        for tile in TILES.iter().flatten() {
            let c = contrast(Color32::WHITE, hex(*tile));
            if c < 4.5 {
                bad.push(format!("tile {tile:06x}: {c:.2}"));
            }
        }
        for (list, dark) in [(NEON_DARK, true), (NEON_LIGHT, false)] {
            for c in list {
                let ratio = contrast(hex(c), Theme::new(Design::Cyber, dark).surface);
                if ratio < 4.5 {
                    bad.push(format!("neon {c:06x}: {ratio:.2}"));
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    #[test]
    fn fonts_cover_every_language() {
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts());
        let _ = ctx.run(Default::default(), |_| {});
        ctx.fonts_mut(|f| {
            for font in [
                FontId::proportional(14.0),
                semibold(14.0),
                bold(14.0),
                serif(14.0),
                FontId::monospace(14.0),
                FontId::new(14.0, FontFamily::Name("mono-bold".into())),
            ] {
                // Georgia only draws monograms.
                let arrows = if font.family == serif(1.0).family {
                    ""
                } else {
                    "…←→↑↓·−"
                };
                for c in "čćđšžëçќѓѕљњџйщъюяάώςΏ".chars().chain(arrows.chars())
                {
                    assert!(f.has_glyph(&font, c), "{c} missing in {font:?}");
                }
            }
        });
    }
}

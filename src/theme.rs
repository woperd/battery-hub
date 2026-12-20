//! Visual theme: two design systems sharing one engine — the iOS 27 "Liquid Glass" look (default:
//! floating translucent capsules, concentric corners, soft depth) and the classic "Aurora Glass"
//! look. Dark/light, accent colours, background scenes (Liquid, Nebula, Aurora, Sunset, Ocean,
//! Minimal, Mono), optional glass panels and animated backgrounds.
//! Everything colour- or typography-related lives here, so the look can be restyled in one file.
#![allow(dead_code)]

use crate::model::{Accent, AnimSpeed, Background, Settings, ThemePref, UiStyle};
use eframe::egui::{
    self, pos2, vec2, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2, Rect, Stroke,
    TextStyle, Theme, ThemePreference, Vec2, Visuals,
};
use std::sync::Arc;

fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Linear blend of two colours.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// Same colour with its alpha scaled by `factor` (0..=1).
pub fn fade(c: Color32, factor: f32) -> Color32 {
    let a = ((c.a() as f32) * factor.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Lighter variant for light theme backgrounds.
fn lighten(c: Color32, dark: bool, k: f32) -> Color32 {
    if dark {
        c
    } else {
        mix(c, rgb(246, 248, 255), k)
    }
}

#[derive(Clone, Debug)]
pub struct Palette {
    pub dark: bool,
    pub glass: bool,
    pub style: UiStyle,
    /// True for the iOS 27 Liquid Glass style (glassy sheen, shadows, capsule geometry).
    pub is_ios: bool,
    pub accent_kind: Accent,
    pub bg_kind: Background,
    /// Concentric corner radii of the active style (outer panels → cards → nested wells).
    pub radius_panel: u8,
    pub radius_card: u8,
    pub radius_nested: u8,
    pub bg_base: Color32,
    pub glow_blue: Color32,
    pub glow_indigo: Color32,
    pub glow_purple: Color32,
    pub panel_fill: Color32,
    pub panel_stroke: Color32,
    pub panel_hi_fill: Color32,
    pub nested_fill: Color32,
    pub nested_stroke: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_blue: Color32,
    pub accent_soft: Color32,
    pub accent_soft_hover: Color32,
    /// Gradient stops of filled primary buttons and the app tile.
    pub primary_a: Color32,
    pub primary_b: Color32,
    pub on_primary: Color32,
    pub btn_fill: Color32,
    pub btn_hover: Color32,
    pub btn_stroke: Color32,
    pub good: Color32,
    pub warn: Color32,
    pub bad: Color32,
    pub charging: Color32,
    pub ring_track: Color32,
    pub spark: Color32,
    pub dot: Color32,
    pub popup_bg: Color32,
    pub hover_overlay: Color32,
}

/// Primary, secondary and charging colours of an accent choice.
fn accent_colors(a: Accent, dark: bool) -> (Color32, Color32, Color32) {
    match (a, dark) {
        (Accent::Aurora, true) => (rgb(198, 182, 255), rgb(122, 166, 255), rgb(142, 198, 255)),
        (Accent::Aurora, false) => (rgb(92, 78, 214), rgb(48, 106, 226), rgb(42, 114, 218)),
        (Accent::Ocean, true) => (rgb(148, 226, 255), rgb(76, 168, 255), rgb(120, 214, 255)),
        (Accent::Ocean, false) => (rgb(16, 112, 192), rgb(24, 124, 224), rgb(10, 128, 200)),
        (Accent::Emerald, true) => (rgb(154, 242, 208), rgb(70, 214, 166), rgb(120, 232, 190)),
        (Accent::Emerald, false) => (rgb(10, 128, 96), rgb(16, 152, 112), rgb(12, 140, 104)),
        (Accent::Sunset, true) => (rgb(255, 196, 158), rgb(255, 132, 112), rgb(255, 176, 118)),
        (Accent::Sunset, false) => (rgb(204, 84, 42), rgb(232, 104, 60), rgb(214, 92, 40)),
        (Accent::Rose, true) => (rgb(255, 184, 226), rgb(255, 116, 186), rgb(255, 150, 206)),
        (Accent::Rose, false) => (rgb(198, 50, 128), rgb(228, 66, 142), rgb(206, 52, 132)),
        (Accent::Mono, true) => (rgb(228, 232, 246), rgb(170, 180, 206), rgb(200, 210, 228)),
        (Accent::Mono, false) => (rgb(58, 64, 86), rgb(84, 92, 120), rgb(72, 80, 108)),
        (Accent::White, true) => (rgb(250, 250, 253), rgb(214, 218, 230), rgb(240, 242, 248)),
        (Accent::White, false) => (rgb(38, 40, 46), rgb(92, 96, 108), rgb(48, 52, 62)),
        (Accent::Black, true) => (rgb(232, 234, 244), rgb(170, 174, 190), rgb(220, 224, 236)),
        (Accent::Black, false) => (rgb(14, 14, 18), rgb(52, 52, 60), rgb(24, 24, 28)),
    }
}

/// iOS 27 system-style colours of an accent choice: (primary, secondary, charging).
fn ios_accent_colors(a: Accent, dark: bool) -> (Color32, Color32, Color32) {
    match (a, dark) {
        (Accent::Aurora, true) => (rgb(122, 162, 255), rgb(167, 139, 250), rgb(100, 210, 255)),
        (Accent::Aurora, false) => (rgb(0, 102, 214), rgb(88, 86, 214), rgb(0, 145, 210)),
        (Accent::Ocean, true) => (rgb(100, 210, 255), rgb(10, 132, 255), rgb(90, 200, 250)),
        (Accent::Ocean, false) => (rgb(0, 112, 192), rgb(38, 150, 220), rgb(0, 130, 200)),
        (Accent::Emerald, true) => (rgb(92, 224, 168), rgb(48, 209, 88), rgb(48, 209, 88)),
        (Accent::Emerald, false) => (rgb(10, 132, 92), rgb(30, 170, 100), rgb(12, 140, 104)),
        (Accent::Sunset, true) => (rgb(255, 176, 110), rgb(255, 138, 76), rgb(255, 190, 120)),
        (Accent::Sunset, false) => (rgb(214, 92, 28), rgb(236, 124, 40), rgb(214, 92, 40)),
        (Accent::Rose, true) => (rgb(255, 150, 200), rgb(255, 100, 160), rgb(255, 160, 210)),
        (Accent::Rose, false) => (rgb(206, 52, 120), rgb(230, 70, 140), rgb(206, 52, 132)),
        (Accent::Mono, true) => (rgb(228, 232, 246), rgb(180, 188, 208), rgb(200, 210, 228)),
        (Accent::Mono, false) => (rgb(58, 64, 86), rgb(84, 92, 120), rgb(72, 80, 108)),
        (Accent::White, true) => (rgb(250, 250, 253), rgb(214, 218, 230), rgb(240, 242, 248)),
        (Accent::White, false) => (rgb(38, 40, 46), rgb(92, 96, 108), rgb(48, 52, 62)),
        (Accent::Black, true) => (rgb(232, 234, 244), rgb(170, 174, 190), rgb(220, 224, 236)),
        (Accent::Black, false) => (rgb(14, 14, 18), rgb(52, 52, 60), rgb(24, 24, 28)),
    }
}

/// Gradient stops and text colour of filled primary buttons in the iOS 27 style.
fn ios_primary_colors(accent: Accent, dark: bool) -> (Color32, Color32, Color32) {
    match (accent, dark) {
        (Accent::Aurora, true) => (rgb(78, 150, 255), rgb(14, 104, 236), rgb(255, 255, 255)),
        (Accent::Aurora, false) => (rgb(64, 150, 255), rgb(10, 108, 240), rgb(255, 255, 255)),
        (Accent::Ocean, true) => (rgb(70, 185, 245), rgb(10, 118, 226), rgb(255, 255, 255)),
        (Accent::Ocean, false) => (rgb(58, 176, 240), rgb(0, 118, 214), rgb(255, 255, 255)),
        (Accent::Emerald, true) => (rgb(58, 202, 136), rgb(10, 148, 98), rgb(255, 255, 255)),
        (Accent::Emerald, false) => (rgb(48, 192, 124), rgb(8, 138, 92), rgb(255, 255, 255)),
        (Accent::Sunset, true) => (rgb(255, 158, 90), rgb(228, 92, 42), rgb(255, 255, 255)),
        (Accent::Sunset, false) => (rgb(250, 144, 72), rgb(218, 86, 34), rgb(255, 255, 255)),
        (Accent::Rose, true) => (rgb(255, 118, 174), rgb(218, 52, 118), rgb(255, 255, 255)),
        (Accent::Rose, false) => (rgb(250, 100, 160), rgb(210, 48, 112), rgb(255, 255, 255)),
        (Accent::Mono, true) => (rgb(112, 114, 126), rgb(58, 60, 70), rgb(255, 255, 255)),
        (Accent::Mono, false) => (rgb(96, 98, 110), rgb(46, 48, 56), rgb(255, 255, 255)),
        (Accent::White, true) => (rgb(255, 255, 255), rgb(212, 216, 228), rgb(12, 13, 18)),
        (Accent::White, false) => (rgb(255, 255, 255), rgb(224, 226, 234), rgb(24, 24, 30)),
        (Accent::Black, true) => (rgb(54, 55, 64), rgb(16, 17, 22), rgb(244, 246, 252)),
        (Accent::Black, false) => (rgb(44, 44, 52), rgb(10, 10, 14), rgb(250, 250, 252)),
    }
}

/// Gradient stops and text colour of filled primary buttons (and the app tile).
fn primary_colors(accent: Accent, dark: bool, ac: Color32, acb: Color32) -> (Color32, Color32, Color32) {
    let white = rgb(255, 255, 255);
    match accent {
        Accent::White => {
            if dark {
                (rgb(255, 255, 255), rgb(212, 216, 228), rgb(12, 13, 18))
            } else {
                (rgb(255, 255, 255), rgb(224, 226, 234), rgb(24, 24, 30))
            }
        }
        Accent::Black => {
            if dark {
                (rgb(54, 55, 64), rgb(14, 14, 18), rgb(244, 246, 252))
            } else {
                (rgb(34, 34, 40), rgb(8, 8, 12), rgb(250, 250, 252))
            }
        }
        _ => {
            if dark {
                (mix(acb, white, 0.08), mix(ac, acb, 0.25), rgb(11, 13, 28))
            } else {
                (acb, ac, white)
            }
        }
    }
}

/// Vivid gradient stops and bolt colour for the app tile / application icon, one per accent.
pub fn vivid_colors(accent: Accent) -> (Color32, Color32, Color32) {
    match accent {
        Accent::Aurora => (rgb(150, 120, 255), rgb(70, 130, 255), rgb(250, 250, 255)),
        Accent::Ocean => (rgb(90, 200, 255), rgb(40, 120, 240), rgb(250, 250, 255)),
        Accent::Emerald => (rgb(80, 225, 180), rgb(25, 160, 125), rgb(250, 250, 255)),
        Accent::Sunset => (rgb(255, 170, 110), rgb(240, 95, 120), rgb(250, 250, 255)),
        Accent::Rose => (rgb(255, 130, 200), rgb(225, 70, 150), rgb(250, 250, 255)),
        Accent::Mono => (rgb(180, 188, 205), rgb(100, 110, 135), rgb(250, 250, 255)),
        Accent::White => (rgb(255, 255, 255), rgb(214, 218, 228), rgb(18, 20, 28)),
        Accent::Black => (rgb(70, 72, 84), rgb(14, 14, 18), rgb(250, 250, 252)),
    }
}

/// Two-tone swatch colours of an accent choice (for the Settings picker).
pub fn accent_pair(a: Accent, dark: bool) -> (Color32, Color32) {
    let (ac, acb, _) = accent_colors(a, dark);
    (ac, acb)
}

/// Colours of a background scene.
pub struct SceneColors {
    pub base: Color32,
    pub top: Color32,
    pub bottom: Color32,
    pub glows: [Color32; 3],
    pub ribbons: [Color32; 3],
    pub waves: [Color32; 3],
}

pub fn scene_colors(style: UiStyle, scene: Background, dark: bool, accent: Accent) -> SceneColors {
    let (ac, acb, _) = if style == UiStyle::Ios27 { ios_accent_colors(accent, dark) } else { accent_colors(accent, dark) };
    let white = rgb(255, 255, 255);
    let black = rgb(0, 0, 0);
    // Black-and-white accents make every scene fully neutral (no navy/blue tint left in the base).
    let neutral = matches!(accent, Accent::Mono | Accent::White | Accent::Black);
    // The background is tinted by the active accent, so changing the accent colour re-colours the
    // whole look (panels, rings, tray icons, background glows/waves/ribbons) at once.
    let lighten = |c: Color32, k: f32| if dark { c } else { mix(c, white, k) };
    let tri = [acb, mix(ac, acb, 0.5), ac];
    match scene {
        Background::Liquid => {
            // iOS 27 wallpaper: deep colour field with large soft blobs in the accent colours and
            // a warm complementary cloud (in light mode — pastel clouds on a milky base).
            if dark {
                let base = if neutral { rgb(6, 6, 8) } else { rgb(5, 6, 13) };
                let bottom = if neutral { rgb(14, 14, 18) } else { rgb(10, 11, 24) };
                let glows = if neutral {
                    [rgb(150, 154, 170), rgb(96, 100, 118), rgb(70, 72, 86)]
                } else {
                    [
                        mix(acb, rgb(88, 101, 242), 0.35),
                        ac,
                        mix(acb, rgb(255, 110, 180), 0.38),
                    ]
                };
                SceneColors { base, top: base, bottom, glows, ribbons: glows, waves: glows }
            } else {
                let top = if neutral { rgb(248, 248, 250) } else { rgb(246, 247, 253) };
                let bottom = if neutral { rgb(232, 233, 238) } else { rgb(235, 239, 250) };
                let glows = if neutral {
                    [rgb(196, 198, 206), rgb(166, 169, 180), rgb(214, 216, 224)]
                } else {
                    [
                        mix(acb, white, 0.42),
                        mix(ac, white, 0.46),
                        mix(mix(acb, rgb(255, 120, 185), 0.38), white, 0.40),
                    ]
                };
                SceneColors { base: top, top, bottom, glows, ribbons: glows, waves: glows }
            }
        }
        Background::Nebula => {
            let base = if neutral {
                if dark { rgb(8, 8, 10) } else { rgb(246, 246, 248) }
            } else {
                lighten(mix(if dark { rgb(10, 12, 28) } else { rgb(236, 240, 251) }, acb, if dark { 0.12 } else { 0.07 }), 0.0)
            };
            SceneColors { base, top: base, bottom: base, glows: tri, ribbons: tri, waves: tri }
        }
        Background::Aurora => {
            let top = if neutral {
                if dark { rgb(6, 6, 8) } else { rgb(248, 248, 250) }
            } else {
                lighten(mix(if dark { rgb(6, 9, 18) } else { rgb(240, 245, 250) }, acb, if dark { 0.10 } else { 0.06 }), 0.0)
            };
            let bottom = if neutral {
                if dark { rgb(12, 12, 16) } else { rgb(242, 242, 246) }
            } else {
                lighten(mix(if dark { rgb(10, 15, 24) } else { rgb(238, 240, 250) }, acb, if dark { 0.20 } else { 0.12 }), 0.0)
            };
            let ribbons = [acb, ac, mix(ac, white, if dark { 0.35 } else { 0.15 })];
            SceneColors { base: top, top, bottom, glows: ribbons, ribbons, waves: ribbons }
        }
        Background::Sunset => {
            let top = if neutral {
                if dark { rgb(10, 10, 12) } else { rgb(250, 250, 252) }
            } else {
                lighten(mix(if dark { rgb(14, 10, 24) } else { rgb(252, 244, 248) }, ac, if dark { 0.14 } else { 0.10 }), 0.0)
            };
            let bottom = if neutral {
                if dark { mix(rgb(22, 22, 26), ac, 0.25) } else { mix(rgb(232, 232, 238), ac, 0.12) }
            } else {
                lighten(mix(if dark { rgb(44, 22, 36) } else { rgb(252, 236, 228) }, ac, if dark { 0.40 } else { 0.28 }), 0.0)
            };
            let glows = [ac, mix(acb, ac, 0.35), mix(ac, white, if dark { 0.30 } else { 0.2 })];
            SceneColors { base: top, top, bottom, glows, ribbons: glows, waves: glows }
        }
        Background::Ocean => {
            let top = if neutral {
                if dark { rgb(6, 6, 8) } else { rgb(248, 248, 250) }
            } else {
                lighten(mix(if dark { rgb(5, 12, 26) } else { rgb(232, 244, 252) }, acb, if dark { 0.14 } else { 0.08 }), 0.0)
            };
            let bottom = if neutral {
                if dark { mix(rgb(14, 14, 18), acb, 0.18) } else { rgb(234, 234, 240) }
            } else {
                lighten(mix(if dark { rgb(8, 24, 42) } else { rgb(214, 232, 250) }, acb, if dark { 0.26 } else { 0.16 }), 0.0)
            };
            let glows = [acb, mix(acb, ac, 0.5), ac];
            let waves = if neutral {
                if dark {
                    [rgb(30, 30, 34), rgb(58, 58, 64), rgb(110, 110, 118)]
                } else {
                    [rgb(226, 226, 232), rgb(206, 206, 214), rgb(176, 176, 186)]
                }
            } else if dark {
                [mix(rgb(14, 32, 60), acb, 0.45), mix(rgb(18, 46, 84), acb, 0.62), mix(acb, ac, 0.35)]
            } else {
                [mix(rgb(214, 228, 246), acb, 0.30), mix(rgb(192, 214, 244), acb, 0.42), mix(acb, ac, 0.22)]
            };
            SceneColors { base: top, top, bottom, glows, ribbons: glows, waves }
        }
        Background::Minimal => {
            let top = if neutral {
                if dark { rgb(10, 10, 12) } else { rgb(248, 248, 250) }
            } else {
                mix(mix(if dark { rgb(13, 15, 25) } else { rgb(244, 246, 252) }, acb, if dark { 0.06 } else { 0.04 }), black, 0.0)
            };
            let bottom = if neutral {
                if dark { rgb(18, 18, 22) } else { rgb(238, 238, 242) }
            } else {
                mix(if dark { rgb(20, 23, 38) } else { rgb(234, 238, 250) }, acb, if dark { 0.08 } else { 0.05 })
            };
            let glows = if dark {
                [mix(acb, rgb(40, 46, 70), 0.35), mix(ac, rgb(40, 46, 70), 0.35), mix(acb, ac, 0.5)]
            } else {
                [mix(acb, white, 0.35), mix(ac, white, 0.35), mix(acb, ac, 0.5)]
            };
            SceneColors { base: top, top, bottom, glows, ribbons: glows, waves: glows }
        }
        Background::Mono => {
            // Neutral black/white base with glows tinted by the accent: with a black-and-white accent
            // it is fully monochrome, with a coloured accent it picks up that colour (synced look).
            let top = if dark { rgb(4, 4, 6) } else { rgb(248, 248, 250) };
            let bottom = if dark { rgb(16, 16, 20) } else { rgb(226, 228, 234) };
            let glows = if dark {
                [mix(acb, rgb(70, 74, 90), 0.45), mix(ac, rgb(70, 74, 90), 0.45), mix(acb, ac, 0.5)]
            } else {
                [mix(acb, white, 0.45), mix(ac, white, 0.45), mix(acb, ac, 0.5)]
            };
            SceneColors { base: top, top, bottom, glows, ribbons: glows, waves: glows }
        }
    }
}

/// Default palette (iOS 27 style, Aurora accent, Liquid background, glass on).
pub fn palette(dark: bool) -> Palette {
    palette_for(UiStyle::Ios27, dark, Accent::Aurora, Background::Liquid, true)
}

pub fn palette_for(style: UiStyle, dark: bool, accent: Accent, bg: Background, glass: bool) -> Palette {
    if style == UiStyle::Ios27 {
        return ios_palette(dark, accent, bg, glass);
    }
    aurora_palette(dark, accent, bg, glass)
}

/// iOS 27 "Liquid Glass" palette: smoked/milky translucent glass with bright specular rims,
/// saturated iOS system accents, soft status colours and generous concentric corner radii.
fn ios_palette(dark: bool, accent: Accent, bg: Background, glass: bool) -> Palette {
    let (ac, acb, charging) = ios_accent_colors(accent, dark);
    let (primary_a, primary_b, on_primary) = ios_primary_colors(accent, dark);
    let sc = scene_colors(UiStyle::Ios27, bg, dark, accent);
    let white = rgb(255, 255, 255);
    let achromatic = matches!(accent, Accent::Mono | Accent::White | Accent::Black);
    let (good, warn, bad) = if achromatic {
        if dark {
            (rgb(198, 202, 212), rgb(234, 236, 242), white)
        } else {
            (rgb(84, 88, 100), rgb(52, 54, 62), rgb(12, 12, 16))
        }
    } else if dark {
        (rgb(48, 209, 88), rgb(255, 214, 10), rgb(255, 69, 58))
    } else {
        (rgb(48, 199, 89), rgb(255, 159, 10), rgb(255, 59, 48))
    };
    if dark {
        let text = rgb(245, 245, 247);
        let text_secondary = if achromatic { rgb(184, 188, 200) } else { rgb(166, 168, 186) };
        let text_muted = if achromatic { rgb(130, 134, 148) } else { rgb(122, 124, 144) };
        let (panel_fill, panel_stroke, panel_hi_fill, nested_fill, nested_stroke, btn_fill, btn_hover, btn_stroke, popup_bg) = if glass {
            (
                rgba(255, 255, 255, 22),
                rgba(255, 255, 255, 62),
                rgba(255, 255, 255, 30),
                rgba(8, 10, 18, 86),
                rgba(255, 255, 255, 34),
                rgba(255, 255, 255, 18),
                rgba(255, 255, 255, 36),
                rgba(255, 255, 255, 54),
                with_alpha(mix(rgb(18, 20, 30), acb, 0.12), 228),
            )
        } else {
            (
                rgb(22, 23, 28),
                rgb(66, 68, 78),
                rgb(30, 31, 38),
                rgb(14, 15, 19),
                rgb(54, 56, 64),
                rgb(34, 35, 42),
                rgb(48, 50, 60),
                rgb(80, 82, 94),
                rgb(22, 23, 28),
            )
        };
        Palette {
            dark: true,
            glass,
            style: UiStyle::Ios27,
            is_ios: true,
            accent_kind: accent,
            bg_kind: bg,
            radius_panel: 28,
            radius_card: 26,
            radius_nested: 18,
            bg_base: sc.base,
            glow_blue: sc.glows[0],
            glow_indigo: sc.glows[1],
            glow_purple: sc.glows[2],
            panel_fill,
            panel_stroke,
            panel_hi_fill,
            nested_fill,
            nested_stroke,
            text,
            text_secondary,
            text_muted,
            accent: ac,
            accent_blue: acb,
            accent_soft: with_alpha(ac, 46),
            accent_soft_hover: with_alpha(ac, 78),
            primary_a,
            primary_b,
            on_primary,
            btn_fill,
            btn_hover,
            btn_stroke,
            good,
            warn,
            bad,
            charging,
            ring_track: rgba(255, 255, 255, 44),
            spark: acb,
            dot: rgba(255, 255, 255, 96),
            popup_bg,
            hover_overlay: with_alpha(ac, 22),
        }
    } else {
        let text = rgb(28, 28, 30);
        let text_secondary = if achromatic { rgb(94, 96, 106) } else { rgb(98, 98, 108) };
        let text_muted = if achromatic { rgb(132, 134, 146) } else { rgb(140, 140, 150) };
        let (panel_fill, panel_stroke, panel_hi_fill, nested_fill, nested_stroke, btn_fill, btn_hover, btn_stroke, popup_bg) = if glass {
            (
                rgba(255, 255, 255, 150),
                rgba(255, 255, 255, 230),
                rgba(255, 255, 255, 190),
                rgba(255, 255, 255, 122),
                rgba(60, 60, 67, 28),
                rgba(255, 255, 255, 160),
                rgba(255, 255, 255, 232),
                rgba(60, 60, 67, 36),
                with_alpha(rgb(250, 250, 253), 238),
            )
        } else {
            (
                rgb(255, 255, 255),
                rgb(214, 215, 222),
                rgb(250, 250, 252),
                rgb(242, 242, 246),
                rgb(212, 213, 220),
                rgb(242, 242, 247),
                rgb(232, 232, 238),
                rgb(204, 205, 212),
                rgb(248, 248, 250),
            )
        };
        Palette {
            dark: false,
            glass,
            style: UiStyle::Ios27,
            is_ios: true,
            accent_kind: accent,
            bg_kind: bg,
            radius_panel: 28,
            radius_card: 26,
            radius_nested: 18,
            bg_base: sc.base,
            glow_blue: sc.glows[0],
            glow_indigo: sc.glows[1],
            glow_purple: sc.glows[2],
            panel_fill,
            panel_stroke,
            panel_hi_fill,
            nested_fill,
            nested_stroke,
            text,
            text_secondary,
            text_muted,
            accent: ac,
            accent_blue: acb,
            accent_soft: with_alpha(ac, 38),
            accent_soft_hover: with_alpha(ac, 64),
            primary_a,
            primary_b,
            on_primary,
            btn_fill,
            btn_hover,
            btn_stroke,
            good,
            warn,
            bad,
            charging,
            ring_track: rgba(60, 60, 67, 38),
            spark: acb,
            dot: rgba(60, 70, 120, 70),
            popup_bg,
            hover_overlay: with_alpha(ac, 20),
        }
    }
}

fn aurora_palette(dark: bool, accent: Accent, bg: Background, glass: bool) -> Palette {
    let (ac, acb, charging) = accent_colors(accent, dark);
    let (primary_a, primary_b, on_primary) = primary_colors(accent, dark, ac, acb);
    let sc = scene_colors(UiStyle::Aurora, bg, dark, accent);
    let white = rgb(255, 255, 255);
    // Black-and-white accents (Моно / Белый / Чёрный) keep the whole interface monochrome: neutral
    // surfaces, neutral text and neutral status colours (no green/amber/red leftovers).
    let achromatic = matches!(accent, Accent::Mono | Accent::White | Accent::Black);
    let (good, warn, bad) = if achromatic {
        if dark {
            (rgb(198, 202, 212), rgb(234, 236, 242), white)
        } else {
            (rgb(84, 88, 100), rgb(52, 54, 62), rgb(12, 12, 16))
        }
    } else if dark {
        (rgb(96, 228, 170), rgb(255, 200, 87), rgb(255, 107, 126))
    } else {
        (rgb(22, 162, 114), rgb(208, 136, 16), rgb(222, 66, 90))
    };

    if dark {
        let text = if achromatic { rgb(246, 246, 248) } else { rgb(244, 246, 255) };
        let text_secondary = if achromatic { rgb(186, 190, 200) } else { rgb(178, 190, 232) };
        let text_muted = if achromatic { rgb(134, 138, 150) } else { rgb(128, 140, 194) };
        let (panel_fill, panel_stroke, panel_hi_fill, nested_fill, nested_stroke, btn_fill, btn_hover, btn_stroke, popup_bg) = if achromatic {
            (
                if glass { with_alpha(white, 18) } else { rgb(18, 18, 20) },
                if glass { with_alpha(rgb(236, 237, 242), 60) } else { rgb(64, 64, 70) },
                if glass { with_alpha(white, 30) } else { rgb(27, 27, 30) },
                if glass { rgba(8, 8, 10, 140) } else { rgb(12, 12, 14) },
                if glass { with_alpha(rgb(230, 232, 238), 54) } else { rgb(48, 48, 54) },
                if glass { rgba(255, 255, 255, 12) } else { rgb(31, 31, 35) },
                if glass { rgba(255, 255, 255, 26) } else { rgb(45, 45, 51) },
                if glass { with_alpha(rgb(230, 232, 238), 84) } else { rgb(84, 84, 92) },
                rgb(22, 22, 25),
            )
        } else {
            (
                if glass { with_alpha(mix(acb, white, 0.35), 18) } else { mix(rgb(20, 23, 46), acb, 0.05) },
                if glass { with_alpha(mix(ac, white, 0.2), 58) } else { mix(rgb(54, 62, 108), acb, 0.14) },
                if glass { with_alpha(mix(acb, white, 0.45), 30) } else { mix(rgb(27, 31, 60), acb, 0.07) },
                if glass { rgba(8, 10, 28, 132) } else { mix(rgb(13, 16, 36), acb, 0.04) },
                if glass { with_alpha(mix(acb, white, 0.35), 52) } else { mix(rgb(46, 54, 96), acb, 0.10) },
                if glass { rgba(255, 255, 255, 12) } else { mix(rgb(31, 35, 66), acb, 0.05) },
                if glass { rgba(255, 255, 255, 26) } else { mix(rgb(44, 49, 88), acb, 0.10) },
                if glass { with_alpha(mix(acb, white, 0.35), 82) } else { mix(rgb(76, 86, 140), acb, 0.16) },
                if glass { rgb(22, 25, 58) } else { rgb(25, 28, 56) },
            )
        };
        Palette {
            dark: true,
            glass,
            style: UiStyle::Aurora,
            is_ios: false,
            accent_kind: accent,
            bg_kind: bg,
            radius_panel: 18,
            radius_card: 18,
            radius_nested: 14,
            bg_base: sc.base,
            glow_blue: sc.glows[0],
            glow_indigo: sc.glows[1],
            glow_purple: sc.glows[2],
            panel_fill,
            panel_stroke,
            panel_hi_fill,
            nested_fill,
            nested_stroke,
            text,
            text_secondary,
            text_muted,
            accent: ac,
            accent_blue: acb,
            accent_soft: with_alpha(ac, 58),
            accent_soft_hover: with_alpha(mix(ac, acb, 0.35), 96),
            primary_a,
            primary_b,
            on_primary,
            btn_fill,
            btn_hover,
            btn_stroke,
            good,
            warn,
            bad,
            charging,
            ring_track: with_alpha(mix(acb, white, 0.3), 46),
            spark: acb,
            dot: with_alpha(mix(ac, white, 0.55), 58),
            popup_bg,
            hover_overlay: with_alpha(ac, 18),
        }
    } else {
        let text = if achromatic { rgb(22, 22, 26) } else { rgb(26, 32, 72) };
        let text_secondary = if achromatic { rgb(84, 88, 98) } else { rgb(78, 92, 150) };
        let text_muted = if achromatic { rgb(122, 126, 138) } else { rgb(116, 128, 180) };
        let (panel_fill, panel_stroke, panel_hi_fill, nested_fill, nested_stroke, btn_fill, btn_hover, btn_stroke, popup_bg) = if achromatic {
            (
                if glass { rgba(255, 255, 255, 172) } else { rgb(250, 250, 252) },
                if glass { with_alpha(rgb(70, 72, 80), 62) } else { rgb(198, 198, 204) },
                if glass { rgba(255, 255, 255, 206) } else { white },
                if glass { rgba(255, 255, 255, 224) } else { rgb(242, 242, 245) },
                if glass { with_alpha(rgb(70, 72, 80), 56) } else { rgb(210, 210, 216) },
                if glass { rgba(255, 255, 255, 176) } else { rgb(238, 238, 242) },
                if glass { with_alpha(rgb(40, 40, 46), 22) } else { rgb(226, 226, 232) },
                if glass { with_alpha(rgb(60, 62, 70), 92) } else { rgb(190, 190, 198) },
                rgb(248, 248, 250),
            )
        } else {
            (
                if glass { rgba(255, 255, 255, 172) } else { mix(rgb(250, 251, 255), acb, 0.025) },
                if glass { with_alpha(mix(acb, rgb(40, 48, 90), 0.45), 62) } else { mix(rgb(196, 204, 228), acb, 0.10) },
                if glass { rgba(255, 255, 255, 206) } else { white },
                if glass { rgba(255, 255, 255, 224) } else { mix(rgb(240, 243, 252), acb, 0.03) },
                if glass { with_alpha(mix(acb, rgb(40, 48, 90), 0.45), 56) } else { mix(rgb(210, 216, 236), acb, 0.08) },
                if glass { rgba(255, 255, 255, 176) } else { mix(rgb(236, 240, 251), acb, 0.04) },
                if glass { with_alpha(acb, 24) } else { mix(rgb(226, 232, 248), acb, 0.10) },
                if glass { with_alpha(mix(acb, rgb(40, 48, 90), 0.4), 92) } else { mix(rgb(190, 200, 228), acb, 0.14) },
                rgb(247, 248, 255),
            )
        };
        Palette {
            dark: false,
            glass,
            style: UiStyle::Aurora,
            is_ios: false,
            accent_kind: accent,
            bg_kind: bg,
            radius_panel: 18,
            radius_card: 18,
            radius_nested: 14,
            bg_base: sc.base,
            glow_blue: sc.glows[0],
            glow_indigo: sc.glows[1],
            glow_purple: sc.glows[2],
            panel_fill,
            panel_stroke,
            panel_hi_fill,
            nested_fill,
            nested_stroke,
            text,
            text_secondary,
            text_muted,
            accent: ac,
            accent_blue: acb,
            accent_soft: with_alpha(ac, 42),
            accent_soft_hover: with_alpha(mix(ac, acb, 0.3), 74),
            primary_a,
            primary_b,
            on_primary,
            btn_fill,
            btn_hover,
            btn_stroke,
            good,
            warn,
            bad,
            charging,
            ring_track: with_alpha(mix(acb, rgb(40, 48, 90), 0.4), 52),
            spark: acb,
            dot: with_alpha(if achromatic { mix(acb, rgb(60, 60, 70), 0.4) } else { mix(acb, rgb(60, 70, 120), 0.35) }, 66),
            popup_bg,
            hover_overlay: with_alpha(ac, 16),
        }
    }
}

/// RGBA pixels of the application icon: the rounded accent-gradient tile with a lightning bolt, the
/// same mark as the header logo and the embedded exe icon. Used for the window/taskbar icon.
pub fn app_icon_rgba(accent: Accent, size: usize) -> Vec<u8> {
    let (c1, c2, bolt) = vivid_colors(accent);
    let s = size as f32;
    let mut out = vec![0u8; size * size * 4];
    // bolt outline in the same proportions as `widgets::draw_app_tile`
    let pts: [(f32, f32); 6] = [
        (0.18, -1.05),
        (-0.62, 0.14),
        (-0.08, 0.14),
        (-0.20, 1.05),
        (0.62, -0.14),
        (0.08, -0.14),
    ];
    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let cx = fx - s * 0.5;
            let cy = fy - s * 0.5;
            let half = s * 0.5 - 1.0;
            let r = half * 0.55;
            let qx = cx.abs() - (half - r);
            let qy = cy.abs() - (half - r);
            let dist = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
            let alpha = (0.5 - dist).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }
            let t = (fx / s * 0.45 + fy / s * 0.55).clamp(0.0, 1.0);
            let mut c = mix(c1, c2, t);
            let sheen = (1.0 - (((fx - s * 0.28).powi(2) + (fy - s * 0.20).powi(2)).sqrt()) / (s * 0.75)).clamp(0.0, 1.0) * 0.20;
            c = mix(c, rgb(255, 255, 255), sheen);
            let px = (fx - s * 0.5) / (s * 0.24);
            let py = (fy - s * 0.5) / (s * 0.24);
            if point_in_polygon(px, py, &pts) {
                c = bolt;
            }
            let i = (y * size + x) * 4;
            out[i] = c.r();
            out[i + 1] = c.g();
            out[i + 2] = c.b();
            out[i + 3] = (alpha * 255.0).round() as u8;
        }
    }
    out
}

fn point_in_polygon(x: f32, y: f32, pts: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let n = pts.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = pts[i];
        let (xj, yj) = pts[j];
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Effective dark/light state for a theme preference.
pub fn is_dark(ctx: &Context, pref: ThemePref) -> bool {
    match pref {
        ThemePref::Dark => true,
        ThemePref::Light => false,
        ThemePref::System => ctx.system_theme().unwrap_or(Theme::Dark) == Theme::Dark,
    }
}

pub fn family_bold() -> FontFamily {
    FontFamily::Name(Arc::from("bh-bold"))
}

pub fn font_bold(size: f32) -> FontId {
    FontId::new(size, family_bold())
}

/// Title text style name (semibold 27 px).
pub fn style_title() -> TextStyle {
    TextStyle::Name("bh-Title".into())
}

pub fn style_section() -> TextStyle {
    TextStyle::Name("bh-Section".into())
}

/// Install system fonts (Segoe UI with real bold weights) when available.
pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();

    let load = |file: &str| -> Option<Vec<u8>> {
        let path = std::path::Path::new("C:\\Windows\\Fonts").join(file);
        std::fs::read(path).ok()
    };

    // Built-in fonts (Ubuntu-Light, emoji icon fonts...) stay as fallbacks.
    let fallbacks: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();

    let add = |name: &str, file: &str, fonts: &mut FontDefinitions| -> bool {
        match load(file) {
            Some(bytes) => {
                fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
                true
            }
            None => false,
        }
    };

    let has_regular = add("bh-segoe", "segoeui.ttf", &mut fonts);
    let has_semibold = add("bh-segoe-semibold", "segoeuisl.ttf", &mut fonts);
    let has_bold = add("bh-segoe-bold", "segoeuib.ttf", &mut fonts);
    let has_symbol = add("bh-segoe-symbol", "seguisym.ttf", &mut fonts);
    let _ = add("bh-segoe-emoji", "seguiemj.ttf", &mut fonts);

    if has_regular || has_bold {
        let mut regular_list: Vec<String> = Vec::new();
        if has_regular {
            regular_list.push("bh-segoe".into());
        }
        if has_symbol {
            regular_list.push("bh-segoe-symbol".into());
        }
        regular_list.extend(fallbacks.clone());
        fonts.families.insert(FontFamily::Proportional, regular_list.clone());

        let mut bold_list: Vec<String> = Vec::new();
        if has_bold {
            bold_list.push("bh-segoe-bold".into());
        } else if has_semibold {
            bold_list.push("bh-segoe-semibold".into());
        } else if has_regular {
            bold_list.push("bh-segoe".into());
        }
        if has_semibold {
            bold_list.push("bh-segoe-semibold".into());
        }
        if has_symbol {
            bold_list.push("bh-segoe-symbol".into());
        }
        bold_list.extend(fallbacks.iter().cloned());
        fonts.families.insert(family_bold(), bold_list);
    }

    ctx.set_fonts(fonts);
}

/// Apply theme preference, palette and typography to the egui context.
pub fn apply(ctx: &Context, settings: &Settings) {
    let pref = match settings.theme {
        ThemePref::System => ThemePreference::System,
        ThemePref::Dark => ThemePreference::Dark,
        ThemePref::Light => ThemePreference::Light,
    };
    ctx.set_theme(pref);

    let dark = palette_for(settings.style, true, settings.accent, settings.background, settings.glass);
    let light = palette_for(settings.style, false, settings.accent, settings.background, settings.glass);
    ctx.set_visuals_of(Theme::Dark, visuals_from(&dark));
    ctx.set_visuals_of(Theme::Light, visuals_from(&light));

    let body = 15.0;
    let small = 12.5;
    ctx.all_styles_mut(|style| {
        style.text_styles.insert(TextStyle::Body, FontId::new(body, FontFamily::Proportional));
        style.text_styles.insert(TextStyle::Button, FontId::new(15.0, FontFamily::Proportional));
        style.text_styles.insert(TextStyle::Small, FontId::new(small, FontFamily::Proportional));
        style.text_styles.insert(TextStyle::Heading, FontId::new(21.0, FontFamily::Proportional));
        style.text_styles.insert(TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace));
        style.text_styles.insert(style_title(), font_bold(27.0));
        style.text_styles.insert(style_section(), font_bold(18.0));

        style.spacing.item_spacing = vec2(10.0, 10.0);
        style.spacing.button_padding = vec2(16.0, 9.0);
        style.spacing.interact_size = vec2(40.0, 34.0);
        style.spacing.combo_width = 150.0;
        style.spacing.menu_margin = egui::Margin::same(8);
        style.spacing.window_margin = egui::Margin::same(18);
        style.spacing.scroll = egui::style::ScrollStyle::solid();
    });
}

fn visuals_from(p: &Palette) -> Visuals {
    let mut v = if p.dark { Visuals::dark() } else { Visuals::light() };
    v.override_text_color = Some(p.text);
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = p.popup_bg;
    v.window_stroke = Stroke::new(1.0, p.panel_stroke);
    v.window_corner_radius = CornerRadius::same(p.radius_panel);
    v.window_shadow = egui::epaint::Shadow {
        offset: [0, if p.is_ios { 18 } else { 10 }],
        blur: if p.is_ios { 54 } else { 36 },
        spread: 0,
        color: if p.is_ios {
            Color32::from_black_alpha(if p.dark { 130 } else { 58 })
        } else {
            Color32::from_black_alpha(if p.dark { 120 } else { 40 })
        },
    };
    v.popup_shadow = egui::epaint::Shadow { offset: [0, 8], blur: 26, spread: 0, color: Color32::from_black_alpha(if p.dark { 120 } else { 40 }) };
    v.menu_corner_radius = CornerRadius::same(if p.is_ios { 16 } else { 14 });
    v.extreme_bg_color = p.nested_fill;
    v.faint_bg_color = p.panel_fill;
    v.selection.bg_fill = p.accent_soft_hover;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.bad;
    v.text_cursor.stroke = Stroke::new(1.6, p.accent);
    if p.dark {
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.panel_stroke);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    }

    let radius = CornerRadius::same(if p.is_ios { 14 } else { 12 });
    let w = &mut v.widgets;
    for state in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    w.noninteractive.bg_fill = Color32::TRANSPARENT;
    w.noninteractive.weak_bg_fill = Color32::TRANSPARENT;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.nested_stroke);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text_secondary);

    w.inactive.bg_fill = p.btn_fill;
    w.inactive.weak_bg_fill = p.btn_fill;
    w.inactive.bg_stroke = Stroke::new(1.0, p.btn_stroke);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);

    w.hovered.bg_fill = p.btn_hover;
    w.hovered.weak_bg_fill = p.btn_hover;
    w.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);

    w.active.bg_fill = p.accent_soft_hover;
    w.active.weak_bg_fill = p.accent_soft_hover;
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.0, p.text);

    w.open.bg_fill = p.btn_hover;
    w.open.weak_bg_fill = p.btn_hover;
    w.open.bg_stroke = Stroke::new(1.0, p.accent);
    w.open.fg_stroke = Stroke::new(1.0, p.text);

    v
}

/// Radial soft glow made of many faint concentric circles.
/// Soft radial halo drawn as ONE triangle mesh with per-vertex colours instead of 30 stacked
/// circles. The ring alpha values reproduce the accumulated alpha of the old circles, so the
/// look is the same while tessellation and GPU draw calls drop by an order of magnitude.
fn glow(painter: &Painter, center: Pos2, radius: f32, color: Color32, strength: f32) {
    const STEPS: usize = 30;
    const RINGS: usize = 8;
    const SECTORS: usize = 24;
    let peak = color.a() as f32 * strength * 0.16;
    // Accumulated alpha of the old circles `idx..=STEPS` (they were drawn from outside in).
    let ring_alpha = |idx: usize| -> u8 {
        let mut inv = 1.0f32;
        for j in idx.max(1)..=STEPS {
            let t = j as f32 / STEPS as f32;
            let a = (peak * (1.0 - t).powf(2.4)).clamp(0.0, 255.0) / 255.0;
            inv *= 1.0 - a;
        }
        ((1.0 - inv) * 255.0).clamp(0.0, 255.0) as u8
    };
    let mut mesh = egui::epaint::Mesh::default();
    mesh.colored_vertex(center, with_alpha(color, ring_alpha(0)));
    for ri in 1..=RINGS {
        let t = ri as f32 / RINGS as f32;
        let idx = (t * STEPS as f32).round() as usize;
        let a = ring_alpha(idx);
        for si in 0..SECTORS {
            let ang = si as f32 / SECTORS as f32 * std::f32::consts::TAU;
            let p = center + vec2(ang.cos(), ang.sin()) * (radius * t);
            mesh.colored_vertex(p, with_alpha(color, a));
        }
    }
    let ring_start = |ri: usize| -> u32 { 1 + (ri as u32 - 1) * SECTORS as u32 };
    for si in 0..SECTORS {
        let s1 = si as u32;
        let s2 = ((si + 1) % SECTORS) as u32;
        mesh.add_triangle(0, ring_start(1) + s1, ring_start(1) + s2);
    }
    for ri in 1..RINGS {
        let (a, b) = (ring_start(ri), ring_start(ri + 1));
        for si in 0..SECTORS {
            let s1 = si as u32;
            let s2 = ((si + 1) % SECTORS) as u32;
            mesh.add_triangle(a + s1, b + s1, b + s2);
            mesh.add_triangle(a + s1, b + s2, a + s2);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Vertical two-colour gradient as a single interpolated quad (was 20-36 stacked bands).
fn vertical_gradient(painter: &Painter, rect: Rect, top: Color32, bottom: Color32, _bands: usize) {
    if rect.height() <= 0.5 {
        return;
    }
    let mut mesh = egui::epaint::Mesh::default();
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
    painter.add(egui::Shape::mesh(mesh));
}

fn paint_particles(painter: &Painter, rect: Rect, color: Color32, animate: bool, time: f32, count: usize) {
    let w = rect.width();
    let h = rect.height();
    let lt = rect.left_top();
    for i in 0..count {
        let mut h1 = (i as u32 + 1).wrapping_mul(2_654_435_761);
        h1 ^= h1 >> 15;
        h1 = h1.wrapping_mul(2_246_822_519);
        let mut h2 = h1 ^ (h1 >> 13);
        h2 = h2.wrapping_mul(3_266_489_917);
        let fx = (h1 % 10_000) as f32 / 10_000.0;
        let fy = (h2 % 10_000) as f32 / 10_000.0;
        let size_seed = ((h1 >> 7) % 100) as f32 / 100.0;
        let r = 0.9 + size_seed * 1.7;
        let mut alpha = 0.45 + size_seed * 0.55;
        let (ox, oy) = if animate {
            alpha *= 0.72 + 0.28 * (time * 0.7 + i as f32 * 1.37).sin();
            let ox = (time * 0.25 + i as f32 * 1.9).sin() * 10.0;
            let oy = (time * 0.2 + i as f32 * 2.6).cos() * 8.0;
            (ox, oy)
        } else {
            (0.0, 0.0)
        };
        let pos = lt + vec2(fx * w + ox, fy * h + oy);
        let a = (color.a() as f32 * alpha).min(255.0) as u8;
        painter.circle_filled(pos, r, with_alpha(color, a));
        if i % 5 == 0 {
            painter.circle_filled(pos, r * 2.6, with_alpha(color, a / 4));
        }
    }
}

/// Paint one background scene inside `rect`. Used for the window background and for the scene
/// preview thumbnails in Settings.
/// Floating glass orbs of the iOS 27 Liquid wallpaper: translucent spheres with a bright top-left
/// specular arc and a faint lower rim, drifting very slowly while animations are enabled.
fn paint_liquid_orbs(painter: &Painter, rect: Rect, sc: &SceneColors, dark: bool, animate: bool, t: f32) {
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let lt = rect.left_top();
    let m = w.min(h);
    let white = rgb(255, 255, 255);
    // (x, y, radius as fraction of min(w, h), drift phase)
    let orbs: [(f32, f32, f32, f32); 5] = [
        (0.80, 0.22, 0.20, 0.0),
        (0.13, 0.70, 0.15, 1.4),
        (0.93, 0.84, 0.11, 2.6),
        (0.42, 0.09, 0.085, 3.7),
        (0.62, 0.90, 0.07, 4.8),
    ];
    for (x, y, r, ph) in orbs {
        let ox = if animate { (t * 0.27 + ph).sin() * w * 0.014 } else { 0.0 };
        let oy = if animate { (t * 0.21 + ph * 1.6).cos() * h * 0.022 } else { 0.0 };
        let c = lt + vec2(w * x + ox, h * y + oy);
        let rad = m * r;
        let fill = if dark {
            with_alpha(mix(sc.glows[0], white, 0.35), 15)
        } else {
            rgba(255, 255, 255, 92)
        };
        painter.circle_filled(c, rad, fill);
        // Soft inner body gradient: a smaller, slightly brighter disc towards the top-left.
        painter.circle_filled(c + vec2(-rad * 0.10, -rad * 0.12), rad * 0.72, if dark { rgba(255, 255, 255, 8) } else { rgba(255, 255, 255, 64) });
        // Bright specular arc along the upper-left rim.
        let rim_a = if dark { 64.0 } else { 200.0 };
        let arc = |from: f32, to: f32, width: f32, alpha: f32| {
            let steps = 22;
            let pts: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let a = from + (to - from) * (i as f32 / steps as f32);
                    c + Vec2::angled(a) * rad
                })
                .collect();
            painter.add(egui::Shape::line(pts, egui::epaint::PathStroke::new(width, rgba(255, 255, 255, alpha as u8))));
        };
        arc((-165f32).to_radians(), (-55f32).to_radians(), 1.6, rim_a);
        arc((25f32).to_radians(), (125f32).to_radians(), 1.2, rim_a * 0.35);
        // Small glint near the top-left of the orb.
        let glint = c + vec2(-rad * 0.42, -rad * 0.48);
        painter.circle_filled(glint, rad * 0.10, rgba(255, 255, 255, if dark { 84 } else { 190 }));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn paint_scene(
    painter: &Painter,
    rect: Rect,
    style: UiStyle,
    scene: Background,
    dark: bool,
    accent: Accent,
    animate: bool,
    particles: bool,
    speed: f32,
    time: f32,
    particle_color: Color32,
) {
    let sc = scene_colors(style, scene, dark, accent);
    let t = if animate { time * speed } else { 0.0 };
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let lt = rect.left_top();
    let white = rgb(255, 255, 255);

    match scene {
        Background::Liquid => {
            // Base colour field + slow, large pastel/saturated clouds.
            vertical_gradient(painter, rect, sc.top, sc.bottom, 28);
            let dx = (t * 0.07).sin() * w * 0.025;
            let dy = (t * 0.05).cos() * h * 0.03;
            let (s0, s1, s2, s3) = if dark { (1.85, 1.55, 1.70, 0.95) } else { (1.85, 1.50, 1.75, 1.10) };
            glow(painter, lt + vec2(w * 0.10 + dx, h * 0.00 + dy), w * 0.72, sc.glows[0], s0);
            glow(painter, lt + vec2(w * 0.94 - dx, h * 0.08 - dy), w * 0.62, sc.glows[1], s1);
            glow(painter, lt + vec2(w * 0.82 + dx * 0.6, h * 1.02 + dy), w * 0.72, sc.glows[2], s2);
            glow(painter, lt + vec2(w * 0.03 - dx * 0.4, h * 0.98 + dy * 0.5), w * 0.52, sc.glows[0], s3);
            // A brighter core near the top centre gives the wallpaper the iOS "lit from behind" depth.
            glow(painter, lt + vec2(w * 0.56, h * 0.02), w * 0.36, mix(sc.glows[1], white, 0.3), if dark { 0.70 } else { 0.85 });
            paint_liquid_orbs(painter, rect, &sc, dark, animate, t);
            if !dark {
                // Milky top wash keeps light-mode glass panels readable over the pastel clouds.
                vertical_gradient(
                    painter,
                    rect,
                    rgba(255, 255, 255, 26),
                    rgba(255, 255, 255, 0),
                    8,
                );
            }
        }
        Background::Nebula => {
            painter.rect_filled(rect, 0.0, sc.base);
            let dx = (t * 0.11).sin() * w * 0.02;
            let dy = (t * 0.08).cos() * h * 0.025;
            glow(painter, lt + vec2(w * 0.16 + dx, h * 0.02 + dy), w * 0.62, sc.glows[0], 1.05);
            glow(painter, lt + vec2(w * 0.96 - dx, h * 0.06 - dy), w * 0.46, sc.glows[1], 0.75);
            glow(painter, lt + vec2(w * 0.02 - dx, h * 0.96 + dy), w * 0.42, sc.glows[0], 0.42);
            glow(painter, lt + vec2(w * 0.92 + dx, h * 0.98 + dy), w * 0.66, sc.glows[2], 1.0);
            glow(painter, lt + vec2(w * 0.10 - dx, h * 0.12), w * 0.22, sc.glows[0], 0.55);
        }
        Background::Aurora => {
            vertical_gradient(painter, rect, sc.top, sc.bottom, 36);
            glow(painter, lt + vec2(w * 0.2, h * 0.15), w * 0.5, sc.glows[0], 0.45);
            glow(painter, lt + vec2(w * 0.85, h * 0.25), w * 0.5, sc.glows[2], 0.5);
            // three nordic-light curtains: fine columns of soft vertical light fading out downwards
            let ribs: [(f32, f32, f32, f32, f32); 3] = [
                (0.0, 0.25, 0.085, 0.9, 0.55),
                (0.35, 0.21, 0.07, 1.3, 2.1),
                (0.70, 0.23, 0.09, 1.0, 4.0),
            ];
            // Each curtain is one smooth gradient mesh (3 rows x 57 columns) instead of
            // 72 columns x 8 stacked thick line segments (= 1728 shapes per frame).
            let cols = 56usize;
            let base_alpha = if dark { 46.0f32 } else { 30.0f32 };
            for (ri, (xoff, amp_frac, len_frac, freq, phase)) in ribs.iter().enumerate() {
                let col = sc.ribbons[ri % 3];
                let len = h * *len_frac;
                let mut mesh = egui::epaint::Mesh::default();
                for c in 0..=cols {
                    let u = c as f32 / cols as f32;
                    let x = lt.x + w * (0.04 + u * 0.92 + xoff * 0.04);
                    let wave = (u * std::f32::consts::TAU * *freq + t * 0.3 + phase).sin();
                    let y0 = lt.y + h * (0.0 + 0.05 * ri as f32) + wave * h * *amp_frac;
                    // the curtain swells in the middle and fades at both sides
                    let edge = (u * std::f32::consts::PI).sin().powf(0.6);
                    let top = edge * base_alpha;
                    mesh.colored_vertex(pos2(x, y0), with_alpha(col, top.min(255.0) as u8));
                    mesh.colored_vertex(pos2(x, y0 + len * 0.5), with_alpha(col, (top * 0.392).min(255.0) as u8));
                    mesh.colored_vertex(pos2(x, y0 + len), with_alpha(col, 0));
                }
                for c in 0..cols as u32 {
                    let a = c * 3;
                    let b = (c + 1) * 3;
                    mesh.add_triangle(a, a + 1, b + 1);
                    mesh.add_triangle(a, b + 1, b);
                    mesh.add_triangle(a + 1, a + 2, b + 2);
                    mesh.add_triangle(a + 1, b + 2, b + 1);
                }
                painter.add(egui::Shape::mesh(mesh));
            }
        }
        Background::Sunset => {
            let split = rect.min.y + h * 0.58;
            let mid = mix(sc.top, sc.bottom, 0.62);
            vertical_gradient(painter, Rect::from_min_max(rect.min, pos2(rect.max.x, split)), sc.top, mid, 22);
            vertical_gradient(painter, Rect::from_min_max(pos2(rect.min.x, split), rect.max), mid, sc.bottom, 20);
            let breathe = (t * 0.35).sin() * h * 0.008;
            let sun_c = lt + vec2(w * 0.72, h * 0.69 + breathe);
            glow(painter, sun_c, w * 0.46, sc.glows[0], 1.25);
            // bright core made of softer glows instead of a hard disc
            glow(painter, sun_c, w.min(h) * 0.24, mix(sc.glows[0], white, 0.45), 0.85);
            glow(painter, lt + vec2(w * 0.14, h * 0.16), w * 0.42, sc.glows[1], 0.55);
            glow(painter, lt + vec2(w * 0.12, h * 0.92), w * 0.5, sc.glows[2], 0.55);
        }
        Background::Ocean => {
            vertical_gradient(painter, rect, sc.top, sc.bottom, 32);
            glow(painter, lt + vec2(w * 0.82, h * 0.12), w * 0.46, sc.glows[0], 0.75);
            glow(painter, lt + vec2(w * 0.12, h * 0.24), w * 0.42, sc.glows[1], 0.5);
            // three wave layers (silhouette made of thin columns)
            let layers: [(f32, f32, f32); 3] = [(0.68, 0.018, 1.1), (0.78, 0.024, 1.55), (0.88, 0.030, 2.0)];
            for (li, (base_frac, amp_frac, cycles)) in layers.iter().enumerate() {
                let col = sc.waves[li];
                let dir = if li % 2 == 0 { 1.0 } else { -1.0 };
                let phase = t * 0.32 * dir + li as f32 * 1.7;
                let amp = h * *amp_frac;
                let cols = 48usize;
                let body = with_alpha(col, if dark { 170 - li as u8 * 14 } else { 150 });
                // Wave body as one strip mesh (top curve → bottom edge) instead of 64 rects.
                let mut mesh = egui::epaint::Mesh::default();
                for c in 0..=cols {
                    let u = c as f32 / cols as f32;
                    let y = lt.y + h * base_frac + (u * std::f32::consts::TAU * cycles + phase).sin() * amp;
                    mesh.colored_vertex(pos2(lt.x + w * u, y), body);
                    mesh.colored_vertex(pos2(lt.x + w * u, rect.max.y), body);
                }
                for c in 0..cols as u32 {
                    let a = c * 2;
                    let b = (c + 1) * 2;
                    mesh.add_triangle(a, a + 1, b + 1);
                    mesh.add_triangle(a, b + 1, b);
                }
                painter.add(egui::Shape::mesh(mesh));
                let mut pts = Vec::with_capacity(34);
                for c in 0..=32 {
                    let u = c as f32 / 32.0;
                    let y = lt.y + h * base_frac + (u * std::f32::consts::TAU * cycles + phase).sin() * amp;
                    pts.push(pos2(lt.x + w * u, y));
                }
                let hi = mix(col, white, 0.5);
                painter.add(egui::Shape::line(pts, egui::epaint::PathStroke::new(1.5, with_alpha(hi, if dark { 110 } else { 130 }))));
            }
        }
        Background::Minimal => {
            vertical_gradient(painter, rect, sc.top, sc.bottom, 24);
            glow(painter, lt + vec2(w * 0.12, h * 0.02), w * 0.55, sc.glows[0], 0.32);
            glow(painter, lt + vec2(w * 0.94, h * 0.98), w * 0.5, sc.glows[1], 0.26);
            // subtle dot grid: all dots in one mesh (was ~1000 separate circle shapes per frame)
            let dot = with_alpha(if dark { rgb(196, 206, 240) } else { rgb(120, 132, 178) }, if dark { 20 } else { 30 });
            let step = 30.0f32;
            let r = 1.15f32;
            let mut mesh = egui::epaint::Mesh::default();
            let mut y = lt.y + 15.0;
            while y < rect.max.y {
                let mut x = lt.x + 15.0;
                while x < rect.max.x {
                    let base = mesh.vertices.len() as u32;
                    mesh.colored_vertex(pos2(x - r, y - r), dot);
                    mesh.colored_vertex(pos2(x + r, y - r), dot);
                    mesh.colored_vertex(pos2(x + r, y + r), dot);
                    mesh.colored_vertex(pos2(x - r, y + r), dot);
                    mesh.add_triangle(base, base + 1, base + 2);
                    mesh.add_triangle(base, base + 2, base + 3);
                    x += step;
                }
                y += step;
            }
            painter.add(egui::Shape::mesh(mesh));
        }
        Background::Mono => {
            vertical_gradient(painter, rect, sc.top, sc.bottom, 24);
            let dx = (t * 0.08).sin() * w * 0.015;
            let dy = (t * 0.06).cos() * h * 0.015;
            glow(painter, lt + vec2(w * 0.15 + dx, h * 0.05 + dy), w * 0.55, sc.glows[0], if dark { 0.5 } else { 0.4 });
            glow(painter, lt + vec2(w * 0.92 - dx, h * 0.95 - dy), w * 0.6, sc.glows[1], if dark { 0.45 } else { 0.35 });
            glow(painter, lt + vec2(w * 0.55, h * 0.12), w * 0.3, sc.glows[2], 0.3);
        }
    }

    if particles {
        let count = match scene {
            Background::Minimal => 14,
            Background::Liquid => 24,
            _ => 34,
        };
        paint_particles(painter, rect, particle_color, animate, t, count);
    }
}

/// Paint the window background: the chosen scene with the animation / particle settings.
pub fn paint_background(painter: &Painter, rect: Rect, pal: &Palette, settings: &Settings, time: f32) {
    let animate = !settings.reduce_motion;
    let speed = settings.anim_speed.factor();
    paint_scene(
        painter,
        rect,
        pal.style,
        settings.background,
        pal.dark,
        settings.accent,
        animate,
        settings.particles,
        speed,
        time,
        pal.dot,
    );
}

/// Small static preview of a background scene (Settings thumbnails).
pub fn paint_thumb(painter: &Painter, rect: Rect, style: UiStyle, scene: Background, dark: bool, accent: Accent) {
    let dot = if dark { rgba(200, 210, 255, 58) } else { rgba(70, 90, 180, 66) };
    paint_scene(painter, rect, style, scene, dark, accent, false, false, 1.0, 0.0, dot);
}

/// Animation speed multiplier.
impl AnimSpeed {
    pub fn factor(self) -> f32 {
        match self {
            AnimSpeed::Slow => 0.5,
            AnimSpeed::Normal => 1.0,
            AnimSpeed::Fast => 1.8,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AnimSpeed::Slow => "Медленно",
            AnimSpeed::Normal => "Обычно",
            AnimSpeed::Fast => "Быстро",
        }
    }
}

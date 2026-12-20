//! Custom-drawn widgets and shapes: glass panels, pill buttons, radio chips, charge ring,
//! sparkline, device icons.
#![allow(dead_code)]

use crate::model::{DeviceKind, HistoryPoint, UiStyle};
use crate::theme::{self, family_bold, Palette};
use eframe::egui::epaint::{PathStroke, Shadow};
use eframe::egui::{
    accesskit::Role, Align2, Color32, Context, CornerRadius, CursorIcon, FontId, Frame, Id, LayerId, Margin, Order, Painter, Pos2,
    Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Soft drop shadow used by iOS 27 glass cards (deep neutral in dark mode, cool haze in light).
pub fn card_shadow(pal: &Palette) -> Shadow {
    Shadow {
        offset: [0, if pal.dark { 8 } else { 10 }],
        blur: if pal.dark { 26 } else { 30 },
        spread: 0,
        color: if pal.dark {
            Color32::from_black_alpha(56)
        } else {
            Color32::from_rgba_unmultiplied(40, 50, 92, 36)
        },
    }
}

/// Floating glass sheet frame for modal windows in the iOS 27 style.
pub fn window_frame(pal: &Palette) -> Frame {
    let stroke_col = if pal.is_ios {
        Color32::from_rgba_unmultiplied(255, 255, 255, if pal.dark { 98 } else { 235 })
    } else {
        pal.panel_stroke
    };
    let f = Frame::NONE
        .fill(pal.popup_bg)
        .stroke(Stroke::new(if pal.is_ios { 1.2 } else { 1.0 }, stroke_col))
        .corner_radius(CornerRadius::same(pal.radius_panel))
        .inner_margin(Margin::same(18));
    if pal.is_ios {
        f.shadow(Shadow {
            offset: [0, 18],
            blur: 52,
            spread: 0,
            color: Color32::from_black_alpha(if pal.dark { 120 } else { 56 }),
        })
    } else {
        f
    }
}

/// Specular top rim + faint inner hairline of an iOS 27 Liquid Glass surface. Painted after the
/// frame content, so the bright edge sits on top of the translucent fill like a glass bevel.
pub fn paint_glass_rim(painter: &Painter, rect: Rect, radius: u8, pal: &Palette) {
    if !pal.is_ios || rect.width() < 24.0 || rect.height() < 16.0 {
        return;
    }
    let r = radius.saturating_sub(1);
    let inset = (radius as f32 * 0.95).max(8.0);
    let y = rect.top() + 1.25;
    let a = if pal.dark { 86 } else { 235 };
    if rect.width() > inset * 2.0 + 4.0 {
        painter.line_segment(
            [Pos2::new(rect.left() + inset, y), Pos2::new(rect.right() - inset, y)],
            Stroke::new(1.2, Color32::from_rgba_unmultiplied(255, 255, 255, a)),
        );
    }
    let inner = if pal.dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 14)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 78)
    };
    painter.rect_stroke(
        rect.shrink(2.0),
        CornerRadius::same(r.saturating_sub(1)),
        Stroke::new(1.0, inner),
        StrokeKind::Inside,
    );
}

/// Specular rim for every visible modal window; drawn on a foreground layer above the window
/// glass so the bright top edge is not covered by the window's own fill.
pub fn paint_window_rim(ctx: &Context, rect: Rect, pal: &Palette) {
    if !pal.is_ios {
        return;
    }
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("bh_windows_rim")));
    paint_glass_rim(&painter, rect, pal.radius_panel, pal);
}

pub fn panel_frame(pal: &Palette) -> Frame {
    let f = Frame::NONE
        .fill(pal.panel_fill)
        .stroke(Stroke::new(1.0, pal.panel_stroke))
        .corner_radius(CornerRadius::same(pal.radius_panel))
        .inner_margin(Margin::same(if pal.is_ios { 18 } else { 16 }));
    if pal.is_ios {
        f.shadow(card_shadow(pal))
    } else {
        f
    }
}

pub fn nested_frame(pal: &Palette) -> Frame {
    Frame::NONE
        .fill(pal.nested_fill)
        .stroke(Stroke::new(1.0, pal.nested_stroke))
        .corner_radius(CornerRadius::same(pal.radius_nested))
        .inner_margin(Margin::same(12))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Refresh,
    Plus,
    Search,
    Eye,
    EyeOff,
    Close,
    Edit,
    Trash,
    Settings,
    Clock,
    Bolt,
    Info,
    Play,
    Minimize,
}

/// Small line icons drawn with the painter (no font dependency).
pub fn draw_icon(painter: &Painter, center: Pos2, size: f32, icon: Icon, color: Color32) {
    let s = size * 0.5;
    let sw = (size * 0.11).max(1.4);
    let stroke = Stroke::new(sw, color);
    let line = |a: Vec2, b: Vec2| {
        painter.line_segment([center + a * s, center + b * s], stroke);
    };
    match icon {
        Icon::Refresh => {
            let r = s * 0.8;
            let start = (-55f32).to_radians();
            let sweep = 300f32.to_radians();
            let mut pts = Vec::new();
            for i in 0..=26 {
                let a = start + sweep * (i as f32 / 26.0);
                pts.push(center + Vec2::angled(a) * r);
            }
            painter.add(Shape::line(pts, PathStroke::new(sw, color)));
            let tip = center + Vec2::angled(start) * r;
            painter.line_segment([tip, tip + Vec2::new(-0.02 * s, -0.56 * s)], stroke);
            painter.line_segment([tip, tip + Vec2::new(0.56 * s, -0.14 * s)], stroke);
        }
        Icon::Plus => {
            line(Vec2::new(-0.65, 0.0), Vec2::new(0.65, 0.0));
            line(Vec2::new(0.0, -0.65), Vec2::new(0.0, 0.65));
        }
        Icon::Search => {
            let c = center + Vec2::new(-0.16, -0.16) * s;
            painter.circle_stroke(c, s * 0.58, stroke);
            let d = 0.41;
            painter.line_segment([c + Vec2::new(d, d) * s, center + Vec2::new(0.85, 0.85) * s], stroke);
        }
        Icon::Close => {
            line(Vec2::new(-0.6, -0.6), Vec2::new(0.6, 0.6));
            line(Vec2::new(-0.6, 0.6), Vec2::new(0.6, -0.6));
        }
        Icon::Eye | Icon::EyeOff => {
            let mut top = Vec::new();
            let mut bottom = Vec::new();
            for i in 0..=14 {
                let t = -1.0 + 2.0 * i as f32 / 14.0;
                let y = (1.0 - t * t) * 0.56;
                top.push(center + Vec2::new(t * 0.95, -y) * s);
                bottom.push(center + Vec2::new(t * 0.95, y) * s);
            }
            painter.add(Shape::line(top, PathStroke::new(sw, color)));
            painter.add(Shape::line(bottom, PathStroke::new(sw, color)));
            if icon == Icon::Eye {
                painter.circle_filled(center, s * 0.27, color);
            } else {
                line(Vec2::new(-0.8, 0.8), Vec2::new(0.8, -0.8));
            }
        }
        Icon::Edit => {
            // pencil body
            painter.add(Shape::line(
                vec![center + Vec2::new(-0.62, 0.62) * s, center + Vec2::new(-0.42, 0.18) * s, center + Vec2::new(0.42, -0.68) * s, center + Vec2::new(0.66, -0.44) * s, center + Vec2::new(-0.18, 0.42) * s, center + Vec2::new(-0.62, 0.62) * s],
                PathStroke::new(sw, color),
            ));
        }
        Icon::Trash => {
            line(Vec2::new(-0.72, -0.52), Vec2::new(0.72, -0.52));
            line(Vec2::new(-0.22, -0.52), Vec2::new(-0.16, -0.78));
            line(Vec2::new(0.22, -0.52), Vec2::new(0.16, -0.78));
            line(Vec2::new(-0.16, -0.78), Vec2::new(0.16, -0.78));
            painter.add(Shape::line(
                vec![center + Vec2::new(-0.48, -0.52) * s, center + Vec2::new(-0.38, 0.78) * s, center + Vec2::new(0.38, 0.78) * s, center + Vec2::new(0.48, -0.52) * s],
                PathStroke::new(sw, color),
            ));
            line(Vec2::new(-0.16, -0.22), Vec2::new(-0.13, 0.5));
            line(Vec2::new(0.16, -0.22), Vec2::new(0.13, 0.5));
        }
        Icon::Bolt => {
            let pts = vec![
                center + Vec2::new(0.18, -0.95) * s,
                center + Vec2::new(-0.55, 0.12) * s,
                center + Vec2::new(-0.06, 0.12) * s,
                center + Vec2::new(-0.2, 0.95) * s,
                center + Vec2::new(0.55, -0.14) * s,
                center + Vec2::new(0.06, -0.14) * s,
            ];
            painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Clock => {
            painter.circle_stroke(center, s * 0.8, stroke);
            painter.line_segment([center, center + Vec2::new(0.0, -0.5) * s], stroke);
            painter.line_segment([center, center + Vec2::new(0.38, 0.16) * s], stroke);
        }
        Icon::Info => {
            painter.circle_stroke(center, s * 0.82, stroke);
            painter.circle_filled(center + Vec2::new(0.0, -0.42) * s, sw * 0.62, color);
            painter.line_segment([center + Vec2::new(0.0, -0.12) * s, center + Vec2::new(0.0, 0.48) * s], stroke);
        }
        Icon::Play => {
            let pts = vec![center + Vec2::new(-0.5, -0.7) * s, center + Vec2::new(0.72, 0.0) * s, center + Vec2::new(-0.5, 0.7) * s];
            painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Settings => {
            painter.circle_stroke(center, s * 0.42, stroke);
            for i in 0..8 {
                let a = i as f32 * TAU / 8.0;
                let dir = Vec2::angled(a);
                painter.line_segment([center + dir * s * 0.62, center + dir * s * 0.92], stroke);
            }
        }
        Icon::Minimize => {
            line(Vec2::new(-0.7, 0.5), Vec2::new(0.7, 0.5));
            line(Vec2::new(-0.2, 0.05), Vec2::new(0.7, 0.5));
            line(Vec2::new(0.7, 0.5), Vec2::new(-0.2, 0.05));
        }
    }
}

/// Window control glyphs of the custom (borderless) title bar.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TitleIcon {
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn draw_title_icon(painter: &Painter, center: Pos2, size: f32, icon: TitleIcon, color: Color32) {
    let s = size * 0.5;
    let sw = (size * 0.105).max(1.35);
    let stroke = Stroke::new(sw, color);
    let line = |a: Vec2, b: Vec2| {
        painter.line_segment([center + a * s, center + b * s], stroke);
    };
    match icon {
        TitleIcon::Minimize => line(Vec2::new(-0.62, 0.05), Vec2::new(0.62, 0.05)),
        TitleIcon::Maximize => {
            let r = Rect::from_center_size(center, Vec2::splat(s * 1.22));
            painter.rect_stroke(r, CornerRadius::same(2), stroke, StrokeKind::Inside);
        }
        TitleIcon::Restore => {
            // Two overlapping squares like the standard "restore down" glyph.
            let back = Rect::from_min_max(center + Vec2::new(-0.22, -0.62) * s, center + Vec2::new(0.62, 0.22) * s);
            let front = Rect::from_min_max(center + Vec2::new(-0.62, -0.22) * s, center + Vec2::new(0.22, 0.62) * s);
            painter.rect_stroke(back, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.rect_stroke(front, CornerRadius::same(2), stroke, StrokeKind::Inside);
        }
        TitleIcon::Close => {
            line(Vec2::new(-0.55, -0.55), Vec2::new(0.55, 0.55));
            line(Vec2::new(-0.55, 0.55), Vec2::new(0.55, -0.55));
        }
    }
}

/// Window control button of the custom title bar: rounded hover highlight in the app style, and a
/// danger-tinted hover for "close" (in monochrome accents `pal.bad` is neutral, so it stays B/W).
pub fn title_bar_button(ui: &mut Ui, pal: &Palette, rect: Rect, icon: TitleIcon, label: &str) -> Response {
    let resp = ui.interact(rect, ui.scope_id().with(("bh_title_btn", label)), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        let close = icon == TitleIcon::Close;
        let painter = ui.painter();
        if hovered || pressed {
            let fill = if close {
                theme::fade(pal.bad, if pressed { 0.36 } else { 0.22 })
            } else if pressed {
                theme::fade(pal.btn_hover, 0.95)
            } else {
                pal.btn_hover
            };
            let body = rect.shrink(0.5);
            painter.rect_filled(body, CornerRadius::same(9), fill);
            if close {
                painter.rect_stroke(body, CornerRadius::same(9), Stroke::new(1.0, theme::fade(pal.bad, 0.55)), StrokeKind::Inside);
            }
        }
        let color = if hovered || pressed { pal.text } else { pal.text_secondary };
        draw_title_icon(painter, rect.center(), 15.0, icon, color);
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Glyph of the iOS-style traffic-light window buttons.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TrafficLight {
    Close,
    Minimize,
    Maximize,
    Restore,
}

/// Round iOS 27 window button (red close / yellow minimize / green zoom). The glyph appears on
/// hover; the hit target is a comfortable square around the 12 px circle.
pub fn traffic_light(ui: &mut Ui, center: Pos2, kind: TrafficLight, label: &str) -> Response {
    let rect = Rect::from_center_size(center, Vec2::splat(26.0));
    let resp = ui.interact(rect, ui.scope_id().with(("bh_tl", label)), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        let (base, rim) = match kind {
            TrafficLight::Close => (Color32::from_rgb(255, 95, 87), Color32::from_rgb(198, 46, 40)),
            TrafficLight::Minimize => (Color32::from_rgb(254, 188, 46), Color32::from_rgb(196, 132, 12)),
            TrafficLight::Maximize | TrafficLight::Restore => {
                (Color32::from_rgb(40, 200, 64), Color32::from_rgb(20, 138, 46))
            }
        };
        let p = ui.painter();
        let col = if pressed { theme::mix(base, Color32::BLACK, 0.16) } else { base };
        p.circle_filled(center + Vec2::new(0.0, 0.7), 6.4, Color32::from_black_alpha(34));
        p.circle_filled(center, 6.2, col);
        p.circle_stroke(center, 6.0, Stroke::new(0.8, theme::fade(rim, 0.75)));
        // soft top sheen
        p.circle_filled(center + Vec2::new(-1.6, -2.2), 2.0, Color32::from_rgba_unmultiplied(255, 255, 255, 44));
        if hovered || pressed {
            let glyph = theme::fade(rim, 0.95);
            let stroke = Stroke::new(1.35, glyph);
            let c = center;
            let s = 2.6f32;
            match kind {
                TrafficLight::Close => {
                    p.line_segment([c + Vec2::new(-s, -s), c + Vec2::new(s, s)], stroke);
                    p.line_segment([c + Vec2::new(-s, s), c + Vec2::new(s, -s)], stroke);
                }
                TrafficLight::Minimize => {
                    p.line_segment([c + Vec2::new(-s - 0.4, 0.0), c + Vec2::new(s + 0.4, 0.0)], stroke);
                }
                TrafficLight::Maximize => {
                    p.line_segment([c + Vec2::new(-s - 0.3, 0.0), c + Vec2::new(s + 0.3, 0.0)], stroke);
                    p.line_segment([c + Vec2::new(0.0, -s - 0.3), c + Vec2::new(0.0, s + 0.3)], stroke);
                }
                TrafficLight::Restore => {
                    p.rect_stroke(
                        Rect::from_center_size(c + Vec2::new(-1.0, -1.0), Vec2::splat(3.6)),
                        CornerRadius::same(1),
                        stroke,
                        StrokeKind::Middle,
                    );
                    p.rect_stroke(
                        Rect::from_center_size(c + Vec2::new(1.0, 1.0), Vec2::splat(3.6)),
                        CornerRadius::same(1),
                        stroke,
                        StrokeKind::Middle,
                    );
                }
            }
        }
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PillStyle {
    Primary,
    Secondary,
    Danger,
}

/// Pill button with an optional drawn icon: full control over fill, stroke and hover.
pub fn icon_pill(ui: &mut Ui, pal: &Palette, icon: Option<Icon>, label: &str, style: PillStyle, enabled: bool) -> Response {
    let font = FontId::proportional(15.0);
    let galley = if label.is_empty() { None } else { Some(ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.text)) };
    let height = 38.0;
    let text_w = galley.as_ref().map(|g| g.size().x).unwrap_or(0.0);
    let icon_w = if icon.is_some() { 19.0 } else { 0.0 };
    let gap = if icon.is_some() && galley.is_some() { 8.0 } else { 0.0 };
    let width = if galley.is_none() { height } else { text_w + icon_w + gap + 34.0 };
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();
        let mut gradient: Option<(Color32, Color32)> = None;
        let (fill, stroke_col, text_col) = match style {
            PillStyle::Primary => {
                let boost = if hovered || pressed { 0.14 } else { 0.0 };
                let a = theme::mix(pal.primary_a, Color32::WHITE, boost);
                let b = theme::mix(pal.primary_b, Color32::WHITE, boost);
                gradient = Some((a, b));
                (
                    a,
                    theme::fade(pal.primary_b, 0.85),
                    pal.on_primary,
                )
            }
            PillStyle::Secondary => (
                if hovered || pressed { pal.btn_hover } else { pal.btn_fill },
                if hovered { pal.accent } else { pal.btn_stroke },
                if hovered { pal.text } else { pal.text_secondary },
            ),
            PillStyle::Danger => (
                theme::fade(pal.bad, if hovered { 0.26 } else { 0.14 }),
                theme::fade(pal.bad, if hovered { 1.0 } else { 0.5 }),
                if hovered { pal.text } else { pal.bad },
            ),
        };
        let (fill, stroke_col, text_col) = if enabled {
            (fill, stroke_col, text_col)
        } else {
            (theme::fade(fill, 0.4), theme::fade(stroke_col, 0.35), theme::fade(text_col, 0.4))
        };
        let painter = ui.painter();
        let body = rect.shrink2(Vec2::new(0.5, 1.0));
        if pal.is_ios && enabled {
            // Soft capsule shadow: accent glow under filled buttons, neutral lift under glass pills.
            let shadow = match style {
                PillStyle::Primary => theme::fade(pal.primary_b, if pal.dark { 0.42 } else { 0.34 }),
                PillStyle::Danger => theme::fade(pal.bad, 0.22),
                PillStyle::Secondary => {
                    if pal.dark {
                        Color32::from_black_alpha(38)
                    } else {
                        Color32::from_rgba_unmultiplied(40, 50, 92, 26)
                    }
                }
            };
            painter.rect_filled(body.translate(Vec2::new(0.0, 2.5)), CornerRadius::same(19), shadow);
        }
        match gradient {
            Some((a, b)) if enabled => {
                fill_rounded_gradient(painter, body, CornerRadius::same(19), a, b);
                painter.rect_stroke(body, CornerRadius::same(19), Stroke::new(1.0, stroke_col), StrokeKind::Inside);
            }
            _ => {
                painter.rect(body, CornerRadius::same(19), fill, Stroke::new(1.0, stroke_col), StrokeKind::Inside);
            }
        }
        if pal.is_ios && enabled {
            // bright top specular line of the glass capsule
            let a = match style {
                PillStyle::Primary => 104u8,
                _ => {
                    if pal.dark {
                        62
                    } else {
                        190
                    }
                }
            };
            let y = body.top() + 1.4;
            if body.width() > 24.0 {
                painter.line_segment(
                    [Pos2::new(body.left() + 18.0, y), Pos2::new(body.right() - 18.0, y)],
                    Stroke::new(1.1, Color32::from_rgba_unmultiplied(255, 255, 255, a)),
                );
            }
        }
        let mut x = body.left() + 17.0;
        let cy = body.center().y;
        if let Some(ic) = icon {
            let ix = if galley.is_none() { body.center().x } else { x + icon_w * 0.5 };
            draw_icon(painter, Pos2::new(ix, cy), 15.0, ic, text_col);
            x += icon_w + gap;
        }
        if let Some(g) = galley {
            // Re-layout with the final text colour, so the label is readable on filled primary pills too.
            let g = if text_col == pal.text {
                g
            } else {
                painter.layout_no_wrap(label.to_string(), font.clone(), text_col)
            };
            let pos = Pos2::new(x, cy - g.size().y * 0.5);
            painter.galley(pos, g, text_col);
        }
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    resp
}

/// Horizontal gradient inside a rounded rectangle: the base is filled with `a` (keeps the rounded
/// corners) and inset vertical stripes blend towards `b` with fading ends.
pub fn fill_rounded_gradient(painter: &Painter, rect: Rect, radius: CornerRadius, a: Color32, b: Color32) {
    painter.rect_filled(rect, radius, a);
    let r = radius.nw as f32;
    let inner = rect.shrink2(Vec2::new((r * 0.55).min(rect.width() * 0.45), 0.8));
    let w = inner.width();
    if w <= 1.0 {
        return;
    }
    let steps = 28;
    for i in 0..steps {
        let t0 = i as f32 / steps as f32;
        let t1 = (i + 1) as f32 / steps as f32;
        let x0 = inner.min.x + w * t0;
        let x1 = inner.min.x + w * t1;
        let c = theme::mix(a, b, (t0 + t1) * 0.5);
        let edge = t0.min(1.0 - t1);
        let k = (edge * 6.0).clamp(0.0, 1.0);
        let c = theme::fade(c, 0.12 + 0.88 * k);
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(x0, inner.min.y), Pos2::new(x1 + 0.6, inner.max.y)),
            0.0,
            c,
        );
    }
}

/// Tab chip for the Settings window (filled gradient when active, outline otherwise).
pub fn tab_chip(ui: &mut Ui, pal: &Palette, selected: bool, label: &str) -> Response {
    let font = FontId::proportional(14.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.text);
    let height = 34.0;
    let width = galley.size().x + 36.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let painter = ui.painter();
        let body = rect.shrink2(Vec2::new(0.5, 1.0));
        if selected {
            fill_rounded_gradient(painter, body, CornerRadius::same(17), pal.primary_a, pal.primary_b);
            painter.rect_stroke(body, CornerRadius::same(17), Stroke::new(1.0, theme::fade(pal.primary_b, 0.85)), StrokeKind::Inside);
        } else {
            let fill = if hovered { pal.btn_hover } else { pal.btn_fill };
            let stroke = if hovered { Stroke::new(1.0, pal.accent) } else { Stroke::new(1.0, pal.btn_stroke) };
            painter.rect(body, CornerRadius::same(17), fill, stroke, StrokeKind::Inside);
        }
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font,
            if selected {
                pal.on_primary
            } else if hovered {
                pal.text
            } else {
                pal.text_secondary
            },
        );
    }
    resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, label));
    resp
}

/// Colour-swatch chip: two-tone gradient dot + label (accent choice in Settings).
pub fn swatch_chip(ui: &mut Ui, pal: &Palette, selected: bool, a: Color32, b: Color32, label: &str) -> Response {
    let font = FontId::proportional(13.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.text);
    let height = 32.0;
    let width = galley.size().x + 48.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let fill = if selected {
            pal.accent_soft
        } else if hovered {
            pal.btn_hover
        } else {
            pal.btn_fill
        };
        let stroke = if selected {
            Stroke::new(1.0, pal.accent)
        } else if hovered {
            // softer than the selected state so the active accent is always unambiguous
            Stroke::new(1.0, theme::fade(pal.accent, 0.45))
        } else {
            Stroke::new(1.0, pal.btn_stroke)
        };
        let painter = ui.painter();
        painter.rect(rect.shrink2(Vec2::new(0.0, 1.0)), CornerRadius::same(16), fill, stroke, StrokeKind::Inside);
        let c = Pos2::new(rect.left() + 17.0, rect.center().y);
        painter.circle_filled(c, 8.0, a);
        painter.circle_filled(c + Vec2::new(2.2, 1.4), 5.4, b);
        if selected {
            painter.circle_stroke(c, 10.0, Stroke::new(1.3, pal.accent));
        }
        painter.text(
            Pos2::new(rect.left() + 31.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            if selected { pal.text } else { pal.text_secondary },
        );
    }
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, label));
    resp
}

/// Background-scene preview thumbnail with a caption (Settings background choice).
pub fn bg_thumb(ui: &mut Ui, pal: &Palette, selected: bool, style: UiStyle, scene: crate::model::Background, dark: bool, accent: crate::model::Accent, label: &str) -> Response {
    let w: f32 = 78.0;
    let thumb_h: f32 = 46.0;
    let font = FontId::proportional(11.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.text);
    let width: f32 = w.max(galley.size().x + 8.0);
    let total_h = thumb_h + 5.0 + galley.size().y;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, total_h), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let trect = Rect::from_min_size(Pos2::new(rect.center().x - w * 0.5, rect.top() + 1.0), Vec2::new(w, thumb_h));
        let inner = trect.shrink(1.0);
        let painter = ui.painter();
        let clipped = painter.with_clip_rect(inner);
        theme::paint_thumb(&clipped, inner, style, scene, dark, accent);
        let stroke = if selected {
            Stroke::new(2.0, pal.accent)
        } else if hovered {
            Stroke::new(1.2, theme::fade(pal.accent, 0.75))
        } else {
            Stroke::new(1.0, pal.panel_stroke)
        };
        painter.rect_stroke(inner, CornerRadius::same(7), stroke, StrokeKind::Inside);
        if selected {
            painter.rect_stroke(inner.expand(2.0), CornerRadius::same(9), Stroke::new(1.0, theme::fade(pal.accent, 0.4)), StrokeKind::Outside);
        }
        painter.text(
            Pos2::new(rect.center().x, trect.bottom() + 4.0),
            Align2::CENTER_TOP,
            label,
            font,
            if selected || hovered { pal.text } else { pal.text_secondary },
        );
    }
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, label));
    resp
}

/// Small summary pill with a coloured dot, bold value and muted caption.
pub fn stat_chip(ui: &mut Ui, pal: &Palette, dot: Color32, value: &str, label: &str) {
    Frame::NONE
        .fill(pal.panel_fill)
        .stroke(Stroke::new(1.0, pal.panel_stroke))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 3.4, dot);
                ui.label(strong(value, 13.5, pal.text));
                ui.label(RichText::new(label).size(12.5).color(pal.text_secondary));
            });
        });
}

/// Simple text pill button.
pub fn pill_button(ui: &mut Ui, pal: &Palette, text: &str, primary: bool) -> Response {
    icon_pill(ui, pal, None, text, if primary { PillStyle::Primary } else { PillStyle::Secondary }, true)
}

/// Chip with a radio indicator (theme / density / tray / sort choice).
pub fn radio_chip(ui: &mut Ui, pal: &Palette, selected: bool, label: &str) -> Response {
    let font = FontId::proportional(13.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.text);
    let height = 30.0;
    let width = galley.size().x + 39.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let fill = if selected {
            pal.accent_soft
        } else if hovered {
            pal.btn_hover
        } else {
            pal.btn_fill
        };
        let stroke = if selected || hovered {
            Stroke::new(1.0, pal.accent)
        } else {
            Stroke::new(1.0, pal.btn_stroke)
        };
        let painter = ui.painter();
        painter.rect(rect.shrink2(Vec2::new(0.0, 1.0)), CornerRadius::same(15), fill, stroke, StrokeKind::Inside);
        let c = Pos2::new(rect.left() + 15.0, rect.center().y);
        painter.circle_stroke(
            c,
            5.6,
            Stroke::new(1.3, if selected { pal.accent } else { pal.text_secondary }),
        );
        if selected {
            painter.circle_filled(c, 2.9, pal.accent);
        }
        painter.text(
            Pos2::new(rect.left() + 27.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            if selected { pal.text } else { pal.text_secondary },
        );
    }
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, label));
    resp
}

/// Green / amber / red by level, blue-ish while charging.
pub fn charge_color(pal: &Palette, pct: u8, charging: bool) -> Color32 {
    if charging {
        pal.charging
    } else if pct <= 20 {
        pal.bad
    } else if pct <= 40 {
        pal.warn
    } else {
        pal.good
    }
}

pub fn draw_ring(painter: &Painter, center: Pos2, radius: f32, thickness: f32, frac: f32, color: Color32, track: Color32) {
    painter.circle_stroke(center, radius, Stroke::new(thickness, track));
    let frac = frac.clamp(0.0, 1.0);
    if frac <= 0.004 {
        return;
    }
    let start = -FRAC_PI_2;
    let sweep = frac * TAU;
    let steps = ((sweep / 0.06).ceil() as usize).max(2);
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = start + sweep * (i as f32 / steps as f32);
            center + Vec2::angled(a) * radius
        })
        .collect();
    painter.add(Shape::line(pts, PathStroke::new(thickness, color)));
    let p0 = center + Vec2::angled(start) * radius;
    let p1 = center + Vec2::angled(start + sweep) * radius;
    painter.circle_filled(p0, thickness * 0.5, color);
    painter.circle_filled(p1, thickness * 0.5, color);
}

/// History sparkline for the last `window_sec` seconds.
pub fn draw_sparkline(painter: &Painter, rect: Rect, points: &[HistoryPoint], now: i64, window_sec: i64, color: Color32, fill: Color32) {
    let pts: Vec<&HistoryPoint> = points.iter().filter(|p| p.t >= now - window_sec).collect();
    let painter = painter.with_clip_rect(rect.expand(2.0));
    // baseline
    painter.line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(1.0, theme::fade(color, 0.25)),
    );
    if pts.is_empty() {
        return;
    }
    let y_of = |c: u8| rect.bottom() - (c as f32 / 100.0) * rect.height();
    let x_of = |t: i64| {
        let f = (t - (now - window_sec)) as f32 / window_sec as f32;
        rect.left() + f.clamp(0.0, 1.0) * rect.width()
    };
    let mut line: Vec<Pos2> = Vec::new();
    if pts.len() == 1 {
        let x = rect.right();
        let y = y_of(pts[0].c);
        line.push(Pos2::new(rect.left(), y));
        line.push(Pos2::new(x, y));
    } else {
        // Step-like line: the level holds until the next sample.
        let first = pts[0];
        line.push(Pos2::new(x_of(first.t), y_of(first.c)));
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            line.push(Pos2::new(x_of(a.t), y_of(a.c)));
            line.push(Pos2::new(x_of(b.t), y_of(a.c)));
            line.push(Pos2::new(x_of(b.t), y_of(b.c)));
        }
        let last = pts[pts.len() - 1];
        line.push(Pos2::new(rect.right(), y_of(last.c)));
    }
    // Soft fill under the line: one convex quad per segment (a single concave polygon would be
    // tessellated incorrectly by the fan triangulator).
    for w in line.windows(2) {
        let (a, b) = (w[0], w[1]);
        if (b.x - a.x).abs() < 0.01 {
            continue;
        }
        let quad = vec![a, b, Pos2::new(b.x, rect.bottom()), Pos2::new(a.x, rect.bottom())];
        painter.add(Shape::convex_polygon(quad, fill, Stroke::NONE));
    }
    painter.add(Shape::line(line.clone(), PathStroke::new(1.8, color)));
    if let Some(last) = line.last() {
        painter.circle_filled(*last, 2.6, color);
    }
}

/// Small horizontal battery glyph (outline + fill).
pub fn draw_battery(painter: &Painter, rect: Rect, pct: Option<u8>, color: Color32, track: Color32, charging: bool) {
    let body_w = rect.width() - rect.height() * 0.28;
    let body = Rect::from_min_size(rect.min, Vec2::new(body_w, rect.height()));
    let radius = CornerRadius::same((rect.height() * 0.32) as u8);
    let stroke = Stroke::new((rect.height() * 0.1).max(1.4), color);
    painter.rect(body, radius, Color32::TRANSPARENT, stroke, StrokeKind::Inside);
    // terminal
    let cap = Rect::from_min_size(
        Pos2::new(rect.left() + body_w + rect.height() * 0.06, rect.center().y - rect.height() * 0.18),
        Vec2::new(rect.height() * 0.16, rect.height() * 0.36),
    );
    painter.rect_filled(cap, CornerRadius::same(2), color);
    let inner = body.shrink(rect.height() * 0.2);
    painter.rect_filled(inner, CornerRadius::same(3), track);
    if let Some(p) = pct {
        let f = (p as f32 / 100.0).clamp(0.0, 1.0);
        if f > 0.0 {
            let w = (inner.width() * f).max(inner.height() * 0.6);
            let fill_rect = Rect::from_min_size(inner.min, Vec2::new(w.min(inner.width()), inner.height()));
            painter.rect_filled(fill_rect, CornerRadius::same(3), color);
        }
    }
    if charging {
        // small bolt in the middle
        let c = inner.center();
        let s = inner.height() * 0.42;
        let bolt = vec![
            c + Vec2::new(s * 0.15, -s),
            c + Vec2::new(-s * 0.45, s * 0.1),
            c + Vec2::new(-s * 0.02, s * 0.1),
            c + Vec2::new(-s * 0.15, s),
            c + Vec2::new(s * 0.45, -s * 0.1),
            c + Vec2::new(s * 0.02, -s * 0.1),
        ];
        painter.add(Shape::convex_polygon(bolt, Color32::WHITE, Stroke::NONE));
    }
}

/// Line icon for a device kind, drawn around `center` within a `size` box.
pub fn draw_kind_icon(painter: &Painter, center: Pos2, size: f32, kind: DeviceKind, color: Color32) {
    let s = size * 0.5;
    let sw = (size * 0.075).max(1.6);
    let stroke = Stroke::new(sw, color);
    match kind {
        DeviceKind::Mouse => {
            let body = Rect::from_center_size(center, Vec2::new(s * 1.05, s * 1.62));
            painter.rect_stroke(body, CornerRadius::same((s * 0.52) as u8), stroke, StrokeKind::Inside);
            painter.line_segment([Pos2::new(center.x, body.top()), Pos2::new(center.x, center.y - s * 0.05)], stroke);
            let wheel = Rect::from_center_size(Pos2::new(center.x, center.y - s * 0.24), Vec2::new(s * 0.2, s * 0.42));
            painter.rect_stroke(wheel, CornerRadius::same((s * 0.1) as u8), Stroke::new(sw * 0.85, color), StrokeKind::Inside);
        }
        DeviceKind::Keyboard => {
            let body = Rect::from_center_size(center + Vec2::new(0.0, -s * 0.04), Vec2::new(s * 2.0, s * 1.32));
            painter.rect_stroke(body, CornerRadius::same((s * 0.22) as u8), stroke, StrokeKind::Inside);
            let key = |x: f32, y: f32, w: f32, h: f32| {
                let r = Rect::from_center_size(Pos2::new(center.x + x * s, center.y + y * s), Vec2::new(w * s, h * s));
                painter.rect_filled(r, CornerRadius::same(1), color);
            };
            for row in 0..2 {
                let y = -0.42 + row as f32 * 0.36;
                for col in 0..5 {
                    key(-0.72 + col as f32 * 0.36, y, 0.2, 0.14);
                }
            }
            key(0.0, 0.36, 0.85, 0.14);
        }
        DeviceKind::Headset => {
            // headband arc
            let r = s * 0.82;
            let c = center + Vec2::new(0.0, s * 0.22);
            let mut pts = Vec::new();
            for i in 0..=18 {
                let a = PI + (i as f32 / 18.0) * PI; // from left (180deg) over the top to right
                pts.push(c + Vec2::angled(a) * r);
            }
            painter.add(Shape::line(pts, PathStroke::new(sw, color)));
            // ear cups
            let left = Rect::from_center_size(Pos2::new(c.x - r, c.y + s * 0.22), Vec2::new(s * 0.42, s * 0.82));
            let right = Rect::from_center_size(Pos2::new(c.x + r, c.y + s * 0.22), Vec2::new(s * 0.42, s * 0.82));
            painter.rect_filled(left, CornerRadius::same((s * 0.2) as u8), color);
            painter.rect_filled(right, CornerRadius::same((s * 0.2) as u8), color);
        }
        DeviceKind::Controller => {
            let body = Rect::from_center_size(center, Vec2::new(s * 2.05, s * 1.28));
            painter.rect_stroke(body, CornerRadius::same((s * 0.62) as u8), stroke, StrokeKind::Inside);
            // d-pad on the left
            let dc = center + Vec2::new(-s * 0.5, 0.0);
            painter.line_segment([dc + Vec2::new(-s * 0.24, 0.0), dc + Vec2::new(s * 0.24, 0.0)], stroke);
            painter.line_segment([dc + Vec2::new(0.0, -s * 0.24), dc + Vec2::new(0.0, s * 0.24)], stroke);
            // buttons on the right
            painter.circle_filled(center + Vec2::new(s * 0.66, -s * 0.18), sw * 0.72, color);
            painter.circle_filled(center + Vec2::new(s * 0.44, s * 0.16), sw * 0.72, color);
        }
        DeviceKind::Other => {
            let body = Rect::from_center_size(center, Vec2::new(s * 1.25, s * 1.7));
            painter.rect_stroke(body, CornerRadius::same((s * 0.28) as u8), stroke, StrokeKind::Inside);
            // bolt
            let c = center;
            let b = s * 0.42;
            let bolt = vec![
                c + Vec2::new(b * 0.15, -b),
                c + Vec2::new(-b * 0.5, b * 0.12),
                c + Vec2::new(-b * 0.03, b * 0.12),
                c + Vec2::new(-b * 0.15, b),
                c + Vec2::new(b * 0.5, -b * 0.12),
                c + Vec2::new(b * 0.03, -b * 0.12),
            ];
            painter.add(Shape::convex_polygon(bolt, color, Stroke::NONE));
        }
    }
}

/// The gradient app tile with a bolt mark (header icon), coloured by the active accent. Uses the
/// same vivid gradient and bolt as the application/window icon, so all icons match.
pub fn draw_app_tile(painter: &Painter, rect: Rect, pal: &Palette) {
    let radius = CornerRadius::same((rect.width() * 0.28) as u8);
    // layered gradient: vivid accent colours, same as `theme::app_icon_rgba`
    let steps = 24;
    let (c1, c2, bolt_color) = theme::vivid_colors(pal.accent_kind);
    let base = theme::mix(c1, c2, 0.5);
    painter.rect_filled(rect, radius, base);
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let color = lerp_color(c1, c2, t);
        let alpha = (215.0 * (1.0 - (t - 0.55).abs() * 0.9)).clamp(0.0, 255.0) as u8;
        let c = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
        let r = Rect::from_min_max(
            Pos2::new(rect.left() + (rect.width() * 0.16 * t), rect.top() + rect.height() * 0.10 * t),
            Pos2::new(rect.right() - rect.width() * 0.10 * (1.0 - t), rect.bottom() - rect.height() * 0.10 * (1.0 - t)),
        );
        painter.rect_filled(r, CornerRadius::same((rect.width() * 0.24) as u8), c);
    }
    // highlight sheen + inner rim
    let sheen = Rect::from_min_size(rect.min, Vec2::new(rect.width(), rect.height() * 0.44));
    painter.rect_filled(sheen, radius, Color32::from_rgba_unmultiplied(255, 255, 255, 22));
    painter.rect_stroke(rect.shrink(0.5), radius, Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 46)), StrokeKind::Inside);
    // bolt glyph
    let c = rect.center();
    let s = rect.width() * 0.24;
    let bolt = vec![
        c + Vec2::new(s * 0.18, -s * 1.05),
        c + Vec2::new(-s * 0.62, s * 0.14),
        c + Vec2::new(-s * 0.08, s * 0.14),
        c + Vec2::new(-s * 0.20, s * 1.05),
        c + Vec2::new(s * 0.62, -s * 0.14),
        c + Vec2::new(s * 0.08, -s * 0.14),
    ];
    painter.add(Shape::convex_polygon(bolt, bolt_color, Stroke::NONE));
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// Title text helper (semibold via bold family).
pub fn title(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).font(theme::font_bold(size)).color(color)
}

/// Text using the bold font family.
pub fn strong(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).font(FontId::new(size, family_bold())).color(color)
}

/// Rounded icon badge (e.g. for a device icon in a list row).
pub fn draw_icon_badge(ui: &mut Ui, pal: &Palette, size: f32, kind: DeviceKind, tint: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same((size * 0.3) as u8),
        theme::fade(tint, 0.16),
        Stroke::new(1.0, theme::fade(tint, 0.35)),
        StrokeKind::Inside,
    );
    draw_kind_icon(painter, rect.center(), size * 0.5, kind, pal.text);
    resp
}

/// Thin progress bar line (as under the action buttons in the reference).
pub fn progress_line(ui: &mut Ui, pal: &Palette, frac: Option<f32>, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 10.0), Sense::hover());
    let bar = Rect::from_center_size(rect.center(), Vec2::new(width, 6.0));
    let painter = ui.painter();
    painter.rect(
        bar,
        CornerRadius::same(3),
        theme::fade(pal.nested_fill, 0.5),
        Stroke::new(1.0, pal.nested_stroke),
        StrokeKind::Inside,
    );
    if let Some(f) = frac {
        let f = f.clamp(0.0, 1.0);
        if f > 0.0 {
            let inner = bar.shrink(1.5);
            let w = (inner.width() * f).max(4.0);
            let fill = Rect::from_min_size(inner.min, Vec2::new(w, inner.height()));
            painter.rect_filled(fill, CornerRadius::same(2), pal.accent_blue);
        }
    }
}

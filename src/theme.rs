//! The look of the app: palette, fonts, icons and a few custom widgets.
//!
//! The interface is deliberately neutral grey so as not to skew the perception of shader colors.
//! The single accent marks what can be adjusted: sliders and their annotations in the code.

use bevy_egui::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin, Painter, Pos2,
    Rect, Response, RichText, Sense, Shadow, Shape, Stroke, StrokeKind, TextStyle, Ui, WidgetInfo, WidgetType, pos2,
    vec2,
};
use std::sync::Arc;

pub const BACKGROUND: Color32 = Color32::from_gray(15);
pub const CARD: Color32 = Color32::from_gray(25);
pub const RAISED: Color32 = Color32::from_gray(38);
pub const HOVER: Color32 = Color32::from_gray(52);
pub const LINE: Color32 = Color32::from_gray(44);
pub const TEXT: Color32 = Color32::from_rgb(232, 231, 227);
pub const MUTED: Color32 = Color32::from_rgb(158, 156, 151);
pub const ACCENT: Color32 = Color32::from_rgb(242, 193, 78);
pub const ON_ACCENT: Color32 = Color32::from_rgb(33, 25, 5);
pub const GOOD: Color32 = Color32::from_rgb(120, 200, 140);
pub const ERROR: Color32 = Color32::from_rgb(255, 122, 112);

pub const GAP: f32 = 8.0;
const RADIUS: u8 = 7;
const CARD_RADIUS: u8 = 12;

fn semibold_family() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn heading(text: impl Into<String>) -> RichText {
    RichText::new(text).font(FontId::new(17.0, semibold_family())).color(TEXT)
}

pub fn strong(text: impl Into<String>) -> RichText {
    RichText::new(text).font(FontId::new(13.5, semibold_family())).color(TEXT)
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.5).color(MUTED)
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(17.0, semibold_family())),
            (TextStyle::Body, FontId::proportional(13.5)),
            (TextStyle::Button, FontId::proportional(13.5)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(12.5)),
        ]
        .into();
        style.animation_time = 0.12;
        let s = &mut style.spacing;
        s.item_spacing = vec2(8.0, 8.0);
        s.button_padding = vec2(10.0, 5.0);
        s.interact_size.y = 28.0;
        s.slider_rail_height = 4.0;
        s.menu_margin = Margin::same(6);
        s.scroll = egui::style::ScrollStyle::thin();

        let v = &mut style.visuals;
        v.override_text_color = None;
        v.panel_fill = BACKGROUND;
        v.window_fill = CARD;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.window_corner_radius = CornerRadius::same(CARD_RADIUS);
        v.menu_corner_radius = CornerRadius::same(10);
        v.window_shadow = Shadow { offset: [0, 12], blur: 36, spread: 0, color: Color32::from_black_alpha(150) };
        v.popup_shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(120) };
        v.extreme_bg_color = BACKGROUND;
        v.weak_text_color = Some(MUTED);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.3);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        let w = &mut v.widgets;
        for (state, fill, text) in [
            (&mut w.noninteractive, CARD, TEXT),
            (&mut w.inactive, RAISED, TEXT),
            (&mut w.hovered, HOVER, Color32::WHITE),
            (&mut w.active, HOVER, Color32::WHITE),
            (&mut w.open, HOVER, Color32::WHITE),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::NONE;
            state.fg_stroke = Stroke::new(1.0, text);
            state.corner_radius = CornerRadius::same(RADIUS);
            state.expansion = 0.0;
        }
        w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    });
}

/// System fonts look native; if they are missing, egui's built-in ones remain.
fn fonts() -> FontDefinitions {
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| "C:/Windows".into()) + "/Fonts/";
    let load = |candidates: &[String]| candidates.iter().find_map(|p| std::fs::read(p).ok());
    let regular = load(&[windows.clone() + "segoeui.ttf", "/System/Library/Fonts/SFNS.ttf".into()]);
    let semibold = load(&[windows.clone() + "seguisb.ttf"]);
    let mono = load(&[windows + "CascadiaMono.ttf", "/System/Library/Fonts/SFNSMono.ttf".into()]);

    let mut fonts = FontDefinitions::default();
    let mut add = |family: FontFamily, name: &str, data: Option<Vec<u8>>| {
        if let Some(data) = data {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(data)));
            fonts.families.entry(family).or_default().insert(0, name.into());
        }
    };
    add(FontFamily::Proportional, "ui", regular);
    add(FontFamily::Monospace, "code", mono);
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    fonts.families.insert(semibold_family(), fallback);
    if let Some(data) = semibold {
        fonts.font_data.insert("ui-semibold".into(), Arc::new(FontData::from_owned(data)));
        fonts.families.get_mut(&semibold_family()).unwrap().insert(0, "ui-semibold".into());
    }
    fonts
}

/// The card that the window is made of.
pub fn card() -> Frame {
    Frame::new().fill(CARD).corner_radius(CARD_RADIUS)
}

/// Rounding for the top corners of an element that sits at the top of a card.
pub fn card_top() -> CornerRadius {
    CornerRadius { nw: CARD_RADIUS, ne: CARD_RADIUS, sw: 0, se: 0 }
}

// ---------------------------------------------------------------- icons

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Play,
    Pause,
    Restart,
    Expand,
    Collapse,
    Reset,
    Help,
    Folder,
    Save,
    Grid,
    Film,
    Close,
    Code,
}

/// Draws an icon in a 16×16 square around `center`, with no dependency on font glyphs.
fn paint_icon(painter: &Painter, center: Pos2, icon: Icon, color: Color32) {
    let at = |x: f32, y: f32| center + vec2(x - 8.0, y - 8.0);
    let stroke = Stroke::new(1.5, color);
    let line = |points: &[(f32, f32)]| {
        painter.add(Shape::line(points.iter().map(|p| at(p.0, p.1)).collect(), stroke));
    };
    let outline = |x0: f32, y0: f32, x1: f32, y1: f32, radius: f32| {
        painter.rect_stroke(Rect::from_min_max(at(x0, y0), at(x1, y1)), radius, stroke, StrokeKind::Middle);
    };
    match icon {
        Icon::Play => {
            painter.add(Shape::convex_polygon(vec![at(4.5, 2.5), at(13.5, 8.0), at(4.5, 13.5)], color, Stroke::NONE));
        }
        Icon::Pause => {
            for x in [4.0, 9.5] {
                painter.rect_filled(Rect::from_min_size(at(x, 3.0), vec2(2.8, 10.0)), 1.0, color);
            }
        }
        Icon::Restart => {
            painter.rect_filled(Rect::from_min_size(at(3.0, 3.0), vec2(2.0, 10.0)), 1.0, color);
            painter.add(Shape::convex_polygon(vec![at(13.0, 3.0), at(13.0, 13.0), at(5.8, 8.0)], color, Stroke::NONE));
        }
        Icon::Expand => {
            for (x, y, dx, dy) in [(2.5, 2.5, 1.0, 1.0), (13.5, 2.5, -1.0, 1.0), (2.5, 13.5, 1.0, -1.0), (13.5, 13.5, -1.0, -1.0)] {
                line(&[(x + dx * 3.5, y), (x, y), (x, y + dy * 3.5)]);
            }
        }
        Icon::Collapse => {
            for (x, y, dx, dy) in [(6.0, 6.0, -1.0, -1.0), (10.0, 6.0, 1.0, -1.0), (6.0, 10.0, -1.0, 1.0), (10.0, 10.0, 1.0, 1.0)] {
                line(&[(x + dx * 3.5, y), (x, y), (x, y + dy * 3.5)]);
            }
        }
        Icon::Reset => {
            let arc = (0..=20).map(|i| {
                let angle = (-150.0 + i as f32 * 14.5f32).to_radians();
                at(8.0 + 5.0 * angle.cos(), 8.0 + 5.0 * angle.sin())
            });
            painter.add(Shape::line(arc.collect(), stroke));
            line(&[(3.2, 2.2), (3.4, 5.6), (6.8, 5.6)]);
        }
        Icon::Help => {
            painter.circle_stroke(center, 6.3, stroke);
            painter.text(center, Align2::CENTER_CENTER, "?", FontId::new(10.5, semibold_family()), color);
        }
        Icon::Folder => line(&[(2.0, 12.8), (2.0, 3.5), (6.2, 3.5), (7.8, 5.3), (14.0, 5.3), (14.0, 12.8), (2.0, 12.8), (2.0, 11.0)]),
        Icon::Save => {
            line(&[(8.0, 2.0), (8.0, 10.0)]);
            line(&[(4.8, 7.0), (8.0, 10.2), (11.2, 7.0)]);
            line(&[(2.5, 10.5), (2.5, 13.5), (13.5, 13.5), (13.5, 10.5)]);
        }
        Icon::Grid => {
            for (x, y) in [(2.5, 2.5), (9.5, 2.5), (2.5, 9.5), (9.5, 9.5)] {
                outline(x, y, x + 4.0, y + 4.0, 1.0);
            }
        }
        Icon::Film => {
            outline(1.8, 4.0, 10.3, 12.0, 2.0);
            painter.add(Shape::convex_polygon(vec![at(11.4, 7.2), at(14.6, 4.8), at(14.6, 11.2), at(11.4, 8.8)], color, Stroke::NONE));
        }
        Icon::Close => {
            line(&[(4.0, 4.0), (12.0, 12.0)]);
            line(&[(12.0, 4.0), (4.0, 12.0)]);
        }
        Icon::Code => {
            line(&[(5.5, 4.0), (1.8, 8.0), (5.5, 12.0)]);
            line(&[(10.5, 4.0), (14.2, 8.0), (10.5, 12.0)]);
        }
    }
}

// ---------------------------------------------------------------- widgets

fn focus_ring(ui: &Ui, response: &Response, radius: u8) {
    if response.has_focus() {
        ui.painter().rect_stroke(response.rect.expand(2.0), radius + 2, Stroke::new(1.5, ACCENT), StrokeKind::Middle);
    }
}

/// Square icon button. `name` is read by assistive technologies and shown in the tooltip with `keys`.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str, keys: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(30.0, 28.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), name));
    let lit = response.hovered() || response.has_focus();
    if lit {
        ui.painter().rect_filled(rect, RADIUS, if response.is_pointer_button_down_on() { HOVER } else { RAISED });
    }
    let color = if lit { Color32::WHITE } else { MUTED };
    paint_icon(ui.painter(), rect.center(), icon, color);
    focus_ring(ui, &response, RADIUS);
    let hint = if keys.is_empty() { name.to_string() } else { format!("{name}  ({keys})") };
    response.on_hover_text(hint)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    /// No background, for the toolbar.
    Quiet,
    /// The main action.
    Primary,
}

/// Button with an icon and text.
pub fn action_button(ui: &mut Ui, icon: Icon, label: &str, tone: Tone) -> Response {
    let family = if tone == Tone::Primary { semibold_family() } else { FontFamily::Proportional };
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::new(13.5, family), Color32::PLACEHOLDER);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 42.0, 30.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let lit = response.hovered() || response.has_focus();
    let (fill, text) = match tone {
        _ if !ui.is_enabled() => (RAISED, MUTED),
        Tone::Primary => (if lit { ACCENT.lerp_to_gamma(Color32::WHITE, 0.25) } else { ACCENT }, ON_ACCENT),
        Tone::Quiet => (if lit { RAISED } else { Color32::TRANSPARENT }, TEXT),
    };
    ui.painter().rect_filled(rect, RADIUS, fill);
    paint_icon(ui.painter(), pos2(rect.left() + 18.0, rect.center().y), icon, text);
    let at = pos2(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, text);
    focus_ring(ui, &response, RADIUS);
    response
}

pub fn switch(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(36.0, 20.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *on, name));
    let t = ui.ctx().animate_bool_responsive(response.id, *on);
    let off = if response.hovered() { Color32::from_gray(74) } else { Color32::from_gray(62) };
    ui.painter().rect_filled(rect, 10.0, off.lerp_to_gamma(ACCENT, t));
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    ui.painter().circle_filled(pos2(x, rect.center().y), 7.0, TEXT.lerp_to_gamma(ON_ACCENT, t));
    focus_ring(ui, &response, 10);
    response
}

/// A one-of-several switch on a shared backing.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) {
    Frame::new().fill(BACKGROUND).corner_radius(RADIUS + 2).inner_margin(2).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (option, label) in options {
                let chosen = value == option;
                let text = RichText::new(*label).color(if chosen { Color32::WHITE } else { MUTED });
                let fill = if chosen { HOVER } else { Color32::TRANSPARENT };
                let button = egui::Button::new(text).fill(fill).min_size(vec2(44.0, 26.0));
                let response = ui.add(button);
                response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, chosen, *label));
                if response.clicked() {
                    *value = *option;
                }
            }
        });
    });
}

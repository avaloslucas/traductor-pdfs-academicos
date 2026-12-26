use crate::config::ThemeSpec;
use eframe::egui::{
    self, pos2, vec2, Color32, CornerRadius, FontFamily, FontId, Margin, Rect, Response, RichText,
    Sense, Shape, Stroke, StrokeKind, TextStyle, Ui, Vec2,
};

// Modern dark minimalist palette (Linear / macOS inspired)
pub const BG_CANVAS: Color32 = Color32::from_rgb(13, 15, 19);
pub const BG_SURFACE: Color32 = Color32::from_rgb(20, 23, 29);
pub const BG_SURFACE_ALT: Color32 = Color32::from_rgb(27, 31, 40);
pub const BG_INPUT: Color32 = Color32::from_rgb(15, 17, 22);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(38, 43, 54);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(62, 71, 88);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(236, 239, 244);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(154, 164, 178);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(104, 116, 134);

pub const ACCENT: Color32 = Color32::from_rgb(47, 129, 247);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(24, 46, 78);

pub const OK: Color32 = Color32::from_rgb(52, 211, 153);
pub const OK_BG: Color32 = Color32::from_rgb(16, 41, 33);
pub const OK_BORDER: Color32 = Color32::from_rgb(31, 94, 72);

pub const WARN: Color32 = Color32::from_rgb(251, 191, 36);
pub const WARN_BG: Color32 = Color32::from_rgb(46, 36, 16);
pub const WARN_BORDER: Color32 = Color32::from_rgb(107, 79, 24);

pub const ERR: Color32 = Color32::from_rgb(248, 113, 113);
pub const ERR_BG: Color32 = Color32::from_rgb(46, 20, 24);
pub const ERR_BORDER: Color32 = Color32::from_rgb(110, 37, 45);

pub const TEAL: Color32 = Color32::from_rgb(94, 210, 175);

pub fn apply_modern_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = vec2(8.0, 7.0);
    style.spacing.button_padding = vec2(10.0, 5.0);
    style.spacing.interact_size = vec2(32.0, 26.0);
    style.spacing.window_margin = Margin::same(16);
    style.spacing.combo_height = 240.0;

    style.text_styles = [
        (TextStyle::Heading, FontId::new(15.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(12.5, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(11.5, FontFamily::Monospace)),
    ]
    .into();

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG_CANVAS;
    v.window_fill = BG_SURFACE;
    v.extreme_bg_color = BG_INPUT;
    v.faint_bg_color = Color32::from_rgb(24, 28, 36);
    v.window_corner_radius = CornerRadius::same(12);
    v.window_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    v.override_text_color = Some(TEXT_PRIMARY);
    v.selection.bg_fill = ACCENT_SOFT;
    v.selection.stroke = Stroke::new(1.0, ACCENT);

    v.widgets.noninteractive.bg_fill = BG_SURFACE;
    v.widgets.noninteractive.weak_bg_fill = BG_SURFACE;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    v.widgets.inactive.bg_fill = BG_SURFACE_ALT;
    v.widgets.inactive.weak_bg_fill = BG_SURFACE_ALT;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_SUBTLE);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    v.widgets.inactive.corner_radius = CornerRadius::same(6);

    v.widgets.hovered.bg_fill = Color32::from_rgb(35, 41, 53);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(35, 41, 53);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.hovered.corner_radius = CornerRadius::same(6);

    v.widgets.active.bg_fill = ACCENT_SOFT;
    v.widgets.active.weak_bg_fill = ACCENT_SOFT;
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.active.corner_radius = CornerRadius::same(6);

    style.visuals = v;
    ctx.set_style(style);
}

pub fn card<R>(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::NONE
        .fill(BG_SURFACE)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(13))
        .show(ui, add_contents)
        .inner
}

pub fn section_title(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).strong().size(13.0).color(TEXT_PRIMARY));
}

pub fn primary_button(ui: &mut Ui, enabled: bool, label: &str, min_size: Vec2) -> Response {
    let fill = if enabled { ACCENT } else { BG_SURFACE_ALT };
    let text_col = if enabled { Color32::WHITE } else { TEXT_MUTED };
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).strong().color(text_col))
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(7))
            .min_size(min_size),
    )
}

pub fn secondary_button(ui: &mut Ui, enabled: bool, label: &str) -> Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).color(if enabled { TEXT_PRIMARY } else { TEXT_MUTED }))
            .fill(BG_SURFACE_ALT)
            .stroke(Stroke::new(1.0, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(6)),
    )
}

pub fn ghost_button(ui: &mut Ui, enabled: bool, label: &str) -> Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).small().color(if enabled { TEXT_SECONDARY } else { TEXT_MUTED }))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(5)),
    )
}

pub fn danger_button(ui: &mut Ui, enabled: bool, label: &str) -> Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).strong().color(if enabled { ERR } else { TEXT_MUTED }))
            .fill(ERR_BG)
            .stroke(Stroke::new(1.0, ERR_BORDER))
            .corner_radius(CornerRadius::same(7))
            .min_size(vec2(108.0, 30.0)),
    )
}

pub fn status_dot(ui: &mut Ui, color: Color32, halo: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 12.0), Sense::hover());
    let c = rect.center();
    if halo {
        ui.painter().circle_filled(c, 5.0, color.gamma_multiply(0.22));
    }
    ui.painter().circle_filled(c, 3.2, color);
}

pub fn icon_check(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
    let p = |x: f32, y: f32| pos2(rect.left() + rect.width() * x, rect.top() + rect.height() * y);
    ui.painter().add(Shape::line(
        vec![p(0.18, 0.55), p(0.42, 0.78), p(0.84, 0.26)],
        Stroke::new(1.8, color),
    ));
}

pub fn icon_cross(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
    let r = rect.shrink(2.8);
    ui.painter().line_segment([r.left_top(), r.right_bottom()], Stroke::new(1.7, color));
    ui.painter().line_segment([r.right_top(), r.left_bottom()], Stroke::new(1.7, color));
}

pub fn icon_dash(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
    let y = rect.center().y;
    ui.painter().line_segment(
        [pos2(rect.left() + 2.5, y), pos2(rect.right() - 2.5, y)],
        Stroke::new(1.6, color),
    );
}

pub fn icon_resumed(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
    let p = |x: f32, y: f32| pos2(rect.left() + rect.width() * x, rect.top() + rect.height() * y);
    let st = Stroke::new(1.5, color);
    ui.painter().add(Shape::line(vec![p(0.16, 0.28), p(0.44, 0.50), p(0.16, 0.72)], st));
    ui.painter().add(Shape::line(vec![p(0.54, 0.28), p(0.82, 0.50), p(0.54, 0.72)], st));
}

pub fn icon_pending_ring(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
    ui.painter().circle_stroke(rect.center(), 4.2, Stroke::new(1.4, TEXT_MUTED));
}

pub fn slim_progress_bar(ui: &mut Ui, progress: f32, fill: Color32, width: f32, height: f32) {
    let p = progress.clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width.max(40.0), height), Sense::hover());
    let r = CornerRadius::same((height / 2.0).round() as u8);
    ui.painter().rect_filled(rect, r, BG_INPUT);
    ui.painter().rect_stroke(rect, r, Stroke::new(1.0, BORDER_SUBTLE), StrokeKind::Inside);
    if p > 0.005 {
        let fill_w = (rect.width() * p).max(height);
        let fill_rect = Rect::from_min_size(rect.min, vec2(fill_w.min(rect.width()), rect.height()));
        ui.painter().rect_filled(fill_rect, r, fill);
    }
}

pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut Ui,
    enabled: bool,
    current: &mut T,
    options: &[(T, &str, &str)],
) -> bool {
    let mut changed = false;
    egui::Frame::NONE
        .fill(BG_INPUT)
        .stroke(Stroke::new(1.0, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for &(val, label, tip) in options {
                    let selected = *current == val;
                    let fill = if selected { ACCENT_SOFT } else { Color32::TRANSPARENT };
                    let stroke = if selected { Stroke::new(1.0, ACCENT) } else { Stroke::NONE };
                    let col = if selected {
                        Color32::WHITE
                    } else if enabled {
                        TEXT_SECONDARY
                    } else {
                        TEXT_MUTED
                    };
                    let resp = ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(RichText::new(label).small().color(col))
                                .fill(fill)
                                .stroke(stroke)
                                .corner_radius(CornerRadius::same(5))
                                .min_size(vec2(64.0, 22.0)),
                        )
                        .on_hover_text(tip);
                    if resp.clicked() && !selected {
                        *current = val;
                        changed = true;
                    }
                }
            });
        });
    changed
}

pub fn pdf_dropzone(
    ui: &mut Ui,
    enabled: bool,
    file_hovered: bool,
    hover_title: &str,
    idle_title: &str,
    subtitle: &str,
) -> Response {
    let desired = vec2(ui.available_width(), 68.0);
    let (rect, resp) = ui.allocate_exact_size(desired, if enabled { Sense::click() } else { Sense::hover() });
    let active = file_hovered || resp.hovered();
    let fill = if file_hovered {
        ACCENT_SOFT.gamma_multiply(0.65)
    } else if resp.hovered() && enabled {
        Color32::from_rgb(20, 24, 33)
    } else {
        BG_INPUT
    };
    let border = if file_hovered {
        Stroke::new(1.8, ACCENT)
    } else if resp.hovered() && enabled {
        Stroke::new(1.2, BORDER_STRONG)
    } else {
        Stroke::new(1.0, BORDER_SUBTLE)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    painter.rect_stroke(rect, CornerRadius::same(8), border, StrokeKind::Inside);

    // Draw small upload/document arrow icon
    let cx = rect.center().x;
    let icon_y = rect.top() + 20.0;
    let ic = if active { ACCENT } else { TEXT_SECONDARY };
    painter.line_segment([pos2(cx, icon_y + 6.0), pos2(cx, icon_y - 6.0)], Stroke::new(1.8, ic));
    painter.add(Shape::line(
        vec![pos2(cx - 5.0, icon_y - 1.0), pos2(cx, icon_y - 6.0), pos2(cx + 5.0, icon_y - 1.0)],
        Stroke::new(1.8, ic),
    ));
    painter.line_segment([pos2(cx - 8.0, icon_y + 9.0), pos2(cx + 8.0, icon_y + 9.0)], Stroke::new(1.6, ic));

    painter.text(
        pos2(cx, rect.top() + 41.0),
        egui::Align2::CENTER_CENTER,
        if file_hovered { hover_title } else { idle_title },
        FontId::new(12.5, FontFamily::Proportional),
        if active { Color32::WHITE } else { TEXT_PRIMARY },
    );
    painter.text(
        pos2(cx, rect.top() + 56.0),
        egui::Align2::CENTER_CENTER,
        subtitle,
        FontId::new(10.5, FontFamily::Proportional),
        TEXT_MUTED,
    );
    resp
}

pub fn theme_swatch_card(
    ui: &mut Ui,
    theme: &ThemeSpec,
    display_name: &str,
    display_desc: &str,
    selected: bool,
    enabled: bool,
    width: f32,
) -> Response {
    let desired = vec2(width, 50.0);
    let (rect, resp) = ui.allocate_exact_size(desired, if enabled { Sense::click() } else { Sense::hover() });
    let painter = ui.painter();

    let bg = if selected {
        ACCENT_SOFT.gamma_multiply(0.55)
    } else if resp.hovered() && enabled {
        Color32::from_rgb(31, 36, 47)
    } else {
        BG_SURFACE_ALT
    };
    let border = if selected {
        Stroke::new(1.6, ACCENT)
    } else if resp.hovered() && enabled {
        Stroke::new(1.0, BORDER_STRONG)
    } else {
        Stroke::new(1.0, BORDER_SUBTLE)
    };
    painter.rect_filled(rect, CornerRadius::same(7), bg);
    painter.rect_stroke(rect, CornerRadius::same(7), border, StrokeKind::Inside);

    // Mini book-page preview (32x18)
    let surf = Color32::from_rgb(theme.surface_bg[0], theme.surface_bg[1], theme.surface_bg[2]);
    let side = Color32::from_rgb(theme.sidebar_bg[0], theme.sidebar_bg[1], theme.sidebar_bg[2]);
    let acc = Color32::from_rgb(theme.accent[0], theme.accent[1], theme.accent[2]);
    let txt = Color32::from_rgb(theme.text[0], theme.text[1], theme.text[2]);

    let preview = Rect::from_min_size(pos2(rect.left() + 8.0, rect.top() + 7.0), vec2(32.0, 18.0));
    painter.rect_filled(preview, CornerRadius::same(3), surf);
    let side_r = Rect::from_min_size(preview.min, vec2(8.0, preview.height()));
    painter.rect_filled(side_r, CornerRadius::same(2), side);
    // Simulated lines + accent bar
    painter.line_segment(
        [pos2(preview.left() + 11.0, preview.top() + 5.0), pos2(preview.right() - 5.0, preview.top() + 5.0)],
        Stroke::new(2.0, acc),
    );
    painter.line_segment(
        [pos2(preview.left() + 11.0, preview.top() + 10.0), pos2(preview.right() - 4.0, preview.top() + 10.0)],
        Stroke::new(1.4, txt.gamma_multiply(0.7)),
    );
    painter.line_segment(
        [pos2(preview.left() + 11.0, preview.top() + 14.0), pos2(preview.right() - 9.0, preview.top() + 14.0)],
        Stroke::new(1.4, txt.gamma_multiply(0.45)),
    );
    painter.rect_stroke(
        preview,
        CornerRadius::same(3),
        Stroke::new(0.9, Color32::from_rgba_unmultiplied(140, 150, 170, 90)),
        StrokeKind::Inside,
    );

    // Blue selected checkmark badge at top-right
    if selected {
        let bc = pos2(rect.right() - 12.0, rect.top() + 12.0);
        painter.circle_filled(bc, 6.5, ACCENT);
        painter.add(Shape::line(
            vec![
                pos2(bc.x - 3.0, bc.y + 0.2),
                pos2(bc.x - 0.8, bc.y + 2.4),
                pos2(bc.x + 3.2, bc.y - 2.2),
            ],
            Stroke::new(1.5, Color32::WHITE),
        ));
    }

    // Theme short name at bottom
    painter.text(
        pos2(rect.left() + 8.0, rect.bottom() - 12.0),
        egui::Align2::LEFT_CENTER,
        display_name,
        FontId::new(11.0, FontFamily::Proportional),
        if selected { Color32::WHITE } else { TEXT_PRIMARY },
    );

    resp.on_hover_text(format!("{display_name}\n{display_desc}"))
}

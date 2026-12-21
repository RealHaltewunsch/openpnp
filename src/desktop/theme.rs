//! Shared OpenPnP desktop palette, fonts and dock styling.

use std::sync::Arc;

use eframe::egui::{self, Color32};

pub(super) const BACKGROUND: Color32 = Color32::from_rgb(15, 20, 26);
pub(super) const SURFACE: Color32 = Color32::from_rgb(23, 31, 40);
pub(super) const TEXT: Color32 = Color32::from_rgb(230, 238, 242);
pub(super) const MUTED: Color32 = Color32::from_rgb(149, 169, 181);
pub(super) const TEAL: Color32 = Color32::from_rgb(88, 220, 187);
pub(super) const AMBER: Color32 = Color32::from_rgb(242, 187, 98);

const DIVIDER: Color32 = Color32::from_rgb(36, 48, 60);
const TAB_ACTIVE: Color32 = Color32::from_rgb(31, 43, 55);
const TAB_HOVERED: Color32 = Color32::from_rgb(28, 39, 51);
const BUTTON: Color32 = Color32::from_rgb(31, 43, 55);
const BUTTON_HOVERED: Color32 = Color32::from_rgb(40, 56, 71);
const BUTTON_ACTIVE: Color32 = Color32::from_rgb(45, 74, 80);
const FAINT_BG: Color32 = Color32::from_rgb(27, 36, 46);
const SEPARATOR: Color32 = Color32::from_rgb(45, 60, 74);

pub(super) fn apply_theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "Atkinson Hyperlegible Next".into(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "fonts/AtkinsonHyperlegibleNext.ttf"
        ))),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "Atkinson Hyperlegible Next".into());
    ctx.set_fonts(fonts);

    // Without an explicit theme preference the first frame follows the OS
    // theme, which would replace the dark visuals with the default light
    // widget style on a light Windows desktop.
    ctx.set_theme(egui::Theme::Dark);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = SURFACE;
    visuals.window_fill = SURFACE;
    visuals.extreme_bg_color = BACKGROUND;
    visuals.faint_bg_color = FAINT_BG;
    visuals.code_bg_color = BACKGROUND;
    visuals.window_stroke = egui::Stroke::new(1.0, DIVIDER);
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = Color32::from_rgb(36, 82, 82);
    visuals.selection.stroke = egui::Stroke::new(1.0, TEXT);
    visuals.hyperlink_color = TEAL;

    visuals.widgets.noninteractive.bg_fill = SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = SURFACE;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, DIVIDER);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, MUTED);
    visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(4);

    visuals.widgets.inactive.bg_fill = BUTTON;
    visuals.widgets.inactive.weak_bg_fill = BUTTON;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, DIVIDER);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT);
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(4);

    visuals.widgets.hovered.bg_fill = BUTTON_HOVERED;
    visuals.widgets.hovered.weak_bg_fill = BUTTON_HOVERED;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, TEAL);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, TEXT);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(4);

    visuals.widgets.active.bg_fill = BUTTON_ACTIVE;
    visuals.widgets.active.weak_bg_fill = BUTTON_ACTIVE;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, TEAL);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, TEXT);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(4);

    visuals.widgets.open.bg_fill = BUTTON_HOVERED;
    visuals.widgets.open.weak_bg_fill = BUTTON_HOVERED;
    visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, TEAL);
    visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0, TEXT);
    visuals.widgets.open.corner_radius = egui::CornerRadius::same(4);

    ctx.set_visuals(visuals);
}

pub(super) fn dock_style(egui_style: &egui::Style) -> egui_dock::Style {
    let mut style = egui_dock::Style::from_egui(egui_style);

    style.dock_area_padding = Some(egui::Margin::same(8));
    style.main_surface_border_stroke = egui::Stroke::new(1.0, DIVIDER);
    style.main_surface_border_rounding = egui::CornerRadius::same(6);

    style.separator.width = 2.0;
    style.separator.extra_interact_width = 4.0;
    style.separator.color_idle = SEPARATOR;
    style.separator.color_hovered = TEAL;
    style.separator.color_dragged = AMBER;

    style.tab_bar.bg_fill = BACKGROUND;
    style.tab_bar.height = 28.0;
    style.tab_bar.hline_color = DIVIDER;
    style.tab_bar.corner_radius = egui::CornerRadius::same(4);

    let active = egui_dock::TabInteractionStyle {
        outline_color: TEAL,
        corner_radius: egui::CornerRadius::same(4),
        bg_fill: TAB_ACTIVE,
        text_color: TEXT,
    };
    let inactive = egui_dock::TabInteractionStyle {
        outline_color: DIVIDER,
        corner_radius: egui::CornerRadius::same(4),
        bg_fill: BACKGROUND,
        text_color: MUTED,
    };
    let focused = egui_dock::TabInteractionStyle {
        outline_color: TEAL,
        corner_radius: egui::CornerRadius::same(4),
        bg_fill: TAB_ACTIVE,
        text_color: TEXT,
    };
    let hovered = egui_dock::TabInteractionStyle {
        outline_color: TEAL,
        corner_radius: egui::CornerRadius::same(4),
        bg_fill: TAB_HOVERED,
        text_color: TEXT,
    };
    style.tab.active = active.clone();
    style.tab.active_with_kb_focus = active;
    style.tab.inactive = inactive.clone();
    style.tab.inactive_with_kb_focus = inactive;
    style.tab.focused = focused.clone();
    style.tab.focused_with_kb_focus = focused;
    style.tab.hovered = hovered;
    style.tab.minimum_width = Some(48.0);
    style.tab.tab_body.bg_fill = SURFACE;
    style.tab.tab_body.inner_margin = egui::Margin::same(10);
    style.tab.tab_body.stroke = egui::Stroke::new(1.0, DIVIDER);
    style.tab.tab_body.corner_radius = egui::CornerRadius::same(4);

    style.buttons.close_tab_color = MUTED;
    style.buttons.close_tab_active_color = TEXT;
    style.buttons.close_tab_bg_fill = BACKGROUND;
    style.buttons.add_tab_color = MUTED;
    style.buttons.add_tab_active_color = TEXT;
    style.buttons.add_tab_bg_fill = BACKGROUND;
    style.buttons.add_tab_border_color = DIVIDER;
    style.buttons.close_all_tabs_color = MUTED;
    style.buttons.close_all_tabs_active_color = TEXT;
    style.buttons.close_all_tabs_bg_fill = BACKGROUND;
    style.buttons.close_all_tabs_border_color = DIVIDER;
    style.buttons.close_all_tabs_disabled_color = DIVIDER;
    style.buttons.collapse_tabs_color = MUTED;
    style.buttons.collapse_tabs_active_color = TEXT;
    style.buttons.collapse_tabs_bg_fill = BACKGROUND;
    style.buttons.collapse_tabs_border_color = DIVIDER;
    style.buttons.minimize_window_color = MUTED;
    style.buttons.minimize_window_active_color = TEXT;
    style.buttons.minimize_window_bg_fill = BACKGROUND;
    style.buttons.minimize_window_border_color = DIVIDER;

    style.overlay.selection_color = TEAL.linear_multiply(0.35);
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_style_uses_the_openpnp_palette() {
        let style = dock_style(&egui::Style::default());
        assert_eq!(style.dock_area_padding, Some(egui::Margin::same(8)));
        assert_eq!(style.separator.width, 2.0);
        assert_eq!(style.separator.color_idle, SEPARATOR);
        assert_eq!(style.separator.color_hovered, TEAL);
        assert_eq!(style.tab_bar.bg_fill, BACKGROUND);
        assert_eq!(style.tab_bar.height, 28.0);
        assert_eq!(style.tab.active.bg_fill, TAB_ACTIVE);
        assert_eq!(style.tab.active.outline_color, TEAL);
        assert_eq!(style.tab.active.text_color, TEXT);
        assert_eq!(style.tab.inactive.bg_fill, BACKGROUND);
        assert_eq!(style.tab.inactive.outline_color, DIVIDER);
        assert_eq!(style.tab.inactive.text_color, MUTED);
        assert_eq!(style.tab.hovered.bg_fill, TAB_HOVERED);
        assert_eq!(style.tab.hovered.text_color, TEXT);
        assert_eq!(style.tab.minimum_width, Some(48.0));
        assert_eq!(style.tab.tab_body.bg_fill, SURFACE);
        assert_eq!(style.tab.tab_body.inner_margin, egui::Margin::same(10));
        assert_eq!(style.buttons.close_tab_color, MUTED);
        assert_eq!(style.buttons.close_tab_active_color, TEXT);
        assert_eq!(style.buttons.close_tab_bg_fill, BACKGROUND);
        assert_eq!(style.buttons.close_all_tabs_bg_fill, BACKGROUND);
        assert_eq!(style.buttons.collapse_tabs_color, MUTED);
        assert_eq!(style.buttons.collapse_tabs_bg_fill, BACKGROUND);
    }

    #[test]
    fn apply_theme_forces_dark_theme_and_widget_palette() {
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        assert_eq!(ctx.theme(), egui::Theme::Dark);
        let style = ctx.style();
        let visuals = &style.visuals;
        assert_eq!(visuals.panel_fill, SURFACE);
        assert_eq!(visuals.window_fill, SURFACE);
        assert_eq!(visuals.extreme_bg_color, BACKGROUND);
        assert_eq!(visuals.faint_bg_color, FAINT_BG);
        assert_eq!(visuals.override_text_color, Some(TEXT));
        assert_eq!(visuals.widgets.noninteractive.fg_stroke.color, MUTED);
        assert_eq!(visuals.widgets.inactive.weak_bg_fill, BUTTON);
        assert_eq!(visuals.widgets.inactive.fg_stroke.color, TEXT);
        assert_eq!(visuals.widgets.hovered.weak_bg_fill, BUTTON_HOVERED);
        assert_eq!(visuals.widgets.hovered.fg_stroke.color, TEXT);
        assert_eq!(visuals.widgets.active.weak_bg_fill, BUTTON_ACTIVE);
        assert_eq!(visuals.widgets.open.weak_bg_fill, BUTTON_HOVERED);
    }
}

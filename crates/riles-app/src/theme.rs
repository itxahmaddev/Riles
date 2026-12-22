//! Colors, spacing and fonts, following the WinUI values the Files app uses.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
    Theme, Visuals,
};
use std::sync::Arc;

pub const TAB_BAR_HEIGHT: f32 = 40.0;
pub const NAV_BAR_HEIGHT: f32 = 48.0;
pub const TOOLBAR_HEIGHT: f32 = 46.0;
pub const STATUS_BAR_HEIGHT: f32 = 32.0;
pub const SIDEBAR_ITEM_HEIGHT: f32 = 32.0;

pub struct Colors {
    /// Title bar, standing in for the Mica backdrop.
    pub mica: Color32,
    /// Active tab, navigation bar and sidebar.
    pub chrome: Color32,
    /// The command toolbar, info pane and cards.
    pub card: Color32,
    pub file_area: Color32,
    pub stroke: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub icon_base: Color32,
    pub icon_alt: Color32,
    pub critical: Color32,
}

const LIGHT: Colors = Colors {
    mica: Color32::from_rgb(232, 232, 232),
    chrome: Color32::from_rgb(243, 243, 243),
    card: Color32::from_rgb(249, 249, 249),
    file_area: Color32::from_rgb(252, 252, 252),
    stroke: Color32::from_rgb(229, 229, 229),
    text: Color32::from_rgb(27, 27, 27),
    text_secondary: Color32::from_rgb(96, 96, 96),
    hover: Color32::from_black_alpha(10),
    selected: Color32::from_black_alpha(17),
    accent: Color32::from_rgb(0, 95, 184),
    on_accent: Color32::WHITE,
    icon_base: Color32::from_rgba_premultiplied(19, 19, 19, 219),
    icon_alt: Color32::from_rgba_premultiplied(96, 96, 96, 102),
    critical: Color32::from_rgb(196, 43, 28),
};

const DARK: Colors = Colors {
    mica: Color32::from_rgb(32, 32, 32),
    chrome: Color32::from_rgb(44, 44, 44),
    card: Color32::from_rgb(43, 43, 43),
    file_area: Color32::from_rgb(39, 39, 39),
    stroke: Color32::from_rgb(58, 58, 58),
    text: Color32::WHITE,
    text_secondary: Color32::from_rgb(197, 197, 197),
    hover: Color32::from_rgba_premultiplied(14, 14, 14, 14),
    selected: Color32::from_rgba_premultiplied(22, 22, 22, 22),
    accent: Color32::from_rgb(96, 205, 255),
    on_accent: Color32::BLACK,
    icon_base: Color32::from_rgba_premultiplied(206, 206, 206, 219),
    icon_alt: Color32::from_rgba_premultiplied(9, 9, 9, 102),
    critical: Color32::from_rgb(255, 153, 164),
};

pub fn colors(visuals: &Visuals) -> &'static Colors {
    if visuals.dark_mode { &DARK } else { &LIGHT }
}

fn visuals(theme: Theme) -> Visuals {
    let (mut visuals, c) = match theme {
        Theme::Light => (Visuals::light(), &LIGHT),
        Theme::Dark => (Visuals::dark(), &DARK),
    };
    visuals.panel_fill = c.chrome;
    visuals.window_fill = c.card;
    visuals.window_stroke = Stroke::new(1.0, c.stroke);
    visuals.extreme_bg_color = c.file_area;
    visuals.faint_bg_color = c.hover;
    visuals.error_fg_color = c.critical;
    visuals.hyperlink_color = c.accent;
    visuals.selection.bg_fill = c.accent.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0, c.accent);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(8);
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.fg_stroke.color = c.text;
    widgets.noninteractive.bg_stroke.color = c.stroke;
    for (state, fill) in [
        (&mut widgets.inactive, c.selected),
        (&mut widgets.hovered, c.hover),
        (&mut widgets.active, c.selected),
        (&mut widgets.open, c.selected),
    ] {
        state.corner_radius = CornerRadius::same(4);
        state.fg_stroke.color = c.text;
        state.weak_bg_fill = fill;
        state.bg_fill = fill;
        state.bg_stroke = Stroke::NONE;
        state.expansion = 0.0;
    }
    visuals
}

pub fn install(ctx: &egui::Context) {
    for theme in [Theme::Light, Theme::Dark] {
        ctx.set_visuals_of(theme, visuals(theme));
    }
    ctx.all_styles_mut(|style| {
        // Otherwise clicks on a file name would select its text instead of the row.
        style.interaction.selectable_labels = false;
        style.spacing.item_spacing = egui::vec2(8.0, 4.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 28.0;
        for (name, size) in [
            (TextStyle::Body, 14.0),
            (TextStyle::Button, 14.0),
            (TextStyle::Small, 12.0),
            (TextStyle::Heading, 20.0),
        ] {
            style
                .text_styles
                .insert(name, FontId::new(size, FontFamily::Proportional));
        }
    });
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
}

/// Uses the Windows UI font when it is installed, as Files does.
pub fn install_fonts(ctx: &egui::Context) {
    let Some(windows) = std::env::var_os("WINDIR") else {
        return;
    };
    let Ok(bytes) = std::fs::read(std::path::Path::new(&windows).join("Fonts/segoeui.ttf")) else {
        return;
    };
    let mut fonts = FontDefinitions::default();
    fonts
        .font_data
        .insert("segoe".to_owned(), Arc::new(FontData::from_owned(bytes)));
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "segoe".to_owned());
    ctx.set_fonts(fonts);
}

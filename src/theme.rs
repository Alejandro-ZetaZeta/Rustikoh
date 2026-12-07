use egui::{Color32, CornerRadius, Stroke, Theme, ThemePreference};
use egui_term::{ColorPalette, TerminalTheme};

pub fn apply(ctx: &egui::Context, dark: bool) {
    let (panel, raised, border, text, muted, accent, error, warn) = if dark {
        (
            Color32::from_rgb(19, 19, 22),
            Color32::from_rgb(28, 28, 33),
            Color32::from_rgb(43, 43, 50),
            Color32::from_rgb(229, 229, 234),
            Color32::from_rgb(145, 145, 158),
            Color32::from_rgb(124, 108, 255),
            Color32::from_rgb(224, 108, 117),
            Color32::from_rgb(229, 192, 123),
        )
    } else {
        (
            Color32::from_rgb(246, 246, 248),
            Color32::from_rgb(236, 236, 240),
            Color32::from_rgb(212, 212, 220),
            Color32::from_rgb(29, 29, 34),
            Color32::from_rgb(104, 104, 116),
            Color32::from_rgb(91, 91, 214),
            Color32::from_rgb(197, 48, 48),
            Color32::from_rgb(154, 103, 0),
        )
    };

    let egui_theme = if dark { Theme::Dark } else { Theme::Light };
    ctx.set_theme(if dark {
        ThemePreference::Dark
    } else {
        ThemePreference::Light
    });

    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.dark_mode = dark;
    visuals.panel_fill = panel;
    visuals.window_fill = panel;
    visuals.faint_bg_color = raised;
    visuals.extreme_bg_color = if dark {
        Color32::from_rgb(10, 10, 12)
    } else {
        Color32::WHITE
    };
    visuals.code_bg_color = raised;
    visuals.window_stroke = Stroke::new(1.0, border);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.hyperlink_color = accent;
    visuals.warn_fg_color = warn;
    visuals.error_fg_color = error;
    visuals.weak_text_color = Some(muted);
    visuals.selection.bg_fill = accent.gamma_multiply(0.28);
    visuals.selection.stroke = Stroke::new(1.0, accent);

    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = CornerRadius::same(6);
    }
    visuals.widgets.noninteractive.bg_fill = panel;
    visuals.widgets.noninteractive.weak_bg_fill = panel;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, text);

    visuals.widgets.inactive.bg_fill = raised;
    visuals.widgets.inactive.weak_bg_fill = raised;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, text);

    visuals.widgets.hovered.bg_fill = if dark {
        Color32::from_rgb(38, 38, 46)
    } else {
        Color32::from_rgb(224, 224, 232)
    };
    visuals.widgets.hovered.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, text);

    visuals.widgets.active.bg_fill = accent.gamma_multiply(0.30);
    visuals.widgets.active.weak_bg_fill = visuals.widgets.active.bg_fill;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, text);
    visuals.widgets.open = visuals.widgets.active;

    let mut style = (*ctx.style_of(egui_theme)).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 24.0;
    ctx.set_style_of(egui_theme, style);
}

pub fn terminal_theme(dark: bool) -> TerminalTheme {
    let mut palette = ColorPalette::default();
    if dark {
        palette.background = "#0b0b0d".into();
        palette.foreground = "#e5e5ea".into();
        palette.black = "#0b0b0d".into();
        palette.bright_black = "#6d6d78".into();
        palette.white = "#d7d7de".into();
        palette.bright_white = "#ffffff".into();
        palette.blue = "#7aa2f7".into();
        palette.bright_blue = "#8fb4ff".into();
        palette.magenta = "#bb9af7".into();
        palette.bright_magenta = "#d0b3ff".into();
        palette.cyan = "#7dcfff".into();
        palette.bright_cyan = "#9be3ff".into();
        palette.dim_foreground = "#8a8a96".into();
    } else {
        palette.background = "#ffffff".into();
        palette.foreground = "#24292f".into();
        palette.black = "#24292f".into();
        palette.bright_black = "#6e7781".into();
        palette.white = "#eaeef2".into();
        palette.bright_white = "#111418".into();
        palette.red = "#cf222e".into();
        palette.bright_red = "#a40e26".into();
        palette.green = "#116329".into();
        palette.bright_green = "#1a7f37".into();
        palette.yellow = "#9a6700".into();
        palette.bright_yellow = "#7d4e00".into();
        palette.blue = "#0969da".into();
        palette.bright_blue = "#0550ae".into();
        palette.magenta = "#8250df".into();
        palette.bright_magenta = "#6639ba".into();
        palette.cyan = "#1b7c83".into();
        palette.bright_cyan = "#0f6b72".into();
        palette.dim_foreground = "#57606a".into();
    }
    TerminalTheme::new(Box::new(palette))
}

pub fn is_dark(theme: Option<Theme>) -> bool {
    !matches!(theme, Some(Theme::Light))
}

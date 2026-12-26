//! Цвета, шрифты и общий вид. Цвета из `reference/web/index.html`.

use std::path::Path;
use std::sync::Arc;

use eframe::egui::epaint::text::VariationCoords;
use eframe::egui::style::WidgetVisuals;
use eframe::egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak,
    Stroke, Style, TextStyle, Theme, Ui, vec2,
};

pub const WHITE: Color32 = Color32::WHITE;
/// Надписи на белых кнопках красного поля.
pub const DEEP_RED: Color32 = Color32::from_rgb(163, 20, 42);
pub const RADIUS: CornerRadius = CornerRadius::same(8);

const BOLD: &str = "bold";
const HEAD: &str = "head";

pub struct Palette {
    pub back: Color32,
    pub ink: Color32,
    pub red: Color32,
    pub hit: Color32,
    pub soft: Color32,
    pub line: Color32,
    pub dim: Color32,
    pub rod: Color32,
    pub floor: Color32,
}

const LIGHT: Palette = Palette {
    back: Color32::WHITE,
    ink: Color32::from_rgb(27, 15, 17),
    red: Color32::from_rgb(201, 31, 55),
    hit: Color32::from_rgb(201, 31, 55),
    soft: Color32::from_rgb(247, 233, 235),
    line: Color32::from_rgb(220, 195, 199),
    dim: Color32::from_rgb(109, 80, 85),
    rod: Color32::from_rgb(138, 16, 34),
    floor: Color32::from_rgb(169, 21, 41),
};

const DARK: Palette = Palette {
    back: Color32::from_rgb(22, 12, 14),
    ink: Color32::from_rgb(248, 238, 240),
    red: Color32::from_rgb(168, 23, 45),
    hit: Color32::from_rgb(255, 93, 115),
    soft: Color32::from_rgb(43, 23, 27),
    line: Color32::from_rgb(84, 50, 58),
    dim: Color32::from_rgb(195, 163, 169),
    rod: Color32::from_rgb(109, 14, 29),
    floor: Color32::from_rgb(131, 16, 31),
};

impl Palette {
    pub fn of(ui: &Ui) -> &'static Self {
        if ui.visuals().dark_mode {
            &DARK
        } else {
            &LIGHT
        }
    }
}

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD.into()))
}

pub fn head(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(HEAD.into()))
}

pub fn install(ctx: &Context) {
    ctx.set_fonts(fonts());
    ctx.style_mut_of(Theme::Light, |style| dress(style, &LIGHT));
    ctx.style_mut_of(Theme::Dark, |style| dress(style, &DARK));
}

/// Шрифты Windows. Встроенные в `egui` остаются запасными: кириллица в них есть.
fn fonts() -> FontDefinitions {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into());
    let folder = Path::new(&windows).join("Fonts");
    let mut fonts = FontDefinitions::default();
    let spare = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let condensed = FontTweak {
        coords: VariationCoords::new([(b"wght", 700.0), (b"wdth", 75.0)]),
        ..FontTweak::default()
    };
    for (family, file, tweak) in [
        (
            FontFamily::Proportional,
            "segoeui.ttf",
            FontTweak::default(),
        ),
        (
            FontFamily::Name(BOLD.into()),
            "seguisb.ttf",
            FontTweak::default(),
        ),
        (FontFamily::Name(HEAD.into()), "bahnschrift.ttf", condensed),
    ] {
        let mut names = Vec::new();
        if let Ok(data) = std::fs::read(folder.join(file)) {
            let data = FontData::from_owned(data).tweak(tweak);
            fonts.font_data.insert(file.into(), Arc::new(data));
            names.push(file.into());
        }
        names.extend(spare.iter().cloned());
        fonts.families.insert(family, names);
    }
    fonts
}

fn dress(style: &mut Style, p: &Palette) {
    style.text_styles = [
        (TextStyle::Body, body(16.0)),
        (TextStyle::Button, bold(16.0)),
        (TextStyle::Small, body(14.0)),
        (TextStyle::Heading, head(28.0)),
        (TextStyle::Monospace, FontId::monospace(14.0)),
    ]
    .into();
    let spacing = &mut style.spacing;
    spacing.item_spacing = vec2(10.0, 8.0);
    spacing.button_padding = vec2(12.0, 8.0);
    spacing.interact_size = vec2(40.0, 40.0);
    spacing.icon_width = 22.0;
    spacing.icon_width_inner = 12.0;
    spacing.slider_rail_height = 6.0;
    spacing.combo_height = 360.0;

    let visuals = &mut style.visuals;
    visuals.override_text_color = None;
    visuals.panel_fill = p.back;
    visuals.window_fill = p.back;
    visuals.window_stroke = Stroke::new(2.0, p.line);
    visuals.extreme_bg_color = p.back;
    visuals.weak_text_color = Some(p.dim);
    visuals.selection.bg_fill = p.red;
    visuals.selection.stroke = Stroke::new(1.0, WHITE);
    visuals.slider_trailing_fill = true;
    visuals.disabled_alpha = 0.45;
    let widget = |edge: Color32| WidgetVisuals {
        bg_fill: p.back,
        weak_bg_fill: p.back,
        bg_stroke: Stroke::new(2.0, edge),
        corner_radius: RADIUS,
        fg_stroke: Stroke::new(1.5, p.ink),
        expansion: 0.0,
    };
    let widgets = &mut visuals.widgets;
    widgets.noninteractive = widget(p.line);
    widgets.inactive = widget(p.line);
    widgets.hovered = widget(p.dim);
    widgets.active = widget(p.ink);
    widgets.open = widget(p.dim);
}

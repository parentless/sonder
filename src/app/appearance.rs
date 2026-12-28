use super::*;
use gpui_kit::component::theme::ThemeColor;

/// The resolved look of the app, shared by every view.
///
/// Views read the palette here at render time rather than holding a copy, so a
/// theme change reaches all of them without any of them going stale.
pub(super) struct Appearance {
    preference: ThemePreference,
    style: ThemeStyle,
    palette: CadencePalette,
    /// The palette before No frame gives it the window's colour, and that
    /// colour once there is one.
    base: CadencePalette,
    ground: Option<no_frame::Ground>,
    /// The component library's own font, put back when Y2K is left.
    library_font: Option<SharedString>,
}

impl gpui_kit::Global for Appearance {}

impl Appearance {
    /// Resolves the appearance for `window`, adopting the stored preference the
    /// first time. A window opened later joins the appearance already in use
    /// rather than resetting it to whatever was on disk at launch.
    pub(super) fn attach(window: &mut Window, cx: &mut App) {
        if !cx.has_global::<Self>() {
            let preferences = services::AppServices::preferences(cx);
            cx.set_global(Self {
                preference: preferences.theme,
                style: preferences.theme_style,
                palette: palette_for(ThemeStyle::Classic, false),
                base: palette_for(ThemeStyle::Classic, false),
                ground: None,
                library_font: None,
            });
        }
        let dark_mode = resolve_dark_mode(Self::preference(cx), window.appearance());
        apply_dark_mode(dark_mode, cx);
    }

    pub(super) fn palette(cx: &App) -> CadencePalette {
        cx.global::<Self>().palette
    }

    /// The colour No frame's window has now.
    pub(super) fn ground(cx: &App) -> Option<no_frame::Ground> {
        cx.global::<Self>().ground
    }

    /// Gives No frame's window its colour, and every view the palette that goes
    /// with it. Called as the main window starts to draw, before its views do.
    pub(super) fn set_ground(ground: no_frame::Ground, cx: &mut App) {
        let appearance = cx.global::<Self>();
        if appearance.style != ThemeStyle::NoFrame || appearance.ground == Some(ground) {
            return;
        }
        let palette = no_frame::palette(appearance.base, ground);
        let appearance = cx.global_mut::<Self>();
        appearance.ground = Some(ground);
        appearance.palette = palette;
        // This also draws every window again, the views kept from the last
        // frame included.
        Theme::update(cx, |theme| {
            apply_palette_to_theme_colors(palette, &mut theme.colors)
        });
    }

    pub(super) fn preference(cx: &App) -> ThemePreference {
        cx.global::<Self>().preference
    }

    pub(super) fn style(cx: &App) -> ThemeStyle {
        cx.global::<Self>().style
    }

    /// Changes the look in every open window at once.
    pub(super) fn set_style(style: ThemeStyle, window: &mut Window, cx: &mut App) {
        cx.global_mut::<Self>().style = style;
        apply_dark_mode(
            resolve_dark_mode(Self::preference(cx), window.appearance()),
            cx,
        );
        cx.refresh_windows();
    }

    pub(super) fn set_ui_zoom(zoom: UiZoom, cx: &mut App) -> anyhow::Result<()> {
        services::AppServices::set_ui_zoom(zoom, cx)?;
        Theme::update(cx, |theme| {
            theme.font_size = px(16. * f32::from(zoom.percent()) / 100.)
        });
        cx.refresh_windows();
        Ok(())
    }

    pub(super) fn set_selection_color(color: SelectionColor, window: &mut Window, cx: &mut App) {
        let services = cx.global_mut::<services::AppServices>();
        services.set_selection_color(color);
        apply_dark_mode(
            resolve_dark_mode(Self::preference(cx), window.appearance()),
            cx,
        );
        cx.refresh_windows();
    }

    pub(super) fn set_preference(preference: ThemePreference, window: &mut Window, cx: &mut App) {
        cx.global_mut::<Self>().preference = preference;
        let dark_mode = resolve_dark_mode(preference, window.appearance());
        apply_dark_mode(dark_mode, cx);
    }

    /// Re-resolves against the system appearance, for when it changes underneath
    /// us. Reports whether the preference actually follows the system.
    pub(super) fn follow_system(window: &mut Window, cx: &mut App) -> bool {
        if cx.global::<Self>().preference != ThemePreference::System {
            return false;
        }
        let dark_mode = is_dark_appearance(window.appearance());
        apply_dark_mode(dark_mode, cx);
        true
    }
}

pub(super) fn palette_for(style: ThemeStyle, dark_mode: bool) -> CadencePalette {
    match (style, dark_mode) {
        (ThemeStyle::Classic, true) => CadencePalette::DARK,
        (ThemeStyle::Classic, false) => CadencePalette::LIGHT,
        (ThemeStyle::Y2k, true) => y2k::DARK,
        (ThemeStyle::Y2k, false) => y2k::LIGHT,
        (ThemeStyle::New, true) => new_look::DARK,
        (ThemeStyle::New, false) => new_look::LIGHT,
        (ThemeStyle::Apple, true) => apple::DARK,
        (ThemeStyle::Apple, false) => apple::LIGHT,
        (ThemeStyle::NoFrame, true) => no_frame::DARK,
        (ThemeStyle::NoFrame, false) => no_frame::LIGHT,
    }
}

/// Makes `dark_mode`'s palette the one every view reads and projects it onto
/// the component library's theme.
fn apply_dark_mode(dark_mode: bool, cx: &mut App) {
    let style = Appearance::style(cx);
    let mut palette = palette_for(style, dark_mode);
    // Y2K and Apple have their own selection colour; the chosen one waits for
    // the others.
    if style == ThemeStyle::Y2k {
        y2k::register_fonts(cx);
    } else if style != ThemeStyle::Apple {
        palette.selection = services::AppServices::preferences(cx)
            .selection_color
            .fill(dark_mode);
    }
    let appearance = cx.global_mut::<Appearance>();
    appearance.palette = palette;
    appearance.base = palette;
    // The window works its colour out again as it draws.
    appearance.ground = None;
    let mode = if dark_mode {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);
    let zoom = services::AppServices::preferences(cx).ui_zoom;
    let font = if palette.y2k() {
        if cx.global::<Appearance>().library_font.is_none() {
            let font = cx.global::<Theme>().font_family.clone();
            cx.global_mut::<Appearance>().library_font = Some(font);
        }
        Some(SharedString::new_static(y2k::FONT))
    } else {
        cx.global_mut::<Appearance>().library_font.take()
    };
    Theme::update(cx, |theme| {
        theme.font_size = px(16. * f32::from(zoom.percent()) / 100.);
        if let Some(font) = font {
            theme.font_family = font;
        }
        apply_palette_to_theme_colors(palette, &mut theme.colors)
    });
}

/// Paints the component library's controls with Sonder's roles, so an input,
/// switch or select sits in a Sonder view without its own palette.
fn apply_palette_to_theme_colors(palette: CadencePalette, colors: &mut ThemeColor) {
    colors.background = rgb(palette.canvas).into();
    colors.foreground = rgb(palette.text_primary).into();
    colors.muted_foreground = rgb(palette.text_muted).into();
    colors.border = rgb(palette.border).into();
    colors.input = rgb(palette.border).into();
    colors.ring = rgb(palette.focus_ring).into();
    colors.primary = rgb(palette.text_primary).into();
    colors.primary_hover = rgb(palette.accent_hover).into();
    colors.primary_foreground = rgb(palette.on_accent).into();
    colors.secondary = rgb(palette.control).into();
    colors.secondary_hover = rgb(palette.control_hover).into();
    colors.secondary_foreground = rgb(palette.text_primary).into();
    colors.danger = rgb(palette.destructive).into();
    colors.danger_foreground = rgb(palette.on_destructive).into();
    colors.popover = rgb(palette.surface_raised).opacity(0.94).into();
    colors.popover_foreground = rgb(palette.text).into();
    colors.accent = rgb(palette.control_hover).into();
    colors.list_hover = rgb(palette.surface_hover).into();
    colors.list_active = rgb(palette.selection).into();
    colors.link = rgb(palette.link).into();
    if palette.apple() {
        colors.primary = rgb(palette.accent).into();
        colors.primary_foreground = rgb(palette.accent_glyph).into();
    }
    if palette.no_frame() {
        // Veils, so they go with whatever is behind them.
        let (ink, thumb) = if palette.dark {
            (0xFFFFFF, 0.24)
        } else {
            (0x000000, 0.24)
        };
        colors.scrollbar_thumb = rgb(ink).opacity(thumb).into();
        colors.scrollbar_thumb_hover = rgb(ink).opacity(thumb * 1.6).into();
    }
    if palette.y2k() {
        colors.primary = rgb(palette.accent).into();
        colors.primary_foreground = rgb(palette.accent_glyph).into();
        // An "off" track has to show on a pearl card.
        colors.switch = rgb(palette.text_muted).opacity(0.5).into();
        colors.switch_thumb = rgb(y2k::switch_thumb(palette.dark)).into();
    }
}

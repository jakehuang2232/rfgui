use rfgui::app::WindowTheme;
use rfgui::style::{
    Border, BorderRadius, BoxShadow, Color, ColorLike, FontFamily, FontSize, Length, NoPercent,
    Padding, TransitionTiming,
};
use rfgui::ui::{global_state, use_platform};
use std::rc::Rc;

/// A shared theme snapshot. Clones share one allocation and compare equal,
/// so components receiving an unchanged theme can skip re-rendering. Editing
/// through `DerefMut` copies on write: the edited theme is a new value.
#[derive(Clone)]
pub struct Theme(Rc<ThemeTokens>);

#[derive(Clone)]
pub struct ThemeTokens {
    pub color: ColorTheme,
    pub typography: TypographyTheme,
    pub spacing: SpacingTheme,
    pub radius: RadiusTheme,
    pub shadow: ShadowTheme,
    pub motion: MotionTheme,
    pub component: ComponentTheme,
}

impl Theme {
    pub fn new(tokens: ThemeTokens) -> Self {
        Self(Rc::new(tokens))
    }
}

impl std::ops::Deref for Theme {
    type Target = ThemeTokens;

    fn deref(&self) -> &ThemeTokens {
        &self.0
    }
}

impl std::ops::DerefMut for Theme {
    fn deref_mut(&mut self) -> &mut ThemeTokens {
        Rc::make_mut(&mut self.0)
    }
}

impl PartialEq for Theme {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone)]
pub struct ColorTheme {
    /// Raw Atom One palette. Use `atom.*` when you want a specific hue;
    /// prefer the semantic sets (`primary`, `error`, ...) for component styling.
    pub atom: AtomColorSchema,
    pub primary: ColorSet,
    pub secondary: ColorSet,
    pub error: ColorSet,
    pub warning: ColorSet,
    pub info: ColorSet,
    pub success: ColorSet,
    pub background: ColorSet,
    pub surface: ColorSet,
    pub layer: SurfaceLayerTheme,
    pub text: TextColorSet,
    pub border: Box<dyn ColorLike>,
    pub divider: Box<dyn ColorLike>,
    pub state: StateColorSet,
}

/// Atom One palette (subset compatible with atom-one-light/dark).
#[derive(Clone)]
pub struct AtomColorSchema {
    pub bg: Box<dyn ColorLike>,
    pub bg_subtle: Box<dyn ColorLike>,
    pub fg: Box<dyn ColorLike>,
    pub fg_subtle: Box<dyn ColorLike>,
    pub comment: Box<dyn ColorLike>,
    pub red: Box<dyn ColorLike>,
    pub red_alt: Box<dyn ColorLike>,
    pub orange: Box<dyn ColorLike>,
    pub orange_alt: Box<dyn ColorLike>,
    pub yellow: Box<dyn ColorLike>,
    pub green: Box<dyn ColorLike>,
    pub cyan: Box<dyn ColorLike>,
    pub blue: Box<dyn ColorLike>,
    pub purple: Box<dyn ColorLike>,
}

#[derive(Clone)]
pub struct SurfaceLayerTheme {
    pub app: Box<dyn ColorLike>,
    pub surface: Box<dyn ColorLike>,
    pub raised: Box<dyn ColorLike>,
    pub inverse: Box<dyn ColorLike>,
    pub on_inverse: Box<dyn ColorLike>,
}

#[derive(Clone)]
pub struct ColorSet {
    pub base: Box<dyn ColorLike>,
    pub on: Box<dyn ColorLike>,
}

#[derive(Clone)]
pub struct TextColorSet {
    pub primary: Box<dyn ColorLike>,
    pub primary_selection_background: Box<dyn ColorLike>,
    pub secondary: Box<dyn ColorLike>,
    pub secondary_selection_background: Box<dyn ColorLike>,
    pub disabled: Box<dyn ColorLike>,
}

#[derive(Clone)]
pub struct StateColorSet {
    pub hover: Box<dyn ColorLike>,
    pub active: Box<dyn ColorLike>,
    pub pressed: Box<dyn ColorLike>,
    pub focus: Box<dyn ColorLike>,
    pub disabled: Box<dyn ColorLike>,
    /// Lightness shift applied to a widget's own background on hover (positive = darker).
    /// Light themes use positive, dark themes use negative.
    pub hover_darken: f32,
}

#[derive(Clone)]
pub struct TypographyTheme {
    pub font_family: FontFamily,
    pub size: FontSizeScale,
    pub weight: FontWeightScale,
    pub line_height: LineHeightScale,
}

#[derive(Clone)]
pub struct FontSizeScale {
    pub xs: FontSize,
    pub sm: FontSize,
    pub md: FontSize,
    pub lg: FontSize,
    pub xl: FontSize,
}

#[derive(Clone)]
pub struct FontWeightScale {
    pub regular: u16,
    pub medium: u16,
    pub bold: u16,
}

#[derive(Clone)]
pub struct LineHeightScale {
    pub xs: f32,
    pub sm: f32,
    pub md: f32,
    pub lg: f32,
    pub xl: f32,
}

#[derive(Clone)]
pub struct SpacingTheme {
    pub unit: Length<NoPercent>,
    pub xs: Length<NoPercent>,
    pub sm: Length<NoPercent>,
    pub md: Length<NoPercent>,
    pub lg: Length<NoPercent>,
    pub xl: Length<NoPercent>,
}

#[derive(Clone)]
pub struct RadiusTheme {
    pub sm: Length,
    pub md: Length,
    pub lg: Length,
}

#[derive(Clone)]
pub struct ShadowTheme {
    pub level_0: BoxShadow,
    pub level_1: BoxShadow,
    pub level_2: BoxShadow,
    pub level_3: BoxShadow,
}

#[derive(Clone)]
pub struct MotionTheme {
    pub duration: DurationScale,
    pub easing: EasingTheme,
}

#[derive(Clone)]
pub struct DurationScale {
    pub fast: u32,
    pub normal: u32,
    pub slow: u32,
}

#[derive(Clone)]
pub struct EasingTheme {
    pub standard: TransitionTiming,
    pub enter: TransitionTiming,
    pub exit: TransitionTiming,
}

#[derive(Clone)]
pub struct ComponentTheme {
    pub button: ButtonTheme,
    pub input: InputTheme,
    pub card: CardTheme,
    pub select: SelectTheme,
    pub slider: SliderTheme,
    pub checkbox: CheckboxTheme,
    pub radio: RadioTheme,
    pub switch: SwitchTheme,
    pub progress: ProgressTheme,
}

/// Shared theme for `Button`, `IconButton`, `ToggleButton`.
#[derive(Clone)]
pub struct ButtonTheme {
    pub size: ButtonSizes,
    pub radius: BorderRadius,
    pub border: Border,
    pub icon_button_radius: BorderRadius,
    pub toggle_button_radius: BorderRadius,
}

#[derive(Clone)]
pub struct ButtonSizes {
    pub small: ButtonSizeSpec,
    pub medium: ButtonSizeSpec,
    pub large: ButtonSizeSpec,
}

#[derive(Clone)]
pub struct ButtonSizeSpec {
    pub padding: Padding,
    pub font_size: FontSize,
    pub icon_size: FontSize,
    pub icon_gap: Length<NoPercent>,
    pub icon_button_size: Length,
    pub icon_button_padding: Padding,
    pub toggle_button_padding: Padding,
}

#[derive(Clone)]
pub struct InputTheme {
    pub padding: Padding,
    pub radius: BorderRadius,
    pub border: Border,
    pub label_width_basis: Length,
    pub label_max_width: Length,
}

#[derive(Clone)]
pub struct CardTheme {
    pub padding: Padding,
    pub radius: BorderRadius,
    pub border: Border,
}

#[derive(Clone)]
pub struct SelectTheme {
    pub trigger_hover_background: Box<dyn ColorLike>,
    pub option_hover_background: Box<dyn ColorLike>,
    pub option_selected_background: Box<dyn ColorLike>,
    pub option_disabled_background: Box<dyn ColorLike>,
    pub option_selected_text: Box<dyn ColorLike>,
    pub option_disabled_text: Box<dyn ColorLike>,
}

#[derive(Clone)]
pub struct SliderTheme {
    pub width: f32,
    pub height: f32,
    pub frame_radius: BorderRadius,
    pub frame_background: Box<dyn ColorLike>,
    pub frame_hover_background: Box<dyn ColorLike>,
    pub frame_active_background: Box<dyn ColorLike>,
    pub frame_disabled_background: Box<dyn ColorLike>,
    pub grab_padding: f32,
    pub grab_width: f32,
    pub grab_radius: BorderRadius,
    pub grab_background: Box<dyn ColorLike>,
    pub grab_hover_background: Box<dyn ColorLike>,
    pub grab_active_background: Box<dyn ColorLike>,
    pub grab_disabled_background: Box<dyn ColorLike>,
}

#[derive(Clone)]
pub struct CheckboxTheme {
    pub size: Length,
    pub radius: BorderRadius,
    pub border_width: Length<NoPercent>,
}

#[derive(Clone)]
pub struct RadioTheme {
    pub size: Length,
    /// Of the dot in the middle of a checked radio.
    pub dot_size: Length,
    pub border_width: Length<NoPercent>,
}

#[derive(Clone)]
pub struct ProgressTheme {
    pub height: Length,
    pub radius: BorderRadius,
}

#[derive(Clone)]
pub struct SwitchTheme {
    pub track_width: Length,
    pub track_height: Length,
    pub track_padding: Padding,
    pub track_radius: BorderRadius,
    pub thumb_width: Length,
    pub thumb_height: Length,
    pub thumb_radius: BorderRadius,
}

fn button_sizes() -> ButtonSizes {
    // Medium preserves the pre-refactor Button sizing (padding x=12, y=0,
    // font size sm). Small/Large scale from there.
    ButtonSizes {
        small: ButtonSizeSpec {
            padding: Padding::uniform(Length::px(2.0)).x(Length::px(8.0)),
            font_size: FontSize::px(12.0),
            icon_size: FontSize::px(14.0),
            icon_gap: Length::px(4.0),
            icon_button_size: Length::px(28.0),
            icon_button_padding: Padding::uniform(Length::px(4.0)),
            toggle_button_padding: Padding::uniform(Length::px(2.0)).x(Length::px(8.0)),
        },
        medium: ButtonSizeSpec {
            padding: Padding::uniform(Length::px(3.0)).x(Length::px(12.0)),
            font_size: FontSize::px(14.0),
            icon_size: FontSize::px(16.0),
            icon_gap: Length::px(6.0),
            icon_button_size: Length::px(36.0),
            icon_button_padding: Padding::uniform(Length::px(6.0)),
            toggle_button_padding: Padding::uniform(Length::px(3.0)).x(Length::px(12.0)),
        },
        large: ButtonSizeSpec {
            padding: Padding::uniform(Length::px(4.0)).x(Length::px(16.0)),
            font_size: FontSize::px(16.0),
            icon_size: FontSize::px(20.0),
            icon_gap: Length::px(8.0),
            icon_button_size: Length::px(44.0),
            icon_button_padding: Padding::uniform(Length::px(8.0)),
            toggle_button_padding: Padding::uniform(Length::px(4.0)).x(Length::px(16.0)),
        },
    }
}

impl Theme {
    pub fn light() -> Self {
        let border_color = Color::rgb(220, 223, 230);

        // Atom One Light palette.
        let atom = AtomColorSchema {
            bg: hex("#fafafa"),
            bg_subtle: hex("#f0f0f0"),
            fg: hex("#383a42"),
            fg_subtle: hex("#696c77"),
            comment: hex("#a0a1a7"),
            red: hex("#e45649"),
            red_alt: hex("#ca1243"),
            orange: hex("#d75f00"),
            orange_alt: hex("#c18401"),
            yellow: hex("#c18401"),
            green: hex("#50a14f"),
            cyan: hex("#0184bc"),
            blue: hex("#4078f2"),
            purple: hex("#a626a4"),
        };

        Self::new(ThemeTokens {
            color: ColorTheme {
                atom: atom.clone(),
                primary: ColorSet {
                    base: atom.blue.clone(),
                    on: hex("#ffffff"),
                },
                secondary: ColorSet {
                    base: atom.purple.clone(),
                    on: hex("#ffffff"),
                },
                error: ColorSet {
                    base: atom.red.clone(),
                    on: hex("#ffffff"),
                },
                warning: ColorSet {
                    base: atom.orange.clone(),
                    on: hex("#ffffff"),
                },
                info: ColorSet {
                    base: atom.cyan.clone(),
                    on: hex("#ffffff"),
                },
                success: ColorSet {
                    base: atom.green.clone(),
                    on: hex("#ffffff"),
                },
                background: ColorSet {
                    base: atom.bg.clone(),
                    on: atom.fg.clone(),
                },
                surface: ColorSet {
                    base: hex("#ffffff"),
                    on: atom.fg.clone(),
                },
                layer: SurfaceLayerTheme {
                    app: atom.bg.clone(),
                    surface: hex("#ffffff"),
                    raised: atom.bg_subtle.clone(),
                    inverse: hex("#282c34"),
                    on_inverse: hex("#abb2bf"),
                },
                text: TextColorSet {
                    primary: atom.fg.clone(),
                    primary_selection_background: rgba(64, 120, 242, 89),
                    secondary: atom.fg_subtle.clone(),
                    secondary_selection_background: rgba(166, 38, 164, 64),
                    disabled: atom.comment.clone(),
                },
                border: Box::new(border_color),
                divider: rgb(229, 229, 230),
                state: StateColorSet {
                    hover: rgba(56, 58, 66, 16),
                    active: rgba(56, 58, 66, 28),
                    pressed: rgba(56, 58, 66, 44),
                    focus: atom.blue.clone(),
                    disabled: rgba(160, 161, 167, 128),
                    hover_darken: -0.14,
                },
            },
            typography: TypographyTheme {
                font_family: FontFamily::new(["Noto Sans CJK TC", "PingFang TC"]),
                size: FontSizeScale {
                    xs: FontSize::px(12.0),
                    sm: FontSize::px(14.0),
                    md: FontSize::px(16.0),
                    lg: FontSize::px(20.0),
                    xl: FontSize::px(24.0),
                },
                weight: FontWeightScale {
                    regular: 400,
                    medium: 500,
                    bold: 700,
                },
                line_height: LineHeightScale {
                    xs: 1.25,
                    sm: 1.35,
                    md: 1.5,
                    lg: 1.4,
                    xl: 1.3,
                },
            },
            spacing: SpacingTheme {
                unit: Length::px(8.0),
                xs: Length::px(4.0),
                sm: Length::px(8.0),
                md: Length::px(12.0),
                lg: Length::px(16.0),
                xl: Length::px(24.0),
            },
            radius: RadiusTheme {
                sm: Length::px(4.0),
                md: Length::px(8.0),
                lg: Length::px(12.0),
            },
            shadow: ShadowTheme {
                level_0: BoxShadow::new().color(Color::transparent()),
                level_1: BoxShadow::new()
                    .color(Color::rgba(0, 0, 0, 77))
                    .offset_y(1.0)
                    .blur(4.0),
                level_2: BoxShadow::new()
                    .color(Color::rgba(0, 0, 0, 102))
                    .offset_y(4.0)
                    .blur(12.0),
                level_3: BoxShadow::new()
                    .color(Color::rgba(0, 0, 0, 128))
                    .offset_y(10.0)
                    .blur(24.0),
            },
            motion: MotionTheme {
                duration: DurationScale {
                    fast: 120,
                    normal: 180,
                    slow: 1000,
                },
                easing: EasingTheme {
                    standard: TransitionTiming::EaseInOut,
                    enter: TransitionTiming::EaseOut,
                    exit: TransitionTiming::EaseIn,
                },
            },
            component: ComponentTheme {
                button: ButtonTheme {
                    size: button_sizes(),
                    radius: BorderRadius::uniform(Length::px(4.0)),
                    border: Border::uniform(Length::px(1.0), &border_color),
                    icon_button_radius: BorderRadius::uniform(Length::px(999.0)),
                    toggle_button_radius: BorderRadius::uniform(Length::px(4.0)),
                },
                input: InputTheme {
                    padding: Padding::uniform(Length::px(0.0)).x(Length::px(12.0)),
                    radius: BorderRadius::uniform(Length::px(4.0)),
                    border: Border::uniform(Length::px(1.0), &border_color),
                    label_width_basis: Length::px(80.0),
                    label_max_width: Length::px(250.0),
                },
                card: CardTheme {
                    padding: Padding::uniform(Length::px(8.0)),
                    radius: BorderRadius::uniform(Length::px(12.0)),
                    border: Border::uniform(Length::px(1.0), &border_color),
                },
                select: SelectTheme {
                    trigger_hover_background: rgba(56, 58, 66, 16),
                    option_hover_background: rgba(56, 58, 66, 16),
                    option_selected_background: rgba(56, 58, 66, 28),
                    option_disabled_background: rgba(160, 161, 167, 128),
                    option_selected_text: rgb(64, 120, 242),
                    option_disabled_text: rgb(160, 161, 167),
                },
                slider: SliderTheme {
                    width: 240.0,
                    height: 18.0,
                    frame_radius: BorderRadius::uniform(Length::px(4.0)),
                    frame_background: rgb(229, 229, 230),
                    frame_hover_background: rgb(220, 223, 230),
                    frame_active_background: rgb(210, 214, 224),
                    frame_disabled_background: rgba(160, 161, 167, 96),
                    grab_padding: 2.0,
                    grab_width: 14.0,
                    grab_radius: BorderRadius::uniform(Length::px(3.0)),
                    grab_background: rgb(64, 120, 242),
                    grab_hover_background: rgb(77, 134, 247),
                    grab_active_background: rgb(48, 103, 227),
                    grab_disabled_background: rgba(160, 161, 167, 192),
                },
                checkbox: CheckboxTheme {
                    size: Length::px(18.0),
                    radius: BorderRadius::uniform(Length::px(4.0)),
                    border_width: Length::px(1.0),
                },
                radio: RadioTheme {
                    size: Length::px(18.0),
                    dot_size: Length::px(8.0),
                    border_width: Length::px(1.0),
                },
                progress: ProgressTheme {
                    height: Length::px(4.0),
                    radius: BorderRadius::uniform(Length::px(2.0)),
                },
                switch: SwitchTheme {
                    track_width: Length::px(44.0),
                    track_height: Length::px(18.0),
                    track_padding: Padding::uniform(Length::px(2.0)),
                    track_radius: BorderRadius::uniform(Length::px(8.0)),
                    thumb_width: Length::px(20.0),
                    thumb_height: Length::px(14.0),
                    thumb_radius: BorderRadius::uniform(Length::px(10.0)),
                },
            },
        })
    }

    pub fn dark() -> Self {
        let border_color = Color::rgb(62, 68, 81);

        // Atom One Dark palette.
        let atom = AtomColorSchema {
            bg: hex("#282c34"),
            bg_subtle: hex("#21252b"),
            fg: hex("#abb2bf"),
            fg_subtle: hex("#9098a3"),
            comment: hex("#5c6370"),
            red: hex("#e06c75"),
            red_alt: hex("#be5046"),
            orange: hex("#d19a66"),
            orange_alt: hex("#e5c07b"),
            yellow: hex("#e5c07b"),
            green: hex("#98c379"),
            cyan: hex("#56b6c2"),
            blue: hex("#61afef"),
            purple: hex("#c678dd"),
        };

        Self::new(ThemeTokens {
            color: ColorTheme {
                atom: atom.clone(),
                primary: ColorSet {
                    base: atom.blue.clone(),
                    on: hex("#282c34"),
                },
                secondary: ColorSet {
                    base: atom.purple.clone(),
                    on: hex("#282c34"),
                },
                error: ColorSet {
                    base: atom.red.clone(),
                    on: hex("#282c34"),
                },
                warning: ColorSet {
                    base: atom.orange.clone(),
                    on: hex("#282c34"),
                },
                info: ColorSet {
                    base: atom.cyan.clone(),
                    on: hex("#282c34"),
                },
                success: ColorSet {
                    base: atom.green.clone(),
                    on: hex("#282c34"),
                },
                background: ColorSet {
                    base: atom.bg.clone(),
                    on: atom.fg.clone(),
                },
                surface: ColorSet {
                    base: atom.bg_subtle.clone(),
                    on: atom.fg.clone(),
                },
                layer: SurfaceLayerTheme {
                    app: atom.bg.clone(),
                    surface: atom.bg_subtle.clone(),
                    raised: hex("#2c313c"),
                    inverse: atom.fg.clone(),
                    on_inverse: atom.bg.clone(),
                },
                text: TextColorSet {
                    primary: hex("#b1b9c9"),
                    primary_selection_background: rgba(97, 175, 239, 102),
                    secondary: rgb(127, 132, 142),
                    secondary_selection_background: rgba(198, 120, 221, 77),
                    disabled: hex("#7c8189"),
                },
                border: Box::new(border_color),
                divider: rgb(44, 49, 60),
                state: StateColorSet {
                    hover: rgba(171, 178, 191, 26),
                    active: rgba(171, 178, 191, 44),
                    pressed: rgba(171, 178, 191, 66),
                    focus: atom.blue.clone(),
                    disabled: rgba(92, 99, 112, 128),
                    hover_darken: 0.14,
                },
            },
            typography: TypographyTheme {
                font_family: FontFamily::new(["Noto Sans CJK TC", "PingFang TC"]),
                size: FontSizeScale {
                    xs: FontSize::px(12.0),
                    sm: FontSize::px(14.0),
                    md: FontSize::px(16.0),
                    lg: FontSize::px(20.0),
                    xl: FontSize::px(24.0),
                },
                weight: FontWeightScale {
                    regular: 400,
                    medium: 500,
                    bold: 700,
                },
                line_height: LineHeightScale {
                    xs: 1.25,
                    sm: 1.35,
                    md: 1.5,
                    lg: 1.4,
                    xl: 1.3,
                },
            },
            spacing: SpacingTheme {
                unit: Length::px(8.0),
                xs: Length::px(4.0),
                sm: Length::px(8.0),
                md: Length::px(12.0),
                lg: Length::px(16.0),
                xl: Length::px(24.0),
            },
            radius: RadiusTheme {
                sm: Length::px(4.0),
                md: Length::px(8.0),
                lg: Length::px(12.0),
            },
            shadow: ShadowTheme {
                level_0: BoxShadow::new().color(Color::transparent()),
                level_1: BoxShadow::new()
                    .color(Color::rgba(0, 0, 0, 77))
                    .offset_y(1.0)
                    .blur(4.0),
                level_2: BoxShadow::new()
                    .color(Color::rgba(0, 0, 0, 102))
                    .offset_y(4.0)
                    .blur(12.0),
                level_3: BoxShadow::new()
                    .color(Color::rgba(0, 0, 0, 128))
                    .offset_y(10.0)
                    .blur(24.0),
            },
            motion: MotionTheme {
                duration: DurationScale {
                    fast: 120,
                    normal: 180,
                    slow: 1000,
                },
                easing: EasingTheme {
                    standard: TransitionTiming::EaseInOut,
                    enter: TransitionTiming::EaseOut,
                    exit: TransitionTiming::EaseIn,
                },
            },
            component: ComponentTheme {
                button: ButtonTheme {
                    size: button_sizes(),
                    radius: BorderRadius::uniform(Length::px(4.0)),
                    border: Border::uniform(Length::px(1.0), &border_color),
                    icon_button_radius: BorderRadius::uniform(Length::px(999.0)),
                    toggle_button_radius: BorderRadius::uniform(Length::px(4.0)),
                },
                input: InputTheme {
                    padding: Padding::uniform(Length::px(0.0)).x(Length::px(12.0)),
                    radius: BorderRadius::uniform(Length::px(4.0)),
                    border: Border::uniform(Length::px(1.0), &border_color),
                    label_width_basis: Length::px(80.0),
                    label_max_width: Length::px(250.0),
                },
                card: CardTheme {
                    padding: Padding::uniform(Length::px(8.0)),
                    radius: BorderRadius::uniform(Length::px(12.0)),
                    border: Border::uniform(Length::px(1.0), &border_color),
                },
                select: SelectTheme {
                    trigger_hover_background: rgba(171, 178, 191, 26),
                    option_hover_background: rgba(171, 178, 191, 26),
                    option_selected_background: rgba(171, 178, 191, 44),
                    option_disabled_background: rgba(92, 99, 112, 128),
                    option_selected_text: rgb(97, 175, 239),
                    option_disabled_text: rgb(92, 99, 112),
                },
                slider: SliderTheme {
                    width: 240.0,
                    height: 18.0,
                    frame_radius: BorderRadius::uniform(Length::px(4.0)),
                    frame_background: rgb(44, 49, 60),
                    frame_hover_background: rgb(56, 62, 74),
                    frame_active_background: rgb(64, 70, 84),
                    frame_disabled_background: rgba(92, 99, 112, 96),
                    grab_padding: 2.0,
                    grab_width: 14.0,
                    grab_radius: BorderRadius::uniform(Length::px(3.0)),
                    grab_background: rgb(77, 139, 189),
                    grab_hover_background: rgb(78, 131, 174),
                    grab_active_background: rgb(55, 121, 178),
                    grab_disabled_background: rgba(92, 99, 112, 192),
                },
                checkbox: CheckboxTheme {
                    size: Length::px(18.0),
                    radius: BorderRadius::uniform(Length::px(4.0)),
                    border_width: Length::px(1.0),
                },
                radio: RadioTheme {
                    size: Length::px(18.0),
                    dot_size: Length::px(8.0),
                    border_width: Length::px(1.0),
                },
                progress: ProgressTheme {
                    height: Length::px(4.0),
                    radius: BorderRadius::uniform(Length::px(2.0)),
                },
                switch: SwitchTheme {
                    track_width: Length::px(44.0),
                    track_height: Length::px(18.0),
                    track_padding: Padding::uniform(Length::px(2.0)),
                    track_radius: BorderRadius::uniform(Length::px(8.0)),
                    thumb_width: Length::px(20.0),
                    thumb_height: Length::px(14.0),
                    thumb_radius: BorderRadius::uniform(Length::px(10.0)),
                },
            },
        })
    }
}

/// Where the theme of an app comes from. See [`use_theme_choice`].
#[derive(Clone, PartialEq)]
pub enum ThemeChoice {
    /// The one that fits the light or dark setting of the system, and the
    /// other as soon as the user changes the setting. `light` also stands in
    /// where the system does not tell.
    System { light: Theme, dark: Theme },
    /// Always this one.
    Fixed(Theme),
}

impl ThemeChoice {
    /// Follows the system with [`Theme::light`] and [`Theme::dark`]. Apps
    /// start with this.
    pub fn system() -> Self {
        Self::System {
            light: Theme::light(),
            dark: Theme::dark(),
        }
    }
}

/// The [`ThemeChoice`] of the app, and a function that sets another one:
///
/// ```ignore
/// let (_, choose_theme) = use_theme_choice();
/// choose_theme(ThemeChoice::system());
/// ```
pub fn use_theme_choice() -> (ThemeChoice, Rc<dyn Fn(ThemeChoice)>) {
    let state = global_state(ThemeChoice::system);
    let choice = state.get();
    (choice, Rc::new(move |next| state.set(next)))
}

/// React-style theme hook. Returns the current theme snapshot plus a
/// callable setter — `let (theme, set_theme) = use_theme();` then call
/// `set_theme(Theme::dark())` to switch.
///
/// The theme follows the light or dark setting of the system until the setter
/// picks one. [`use_theme_choice`] goes back to following it.
///
/// The setter is an `Rc<dyn Fn(Theme)>` so it can be cloned into event
/// closures and invoked with plain call syntax.
pub fn use_theme() -> (Theme, Rc<dyn Fn(Theme)>) {
    let (choice, choose) = use_theme_choice();
    let theme = match choice {
        ThemeChoice::Fixed(theme) => theme,
        ThemeChoice::System { light, dark } => match use_platform().theme {
            WindowTheme::Light => light,
            WindowTheme::Dark => dark,
        },
    };
    (theme, Rc::new(move |next| choose(ThemeChoice::Fixed(next))))
}

fn hex(hex_string: &str) -> Box<dyn ColorLike> {
    let [r, g, b, a] = Color::hex(hex_string).to_rgba_u8();
    Box::new(Color::rgba(r, g, b, a))
}

fn rgb(r: u8, g: u8, b: u8) -> Box<dyn ColorLike> {
    Box::new(Color::rgb(r, g, b))
}

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Box<dyn ColorLike> {
    Box::new(Color::rgba(r, g, b, a))
}

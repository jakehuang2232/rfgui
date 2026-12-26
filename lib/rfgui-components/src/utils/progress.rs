use crate::material_symbol::ProgressActivityIcon;
use crate::use_theme;
use rfgui::style;
use rfgui::style::{
    Angle, Animation, Animator, FontSize, Keyframe, Layout, Length, Position, Repeat, Rotate,
    Transform, Transition, TransitionProperty, Translate,
};
use rfgui::ui::{AriaRole, RsxNode, Semantics, component, rsx, use_platform};
use rfgui::view::Element;

/// A bar that fills as work gets done, as wide as its parent. `value` is how
/// much is done, from 0 to `max`, which defaults to 1.
///
/// Without a `value` a part of it keeps moving, for work that cannot tell how
/// far it is. It stands still for users who want less motion.
///
/// `label` names the work for assistive technology. It is not shown.
#[component]
pub fn ProgressBar(value: Option<f64>, max: Option<f64>, label: &Option<String>) -> RsxNode {
    let theme = use_theme().0;
    let progress = &theme.component.progress;
    let color = theme.color.primary.base.clone();
    let max = max
        .filter(|max| max.is_finite() && *max > 0.0)
        .unwrap_or(1.0);
    let value = value.map(|value| {
        if value.is_nan() {
            0.0
        } else {
            value.clamp(0.0, max)
        }
    });
    let fill = if let Some(value) = value {
        rsx! {
            <Element key="value" style={{
                width: Length::percent((value / max * 100.0) as f32),
                height: Length::percent(100.0),
                border_radius: progress.radius,
                background: color,
                transition: [
                    Transition::new(TransitionProperty::Width, theme.motion.duration.normal)
                        .timing(theme.motion.easing.standard),
                ],
            }} />
        }
    } else {
        const PART: f32 = 40.0;
        // In percent of the moving part itself.
        let at = |x: f32| {
            style! {
                transform: Transform::new([Translate::xy(Length::percent(x), Length::Zero)]),
            }
        };
        let moving = Animator::new([Animation::new([
            Keyframe::new(0.0, at(-100.0)),
            Keyframe::new(1.0, at(100.0 / PART * 100.0)),
        ])])
        .duration(1400)
        .ease_in_out()
        .repeat(Repeat::Infinite);
        let still = use_platform().reduce_motion;
        rsx! {
            <Element key="unknown" style={{
                position: Position::absolute().left(Length::Zero).top(Length::Zero),
                width: Length::percent(PART),
                height: Length::percent(100.0),
                border_radius: progress.radius,
                background: color,
                animator: (!still).then_some(moving),
            }} />
        }
    };
    let semantics = Semantics {
        label: label.clone(),
        value: value.map(|value| value.to_string()),
        min_value: value.map(|_| "0".into()),
        max_value: value.map(|_| max.to_string()),
        ..Semantics::new(AriaRole::ProgressBar)
    };
    rsx! {
        <Element semantics={semantics} style={{
            width: Length::percent(100.0),
            height: progress.height,
            layout: Layout::flow().row().no_wrap(),
            border_radius: progress.radius,
            background: theme.color.state.active.clone(),
        }}>
            {fill}
        </Element>
    }
}

/// A turning circle for work that cannot tell how far it is. It stands still
/// for users who want less motion. `size` defaults to the medium font size, to
/// sit beside text.
///
/// `label` names the work for assistive technology. It is not shown.
#[component]
pub fn Spinner(size: Option<FontSize>, label: &Option<String>) -> RsxNode {
    let theme = use_theme().0;
    let turned = |degrees| {
        style! { transform: Transform::new([Rotate::z(Angle::deg(degrees))]) }
    };
    let turning = Animator::new([Animation::new([
        Keyframe::new(0.0, turned(0.0)),
        Keyframe::new(1.0, turned(360.0)),
    ])])
    .duration(1000)
    .repeat(Repeat::Infinite);
    let still = use_platform().reduce_motion;
    let semantics = Semantics {
        label: label.clone(),
        ..Semantics::new(AriaRole::ProgressBar)
    };
    rsx! {
        <Element semantics={semantics}>
            <ProgressActivityIcon style={{
                font_size: size.unwrap_or(theme.typography.size.md),
                color: theme.color.primary.base.clone(),
                animator: (!still).then_some(turning),
            }} />
        </Element>
    }
}

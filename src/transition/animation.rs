#![allow(missing_docs)]

//! Keyframe animation runtime used by the typed `animator` style property.
use rustc_hash::{FxHashMap, FxHashSet};

use super::{
    LayoutField, LayoutSample, RunResult, StyleField, StyleSample, StyleValue, TimeFunction,
};
use crate::style::TransitionTiming;
use crate::style::{
    Animator, Direction, FillMode, ParsedValue, PlayState, PropertyId, Repeat, Style,
};

#[derive(Clone, Debug, PartialEq)]
pub struct AnimationRequest {
    pub target: u64,
    pub animator: Animator,
}

#[derive(Clone, Debug, PartialEq)]
struct CompiledKeyframe {
    progress: f32,
    style_values: FxHashMap<StyleField, StyleValue>,
    layout_values: FxHashMap<LayoutField, f32>,
}

#[derive(Clone, Debug, PartialEq)]
struct ActiveAnimation {
    keyframes: Vec<CompiledKeyframe>,
    duration_ms: u32,
    delay_ms: i32,
    timing: TimeFunction,
    repeat: Repeat,
    direction: Direction,
    fill_mode: FillMode,
    play_state: PlayState,
    started_at_seconds: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
struct ActiveAnimator {
    target: u64,
    animator: Animator,
    animations: Vec<ActiveAnimation>,
}

#[derive(Debug, Default)]
pub struct AnimationPlugin {
    animators: FxHashMap<u64, ActiveAnimator>,
    completed_animators: FxHashMap<u64, ActiveAnimator>,
    style_samples: Vec<StyleSample>,
    layout_samples: Vec<LayoutSample>,
    /// Fields the last run wrote. A field no animation writes any more
    /// goes back to its element's own style.
    applied_style_fields: FxHashSet<(u64, StyleField)>,
    applied_layout_fields: FxHashSet<(u64, LayoutField)>,
    released_style_fields: Vec<(u64, StyleField)>,
    released_layout_fields: Vec<(u64, LayoutField)>,
}

impl AnimationPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start_animator(&mut self, request: AnimationRequest) {
        if request.animator.is_empty() {
            self.animators.remove(&request.target);
            self.completed_animators.remove(&request.target);
            return;
        }
        if self
            .animators
            .get(&request.target)
            .is_some_and(|active| active.animator == request.animator)
        {
            return;
        }
        if self
            .completed_animators
            .get(&request.target)
            .is_some_and(|completed| completed.animator == request.animator)
        {
            return;
        }
        self.completed_animators.remove(&request.target);
        let animations = request
            .animator
            .animations()
            .iter()
            .map(|animation| ActiveAnimation {
                keyframes: compile_keyframes(animation.keyframes()),
                duration_ms: request.animator.resolved_duration_ms(animation),
                delay_ms: request.animator.resolved_delay_ms(animation),
                timing: map_animation_timing(request.animator.resolved_timing(animation)),
                repeat: request.animator.resolved_repeat(animation),
                direction: request.animator.resolved_direction(animation),
                fill_mode: request.animator.resolved_fill_mode(animation),
                play_state: request.animator.resolved_play_state(animation),
                started_at_seconds: None,
            })
            .collect();
        self.animators.insert(
            request.target,
            ActiveAnimator {
                target: request.target,
                animator: request.animator,
                animations,
            },
        );
    }

    pub fn take_style_samples(&mut self) -> Vec<StyleSample> {
        std::mem::take(&mut self.style_samples)
    }

    pub fn take_layout_samples(&mut self) -> Vec<LayoutSample> {
        std::mem::take(&mut self.layout_samples)
    }

    /// Style fields the last run stopped writing because their animation
    /// ended without a forwards fill, or was removed or replaced. Each
    /// element shows its own style for them again.
    pub fn take_released_style_fields(&mut self) -> Vec<(u64, StyleField)> {
        std::mem::take(&mut self.released_style_fields)
    }

    /// Layout counterpart of [`Self::take_released_style_fields`].
    pub fn take_released_layout_fields(&mut self) -> Vec<(u64, LayoutField)> {
        std::mem::take(&mut self.released_layout_fields)
    }

    pub fn prune_targets(&mut self, keep_targets: &FxHashSet<u64>) {
        self.animators
            .retain(|target, _| keep_targets.contains(target));
        self.completed_animators
            .retain(|target, _| keep_targets.contains(target));
        self.applied_style_fields
            .retain(|(target, _)| keep_targets.contains(target));
        self.applied_layout_fields
            .retain(|(target, _)| keep_targets.contains(target));
    }

    /// True when any animator state exists that [`Self::prune_targets`]
    /// could clear; lets callers skip building the keep-set on idle frames.
    pub fn has_prunable_targets(&self) -> bool {
        !self.animators.is_empty()
            || !self.completed_animators.is_empty()
            || !self.applied_style_fields.is_empty()
            || !self.applied_layout_fields.is_empty()
    }

    pub fn active_targets(&self) -> FxHashSet<u64> {
        self.animators.keys().copied().collect()
    }

    /// Whether an animation of `target` has yet to end.
    pub(crate) fn is_running(&self, target: u64) -> bool {
        self.animators.contains_key(&target)
    }

    /// Samples every animation at `now_seconds`, the frame clock. Frames
    /// that never arrived are not replayed: an animation whose active
    /// interval passed in the gap is sampled as ended.
    pub fn run_animations(&mut self, now_seconds: f64) -> RunResult {
        self.style_samples.clear();
        self.layout_samples.clear();

        let mut merged_style = FxHashMap::<(u64, StyleField), StyleValue>::default();
        let mut merged_layout = FxHashMap::<(u64, LayoutField), f32>::default();
        let mut keep_running = false;
        let mut finished_targets = Vec::new();

        for (&target, animator) in &mut self.animators {
            let mut target_keep_running = false;
            for animation in &mut animator.animations {
                let sample = sample_animation_progress(animation, now_seconds);
                target_keep_running |= sample.keep_running;
                let Some(progress) = sample.progress else {
                    continue;
                };
                for (field, value) in sample_style_fields(animation, progress) {
                    merged_style.insert((target, field), value);
                }
                for (field, value) in sample_layout_fields(animation, progress) {
                    merged_layout.insert((target, field), value);
                }
            }
            if target_keep_running {
                keep_running = true;
            } else {
                finished_targets.push(target);
            }
        }

        for target in finished_targets {
            if let Some(animator) = self.animators.remove(&target) {
                self.completed_animators.insert(target, animator);
            }
        }

        for (&target, animator) in &self.completed_animators {
            for animation in &animator.animations {
                let Some(progress) = sample_completed_fill_progress(animation) else {
                    continue;
                };
                for (field, value) in sample_style_fields(animation, progress) {
                    merged_style.insert((target, field), value);
                }
                for (field, value) in sample_layout_fields(animation, progress) {
                    merged_layout.insert((target, field), value);
                }
            }
        }

        let applied_style: FxHashSet<_> = merged_style.keys().copied().collect();
        let applied_layout: FxHashSet<_> = merged_layout.keys().copied().collect();
        self.released_style_fields = self
            .applied_style_fields
            .difference(&applied_style)
            .copied()
            .collect();
        self.released_layout_fields = self
            .applied_layout_fields
            .difference(&applied_layout)
            .copied()
            .collect();
        self.applied_style_fields = applied_style;
        self.applied_layout_fields = applied_layout;

        self.style_samples = merged_style
            .into_iter()
            .map(|((target, field), value)| StyleSample {
                target,
                field,
                value,
            })
            .collect();
        self.layout_samples = merged_layout
            .into_iter()
            .map(|((target, field), value)| LayoutSample {
                target,
                field,
                value,
            })
            .collect();

        RunResult {
            needs_layout: !self.layout_samples.is_empty()
                || !self.released_layout_fields.is_empty(),
            needs_paint: !self.style_samples.is_empty() || !self.released_style_fields.is_empty(),
            keep_running,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ProgressSample {
    /// `None` leaves the element's own style showing.
    progress: Option<f32>,
    keep_running: bool,
}

fn compile_keyframes(keyframes: &[crate::style::Keyframe]) -> Vec<CompiledKeyframe> {
    keyframes
        .iter()
        .map(|keyframe| CompiledKeyframe {
            progress: keyframe.progress(),
            style_values: compile_style_fields(keyframe.style()),
            layout_values: compile_layout_fields(keyframe.style()),
        })
        .collect()
}

fn compile_style_fields(style: &Style) -> FxHashMap<StyleField, StyleValue> {
    let mut out = FxHashMap::default();
    for declaration in style.declarations() {
        match declaration.property {
            PropertyId::Opacity => {
                if let ParsedValue::Opacity(value) = &declaration.value {
                    out.insert(StyleField::Opacity, StyleValue::Scalar(value.value()));
                }
            }
            PropertyId::BackgroundColor => {
                if let ParsedValue::Color(value) = &declaration.value {
                    out.insert(
                        StyleField::BackgroundColor,
                        StyleValue::Color(value.to_color()),
                    );
                }
            }
            PropertyId::Color => {
                if let ParsedValue::Color(value) = &declaration.value {
                    out.insert(StyleField::Color, StyleValue::Color(value.to_color()));
                }
            }
            PropertyId::BorderTopColor => {
                if let ParsedValue::Color(value) = &declaration.value {
                    out.insert(
                        StyleField::BorderTopColor,
                        StyleValue::Color(value.to_color()),
                    );
                }
            }
            PropertyId::BorderRightColor => {
                if let ParsedValue::Color(value) = &declaration.value {
                    out.insert(
                        StyleField::BorderRightColor,
                        StyleValue::Color(value.to_color()),
                    );
                }
            }
            PropertyId::BorderBottomColor => {
                if let ParsedValue::Color(value) = &declaration.value {
                    out.insert(
                        StyleField::BorderBottomColor,
                        StyleValue::Color(value.to_color()),
                    );
                }
            }
            PropertyId::BorderLeftColor => {
                if let ParsedValue::Color(value) = &declaration.value {
                    out.insert(
                        StyleField::BorderLeftColor,
                        StyleValue::Color(value.to_color()),
                    );
                }
            }
            PropertyId::BoxShadow => {
                if let ParsedValue::BoxShadow(value) = &declaration.value {
                    out.insert(StyleField::BoxShadow, StyleValue::BoxShadow(value.clone()));
                }
            }
            PropertyId::Backdrop => {
                if let ParsedValue::Backdrop(value) = &declaration.value {
                    out.insert(StyleField::Backdrop, StyleValue::Backdrop(value.clone()));
                }
            }
            PropertyId::Transform => {
                if let ParsedValue::Transform(value) = &declaration.value {
                    out.insert(StyleField::Transform, StyleValue::Transform(value.clone()));
                }
            }
            PropertyId::TransformOrigin => {
                if let ParsedValue::TransformOrigin(value) = &declaration.value {
                    out.insert(
                        StyleField::TransformOrigin,
                        StyleValue::TransformOrigin(*value),
                    );
                }
            }
            PropertyId::BorderTopLeftRadius
            | PropertyId::BorderTopRightRadius
            | PropertyId::BorderBottomRightRadius
            | PropertyId::BorderBottomLeftRadius
            | PropertyId::BorderRadius => {
                if let ParsedValue::Length(value) = &declaration.value {
                    if let Some(radius) = resolve_numeric_length(*value) {
                        let corners = match declaration.property {
                            PropertyId::BorderTopLeftRadius => 0..1,
                            PropertyId::BorderTopRightRadius => 1..2,
                            PropertyId::BorderBottomRightRadius => 2..3,
                            PropertyId::BorderBottomLeftRadius => 3..4,
                            _ => 0..4,
                        };
                        let radii = out
                            .entry(StyleField::BorderRadius)
                            .or_insert(StyleValue::CornerRadii([0.0; 4]));
                        if let StyleValue::CornerRadii(radii) = radii {
                            radii[corners].fill(radius.max(0.0));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn compile_layout_fields(style: &Style) -> FxHashMap<LayoutField, f32> {
    let mut out = FxHashMap::default();
    for declaration in style.declarations() {
        match declaration.property {
            PropertyId::Width => {
                if let ParsedValue::Length(value) = &declaration.value
                    && let Some(width) = resolve_numeric_length(*value)
                {
                    out.insert(LayoutField::Width, width.max(0.0));
                }
            }
            PropertyId::Height => {
                if let ParsedValue::Length(value) = &declaration.value
                    && let Some(height) = resolve_numeric_length(*value)
                {
                    out.insert(LayoutField::Height, height.max(0.0));
                }
            }
            _ => {}
        }
    }
    out
}

fn resolve_numeric_length(length: crate::style::Length) -> Option<f32> {
    match length {
        crate::style::Length::Px(value) => Some(value),
        crate::style::Length::Zero => Some(0.0),
        _ => None,
    }
}

fn map_animation_timing(timing: TransitionTiming) -> TimeFunction {
    match timing {
        TransitionTiming::Linear => TimeFunction::Linear,
        TransitionTiming::EaseIn => TimeFunction::EaseIn,
        TransitionTiming::EaseOut => TimeFunction::EaseOut,
        TransitionTiming::EaseInOut => TimeFunction::EaseInOut,
    }
}

fn sample_animation_progress(animation: &mut ActiveAnimation, now_seconds: f64) -> ProgressSample {
    const IDLE: ProgressSample = ProgressSample {
        progress: None,
        keep_running: false,
    };
    if animation.keyframes.is_empty() {
        return IDLE;
    }
    if matches!(animation.play_state, PlayState::Paused) {
        return ProgressSample {
            progress: sample_completed_fill_progress(animation),
            keep_running: false,
        };
    }

    // The timeline starts on the frame that first samples the animation,
    // however long ago the frame before it was drawn.
    let started = *animation.started_at_seconds.get_or_insert(now_seconds);
    let elapsed_ms = ((now_seconds - started) * 1000.0) as f32;
    let local_ms = elapsed_ms - animation.delay_ms as f32;
    let duration_ms = animation.duration_ms.max(0) as f32;

    if local_ms < 0.0 {
        // Still in its delay: only a backwards fill shows the first frame.
        let progress = matches!(animation.fill_mode, FillMode::Backwards | FillMode::Both)
            .then(|| boundary_progress(animation.direction, 0, false));
        return ProgressSample {
            progress,
            keep_running: true,
        };
    }

    let total_iterations = match animation.repeat {
        Repeat::Count(count) => count,
        Repeat::Infinite => u32::MAX,
    };
    if total_iterations == 0 {
        return IDLE;
    }

    let ended = duration_ms <= f32::EPSILON
        || match animation.repeat {
            Repeat::Count(count) => local_ms / duration_ms >= count as f32,
            Repeat::Infinite => false,
        };
    if ended {
        return ProgressSample {
            progress: sample_completed_fill_progress(animation),
            keep_running: false,
        };
    }

    let overall_progress = local_ms / duration_ms;
    let iteration_index = overall_progress.floor().max(0.0) as u32;
    let iteration_progress = overall_progress.fract();
    let directed_progress = directed_progress(
        animation.direction,
        iteration_index,
        animation.timing.sample(iteration_progress),
    );
    ProgressSample {
        progress: Some(directed_progress),
        keep_running: true,
    }
}

/// What an animation that stopped advancing leaves on its element: a
/// paused one holds its first frame; a finished one holds its last frame
/// only with a forwards fill.
fn sample_completed_fill_progress(animation: &ActiveAnimation) -> Option<f32> {
    if matches!(animation.play_state, PlayState::Paused) {
        return Some(boundary_progress(animation.direction, 0, false));
    }
    match animation.fill_mode {
        FillMode::Forwards | FillMode::Both => Some(boundary_progress(
            animation.direction,
            completed_iteration_index(animation.repeat),
            true,
        )),
        FillMode::None | FillMode::Backwards => None,
    }
}

fn completed_iteration_index(repeat: Repeat) -> u32 {
    match repeat {
        Repeat::Count(count) => count.saturating_sub(1),
        Repeat::Infinite => 0,
    }
}

fn boundary_progress(direction: Direction, iteration_index: u32, at_end: bool) -> f32 {
    let raw = if at_end { 1.0 } else { 0.0 };
    directed_progress(direction, iteration_index, raw)
}

fn directed_progress(direction: Direction, iteration_index: u32, raw_progress: f32) -> f32 {
    let reverse = match direction {
        Direction::Normal => false,
        Direction::Reverse => true,
        Direction::Alternate => iteration_index % 2 == 1,
        Direction::AlternateReverse => iteration_index % 2 == 0,
    };
    if reverse {
        1.0 - raw_progress.clamp(0.0, 1.0)
    } else {
        raw_progress.clamp(0.0, 1.0)
    }
}

fn sample_style_fields(
    animation: &ActiveAnimation,
    progress: f32,
) -> Vec<(StyleField, StyleValue)> {
    const FIELDS: [StyleField; 12] = [
        StyleField::Opacity,
        StyleField::BorderRadius,
        StyleField::BackgroundColor,
        StyleField::Color,
        StyleField::BorderTopColor,
        StyleField::BorderRightColor,
        StyleField::BorderBottomColor,
        StyleField::BorderLeftColor,
        StyleField::BoxShadow,
        StyleField::Backdrop,
        StyleField::Transform,
        StyleField::TransformOrigin,
    ];
    let mut out = Vec::new();
    for field in FIELDS {
        if let Some(value) = sample_style_field(animation, field, progress) {
            out.push((field, value));
        }
    }
    out
}

fn sample_style_field(
    animation: &ActiveAnimation,
    field: StyleField,
    progress: f32,
) -> Option<StyleValue> {
    let mut previous: Option<(f32, StyleValue)> = None;
    let mut next: Option<(f32, StyleValue)> = None;
    for keyframe in &animation.keyframes {
        let Some(value) = keyframe.style_values.get(&field).cloned() else {
            continue;
        };
        if keyframe.progress <= progress {
            previous = Some((keyframe.progress, value.clone()));
        }
        if keyframe.progress >= progress {
            next = Some((keyframe.progress, value));
            break;
        }
    }
    sample_segment_value(previous, next, progress, |from, to, t| {
        field.interpolate_value(from, to, t)
    })
}

fn sample_layout_fields(animation: &ActiveAnimation, progress: f32) -> Vec<(LayoutField, f32)> {
    [LayoutField::Width, LayoutField::Height]
        .into_iter()
        .filter_map(|field| {
            sample_layout_field(animation, field, progress).map(|value| (field, value))
        })
        .collect()
}

fn sample_layout_field(
    animation: &ActiveAnimation,
    field: LayoutField,
    progress: f32,
) -> Option<f32> {
    let mut previous: Option<(f32, f32)> = None;
    let mut next: Option<(f32, f32)> = None;
    for keyframe in &animation.keyframes {
        let Some(value) = keyframe.layout_values.get(&field).copied() else {
            continue;
        };
        if keyframe.progress <= progress {
            previous = Some((keyframe.progress, value));
        }
        if keyframe.progress >= progress {
            next = Some((keyframe.progress, value));
            break;
        }
    }
    sample_segment_value(previous, next, progress, |from, to, t| {
        from + (to - from) * t
    })
}

fn sample_segment_value<T, F>(
    previous: Option<(f32, T)>,
    next: Option<(f32, T)>,
    progress: f32,
    interpolate: F,
) -> Option<T>
where
    T: Clone,
    F: Fn(T, T, f32) -> T,
{
    match (previous, next) {
        (Some((_, value)), None) | (None, Some((_, value))) => Some(value),
        (Some((from_progress, from)), Some((to_progress, to))) => {
            if (to_progress - from_progress).abs() <= f32::EPSILON {
                return Some(to);
            }
            let segment_t =
                ((progress - from_progress) / (to_progress - from_progress)).clamp(0.0, 1.0);
            Some(interpolate(from, to, segment_t))
        }
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests;

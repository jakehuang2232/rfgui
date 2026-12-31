//! The color that the parts of a picker change together.
use super::hsv::Hsv;
use rfgui::style::Color;
use rfgui::ui::{Binding, use_state};
use std::cell::Cell;
use std::rc::Rc;

pub(super) type ColorHandler = Rc<dyn Fn(Color)>;

/// Makes the next color from the last one.
type Change<'a> = dyn Fn(Hsv, Color) -> (Hsv, Color) + 'a;

#[derive(Clone)]
pub(super) struct Edit {
    pub color: Color,
    pub hsv: Hsv,
    pub disabled: bool,
    apply: Rc<dyn Fn(&Change<'_>)>,
    end: Rc<dyn Fn()>,
}

impl Edit {
    pub fn alpha(&self) -> u8 {
        self.color.to_rgba_u8()[3]
    }

    /// Replaces the color with what the function makes of it. The alpha stays.
    pub fn change(&self, change: impl Fn(Hsv) -> Hsv) {
        (self.apply)(&|hsv, color| {
            let next = change(hsv);
            (next, next.color(color.to_rgba_u8()[3]))
        });
    }

    pub fn change_alpha(&self, change: impl Fn(u8) -> u8) {
        (self.apply)(&|hsv, color| (hsv, color.with_alpha(change(color.to_rgba_u8()[3]))));
    }

    pub fn set(&self, color: Color) {
        (self.apply)(&|hsv, _| (hsv.following(color), color));
    }

    /// Call when a drag or a single step is over.
    pub fn end(&self) {
        (self.end)();
    }
}

/// Hooks up the props that the components have in common.
pub(super) fn use_edit(
    binding: &Option<Binding<Color>>,
    value: Option<Color>,
    disabled: Option<bool>,
    on_change: &Option<ColorHandler>,
    on_change_end: &Option<ColorHandler>,
) -> Edit {
    let own = use_state(|| value.unwrap_or(Color::rgb(255, 0, 0)));
    let binding = match binding {
        Some(binding) => binding.snapshot(),
        None => own.binding(),
    };
    let kept = use_state(|| Hsv::of(binding.get())).binding();
    let changed = use_state(|| Rc::new(Cell::new(false))).get();
    let color = binding.get();
    let hsv = kept.get().following(color);

    let end = {
        let (binding, changed) = (binding.clone(), changed.clone());
        let on_change_end = on_change_end.clone();
        Rc::new(move || {
            if changed.take()
                && let Some(on_change_end) = &on_change_end
            {
                on_change_end(binding.get_committed());
            }
        })
    };
    let on_change = on_change.clone();
    let apply = Rc::new(move |change: &Change<'_>| {
        let before = binding.get_committed();
        let (hsv, color) = change(kept.get_committed().following(before), before);
        kept.set(hsv);
        if color != before {
            changed.set(true);
            binding.set(color);
            if let Some(on_change) = &on_change {
                on_change(color);
            }
        }
    });
    Edit {
        color,
        hsv,
        disabled: disabled.unwrap_or(false),
        apply,
        end,
    }
}

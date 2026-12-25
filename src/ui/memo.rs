//! Values and functions a component keeps between renders.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use crate::ui::use_state;

/// What a `use_memo` slot keeps. The slot itself is never set, so it is
/// always equal to itself.
struct Kept<D, T>(Rc<RefCell<Option<(D, T)>>>);

impl<D, T> Clone for Kept<D, T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<D, T> PartialEq for Kept<D, T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Keeps what `compute` returned, and runs it again only in a render whose
/// `deps` differ from the ones it last ran with. `()` never differs.
///
/// Everything `compute` uses that can change belongs in `deps`; what is left
/// out stays as it was. `compute` must not call hooks.
///
/// ```ignore
/// let visible = use_memo((rows.clone(), query.get()), || filter(&rows, &query.get()));
/// ```
pub fn use_memo<D, T>(deps: D, compute: impl FnOnce() -> T) -> T
where
    D: PartialEq + 'static,
    T: Clone + 'static,
{
    let kept = use_state(|| Kept::<D, T>(Rc::default())).get();
    let current = match &*kept.0.borrow() {
        Some((of, value)) if *of == deps => Some(value.clone()),
        _ => None,
    };
    if let Some(value) = current {
        return value;
    }
    let value = compute();
    let previous = kept.0.replace(Some((deps, value.clone())));
    drop(previous);
    value
}

/// Keeps `callback`, and takes a new one only in a render whose `deps` differ
/// from the ones of the last it took. `()` never differs.
///
/// A component given a [`Callback`] as a prop is not rendered again for it
/// while it stays the same. A list hands one to all of its rows, and each
/// passes back what tells it apart:
///
/// ```ignore
/// let selected = use_state(|| None);
/// let current = selected.get();
/// let select = use_callback((), move |id| selected.set(Some(id)));
/// ids.iter().map(|&id| rsx! {
///     <Row key={id} id={id} selected={current == Some(id)} select={select.clone()} />
/// })
/// ```
///
/// A state read in `callback` has the value of the render that made it, so
/// put that value in `deps`, or change the state with `update`.
pub fn use_callback<D, A>(deps: D, callback: impl Fn(A) + 'static) -> Callback<A>
where
    D: PartialEq + 'static,
    A: 'static,
{
    use_memo(deps, || Callback::new(callback))
}

/// A function to pass to components. Copies of one are equal, and two that
/// were made apart are not; [`use_callback`] keeps one between renders.
pub struct Callback<A = ()>(Rc<dyn Fn(A)>);

impl<A> Callback<A> {
    pub fn new(callback: impl Fn(A) + 'static) -> Self {
        Self(Rc::new(callback))
    }

    pub fn call(&self, argument: A) {
        (self.0)(argument)
    }
}

impl<A> Clone for Callback<A> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<A> PartialEq for Callback<A> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl<A> fmt::Debug for Callback<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Callback")
    }
}

#[cfg(test)]
mod tests;

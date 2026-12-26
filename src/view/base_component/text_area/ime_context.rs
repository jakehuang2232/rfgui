//! `TextAreaImeContext` — given to the box of a projection via
//! `provide_context_node`, with what is being composed when the caret is in it.
//! The text of the projection shows that at the caret.
//!
//! See decision A7 in `docs/design/textarea-v2.md`.

#[derive(Clone, Debug)]
pub struct TextAreaImeContext {
    pub preedit: String,
    pub preedit_cursor: Option<(usize, usize)>,
    pub local_cursor_in_projection: usize,
}

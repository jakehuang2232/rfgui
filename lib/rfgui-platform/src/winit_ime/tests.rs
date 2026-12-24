//! Inject winit messages through the shared adapter. A real input method
//! and its candidate window need separate verification on a visible desktop.
use super::*;
use rfgui::{
    ui::{Binding, rsx},
    view::TextArea,
};

fn editor() -> (Viewport, Binding<String>) {
    let text = Binding::new(String::new());
    let mut v = Viewport::new();
    v.render_rsx(&rsx! {<TextArea auto_focus multiline={false} binding={text.clone()}/>})
        .unwrap();
    (v, text)
}

fn compose(v: &mut Viewport, reading: &str, result: &str) {
    dispatch(v, Ime::Enabled);
    for text in [reading, result] {
        dispatch(v, Ime::Preedit(text.into(), Some((0, text.len()))));
        assert!(v.is_ime_composing());
    }
    dispatch(v, Ime::Preedit(String::new(), None));
    dispatch(v, Ime::Commit(result.into()));
    assert!(!v.is_ime_composing());
    dispatch(v, Ime::Disabled);
}

#[test]
fn untagged_commit_after_a_window_switch_cannot_reach_either_editor() {
    let (mut a, chinese) = editor();
    let (mut b, japanese) = editor();
    b.set_host_focus(false);
    dispatch(&mut a, Ime::Enabled);
    dispatch(&mut a, Ime::Preedit("ㄊㄞˊ".into(), None));
    a.set_host_focus(false);
    b.set_host_focus(true);
    compose(&mut b, "にほんご", "日本語");
    b.set_host_focus(false);
    a.set_host_focus(true);
    dispatch(&mut a, Ime::Preedit(String::new(), None));
    dispatch(&mut a, Ime::Commit("台".into()));
    assert_eq!(chinese.snapshot().get(), "");
    compose(&mut a, "ㄊㄞˊㄨㄢ", "臺灣");
    assert_eq!(chinese.snapshot().get(), "臺灣");
    assert_eq!(japanese.snapshot().get(), "日本語");
}

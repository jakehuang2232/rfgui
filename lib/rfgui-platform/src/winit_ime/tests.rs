//! Inject winit messages through the shared adapter. A real input method
//! and its candidate window need separate verification on a visible desktop.
use super::*;
use rfgui::{
    app::{AppEvent, WindowRelation},
    host::WindowHost,
    ui::{Binding, rsx},
    view::{TextArea, Viewport},
};
use std::rc::Rc;

fn editor() -> (Rc<WindowHost>, Binding<String>) {
    let text = Binding::new(String::new());
    let mut v = Viewport::new();
    v.render_rsx(&rsx! {<TextArea auto_focus multiline={false} binding={text.clone()}/>})
        .unwrap();
    let host = WindowHost::new(WindowRelation::Independent, None);
    host.connect(v, |_| {});
    (host, text)
}

fn is_composing(host: &WindowHost) -> bool {
    host.with_viewport(|v| v.is_ime_composing()).unwrap()
}

fn compose(v: &WindowHost, reading: &str, result: &str) {
    v.push(input(Ime::Enabled));
    for text in [reading, result] {
        v.push(input(Ime::Preedit(text.into(), Some((0, text.len())))));
        assert!(is_composing(v));
    }
    v.push(input(Ime::Preedit(String::new(), None)));
    v.push(input(Ime::Commit(result.into())));
    assert!(!is_composing(v));
    v.push(input(Ime::Disabled));
}

#[test]
fn untagged_commit_after_a_window_switch_cannot_reach_either_editor() {
    let (a, chinese) = editor();
    let (b, japanese) = editor();
    b.push(AppEvent::HostFocus(false));
    a.push(input(Ime::Enabled));
    a.push(input(Ime::Preedit("ㄊㄞˊ".into(), None)));
    a.push(AppEvent::HostFocus(false));
    b.push(AppEvent::HostFocus(true));
    compose(&b, "にほんご", "日本語");
    b.push(AppEvent::HostFocus(false));
    a.push(AppEvent::HostFocus(true));
    a.push(input(Ime::Preedit(String::new(), None)));
    a.push(input(Ime::Commit("台".into())));
    assert_eq!(chinese.snapshot().get(), "");
    compose(&a, "ㄊㄞˊㄨㄢ", "臺灣");
    assert_eq!(chinese.snapshot().get(), "臺灣");
    assert_eq!(japanese.snapshot().get(), "日本語");
}

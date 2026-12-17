use super::*;

#[test]
fn platform_requests_empty_by_default() {
    let r = PlatformRequests::default();
    assert!(r.is_empty());
}

#[test]
fn applying_services_consumes_only_portable_requests_once() {
    use std::sync::{Arc, Mutex};
    let calls = Arc::new(Mutex::new(Vec::new()));
    let cursors = calls.clone();
    let mut cursor =
        CallbackCursorSink::new(move |value| cursors.lock().unwrap().push(Some(value)));
    let redraws = calls.clone();
    let redraw = CallbackRedrawRequester::new(move || redraws.lock().unwrap().push(None));
    let mut clipboard = NullClipboard::default();
    clipboard.set("old");
    let mut batch = PlatformRequests {
        cursor: Some(Cursor::Text),
        request_redraw: true,
        request_paste: true,
        clipboard_write: Some("新的".into()),
        window_commands: vec![WindowCommand::Close],
        ime_commands: vec![ImeCommand::Disable],
        ..Default::default()
    };
    for expected in [Some("新的"), None] {
        let text = batch.apply_services(PlatformServices {
            clipboard: &mut clipboard,
            cursor: &mut cursor,
            redraw: &redraw,
        });
        assert_eq!(text.as_deref(), expected);
    }
    assert_eq!(*calls.lock().unwrap(), [Some(Cursor::Text), None]);
    assert_eq!(batch.window_commands, [WindowCommand::Close]);
    assert_eq!(batch.ime_commands, [ImeCommand::Disable]);
}

#[test]
fn headless_hosts_keep_independent_clipboards_and_filter_empty_paste() {
    let mut a = HeadlessBackend::default();
    let mut b = HeadlessBackend::default();
    let mut view = crate::view::Viewport::new();
    view.set_clipboard_text("alpha");
    view.request_redraw();
    let mut requests = view.drain_platform_requests();
    requests.apply_services(a.services());
    assert!(requests.is_empty());
    assert_eq!(a.clipboard.get().as_deref(), Some("alpha"));
    assert_eq!(b.clipboard.get(), None);
    b.clipboard.set("");
    requests.request_paste = true;
    assert!(requests.apply_services(b.services()).is_none());
    assert!(requests.is_empty());
}

use super::*;

#[test]
fn headless_viewports_keep_their_own_clipboard() {
    let mut a = crate::view::Viewport::new();
    let mut b = crate::view::Viewport::new();
    a.set_clipboard_text("alpha");
    assert_eq!(a.clipboard_text().as_deref(), Some("alpha"));
    a.flush_platform();
    let host = a.platform_mut::<HeadlessBackend>().unwrap();
    assert_eq!(host.clipboard.get().as_deref(), Some("alpha"));
    host.clipboard.set("beta");
    assert_eq!(a.clipboard_text().as_deref(), Some("beta"));
    assert_eq!(b.clipboard_text(), None);
}

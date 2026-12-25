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

#[test]
fn the_clipboard_holds_one_thing_in_several_forms() {
    let mut view = crate::view::Viewport::new();
    let image = crate::platform::ImageData::new(1, 1, vec![1, 2, 3, 255]).unwrap();
    view.set_clipboard_items(vec![
        DragPayload::Html("<b>a</b>".into()),
        DragPayload::Image(image.clone()),
        DragPayload::Text(String::new()),
    ]);
    view.flush_platform();
    let data = crate::ui::DataTransfer::from(view.clipboard_items());
    assert_eq!(data.html().as_deref(), Some("<b>a</b>"));
    assert_eq!(data.image(), Some(image));
    assert_eq!(data.text(), None);
}

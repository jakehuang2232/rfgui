//! Exercise keyboard defaults against the real control tree and its popup.
use rfgui::platform::{Key, Modifiers, PlatformKeyEvent};
use rfgui::ui::{Binding, render_root, rsx};
use rfgui::view::{Element, Viewport};
use rfgui_components::{Button, Select};

fn label(value: &String, _: usize) -> String {
    value.clone()
}

fn draw(view: &mut Viewport, selected: &Binding<String>) {
    let root = view.with_ui_runtime(|| render_root(|| rsx! {
        <Element>
            <Select::<String,String> value={selected.clone()}
                data={vec!["A".into(),"B".into()]} to_label={label as fn(&String,usize)->String}/>
            <Button disabled>"Skip"</Button>
            <Button>"Next"</Button>
        </Element>
    }));
    view.render_rsx(&root).unwrap();
}

fn has_option(view: &Viewport) -> bool {
    view.node_arena().iter().any(|(_, node)| {
        node.element
            .as_any()
            .downcast_ref::<rfgui::view::base_component::Text>()
            .is_some_and(|text| text.content() == "B")
    })
}

#[test]
fn tab_closes_select_and_skips_disabled_button_without_changing_selection() {
    let mut view = Viewport::new();
    view.set_size(400, 300);
    let selected = Binding::new("A".to_string());
    draw(&mut view, &selected);
    assert!(!has_option(&view));
    let mut tab = PlatformKeyEvent {
        key: Key::Tab,
        characters: None,
        modifiers: Modifiers::empty(),
        repeat: false,
        is_composing: false,
        pressed: true,
        timestamp: rfgui::time::Instant::now(),
    };
    assert!(view.dispatch_platform_key_event_outcome(&tab).handled);
    draw(&mut view, &selected);
    assert!(!has_option(&view));
    let open = PlatformKeyEvent {
        key: Key::Enter,
        ..tab.clone()
    };
    assert!(view.dispatch_platform_key_event_outcome(&open).handled);
    view.dispatch_platform_key_event_outcome(&PlatformKeyEvent {
        pressed: false,
        ..open
    });
    draw(&mut view, &selected);
    assert!(has_option(&view));
    let select = view.focused_node_id().unwrap();
    let controls = view.node_arena().children_of(view.node_arena().roots()[0]);
    let next = *controls.last().unwrap();
    assert!(view.dispatch_platform_key_event_outcome(&tab).handled);
    assert_eq!(view.focused_node_id(), Some(next));
    draw(&mut view, &selected);
    assert!(!has_option(&view));
    assert_eq!(selected.snapshot().get(), "A");
    tab.modifiers = Modifiers::SHIFT;
    assert!(view.dispatch_platform_key_event_outcome(&tab).handled);
    assert_eq!(view.focused_node_id(), Some(select));
    draw(&mut view, &selected);
    assert!(!has_option(&view));
    view.set_host_focus(false);
    draw(&mut view, &selected);
    view.set_host_focus(true);
    draw(&mut view, &selected);
    assert!(!has_option(&view));
}

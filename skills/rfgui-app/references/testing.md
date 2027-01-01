# Testing an app without a window

The helpers below find things by role and name, act on them and render the next frame. Copy them into the tests of the app.

```rust
use rfgui::app::{App, AppContext};
use rfgui::platform::{
    Modifiers, PlatformInputType, PlatformPointerButton, PlatformPointerEvent,
    PlatformPointerEventKind, PlatformTextInput, PlatformWheelEvent, WheelDeltaMode, WheelPhase,
};
use rfgui::ui::{AriaRole, RsxNode, component, rsx, use_state};
use rfgui::view::viewport::{SemanticAction, SemanticNode};
use rfgui::view::{Element, Text, Viewport};
use rfgui_components::{Button, Dialog, Select, TextField};
use std::rc::Rc;
use std::time::Duration;

fn label(size: &String, _index: usize) -> String {
    size.clone()
}

#[component]
fn Order() -> RsxNode {
    let name = use_state(String::new);
    let size = use_state(|| "Small".to_string());
    let asking = use_state(|| false);
    let sent = use_state(|| false);
    let error = name.get().is_empty().then(|| "Enter a name".to_string());
    let ready = error.is_none();
    let ask: Rc<dyn Fn()> = {
        let asking = asking.clone();
        Rc::new(move || asking.set(ready))
    };
    let send = {
        let (asking, sent) = (asking.clone(), sent.clone());
        move |_: &mut rfgui::ui::ClickEvent| {
            asking.set(false);
            sent.set(true);
        }
    };
    rsx! {
        <Element>
            <TextField label="Name" binding={name.binding()} error={error} />
            <Select::<String, String>
                accessible_name="Size"
                data={vec!["Small".to_string(), "Large".to_string()]}
                to_label={label as fn(&String, usize) -> String}
                to_value={label as fn(&String, usize) -> String}
                value={size.binding()}
            />
            <Button on_click={move |_| ask()}>Order</Button>
            <Dialog open={asking.binding()} title="Send the order?" actions={rsx! {
                <Button on_click={send}>Send</Button>
            }}>
                <Text>{format!("{} for {}", size.get(), name.get())}</Text>
            </Dialog>
            {sent.get().then(|| rsx! { <Text>Sent</Text> })}
        </Element>
    }
}

struct OrderApp;

impl App for OrderApp {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        rsx! { <Order /> }
    }
}

fn open(app: impl App + 'static) -> Viewport {
    let mut view = Viewport::new();
    view.set_size(800, 600);
    view.set_app(Box::new(app));
    view.render_frame();
    view
}

fn find(view: &Viewport, role: AriaRole, name: &str) -> Option<SemanticNode> {
    let tree = view.semantic_tree();
    let found = tree.nodes().iter().find(|node| {
        node.properties.role == role && node.properties.label.as_deref() == Some(name)
    });
    found.cloned()
}

fn act(view: &mut Viewport, role: AriaRole, name: &str, action: SemanticAction) {
    let Some(node) = find(view, role, name) else {
        let tree = view.semantic_tree();
        let all: Vec<_> = tree.nodes().iter().map(|node| &node.properties).collect();
        panic!("no {role:?} {name:?} in {all:#?}");
    };
    assert!(view.dispatch_semantic_action(&node.id, action), "{name} is not available");
    view.render_frame();
}

fn press(view: &mut Viewport, name: &str) {
    act(view, AriaRole::Button, name, SemanticAction::Activate);
}

fn type_into(view: &mut Viewport, field: &str, text: &str) {
    act(view, AriaRole::TextBox, field, SemanticAction::Focus);
    assert!(view.dispatch_platform_text_input(&PlatformTextInput {
        text: text.into(),
        input_type: PlatformInputType::Typing,
        is_composing: false,
    }));
    view.render_frame();
}

fn choose(view: &mut Viewport, select: &str, option: &str) {
    act(view, AriaRole::ComboBox, select, SemanticAction::Activate);
    act(view, AriaRole::Option, option, SemanticAction::Activate);
}

/// Clicks at a place in logical pixels, such as the middle of the `bounds` of a
/// node. Finds what is on top there, as a mouse does.
fn click(view: &mut Viewport, x: f32, y: f32) {
    use PlatformPointerEventKind::{Click, Down, Move, Up};
    let left = PlatformPointerButton::Left;
    for kind in [Move { x, y }, Down(left), Up(left), Click(left)] {
        view.dispatch_platform_pointer_event(&PlatformPointerEvent::mouse(kind));
    }
    view.render_frame();
}

/// Scrolls down what is at this place.
fn scroll(view: &mut Viewport, position: (f32, f32), pixels: f32) {
    let event = PlatformWheelEvent {
        delta_x: 0.0,
        delta_y: pixels,
        position,
        modifiers: Modifiers::default(),
        delta_mode: WheelDeltaMode::Pixel,
        phase: WheelPhase::Changed,
        timestamp: view.now(),
    };
    view.dispatch_platform_wheel_event(&event);
    view.render_frame();
}

/// Lets animations end, then draws the app into a file in the folder that
/// `PICTURES` names. Does nothing without that.
fn save(view: &mut Viewport, name: &str) {
    let Some(folder) = std::env::var_os("PICTURES") else {
        return;
    };
    view.advance(Duration::from_secs(1));
    let file = std::path::Path::new(&folder).join(name);
    std::fs::write(file, view.picture().unwrap().to_png()).unwrap();
}

// In a project, this is a `#[test]`.
fn main() {
    let mut view = open(OrderApp);
    let field = find(&view, AriaRole::TextBox, "Name").unwrap();
    assert_eq!(field.properties.description.as_deref(), Some("Enter a name"));
    press(&mut view, "Order");
    assert!(find(&view, AriaRole::Dialog, "Send the order?").is_none());
    let button = find(&view, AriaRole::Button, "Order").unwrap();
    assert!(button.bounds.x + button.bounds.width <= 800.0);

    type_into(&mut view, "Name", "Ada");
    choose(&mut view, "Size", "Large");
    press(&mut view, "Order");
    assert!(find(&view, AriaRole::Dialog, "Send the order?").is_some());
    assert!(find(&view, AriaRole::StaticText, "Large for Ada").is_some());

    let send = find(&view, AriaRole::Button, "Send").unwrap().bounds;
    click(&mut view, send.x + send.width / 2.0, send.y + send.height / 2.0);
    assert!(find(&view, AriaRole::StaticText, "Sent").is_some());
    scroll(&mut view, (400.0, 300.0), 100.0);
    save(&mut view, "sent.png");
}
```

| Component | Role | Name and state |
| --- | --- | --- |
| `Text` | `StaticText` | Its text is the name. Inside of a button it becomes the name of the button |
| `Button`, `IconButton` | `Button` | Its text, or `accessible_name` |
| `TextField` | `TextBox` | `label` or `accessible_name`. The text is in `value`, the error or hint in `description` |
| `Select` | `ComboBox` | `accessible_name`. Its items are `Option`s and exist while it is open |
| `Dialog` | `Dialog` | `title`. What is behind it is not in the tree while it is open |
| An `Element` | None | Only with `semantics={Semantics::new(AriaRole::ListItem).label(...)}`. Give rows one to find them |

- A press on a control that is disabled is refused, and `act` fails.
- `bounds` are in logical pixels from the top left of the window. `press` reaches a button wherever it is. `click` also notices if something covers it.
- Results of `ui_channel` arrive with a later `render_frame`. Render in a loop with a short sleep and a deadline until the text is there.
- To pick an item of the menu bar, pass its place in `view.menu_bar().items()` to `view.dispatch_app_menu`. `menu_item_enabled` tells whether it is gray. `MenuBar` shows from the second `render_frame` on.
- `Viewport::new()` has no file dialogs. Test the function that does the work by itself. To test the way there as well, write a `Platform` whose `show_file_dialog` keeps the reply, and pass it to `Viewport::with_platform`; `src/platform/PLATFORM.md` has a minimal one. `RecordingPlatform` and the feature `renderer-test-support` are for the tests of RFGUI itself.

## Time

`view.advance(duration)` lets time pass at once: animations move on, and `use_timeout` and `use_interval` fire. From the first call on, the time of that viewport stands still in between. `view.now()` is that time, for the timestamps of wheel and touch events. `advance` waits for images that are loading, but not for threads of the app.

## Pictures

`view.picture()` draws what the app shows now, in the size of `set_size`. For sharper text, call `set_scale_factor(2.0)` and `set_size` with twice the pixels.

- A test should not need it to pass, as not every machine has a GPU. The example saves one only for `PICTURES=/path/to/folder cargo test`.
- Something that fades in is not to be seen yet in the frame that adds it. Call `advance` first.
- Fonts and edges differ between systems, so do not compare pictures pixel by pixel with saved ones.
- The clipboard, the shortcuts and light or dark come from the platform, and `Viewport::new()` has one that is the same everywhere. A hint such as "Ctrl+K" can say something else in the real window.
- Look at several states: empty, full, an error, a dialog, a narrow window, light and dark.

## Looking at the running app

| Environment variable | Shows |
| --- | --- |
| `RFGUI_DEBUG_GEOMETRY_OVERLAY=1` | Outlines of the elements |
| `RFGUI_DEBUG_RETAINED_AUTO=1` | What is drawn again: green is reused, orange and red are not |
| `RFGUI_TRACE_RENDER_TIME=1` | How long each part of a frame takes, on the console |

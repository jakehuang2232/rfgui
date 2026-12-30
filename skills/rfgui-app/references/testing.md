# Testing an app without a window

The helpers below find things by role and name, act on them and render the next frame. Copy them into the tests of the app.

```rust
use rfgui::app::{App, AppContext};
use rfgui::platform::{PlatformInputType, PlatformTextInput};
use rfgui::ui::{AriaRole, RsxNode, component, rsx, use_state};
use rfgui::view::viewport::{SemanticAction, SemanticNode};
use rfgui::view::{Element, Text, Viewport};
use rfgui_components::{Button, Dialog, Select, TextField};
use std::rc::Rc;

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

// In a project, this is a `#[test]`.
fn main() {
    let mut view = open(OrderApp);
    let field = find(&view, AriaRole::TextBox, "Name").unwrap();
    assert_eq!(field.properties.description.as_deref(), Some("Enter a name"));
    press(&mut view, "Order");
    assert!(find(&view, AriaRole::Dialog, "Send the order?").is_none());

    type_into(&mut view, "Name", "Ada");
    choose(&mut view, "Size", "Large");
    press(&mut view, "Order");
    assert!(find(&view, AriaRole::Dialog, "Send the order?").is_some());
    assert!(find(&view, AriaRole::StaticText, "Large for Ada").is_some());

    press(&mut view, "Send");
    assert!(find(&view, AriaRole::StaticText, "Sent").is_some());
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
- An animation or a `use_timeout` goes by the real time. Results of `ui_channel` arrive with a later `render_frame`. Render in a loop with a short sleep and a deadline until the text is there.
- `Viewport::new()` has no file dialogs. Test the function that does the work by itself. To test the way there as well, write a `Platform` whose `show_file_dialog` keeps the reply, and pass it to `Viewport::with_platform`; `src/platform/PLATFORM.md` has a minimal one. `RecordingPlatform` and the feature `renderer-test-support` are for the tests of RFGUI itself.

There is no layout: `bounds` mean nothing, and a virtual list does not know which rows are in view.

## Looking at the running app

| Environment variable | Shows |
| --- | --- |
| `RFGUI_DEBUG_GEOMETRY_OVERLAY=1` | Outlines of the elements |
| `RFGUI_DEBUG_RETAINED_AUTO=1` | What is drawn again: green is reused, orange and red are not |
| `RFGUI_TRACE_RENDER_TIME=1` | How long each part of a frame takes, on the console |

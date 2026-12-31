# Component library

`rfgui-components` has the parts below. Look up all props in the `*Props` struct of the component, or in the parameters of its function, in `src/inputs`, `src/layout` and `src/utils` of the package.

| Component | Important props |
| --- | --- |
| `Button` | `on_click`, `variant`, `color`, `size`, `disabled`, `full_width`, `start_icon`, `end_icon`. The label is its child |
| `IconButton` | `on_click`, `accessible_name`, `tooltip`. The icon is its child |
| `TextField` | `label` or `accessible_name`, `binding`, `placeholder`, `hint`, `error`, `max_length`, `on_change`, `on_submit` |
| `NumberField::<T>` | `binding`, `min`, `max`, `step`, `label` |
| `Checkbox`, `Switch` | `label`, and `binding` or `checked` with `on_change` |
| `RadioGroup::<T>` with `Radio::<T>` | `binding` and `label` on the group, `value` and `label` on each |
| `Select::<Data, Value>` | `data`, `to_label`, `to_value`, `value` as a binding |
| `Slider` | `binding`, `min`, `max`, `label` |
| `ColorPicker` | The complete panel: `binding` as a `Binding<Color>`, `area` as a `ColorPickerArea` (`Wheel(ColorWheelShape)` or `Rectangle`), `alpha`, `formats` as a `Vec<ColorFormat>`, `swatches`, `on_add_swatch`, `preview`, `width`, `on_change`, `on_change_end` |
| `ColorField` | A button with the color that opens a `ColorPicker` in a popup. The same props, and `label`, `compact` |
| `ColorWheel` | Only the ring with a triangle or a square: `binding`, `shape` as a `ColorWheelShape`, `size` and `ring_width` in pixels, `on_change`, `on_change_end` |
| `ToggleButton`, `ToggleButtonGroup` | `value`, `selected`, and a binding as `value` of the group |
| `Tabs::<T>`, `TabList`, `Tab::<T>`, `TabPanel::<T>` | `binding` on `Tabs`, `value` on the tabs and panels |
| `Dialog` | `open` as a binding, `title`, `actions`, `persistent` |
| `Alert` | `severity`, `on_close`. The message is its child |
| `Snackbar` | `open`, `message`, `auto_hide_duration`, `on_close` |
| `Tooltip` | `placement`. `Button` and `IconButton` take one as `tooltip` and show it under the pointer: `tooltip={rsx! { <Tooltip>"Save"</Tooltip> }}`. Text wraps at 300 px |
| `ProgressBar`, `Spinner` | `value` and `max`. Without a value the bar shows that something is going on |
| `Table::<T>` | `rows` as `Rc<Vec<T>>`, `columns`, `height`, `sort`. Builds only the rows in view |
| `VirtualList`, `DynamicVirtualList` | `item_count`, `row_height`, `height`, `row_key`, `render_row` |
| `TreeView::<T>` | `nodes`, `expanded_binding`, `selected_binding` |
| `Grid`, `GridCell` | `columns`, `column_gap`, `row_gap`, `column_span`. Every child is a cell |
| `Accordion`, `Window`, `MenuBar`, `TitleBar` | `Window` is a panel inside the app, not a window of the system |
| Icons, in `rfgui_components::material_symbol` | One component for each symbol: `<DeleteIcon />`. Their size is the `font_size` |

- With `binding`, a control changes the state by itself. With `value` or `checked` it only shows what it is given, and `on_change` has to change the state.
- `on_change` and `on_submit` of the library take an `Rc<dyn Fn(...)>`. Give the variable that type.
- `to_label` and `to_value` of `Select` are plain functions, not closures that capture. The value can be an enum or an `Option` of one, for example for a filter with "All".

## A form

```rust
use rfgui::style::{Layout, Length};
use rfgui::ui::{ClickEvent, RsxNode, component, rsx, use_state};
use rfgui::view::{Element, Text};
use rfgui_components::{
    Button, ButtonColor, ButtonVariant, Dialog, Radio, RadioGroup, Select, Slider, Switch,
    TextField, use_theme,
};

#[derive(Clone, Copy, PartialEq)]
enum Plan {
    Free,
    Team,
}

fn label(name: &String, _index: usize) -> String {
    name.clone()
}

#[component]
fn Settings() -> RsxNode {
    let (theme, _) = use_theme();
    let name = use_state(String::new);
    let plan = use_state(|| Plan::Free);
    let language = use_state(|| "English".to_string());
    let volume = use_state(|| 40.0_f64);
    let updates = use_state(|| true);
    let asking = use_state(|| false);

    let error = name.get().is_empty().then(|| "Enter a name".to_string());
    let languages = vec!["English".to_string(), "Deutsch".to_string()];
    let ask = {
        let asking = asking.clone();
        move |_: &mut ClickEvent| asking.set(true)
    };
    let cancel = asking.clone();
    let reset = {
        let (asking, volume) = (asking.clone(), volume.clone());
        move |_: &mut ClickEvent| {
            volume.set(40.0);
            asking.set(false);
        }
    };
    rsx! {
        <Element style={{
            width: Length::px(320.0),
            layout: Layout::flow().column(),
            gap: theme.spacing.md,
        }}>
            <TextField label="Name" binding={name.binding()} error={error} />
            <RadioGroup::<Plan> label="Plan" binding={plan.binding()}>
                <Radio::<Plan> value={Plan::Free} label="Free" />
                <Radio::<Plan> value={Plan::Team} label="Team" />
            </RadioGroup>
            <Select::<String, String>
                accessible_name="Language"
                data={languages}
                to_label={label as fn(&String, usize) -> String}
                to_value={label as fn(&String, usize) -> String}
                value={language.binding()}
            />
            <Slider label="Volume" binding={volume.binding()} min=0.0 max=100.0 />
            <Switch label="Look for updates" binding={updates.binding()} />
            <Button color={ButtonColor::Error} variant={ButtonVariant::Outlined} on_click={ask}>
                "Reset…"
            </Button>
            <Dialog open={asking.binding()} title="Reset the volume?" actions={rsx! {
                <Button variant={ButtonVariant::Text} on_click={move |_| cancel.set(false)}>Cancel</Button>
                <Button on_click={reset}>Reset</Button>
            }}>
                <Text>"It goes back to 40."</Text>
            </Dialog>
        </Element>
    }
}
```

## Many rows

```rust
use rfgui::style::{Layout, Length};
use rfgui::ui::{RsxNode, component, rsx, use_memo, use_state};
use rfgui::view::{Element, Text};
use rfgui_components::{Table, TableColumn, VirtualList, VirtualRowBuilder};
use std::rc::Rc;

struct File {
    name: String,
    bytes: u64,
}

#[component]
fn Files() -> RsxNode {
    let files = use_memo((), || {
        let file = |i: u64| File { name: format!("file-{i}.txt"), bytes: i * 37 };
        Rc::new((0..10_000).map(file).collect::<Vec<_>>())
    });
    let sort = use_state(|| None);
    let columns = vec![
        TableColumn::text("Name", |file: &File| file.name.clone())
            .share(1.0)
            .sort_by(|a, b| a.name.cmp(&b.name)),
        TableColumn::text("Bytes", |file: &File| file.bytes.to_string())
            .width(90.0)
            .align_end()
            .sort_by(|a, b| a.bytes.cmp(&b.bytes)),
    ];
    let row: VirtualRowBuilder = Rc::new(|index| rsx! { <Text>{format!("Row {index}")}</Text> });
    rsx! {
        <Element style={{ width: Length::px(480.0), layout: Layout::flow().column() }}>
            <Table::<File> rows={files} columns={columns} height=320.0 sort={sort.binding()} accessible_name="Files" />
            <VirtualList item_count=100_000 row_height=28.0 height=224.0 render_row={row} />
        </Element>
    }
}
```

A row loses its state when it scrolls out of view. Keep what has to last in the component around the list. Give `row_key` when rows can move.

## Theme

`use_theme()` returns the theme and a function that sets another one. It follows light and dark of the system until the app sets one.

- `theme.color`: `layer.app`, `layer.surface`, `layer.raised`, `text.primary`, `text.secondary`, `primary.base` with `primary.on` for what is on top of it, the same for `error`, `warning`, `success` and `info`, `state.hover`, `border`, `divider`. Clone them: `background: theme.color.layer.raised.clone()`. A `Border` takes a reference: `theme.color.divider.as_ref()`.
- `theme.spacing`: `xs`, `sm`, `md`, `lg`, `xl`, for `gap` and `padding`.
- `theme.radius`: `sm`, `md`, `lg`. `Length`s for `BorderRadius`.
- `theme.typography.size`: `xs` to `xl`, for `font_size`.
- `Theme::light()` and `Theme::dark()` make the two built-in themes.

`rfgui` knows no theme. An `Element` or a `Text` has the color of the nearest element that sets one, so set `background` and `color` at the root of the app.

## Colors of your own

Change a copy of the theme, and set it once at the root, before anything calls `use_theme`. The components of the library and your own then follow it, with the light or dark setting of the system.

```rust
use rfgui::style::{BorderRadius, Color, ColorLike, Length};
use rfgui::ui::{RsxNode, component, global_state, rsx};
use rfgui_components::{Button, Theme, ThemeChoice};

fn color(hex: &'static str) -> Box<dyn ColorLike> {
    Box::new(Color::hex(hex))
}

fn with_colors(mut theme: Theme, accent: &'static str, on_accent: &'static str) -> Theme {
    theme.color.primary.base = color(accent);
    theme.color.primary.on = color(on_accent);
    theme.component.button.radius = BorderRadius::uniform(Length::px(8.0));
    theme
}

#[component]
fn Root() -> RsxNode {
    global_state(|| ThemeChoice::System {
        light: with_colors(Theme::light(), "#0f766e", "#ffffff"),
        dark: with_colors(Theme::dark(), "#5eead4", "#042f2e"),
    });
    rsx! { <Button>Save</Button> }
}
```

To let the user choose, call the function from `use_theme_choice` with `ThemeChoice::Fixed(theme)`. Two themes are equal only if one is a clone of the other, so do not build a new one in each render.

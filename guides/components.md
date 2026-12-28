# Components

How to write components with `#[component]` and `rsx!`: composition, props and children, keys, and the two ways to go beyond the built-in elements.

## Reusable composition

```rust
use rfgui::style::{Layout, Length};
use rfgui::ui::{RsxNode, component, rsx};
use rfgui::view::{Element, Text};

#[component]
fn Card() -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::px(180.0),
            height: Length::px(100.0),
            layout: Layout::flow().column(),
        }}>
            <Text>Hello Component</Text>
        </Element>
    }
}
```

## Props and children

A component's parameters are its props. An `Option` prop may be left out, or given its value directly; a `children: Vec<RsxNode>` parameter takes the nested content. The component node keeps its props and the render borrows them, so a parameter is `&T` (`&str` and `&[T]` for a `String` or `Vec<T>` prop), or a `Copy` value; clone what the output takes.

```rust
use rfgui::style::{Border, BorderRadius, Color, Layout, Length, Padding};
use rfgui::ui::{RsxNode, component, rsx};
use rfgui::view::{Element, Text};

#[component]
fn Panel(title: &str, accent: Option<Color>, children: Vec<RsxNode>) -> RsxNode {
    let accent = accent.unwrap_or(Color::rgb(31, 41, 55));
    rsx! {
        <Element style={{
            layout: Layout::flow().column(),
            gap: Length::px(8.0),
            padding: Padding::uniform(Length::px(12.0)),
            border: Border::uniform(Length::px(2.0), &accent),
            border_radius: BorderRadius::uniform(Length::px(10.0)),
        }}>
            <Text>{title}</Text>
            {children}
        </Element>
    }
}

fn danger_zone() -> RsxNode {
    rsx! {
        <Panel title="Danger zone" accent={Color::rgb(224, 108, 117)}>
            <Text>Deleting a project cannot be undone.</Text>
        </Panel>
    }
}
```

## Skipping unchanged components

A component whose props and children equal those of its last render, and whose state did not change, is not rendered again. A closure made during a render is a new one each time, and a `Binding` carries the value of its render, so passing either renders the component again. Keep one instead:

- `use_callback(deps, callback)` keeps a function, as a `Callback` to pass to components.
- `use_memo(deps, compute)` keeps any other value, such as a filtered list.

Both take a new one only when `deps` differ from the last render's; `()` never differs. They are hooks, so call them outside loops: a list hands one callback to all of its rows, and each row passes back its own id.

```rust
use rfgui::ui::{Callback, RsxNode, component, rsx, use_callback, use_state};
use rfgui::view::{Element, Text};

#[component]
fn Row(id: usize, selected: bool, select: &Callback<usize>) -> RsxNode {
    let select = select.clone();
    rsx! {
        <Element on_click={move |_| select.call(id)}>
            <Text>{if selected { "Selected" } else { "Not selected" }}</Text>
        </Element>
    }
}

#[component]
fn List(ids: &[usize]) -> RsxNode {
    let selected = use_state(|| None::<usize>);
    let current = selected.get();
    let select = use_callback((), move |id| selected.set(Some(id)));
    let rows = ids.iter().map(|&id| {
        rsx! { <Row key={id} id={id} selected={current == Some(id)} select={select.clone()} /> }
    });
    rsx! { <Element>{rows.collect::<Vec<_>>()}</Element> }
}
```

Selecting a row renders the list and the rows whose `selected` changed. A state read inside a kept callback still has the value of the render that made it: add that value to `deps`, or change the state with `update`, which receives the current one.

## Custom layout

A component that places its children with its own algorithm, such as a grid, a masonry wall or a dock, implements `LayoutPolicy` from `rfgui::view::layout` and passes it to an `Element` through the `custom_layout` prop. `measure` sizes the content and `place` positions the children; a child carries per-child input, such as a column span, in its `layout_data` prop. The `Element` keeps handling padding, borders, scrolling, clipping, hit testing and painting.

The [custom layouts guide](custom-layouts.md) walks through a complete policy. `Grid` in `rfgui-components` is built this way.

## Custom host paint

A host element that paints content of its own implements a retained paint hook on `ElementTrait` instead of building render passes:

- `record_custom_leaf_paint` / `record_custom_wrapper_paint` record typed fill commands covering the engine-provided bounds, before or after the children the engine traverses.
- `prepared_gpu_paint_source` returns a `GpuPaintSource` frozen in `Layoutable::prepare_paint_resources`: one validated WGSL draw, or a set of render passes, that the engine renders into its own texture and composites with the scene's transforms, clips, and effects. `examples/bin/01_window/pages/custom_gpu/particle_demo.rs` is a complete example with one draw, and `examples/bin/01_window/pages/render_passes` one with passes.

Prefer composing built-in elements when they can express the content. The [custom retained components guide](custom-retained-components.md) lists what each kind of host must keep coherent.

## Keys

RSX currently supports two kinds of `key`:

- local key: only affects sibling identity within the same parent
- global key: must be globally unique within one root render and can preserve component state when moving across parents

```rust
use rfgui::ui::{GlobalKey, rsx};
use rfgui::view::Element;

let tree = rsx! {
    <Element style={{}}>
        <Element key="item-1" style={{}} />
        <Element key={GlobalKey::from("dialog-root")} style={{}} />
    </Element>
};
```

Notes:

- String and numeric `key` values are treated as local keys, for example `key="item-1"`.
- `GlobalKey` must be written as a Rust expression, so use `key={GlobalKey::from("dialog-root")}`.
- Reusing the same `GlobalKey` in a single root render is an error. Trees built outside a root render are not checked.
- Reconciliation identity is based on `type + key`; `<Button key={...} />` and `<Element key={...} />` are not treated as the same node.


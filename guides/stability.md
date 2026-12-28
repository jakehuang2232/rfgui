# Stability

RFGUI is in beta. A release may still change or remove any API, and its [changelog](../changelogs/) lists what it breaks. This page says which parts are meant to be used, and how to write code that later releases are less likely to break.

## What is public

Everything in the documentation of `rfgui`, `rfgui-platform` and `rfgui-components` can be used. It comes in three groups that differ in how much they are expected to change:

| Group | Where | Expect |
| --- | --- | --- |
| Apps and components | `ui`, `style`, `transition`, `app`, `view` with its host tags, `rfgui-components`, `rfgui_platform::run` | Few changes, mostly additions |
| Hosts, custom elements and custom layouts | `platform`, `host`, `view::viewport`, `view::host_element`, `view::base_component`, `view::node_arena`, `view::layout`, `view::gpu_paint` | Changes when the engine gains a feature. `Platform` and `ElementTrait` get new methods |
| Custom passes | `view::frame_graph` and `view::render_pass`: the pass traits, their contexts and builders, and the resources a pass declares. An element adds its passes through `GpuPaintPasses` in `view::gpu_paint` | Changes with the renderer, and with the version of wgpu |

The passes that the engine draws with, its caches, and the code that applies updates to the tree are internal and cannot be reached from outside. Items hidden from the documentation, and the Cargo feature `renderer-test-support`, are for the tests of this repository.

## Enums that grow

Enums that are likely to get more variants are marked `#[non_exhaustive]`, for example `AppEvent`, `Key`, `Cursor`, `AriaRole`, `WindowCommand` and `StyleValue`. A `match` on one of them needs a wildcard arm, and a new variant then breaks nothing:

```rust
match event {
    AppEvent::PlatformChanged(info) => self.follow(info),
    _ => {}
}
```

## Structs that grow

Structs are not marked, because that would also forbid writing them with `..`. So a release may add a field to a config, an event or a style.

- End a struct that you write out with `..Default::default()` where it has a default. `style={{ ... }}` in `rsx!` does this for you.
- Read the fields of an event by name, or take it apart with `..`.

```rust
let config = AppConfig {
    title: "Notes".into(),
    ..Default::default()
};
```

## Versions

Use the same version of all RFGUI packages. A release that breaks code raises the second number, as 0.2.0 did after 0.1.0, so `cargo update` does not move an app to it. Betas with the same first three numbers, such as `0.2.0-beta.1` and `0.2.0-beta.2`, only add and fix things, and `cargo update` does move between those.

# rfgui-components

Components for apps made with [RFGUI](https://github.com/jakehuang2232/rfgui): inputs, menus, dialogs, tabs, tables, trees, long lists and icons, with a theme that follows the light or dark setting of the system.

```rust
use rfgui::ui::{RsxNode, component, rsx, use_state};
use rfgui_components::{Button, ButtonVariant, Switch};

#[component]
fn Settings() -> RsxNode {
    let dark = use_state(|| false);
    rsx! {
        <Switch label="Dark mode" binding={dark.binding()} />
        <Button variant={Some(ButtonVariant::Contained)}>Save</Button>
    }
}
```

The showcase in the repository has each of them with an example to try. Use the same version as `rfgui`.

## License

MIT, except for the Material Symbols font, which is Apache-2.0. See [LICENSE](LICENSE) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

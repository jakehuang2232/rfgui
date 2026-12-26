# rfgui-platform

Opens windows for apps made with [RFGUI](https://github.com/jakehuang2232/rfgui), on macOS, Windows, Linux, the BSDs and in browsers.

```rust
use rfgui::app::{App, AppContext};
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::Text;
use rfgui_platform::AppConfig;

struct Hello;

impl App for Hello {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        rsx! { <Text>"Hello"</Text> }
    }
}

fn main() {
    rfgui_platform::run(Hello, AppConfig::default());
}
```

`run_with` takes a `RunConfig` for the app as a whole: a single instance, where images come from, and what to do at the end. `WindowConfigMacOS`, `WindowConfigWindows`, `WindowConfigUnix` and `WindowConfigWeb` have the settings that only one system has.

| Feature | Default | |
| --- | --- | --- |
| `system-fonts` | yes | Find the fonts of the system |
| `desktop-clipboard` | yes | The system clipboard on Windows, Linux and BSD. macOS always has it |
| `file-dialogs` | yes | Open and save dialogs on Windows, Linux and BSD. macOS and browsers always have them |
| `accessibility` | no | Screen reader support in native windows |

Use the same version as `rfgui`.

## License

[MIT](LICENSE)

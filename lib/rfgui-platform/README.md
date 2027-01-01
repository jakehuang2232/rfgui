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

`run_with` takes a `RunConfig` for the app as a whole: a single instance, where images come from, how much graphics memory to set aside, and what to do at the end. `WindowConfigMacOS`, `WindowConfigWindows`, `WindowConfigUnix` and `WindowConfigWeb` have the settings that only one system has. `languages`, `info`, `screen_under_pointer`, `keep_screen_on`, `clipboard` and `open` need no window, so a command line program can use them too.

| Feature | Default | |
| --- | --- | --- |
| `system-fonts` | yes | Find the fonts of the system |
| `image-codecs` | yes | Pictures on the clipboard and in drags to and from other apps. Without it, only Windows still has them, and only in drags |
| `desktop-clipboard` | yes | The system clipboard on Windows, Linux and BSD. macOS always has it |
| `file-dialogs` | yes | Open and save dialogs on Windows, Linux and BSD. macOS and browsers always have them |
| `accessibility` | no | Screen reader support in native windows |

`svg`, `dx12`, `vulkan`, `gles`, `metal` and `webgpu` turn on the features of `rfgui` with the same names, which are on by default there.

Use the same version as `rfgui`.

## License

[MIT](LICENSE)

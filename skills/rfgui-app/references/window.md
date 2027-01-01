# The window and the app

`rfgui_platform::run(app, config)` opens one window. `run_with` also takes settings of the app as a whole, and any number of windows. Each window has an `App` of its own.

This editor saves by itself, half a second after a change at the latest, and once more before the window closes. What components and the `App` both need is in a value of its own that they share.

```rust,no_run
use rfgui::app::{App, AppContext};
use rfgui::ui::{RsxNode, TextChangeEvent, component, rsx, use_interval, use_state};
use rfgui::view::{Element, Text, TextArea};
use rfgui_platform::{AppConfig, RunConfig};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

#[derive(PartialEq)]
struct Document {
    path: PathBuf,
    text: RefCell<String>,
    unsaved: Cell<bool>,
}

impl Document {
    fn open(path: PathBuf) -> std::io::Result<Self> {
        let text = match std::fs::read_to_string(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            read => read?,
        };
        Ok(Self { path, text: RefCell::new(text), unsaved: Cell::new(false) })
    }

    fn change(&self, text: &str) {
        self.text.replace(text.to_string());
        self.unsaved.set(true);
    }

    fn save(&self) -> std::io::Result<()> {
        if self.unsaved.get() {
            std::fs::write(&self.path, &*self.text.borrow())?;
            self.unsaved.set(false);
        }
        Ok(())
    }
}

#[component]
fn Editor(document: &Rc<Document>) -> RsxNode {
    let text = use_state(|| document.text.borrow().clone());
    let unsaved = use_state(|| false);
    let error = use_state(|| None::<String>);
    let change = {
        let (document, unsaved) = (document.clone(), unsaved.clone());
        move |event: &mut TextChangeEvent| {
            document.change(&event.value);
            unsaved.set(true);
        }
    };
    let save = {
        let (document, unsaved, error) = (document.clone(), unsaved.clone(), error.clone());
        move || {
            error.set(document.save().err().map(|error| error.to_string()));
            unsaved.set(document.unsaved.get());
        }
    };
    // Tries again if it fails, and stops once everything is saved.
    use_interval(unsaved.get(), Duration::from_millis(500), save);
    let problem = error.get().map(|error| rsx! { <Text>{format!("Not saved: {error}")}</Text> });
    rsx! {
        <Element>
            <TextArea binding={text.binding()} on_change={change} />
            {problem}
        </Element>
    }
}

struct Notes {
    document: Rc<Document>,
}

impl App for Notes {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        rsx! { <Editor document={self.document.clone()} /> }
    }

    /// The last chance to save.
    fn on_shutdown(&mut self, _ctx: &mut AppContext<'_>) {
        if let Err(error) = self.document.save() {
            eprintln!("could not save: {error}");
        }
    }
}

fn main() -> std::io::Result<()> {
    let document = Rc::new(Document::open("notes.txt".into())?);
    let window = AppConfig {
        title: "Notes".into(),
        initial_size: (1000, 700),
        min_size: Some((360, 400)),
        ..Default::default()
    };
    // Two that run at once would overwrite what the other has saved.
    let run = RunConfig {
        single_instance: Some("com.example.notes".into()),
        ..Default::default()
    };
    let app: Box<dyn App> = Box::new(Notes { document });
    rfgui_platform::run_with(run, [(app, window)]);
    Ok(())
}
```

- To ask before closing, return `false` from `App::should_close` and set state that shows a `Dialog`. Send `WindowCommand::Close` once the user has decided. It does not ask again.
- An app that quits on macOS does not come back from `run_with`. What has to happen at the end belongs into `on_shutdown` or `RunConfig::on_exit`, not after it.
- `App::on_launch` gets the files that the user opens with the app, `App::shortcuts` has the keys of the whole window, and `App::menu_bar` its menus.
- Photos show in their own colors, and HDR pictures brighter than white, where the screen can. There is nothing to do for it. `AppConfig::colors` changes it for the window, such as `max_brightness` for an app in which photos should not outshine the rest, and `colors={ImageColors::Srgb}` for one `<Image>`, such as a thumbnail.
- What only one system has, such as a transparent title bar on macOS, is in `WindowConfigMacOS`, `WindowConfigWindows` and `WindowConfigUnix` of `rfgui-platform`. Each takes the `AppConfig` as `app`.
- `rfgui_platform` has `languages()`, `info()`, `screen_under_pointer()`, `clipboard()` and `open(target)`, which work before `run` or without a window, as for the answer to `--help`. `languages()` gives tags such as `zh-Hant-TW`, the preferred one first. Translations are up to the app. In a component, use `use_platform()` and `event.meta.viewport()` instead.
- `rfgui_platform::keep_screen_on()` keeps the screen from turning off until its result is dropped, as for a slide show. Take it in `use_mount`, and drop it in the cleanup.
- Browsers have `run` only, and no files. The page can close without `on_shutdown`.

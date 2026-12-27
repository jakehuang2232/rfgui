//! A small text editor with a menu bar, context menus and file dialogs.
use rfgui::app::{App, AppContext};
use rfgui::platform::{FileDialog, FileHandle, Key};
use rfgui::style::{Border, Color, FontSize, Layout, Length, Padding, flex};
use rfgui::ui::{
    Binding, ContextMenuEvent, Menu, MenuEvent, MenuItem, RsxNode, Shortcut, StandardItem, rsx,
};
use rfgui::view::{Element, Text, TextArea};
use rfgui_components::MenuBar;
use rfgui_platform::AppConfig;

struct Editor {
    text: Binding<String>,
    status: Binding<String>,
    large: Binding<bool>,
}

fn text_files(dialog: FileDialog) -> FileDialog {
    dialog.filter("Text", ["txt", "md", "rs"])
}

impl Editor {
    /// A `Binding` reads what it held when it was taken, so take new ones for
    /// each render.
    fn current(&self) -> Self {
        Self {
            text: self.text.snapshot(),
            status: self.status.snapshot(),
            large: self.large.snapshot(),
        }
    }

    fn open(&self) -> impl Fn(&mut MenuEvent) + 'static {
        let (text, status) = (self.text.clone(), self.status.clone());
        move |event| {
            let (text, status) = (text.clone(), status.clone());
            let show = move |files: Vec<FileHandle>| {
                let Some(file) = files.into_iter().next() else {
                    return status.set("Nothing opened".into());
                };
                let name = file.name().to_owned();
                file.read(move |bytes| match bytes {
                    Ok(bytes) => {
                        text.set(String::from_utf8_lossy(&bytes).into_owned());
                        status.set(format!("Opened {name}"));
                    }
                    Err(error) => status.set(format!("{name}: {error}")),
                });
            };
            let dialog = text_files(FileDialog::open());
            event.viewport.show_file_dialog(dialog, show);
        }
    }

    fn save(&self) -> impl Fn(&mut MenuEvent) + 'static {
        let (text, status) = (self.text.clone(), self.status.clone());
        move |event| {
            let (text, status) = (text.get().into_bytes(), status.clone());
            let write = move |files: Vec<FileHandle>| {
                let Some(file) = files.into_iter().next() else {
                    return status.set("Not saved".into());
                };
                let name = file.name().to_owned();
                file.write(text, move |result| {
                    status.set(match result {
                        Ok(()) => format!("Saved {name}"),
                        Err(error) => format!("{name}: {error}"),
                    });
                });
            };
            let dialog = text_files(FileDialog::save("untitled.txt"));
            event.viewport.show_file_dialog(dialog, write);
        }
    }

    fn view_menu(&self) -> Menu {
        let large = self.large.clone();
        Menu::new()
            .item(
                MenuItem::new("Large Text")
                    .checked(large.get())
                    .shortcut(Shortcut::primary(Key::KeyL))
                    .on_select(move |_| large.update(|large| *large = !*large)),
            )
            .item(MenuItem::standard(StandardItem::Fullscreen))
    }
}

impl App for Editor {
    fn menu_bar(&mut self, _: &mut AppContext<'_>) -> Option<Menu> {
        use StandardItem::*;
        let now = self.current();
        let clear = now.text.clone();
        let is_empty = clear.get().is_empty();
        let file = Menu::new()
            .item(
                MenuItem::new("Open…")
                    .shortcut(Shortcut::primary(Key::KeyO))
                    .on_select(now.open()),
            )
            .item(
                MenuItem::new("Save…")
                    .shortcut(Shortcut::primary(Key::KeyS))
                    .enabled(!is_empty)
                    .on_select(now.save()),
            )
            .separator()
            .item(MenuItem::standard(Close))
            .item(MenuItem::standard(Quit));
        let edit = [Undo, Redo, Cut, Copy, Paste, SelectAll].map(MenuItem::standard);
        let edit = edit.into_iter().fold(Menu::new(), Menu::item).separator();
        let more = Menu::new().item(
            MenuItem::new("Clear All")
                .enabled(!is_empty)
                .on_select(move |_| clear.set(String::new())),
        );
        Some(
            Menu::new()
                .submenu("File", file)
                .submenu("Edit", edit.submenu("More", more))
                .submenu("View", now.view_menu()),
        )
    }

    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let now = self.current();
        let size = if now.large.get() { 24. } else { 15. };
        let view = now.view_menu();
        rsx! {
            <Element style={{
                width: Length::percent(100.),
                height: Length::percent(100.),
                layout: Layout::flex().column(),
                color: Color::hex("#E6E9EF"),
                background: Color::hex("#1D2432"),
            }}>
                <MenuBar/>
                <Element style={{
                    width: Length::percent(100.),
                    flex: flex().grow(1.).basis(Length::px(0.)),
                    layout: Layout::flex().column(),
                    padding: Padding::uniform(Length::px(12.)),
                }}>
                    <TextArea
                        auto_focus
                        multiline
                        binding={now.text.clone()}
                        style={{
                            flex: flex().grow(1.),
                            font_size: FontSize::px(size),
                        }}
                    />
                </Element>
                <Element
                    on_context_menu={move |event: &mut ContextMenuEvent| event.show_menu(view.clone())}
                    style={{
                        width: Length::percent(100.),
                        padding: Padding::uniform(Length::px(8.)),
                        border: Border::uniform(Length::px(1.), &Color::hex("#3A4354")),
                    }}
                >
                    <Text>{now.status.get()}</Text>
                </Element>
            </Element>
        }
    }
}

fn main() {
    let app = Editor {
        text: Binding::new("Press the right button here.".into()),
        status: Binding::new("Ready".into()),
        large: Binding::new(false),
    };
    let config = AppConfig {
        title: "Menus".into(),
        initial_size: (560, 380),
        ..Default::default()
    };
    examples::register_fonts();
    rfgui_platform::run(app, config);
}

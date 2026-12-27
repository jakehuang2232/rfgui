use crate::rfgui::style::{Align, Border, Color, ColorLike, Layout, Length, Padding, flex};
use crate::rfgui::ui::{
    ContextMenuEvent, KeyboardActivation, Menu, MenuItem, RsxNode, State, component, rsx, use_state,
};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::material_symbol::StarIcon;
use crate::rfgui_components::{TextField, use_theme};
use crate::showcase::{Caption, Demo};

const LABELS: [&str; 4] = ["None", "Red", "Green", "Blue"];

#[derive(Clone, PartialEq)]
struct File {
    id: usize,
    name: String,
    starred: bool,
    /// An index into `LABELS`.
    label: usize,
}

/// What the user can do with `file`.
fn file_menu(files: &State<Vec<File>>, file: &File) -> Menu {
    let id = file.id;
    let change = |change: fn(&mut File, usize), to: usize| {
        let files = files.clone();
        move |_: &mut _| {
            files.update(move |files| {
                if let Some(file) = files.iter_mut().find(|file| file.id == id) {
                    change(file, to);
                }
            })
        }
    };
    let labels = (LABELS.iter().enumerate()).fold(Menu::new(), |menu, (index, &name)| {
        let item = MenuItem::new(name).checked(file.label == index);
        menu.item(item.on_select(change(|file, label| file.label = label, index)))
    });
    let (copies, rest) = (files.clone(), files.clone());
    Menu::new()
        .item(
            MenuItem::new("Starred")
                .checked(file.starred)
                .on_select(change(|file, _| file.starred = !file.starred, 0)),
        )
        .submenu("Label", labels)
        .separator()
        .item(MenuItem::new("Duplicate").on_select(move |_| {
            copies.update(move |files| {
                let new = files.iter().map(|file| file.id + 1).max().unwrap_or(0);
                if let Some(at) = files.iter().position(|file| file.id == id) {
                    let mut copy = files[at].clone();
                    (copy.id, copy.name) = (new, format!("Copy of {}", copy.name));
                    files.insert(at + 1, copy);
                }
            })
        }))
        .item(
            MenuItem::new("Delete")
                .enabled(files.get().len() > 1)
                .on_select(move |_| rest.update(move |files| files.retain(|file| file.id != id))),
        )
}

#[component]
fn FileRow(file: &File, files: &State<Vec<File>>, chosen: &State<usize>) -> RsxNode {
    let (theme, _) = use_theme();
    let atom = &theme.color.atom;
    let label: Box<dyn ColorLike> = match file.label {
        1 => atom.red.clone(),
        2 => atom.green.clone(),
        3 => atom.blue.clone(),
        _ => Box::new(Color::transparent()),
    };
    let id = file.id;
    let choose = chosen.clone();
    let open = {
        let (file, files, chosen) = (file.clone(), files.clone(), chosen.clone());
        move |event: &mut ContextMenuEvent| {
            chosen.set(id);
            event.show_menu(file_menu(&files, &file));
        }
    };
    rsx! {
        <Element
            focusable
            keyboard_activation={KeyboardActivation::Button}
            on_click={move |_| choose.set(id)}
            on_context_menu={open}
            style={{
                width: Length::percent(100.0),
                layout: Layout::flex().row().align(Align::Center),
                gap: theme.spacing.sm,
                padding: Padding::uniform(theme.spacing.sm),
                background: if chosen.get() == id {
                    theme.color.state.active.clone()
                } else {
                    Box::new(Color::transparent()) as Box<dyn ColorLike>
                },
            }}
        >
            <Element style={{
                width: Length::px(10.0),
                height: Length::px(10.0),
                background: label,
                border_radius: Length::px(5.0),
            }} />
            <Element style={{ flex: flex().grow(1.0) }}>
                <Text>{file.name.clone()}</Text>
            </Element>
            {file.starred.then(|| rsx! {
                <StarIcon style={{
                    font_size: theme.typography.size.md,
                    color: theme.color.warning.base.clone(),
                }} />
            })}
        </Element>
    }
}

#[component]
pub fn ContextMenus() -> RsxNode {
    let (theme, _) = use_theme();
    let files = use_state(|| {
        let names = ["Budget.xlsx", "Holiday.jpg", "Notes.md"];
        let file = |(id, name): (usize, &str)| File {
            id,
            name: name.to_owned(),
            starred: id == 1,
            label: id,
        };
        names.into_iter().enumerate().map(file).collect::<Vec<_>>()
    });
    let chosen = use_state(|| 0_usize);
    let text = use_state(|| String::from("Press the right button here"));
    let rows = (files.get().iter())
        .map(|file| {
            rsx! {
                <FileRow
                    key={file.id}
                    file={file.clone()}
                    files={files.clone()}
                    chosen={chosen.clone()}
                />
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Demo
            title="Context menus"
            description="Press the right button on a file, or choose one and press Shift+F10. On macOS and Windows the menu comes from the system. Elsewhere the window draws one in the same place."
        >
            <Element style={{
                width: Length::px(320.0),
                max_width: Length::percent(100.0),
                layout: Layout::flow().column().no_wrap(),
                background: theme.color.layer.raised.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                {rows}
            </Element>
            <Caption text="Text fields come with a menu to cut, copy, paste and select all" />
            <Element style={{ width: Length::px(320.0), max_width: Length::percent(100.0) }}>
                <TextField accessible_name="Text with a menu" binding={text.binding()} />
            </Element>
        </Demo>
    }
}

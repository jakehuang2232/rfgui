use super::driver::Driver;
use crate::{Table, TableColumn};
use rfgui::platform::PlatformPointerEventKind as Kind;
use rfgui::ui::{AriaRole, rsx};
use rfgui::view::Element;
use std::rc::Rc;

type File = (&'static str, u32);

fn page(files: Vec<File>) -> Driver {
    Driver::new(|_| {
        let files = Rc::new(files);
        move || {
            let columns = vec![
                TableColumn::text("Name", |file: &File| file.0.to_owned()),
                TableColumn::text("Size", |file: &File| file.1.to_string())
                    .width(100.)
                    .align_end()
                    .sort_by(|a, b| a.1.cmp(&b.1)),
            ];
            rsx! {
                <Element>
                    <Table::<File> rows={files.clone()} columns={columns} height=200.0 accessible_name="Files" />
                </Element>
            }
        }
    })
}

fn names(page: &Driver) -> Vec<String> {
    page.labels(AriaRole::Cell).into_iter().step_by(2).collect()
}

#[test]
fn a_title_sorts_up_then_down_then_not_at_all() {
    let mut page = page(vec![("a", 2), ("b", 1), ("c", 2), ("d", 3)]);
    let size = page.find(AriaRole::ColumnHeader, "Size");
    for order in ["bacd", "dacb", "abcd"] {
        page.click_on(&size);
        assert_eq!(names(&page).concat(), order, "equal rows keep their order");
    }
    // This column cannot be sorted.
    let name = page.find(AriaRole::ColumnHeader, "Name");
    page.click_on(&name);
    assert_eq!(names(&page).concat(), "abcd");
}

#[test]
fn dragging_the_edge_of_a_title_resizes_the_whole_column() {
    let mut page = page(vec![("a", 2), ("b", 1)]);
    let widths = |page: &Driver| {
        let width = |role, label| page.find(role, label).bounds.width;
        [
            width(AriaRole::ColumnHeader, "Name"),
            width(AriaRole::Cell, "a"),
            width(AriaRole::ColumnHeader, "Size"),
            width(AriaRole::Cell, "2"),
        ]
    };
    assert_eq!(widths(&page), [300., 300., 100., 100.]);
    page.press(297., 10.);
    page.pointer(Kind::Move { x: 197., y: 10. });
    assert_eq!(widths(&page), [200., 200., 100., 100.]);
    // Never too narrow to be found again, and not while the button is up.
    page.pointer(Kind::Move { x: 5., y: 10. });
    page.release();
    page.pointer(Kind::Move { x: 150., y: 10. });
    assert_eq!(widths(&page), [48., 48., 100., 100.]);
    // The edge of a column that can be sorted only resizes it.
    page.press(145., 10.);
    page.release();
    assert_eq!(names(&page).concat(), "ab");
}

#[test]
fn a_long_table_builds_only_the_rows_on_screen() {
    let page = page(vec![("a", 1); 10_000]);
    let table = page.find(AriaRole::Table, "Files");
    assert_eq!(table.properties.set_size, Some(10_000));
    assert!(names(&page).len() < 12, "{}", names(&page).len());
}

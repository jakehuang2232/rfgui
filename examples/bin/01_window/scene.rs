use crate::doc::{Navigator, use_narrow_window};
use crate::inspector_panel::InspectorPanel;
use crate::page::Page;
use crate::pages::{AllSections, PageView};
use crate::rfgui::app::WindowTheme;
use crate::rfgui::platform::Key;
use crate::rfgui::style::{Color, ColorLike, Layout, Length};
use crate::rfgui::ui::{
    Callback, Provider, RsxNode, ScrollAlignment, ScrollIntoViewOptions, Shortcut, ShortcutMap,
    component, rsx, use_callback, use_mount, use_node_ref, use_platform, use_state, use_viewport,
};
use crate::rfgui::view::Element;
use crate::rfgui_components::{Theme, use_theme};
use crate::search::{self, Hit};
use crate::sidebar::{Drawer, Sidebar, TopBar};
use std::cell::Cell;
use std::rc::Rc;

/// The table of contents and the open page, with the Inspector floating above.
#[component]
pub fn MainScene(initial_page: Option<Page>) -> RsxNode {
    let page = use_state(|| initial_page.unwrap_or(Page::Welcome));
    // The chapters unfolded in the sidebar. Opening a page unfolds its own.
    let unfolded = use_state(|| page.get().group().into_iter().collect::<Vec<_>>());
    let drawer_open = use_state(|| false);
    let open = {
        let (page, unfolded) = (page.clone(), unfolded.clone());
        let drawer_open = drawer_open.clone();
        use_callback((), move |target: Page| {
            page.set(target);
            drawer_open.set(false);
            unfolded.update(move |unfolded| {
                if let Some(group) = target.group()
                    && !unfolded.contains(&group)
                {
                    unfolded.push(group);
                }
            });
        })
    };
    let sections = use_state(AllSections::new).get();
    let open_hit = {
        let (open, sections) = (open.clone(), sections.clone());
        use_callback((), move |hit: Hit| {
            open.call(hit.page);
            let section = hit
                .section
                .and_then(|title| sections.of(hit.page).find(title));
            if let Some(section) = section {
                section.scroll_into_view(ScrollIntoViewOptions {
                    block: ScrollAlignment::Start,
                    ..Default::default()
                });
            }
        })
    };
    let is_narrow = use_narrow_window();
    let search_field = use_node_ref();
    let shortcuts = {
        let (field, drawer_open) = (search_field.clone(), drawer_open.clone());
        ShortcutMap::new().bind(Shortcut::primary(search::KEY), move |_| {
            // Only a narrow window has the drawer, which holds the field.
            drawer_open.set(is_narrow);
            field.focus();
            field.select_all();
        })
    };
    let system_theme = use_platform().theme;
    let dark_mode = use_state(|| system_theme == WindowTheme::Dark);
    let animation_on = use_state(|| true);
    let inspector_open = use_state(|| false);

    let (theme, set_theme) = use_theme();
    let viewport = use_viewport();
    let background = theme.color.background.base.clone();
    let (start, keep_theme) = (theme.clone(), set_theme.clone());
    use_mount(move || {
        viewport.set_clear_color(background.to_style_color().to_color());
        // From here on the switch decides, not the system.
        keep_theme(start);
    });
    let on_dark_mode = Rc::new(move |on: bool| {
        if on {
            set_theme(Theme::dark());
            viewport.set_clear_color(Color::rgb(40, 44, 52));
        } else {
            set_theme(Theme::light());
            viewport.set_clear_color(Color::rgb(240, 240, 240));
        }
    }) as Rc<dyn Fn(bool)>;

    let current = page.get();
    // The page about surfaces outlines them, while it is open.
    let page_shows_surfaces = use_state(|| true);
    let inspector_shows_surfaces = use_state(|| false);
    let outlined = use_state(|| Rc::new(Cell::new(false))).get();
    let outline =
        inspector_shows_surfaces.get() || (current == Page::Surfaces && page_shows_surfaces.get());
    if outlined.replace(outline) != outline {
        viewport.set_debug_retained_auto_overlay(outline);
    }

    let sidebar = rsx! {
        <Sidebar
            page={current}
            open={open.clone()}
            search_field={search_field}
            open_hit={open_hit}
            unfolded={unfolded.binding()}
            dark_mode={dark_mode.binding()}
            on_dark_mode={on_dark_mode.clone()}
            inspector_open={inspector_open.binding()}
        />
    };
    let (beside_page, drawer) = if is_narrow {
        let show = drawer_open.clone();
        let hide = {
            let drawer_open = drawer_open.clone();
            Callback::new(move |()| drawer_open.set(false))
        };
        let keys = (shortcuts.clone()).bind(Shortcut::plain(Key::Escape), {
            let hide = hide.clone();
            move |_| hide.call(())
        });
        let drawer = (drawer_open.get())
            .then(|| rsx! { <Drawer shortcuts={keys} hide={hide}>{sidebar}</Drawer> });
        (
            rsx! { <TopBar on_menu={Callback::new(move |()| show.set(true))} /> },
            drawer,
        )
    } else {
        (sidebar, None)
    };
    let layout = if is_narrow {
        Layout::flex().column()
    } else {
        Layout::flex().row()
    };

    let shell = rsx! {
        <Element shortcuts={shortcuts} style={{
            width: Length::percent(100.0),
            height: Length::percent(100.0),
            layout: layout,
            background: theme.color.background.base.clone(),
            color: theme.color.text.primary.clone(),
            font: theme.typography.font_family.clone(),
            font_size: theme.typography.size.sm,
        }}>
            {beside_page}
            // Keyed by page, so each page opens scrolled to its top.
            <Provider::<Navigator> value={Navigator(open)}>
                <PageView
                    key={current.key()}
                    page={current}
                    sections={sections.of(current).clone()}
                    animation_on={animation_on.binding()}
                    show_surfaces={page_shows_surfaces.binding()}
                />
            </Provider>
            {drawer}
        </Element>
    };
    RsxNode::fragment(vec![
        shell,
        rsx! {
            <InspectorPanel
                open={inspector_open.get()}
                dark_mode={dark_mode.binding()}
                on_dark_mode={on_dark_mode}
                animation_on={animation_on.binding()}
                show_surfaces={inspector_shows_surfaces.binding()}
            />
        },
    ])
}

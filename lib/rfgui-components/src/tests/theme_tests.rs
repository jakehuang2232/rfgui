use super::driver::Driver;
use crate::{Theme, ThemeChoice, use_theme, use_theme_choice};
use rfgui::app::WindowTheme;
use rfgui::style::{ColorLike, FontSize};
use rfgui::ui::{RsxNode, component, profile_ui_work, render_root, rsx};
use rfgui::view::Element;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[test]
fn theme_clones_share_identity_and_edits_copy_on_write() {
    let theme = Theme::dark();
    let shared = theme.clone();
    assert!(theme == shared, "a clone is the same theme");
    assert!(
        Theme::dark() != Theme::dark(),
        "separately built themes are distinct values"
    );

    let mut edited = shared.clone();
    edited.typography.size.md = FontSize::px(31.0);
    assert!(edited != theme, "an edit produces a new theme value");
    assert!(
        theme == shared,
        "editing a clone leaves the original untouched"
    );
    assert_ne!(theme.typography.size.md, FontSize::px(31.0));
    assert_eq!(edited.typography.size.md, FontSize::px(31.0));
}

#[component]
fn ThemedPanel(theme: &Theme) -> RsxNode {
    rsx! { <Element style={{ font_size: theme.typography.size.md }} /> }
}

#[component]
fn ThemedPage(tick: i64) -> RsxNode {
    let theme = use_theme().0;
    rsx! {
        <Element>
            {tick.to_string()}
            <ThemedPanel theme={theme} />
        </Element>
    }
}

#[test]
fn unchanged_theme_prop_skips_child_render() {
    let _ = render_root(|| rsx! { <ThemedPage tick={0} /> });
    let (_, work) = profile_ui_work(|| render_root(|| rsx! { <ThemedPage tick={1} /> }));
    assert_eq!(
        work.component_renders, 1,
        "only the page re-renders; its themed child is reused"
    );
    assert_eq!(work.memo_hits, 1);

    let (_, set_theme) = use_theme();
    set_theme(Theme::light());
    let (_, work) = profile_ui_work(|| render_root(|| rsx! { <ThemedPage tick={1} /> }));
    assert_eq!(
        work.component_renders, 2,
        "a new theme re-renders the page and its themed child"
    );
}

#[test]
fn the_theme_follows_the_system_until_the_app_picks_one() {
    let is_dark = Rc::new(Cell::new(None));
    let pick = Rc::new(RefCell::new(None));
    let mut page = {
        let (is_dark, pick) = (is_dark.clone(), pick.clone());
        Driver::new(|_| {
            move || {
                let (theme, set_theme) = use_theme();
                let [red, ..] = theme.color.background.base.to_rgba_u8();
                is_dark.set(Some(red < 128));
                *pick.borrow_mut() = Some((set_theme, use_theme_choice().1));
                rsx! { <Element /> }
            }
        })
    };
    assert_eq!(is_dark.get(), Some(false));
    page.set_system_theme(WindowTheme::Dark);
    assert_eq!(is_dark.get(), Some(true));

    let (set_theme, choose_theme) = pick.borrow().clone().unwrap();
    set_theme(Theme::dark());
    page.set_system_theme(WindowTheme::Light);
    assert_eq!(is_dark.get(), Some(true));
    choose_theme(ThemeChoice::system());
    page.frame();
    assert_eq!(is_dark.get(), Some(false));
}

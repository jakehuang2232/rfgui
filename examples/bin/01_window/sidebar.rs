use crate::page::{PAGE_GROUPS, Page};
use crate::rfgui::style::{
    Align, Anchor, Border, ClipMode, Color, ColorLike, Cursor, JustifyContent, Layout, Length,
    Padding, Position, ScrollDirection, flex,
};
use crate::rfgui::ui::{
    AriaRole, Binding, Callback, ClickEvent, FocusRing, KeyboardActivation, NodeRef,
    PointerDownEvent, RsxNode, Semantics, ShortcutMap, component, rsx, use_state,
};
use crate::rfgui::view::{Element, Image, ImageFit, ImageSampling, Text};
use crate::rfgui_components::material_symbol::{ChevronRightIcon, ExpandMoreIcon, MenuIcon};
use crate::rfgui_components::{IconButton, Switch, Theme, use_theme};
use crate::search::{Hit, SearchField, SearchResults, find};
use crate::utils::output_image_source;
use std::rc::Rc;

const WIDTH: f32 = 232.0;

/// The table of contents, whose chapters fold, with the search above it and the
/// theme and Inspector switches below.
#[component]
pub fn Sidebar(
    page: Page,
    open: &Callback<Page>,
    search_field: &NodeRef,
    open_hit: &Callback<Hit>,
    unfolded: &Binding<Vec<usize>>,
    dark_mode: &Binding<bool>,
    on_dark_mode: &Rc<dyn Fn(bool)>,
    inspector_open: &Binding<bool>,
) -> RsxNode {
    let (theme, _) = use_theme();
    let query = use_state(String::new);
    let chosen = use_state(|| 0_usize);
    let is_searching = !query.get().trim().is_empty();
    let hits = find(&query.get());
    let open_hit = {
        let (query, open_hit) = (query.clone(), open_hit.clone());
        Callback::new(move |hit| {
            query.set(String::new());
            open_hit.call(hit);
        })
    };
    let groups = PAGE_GROUPS
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let is_unfolded = unfolded.get().contains(&index);
            let pages = if is_unfolded { group.pages } else { &[] };
            let items = pages
                .iter()
                .map(|&target| nav_item(&theme, target, page, open.clone()))
                .collect::<Vec<_>>();
            let unfolded = unfolded.clone();
            let fold = move |_: &mut ClickEvent| {
                unfolded.update(move |unfolded| {
                    if is_unfolded {
                        unfolded.retain(|&it| it != index);
                    } else {
                        unfolded.push(index);
                    }
                });
            };
            let arrow = if is_unfolded {
                rsx! { <ExpandMoreIcon /> }
            } else {
                rsx! { <ChevronRightIcon /> }
            };
            rsx! {
                <Element key={index} style={{
                    width: Length::percent(100.0),
                    layout: Layout::flow().column().no_wrap(),
                    gap: Length::px(1.0),
                }}>
                    <Element
                        focusable
                        keyboard_activation={KeyboardActivation::Button}
                        style={{
                            width: Length::percent(100.0),
                            layout: Layout::flex()
                                .row()
                                .justify_content(JustifyContent::SpaceBetween)
                                .align(Align::Center),
                            padding: Padding::uniform(theme.spacing.xs).x(theme.spacing.md),
                            border_radius: theme.radius.md,
                            color: theme.color.text.secondary.clone(),
                            font_size: theme.typography.size.sm,
                            font_weight: theme.typography.weight.medium,
                            cursor: Cursor::Pointer,
                            hover: { background: theme.color.state.hover.clone() },
                        }}
                        on_click={fold}
                    >
                        <Text>{group.title}</Text>
                        {arrow}
                    </Element>
                    {items}
                </Element>
            }
        })
        .collect::<Vec<_>>();
    let contents = if is_searching {
        vec![
            rsx! { <SearchResults hits={hits.clone()} chosen={chosen.get()} open={open_hit.clone()} /> },
        ]
    } else {
        groups
    };

    rsx! {
        <Element style={{
            width: Length::px(WIDTH),
            height: Length::percent(100.0),
            flex: flex().shrink(0.0),
            layout: Layout::flex().column(),
            background: theme.color.layer.surface.clone(),
            border: Border::uniform(Length::Zero, theme.color.divider.as_ref())
                .right(Some(Length::px(1.0)), None),
        }}>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flex().row().align(Align::Center),
                gap: theme.spacing.sm,
                padding: Padding::uniform(theme.spacing.md).x(theme.spacing.lg),
            }}>
                <Image
                    style={{ width: Length::px(28.0), height: Length::px(28.0) }}
                    source={output_image_source("rfgui-logo.png")}
                    sampling={ImageSampling::Linear}
                    fit={ImageFit::Contain}
                />
                <Text style={{
                    font_size: theme.typography.size.lg,
                    font_weight: theme.typography.weight.bold,
                }}>RFGUI</Text>
            </Element>
            <Element style={{
                width: Length::percent(100.0),
                padding: Padding::uniform(theme.spacing.sm).top(Length::Zero),
            }}>
                <SearchField
                    field={search_field.clone()}
                    query={query.binding()}
                    chosen={chosen.binding()}
                    open={open_hit.clone()}
                />
            </Element>
            // Keyed, so that both lists start at their top.
            <Element key={is_searching} style={{
                width: Length::percent(100.0),
                flex: flex().grow(1.0).shrink(1.0),
                min_height: Length::Zero,
                layout: Layout::flow().column().no_wrap(),
                gap: theme.spacing.xs,
                padding: Padding::uniform(Length::Zero).x(theme.spacing.sm),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                {contents}
            </Element>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().column().no_wrap(),
                gap: theme.spacing.sm,
                padding: Padding::uniform(theme.spacing.sm),
                border: Border::uniform(Length::Zero, theme.color.divider.as_ref())
                    .top(Some(Length::px(1.0)), None),
            }}>
                {nav_item(&theme, Page::Licenses, page, open.clone())}
                <Element style={{
                    layout: Layout::flow().column().no_wrap(),
                    gap: theme.spacing.sm,
                    padding: Padding::uniform(Length::Zero).x(theme.spacing.md).y(theme.spacing.xs),
                }}>
                    <Switch label="Dark mode" binding={dark_mode.clone()} on_change={on_dark_mode.clone()} />
                    <Switch label="Inspector" binding={inspector_open.clone()} />
                </Element>
            </Element>
        </Element>
    }
}

/// Stands in for the sidebar in a narrow window.
#[component]
pub fn TopBar(on_menu: &Callback<()>) -> RsxNode {
    let (theme, _) = use_theme();
    let on_menu = on_menu.clone();
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            flex: flex().shrink(0.0),
            layout: Layout::flex().row().align(Align::Center),
            gap: theme.spacing.sm,
            padding: Padding::uniform(theme.spacing.xs).x(theme.spacing.sm),
            background: theme.color.layer.surface.clone(),
            border: Border::uniform(Length::Zero, theme.color.divider.as_ref())
                .bottom(Some(Length::px(1.0)), None),
        }}>
            <IconButton accessible_name="Open the chapters" on_click={move |_| on_menu.call(())}>
                <MenuIcon />
            </IconButton>
            <Text style={{
                font_size: theme.typography.size.lg,
                font_weight: theme.typography.weight.bold,
            }}>RFGUI</Text>
        </Element>
    }
}

/// Holds the sidebar above the page, which it dims. A press on the page hides
/// it again.
#[component]
pub fn Drawer(shortcuts: &ShortcutMap, hide: &Callback<()>, children: Vec<RsxNode>) -> RsxNode {
    let hide = hide.clone();
    let on_press = move |event: &mut PointerDownEvent<'_>| {
        if event.meta.target_id() == event.meta.current_target_id() {
            hide.call(());
        }
    };
    rsx! {
        <Element
            modal
            focusable
            tab_index={-1}
            focus_ring={FocusRing::NONE}
            semantics={Semantics::new(AriaRole::Dialog).label("Chapters")}
            shortcuts={shortcuts.clone()}
            on_pointer_down={on_press}
            style={{
                position: Position::absolute()
                    .anchor(Anchor::Viewport)
                    .left(Length::Zero)
                    .top(Length::Zero)
                    .clip(ClipMode::Viewport),
                width: Length::vw(100.0),
                height: Length::vh(100.0),
                layout: Layout::flex().row(),
                background: Color::rgba(0, 0, 0, 128),
            }}
        >
            {children}
        </Element>
    }
}

fn nav_item(theme: &Theme, target: Page, current: Page, open: Callback<Page>) -> RsxNode {
    let selected = target == current;
    let background: Box<dyn ColorLike> = if selected {
        theme.color.state.active.clone()
    } else {
        Box::new(Color::transparent())
    };
    let color = if selected {
        theme.color.primary.base.clone()
    } else {
        theme.color.text.primary.clone()
    };
    rsx! {
        <Element
            key={target.key()}
            style={{
                width: Length::percent(100.0),
                layout: Layout::flex().row().align(Align::Center),
                gap: theme.spacing.sm,
                padding: Padding::uniform(Length::px(3.0)).x(theme.spacing.md),
                border_radius: theme.radius.md,
                background: background,
                color: color,
                cursor: Cursor::Pointer,
                hover: {
                    background: theme.color.state.hover.clone(),
                },
            }}
            on_click={move |_| open.call(target)}
        >
            <Element style={{ font_size: theme.typography.size.lg }}>
                {target.icon()}
            </Element>
            <Text>{target.title()}</Text>
        </Element>
    }
}

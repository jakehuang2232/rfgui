//! Building blocks of the documentation pages: prose, live examples and links
//! between pages.

use crate::page::Page;
use crate::rfgui::style::{Align, Border, Cursor, Layout, Length, NoPercent, Padding, flex};
use crate::rfgui::ui::{
    Binding, Callback, KeyboardActivation, NodeRef, RsxNode, State, component, rsx, use_context,
    use_context_expect, use_viewport,
};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{ButtonSize, Slider, ToggleButton, use_theme};
use std::rc::Rc;

/// Below this width of the window, the page gets all of it. The table of
/// contents waits in a drawer.
const NARROW_WINDOW: f32 = 720.0;

/// Whether the window is narrower than that.
pub fn use_narrow_window() -> bool {
    use_viewport().size().0 < NARROW_WINDOW
}

/// Opens pages from anywhere inside one.
#[derive(Clone)]
pub struct Navigator(pub Callback<Page>);

/// Where the sections of a page are, so its outline can find them.
#[derive(Clone, PartialEq)]
pub struct Sections(pub Rc<[(&'static str, NodeRef)]>);

impl Sections {
    pub fn new(titles: &[&'static str]) -> Self {
        Self(
            titles
                .iter()
                .map(|&title| (title, NodeRef::new()))
                .collect(),
        )
    }

    pub fn find(&self, title: &str) -> Option<NodeRef> {
        let section = self.0.iter().find(|(name, _)| *name == title)?;
        Some(section.1.clone())
    }
}

/// A heading and what belongs to it. List its title in `outline` of
/// `pages/mod.rs` to show it beside the page.
#[component]
pub fn Section(title: &str, children: Vec<RsxNode>) -> RsxNode {
    let (theme, _) = use_theme();
    let anchor = use_context::<Sections>().and_then(|sections| sections.find(title));
    rsx! {
        <Element
            node_ref={anchor}
            style={{
                width: Length::percent(100.0),
                layout: Layout::flow().column().no_wrap(),
                gap: theme.spacing.md,
                padding: Padding::new().top(theme.spacing.lg),
            }}
        >
            <Text style={{
                font_size: theme.typography.size.lg,
                font_weight: theme.typography.weight.bold,
            }}>{title}</Text>
            {children}
        </Element>
    }
}

/// Running text. `Code` and `PageLink` flow with it.
#[component]
pub fn Paragraph(children: Vec<RsxNode>) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            layout: Layout::Inline,
            line_height: 1.6,
        }}>
            {children}
        </Element>
    }
}

/// The name of a property or a value inside running text.
#[component]
pub fn Code(text: &str) -> RsxNode {
    let (theme, _) = use_theme();
    rsx! {
        <Element style={{
            padding: Padding::uniform(Length::Zero).x(Length::px(5.0)),
            background: theme.color.layer.raised.clone(),
            color: theme.color.primary.base.clone(),
            border_radius: theme.radius.sm,
        }}>
            <Text>{text}</Text>
        </Element>
    }
}

/// Something that is easy to get wrong.
#[component]
pub fn Note(title: &str, children: Vec<RsxNode>) -> RsxNode {
    let (theme, _) = use_theme();
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            layout: Layout::flow().column().no_wrap(),
            gap: theme.spacing.xs,
            padding: Padding::uniform(theme.spacing.md),
            background: theme.color.layer.surface.clone(),
            border: Border::uniform(Length::Zero, theme.color.warning.base.as_ref())
                .left(Some(Length::px(3.0)), None),
        }}>
            <Text style={{ font_weight: theme.typography.weight.medium }}>{title}</Text>
            {children}
        </Element>
    }
}

/// The frame around a live example.
#[component]
pub fn Example(children: Vec<RsxNode>) -> RsxNode {
    let (theme, _) = use_theme();
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            layout: Layout::flow().column().no_wrap(),
            gap: theme.spacing.md,
            padding: Padding::uniform(theme.spacing.lg),
            background: theme.color.layer.surface.clone(),
            border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
            border_radius: theme.radius.lg,
        }}>
            {children}
        </Element>
    }
}

/// The settings of an example, wrapping onto new lines.
#[component]
pub fn Settings(children: Vec<RsxNode>) -> RsxNode {
    let (theme, _) = use_theme();
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            layout: Layout::flow().row().wrap(),
            gap: theme.spacing.md,
        }}>
            {children}
        </Element>
    }
}

/// The container that an example is about, to see how it treats its children.
#[component]
pub fn Container(
    layout: Layout,
    width: Option<Length>,
    gap: Option<Length<NoPercent>>,
    children: Vec<RsxNode>,
) -> RsxNode {
    let (theme, _) = use_theme();
    rsx! {
        <Element style={{
            width: width.unwrap_or(Length::percent(100.0)),
            max_width: Length::percent(100.0),
            layout: layout,
            gap: gap.unwrap_or(theme.spacing.sm),
            padding: Padding::uniform(theme.spacing.md),
            background: theme.color.layer.raised.clone(),
            border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
            border_radius: theme.radius.md,
        }}>
            {children}
        </Element>
    }
}

/// Sets `state` to what is picked in a `Choice`.
pub fn pick(state: &State<usize>) -> Callback<usize> {
    let state = state.clone();
    Callback::new(move |index| state.set(index))
}

/// One property of an example with the values to pick from. `selected` is an
/// index into `options`, and `on_pick` gets the new one.
#[component]
pub fn Choice(
    property: &str,
    options: &Vec<&'static str>,
    selected: usize,
    on_pick: &Callback<usize>,
) -> RsxNode {
    let buttons = options
        .iter()
        .enumerate()
        .map(|(index, &option)| {
            let on_pick = on_pick.clone();
            rsx! {
                <ToggleButton
                    key={option}
                    size={Some(ButtonSize::Small)}
                    selected={Some(index == selected)}
                    on_click={move |_| on_pick.call(index)}
                >
                    {option}
                </ToggleButton>
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Setting name={property.to_string()}>
            <Element style={{ layout: Layout::flow().row().wrap(), gap: Length::px(2.0) }}>
                {buttons}
            </Element>
        </Setting>
    }
}

/// One numeric property of an example, shown with its current value.
#[component]
pub fn Amount(property: &str, unit: &str, min: f64, max: f64, binding: &Binding<f64>) -> RsxNode {
    let name = format!("{property}: {:.0}{unit}", binding.get());
    rsx! {
        <Setting name={name}>
            <Element style={{ width: Length::px(240.0) }}>
                <Slider binding={binding.clone()} min={min} max={max} />
            </Element>
        </Setting>
    }
}

#[component]
fn Setting(name: &str, children: Vec<RsxNode>) -> RsxNode {
    let (theme, _) = use_theme();
    rsx! {
        <Element style={{ layout: Layout::flow().column().no_wrap(), gap: theme.spacing.xs }}>
            <Text style={{
                color: theme.color.text.secondary.clone(),
                font_size: theme.typography.size.xs,
            }}>{name}</Text>
            {children}
        </Element>
    }
}

/// The title of another page, which opens it.
#[component]
pub fn PageLink(page: Page) -> RsxNode {
    let (theme, _) = use_theme();
    let Navigator(open) = use_context_expect::<Navigator>();
    rsx! {
        <Element
            focusable
            keyboard_activation={KeyboardActivation::Button}
            style={{
                color: theme.color.primary.base.clone(),
                cursor: Cursor::Pointer,
                border_radius: theme.radius.sm,
                hover: { background: theme.color.state.hover.clone() },
            }}
            on_click={move |_| open.call(page)}
        >
            <Text>{page.title()}</Text>
        </Element>
    }
}

/// Links to the pages before and after this one.
#[component]
pub fn Pager(page: Page) -> RsxNode {
    let (theme, _) = use_theme();
    let pages = Page::in_order().collect::<Vec<_>>();
    let at = pages.iter().position(|&it| it == page);
    let previous = at.and_then(|at| pages.get(at.checked_sub(1)?)).copied();
    let next = at.and_then(|at| pages.get(at + 1)).copied();
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            layout: Layout::flex().row(),
            gap: theme.spacing.md,
            padding: Padding::new().top(theme.spacing.lg),
        }}>
            <PagerCard label="Previous" page={previous} />
            <PagerCard label="Next" page={next} />
        </Element>
    }
}

#[component]
fn PagerCard(label: &str, page: Option<Page>) -> RsxNode {
    let (theme, _) = use_theme();
    let Navigator(open) = use_context_expect::<Navigator>();
    let Some(page) = page else {
        // Keeps the other card on its own side.
        return rsx! { <Element style={{ flex: flex().grow(1.0).basis(Length::Zero) }} /> };
    };
    rsx! {
        <Element
            focusable
            keyboard_activation={KeyboardActivation::Button}
            style={{
                flex: flex().grow(1.0).basis(Length::Zero),
                layout: Layout::flow().column().no_wrap().align(Align::Start),
                gap: theme.spacing.xs,
                padding: Padding::uniform(theme.spacing.md),
                border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                border_radius: theme.radius.md,
                cursor: Cursor::Pointer,
                hover: {
                    border: Border::uniform(Length::px(1.0), theme.color.primary.base.as_ref()),
                },
            }}
            on_click={move |_| open.call(page)}
        >
            <Text style={{
                color: theme.color.text.secondary.clone(),
                font_size: theme.typography.size.xs,
            }}>{label}</Text>
            <Text style={{ font_weight: theme.typography.weight.medium }}>{page.title()}</Text>
        </Element>
    }
}

//! Finds pages and their sections by what they are about.

use crate::page::Page;
use crate::pages::outline_of;
use crate::rfgui::platform::Key;
use crate::rfgui::style::{Align, Border, Color, ColorLike, Cursor, Layout, Length, Padding, flex};
use crate::rfgui::ui::{
    AriaRole, Binding, Callback, FocusRing, KeyDownEvent, NodeRef, RsxNode, Semantics, Shortcut,
    component, rsx, use_viewport,
};
use crate::rfgui::view::{Element, Text, TextArea};
use crate::rfgui_components::material_symbol::SearchIcon;
use crate::rfgui_components::use_theme;

/// The key that leads to the search field, with Cmd or Ctrl.
pub const KEY: Key = Key::KeyK;

/// Almost every page has these sections, so they say nothing about it.
const COMMON_SECTIONS: [&str; 3] = ["Try it", "Things to watch for", "Related pages"];

/// As large as the icons beside the page titles.
const ICON_SIZE: f32 = 20.0;

/// Something that matches a search: a page, or one of its sections.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub page: Page,
    pub section: Option<&'static str>,
    /// What the page explains and was searched for, if its title does not say.
    term: Option<&'static str>,
}

/// The pages that contain all the words of `query`, those with the words in
/// their title first. Each is followed by its matching sections.
pub fn find(query: &str) -> Vec<Hit> {
    let query = plain(query);
    let words = query.split_whitespace().collect::<Vec<_>>();
    if words.is_empty() {
        return Vec::new();
    }
    let mut pages = Page::in_order()
        .chain([Page::Licenses])
        .filter_map(|page| page_hits(page, &words))
        .collect::<Vec<_>>();
    pages.sort_by_key(|(rank, _)| *rank);
    pages.into_iter().flat_map(|(_, hits)| hits).collect()
}

/// How far down the page belongs, and its hits.
fn page_hits(page: Page, words: &[&str]) -> Option<(u8, Vec<Hit>)> {
    let title = plain(page.title());
    let sections = (outline_of(page).iter().copied())
        .filter(|section| !COMMON_SECTIONS.contains(section))
        .collect::<Vec<_>>();
    let about = [&[page.summary()], &sections[..], terms_of(page)].concat();
    let about = plain(&about.join("\n"));
    if !(words.iter()).all(|word| title.contains(word) || about.contains(word)) {
        return None;
    }
    let missing = (words.iter())
        .filter(|word| !title.contains(**word))
        .collect::<Vec<_>>();
    let terms = terms_of(page).iter().copied();
    let is_term = |term: &&str| missing.iter().any(|word| plain(term) == **word);
    let has_term = |term: &&str| missing.iter().any(|word| plain(term).contains(**word));
    let exact = terms.clone().find(is_term);
    let term = exact.or_else(|| terms.clone().find(has_term));
    let rank = if title.starts_with(words[0]) {
        0
    } else if missing.is_empty() {
        1
    } else if exact.is_some() {
        2
    } else if term.is_some() {
        3
    } else {
        4
    };
    let sections = sections.into_iter().filter(|section| {
        let section = plain(section);
        words.iter().all(|word| section.contains(word))
    });
    let mut hits = vec![Hit {
        page,
        section: None,
        term,
    }];
    hits.extend(sections.map(|section| Hit {
        page,
        section: Some(section),
        term: None,
    }));
    Some((rank, hits))
}

/// So that `box shadow` finds `box_shadow`.
fn plain(text: &str) -> String {
    text.to_lowercase().replace('_', " ")
}

/// Names that someone may look for and that the page explains.
fn terms_of(page: Page) -> &'static [&'static str] {
    match page {
        Page::Welcome => &["rfgui-platform", "rfgui-components"],
        Page::State => &["use_state", "props", "children", "#[component]", "rsx!"],
        Page::Keys => &["key", "GlobalKey", "list"],
        Page::Sharing => &["Binding", "Provider", "use_context", "use_global_state"],
        Page::Memo => &["use_memo", "use_callback", "Callback"],
        Page::Lifecycle => &["use_mount", "use_timeout", "use_interval"],
        Page::ErrorBoundary => &["fallback", "reset_key", "panic"],
        Page::Layout => &[
            "Layout::flow",
            "Layout::flex",
            "Layout::Inline",
            "LayoutPolicy",
        ],
        Page::Flow => &["align", "cross_size", "gap", "justify_content", "wrap"],
        Page::Flex => &[
            "grow",
            "shrink",
            "basis",
            "align",
            "cross_size",
            "gap",
            "justify_content",
            "wrap",
        ],
        Page::Inline => &["vertical_align", "line_height", "baseline"],
        Page::Grid => &[
            "GridColumn",
            "GridCell",
            "row_align",
            "column_span",
            "table",
        ],
        Page::Sizing => &[
            "width",
            "height",
            "min_width",
            "max_width",
            "percent",
            "calc",
            "vw",
        ],
        Page::Positioning => &[
            "Position::absolute",
            "anchor",
            "collision",
            "ClipMode",
            "clip",
            "popup",
        ],
        Page::Scrolling => &[
            "scroll_direction",
            "on_scroll",
            "scroll_to",
            "scroll_into_view",
            "VirtualList",
        ],
        Page::Styling => &["style", "hover", "cursor", "theme", "use_theme", "padding"],
        Page::Appearance => &[
            "background",
            "gradient",
            "mirrored",
            "border",
            "border_radius",
            "border_image",
            "box_shadow",
            "opacity",
        ],
        Page::Backdrop => &[
            "backdrop",
            "blur",
            "frosted glass",
            "liquid glass",
            "refraction",
            "dispersion",
            "lens",
            "brightness",
            "contrast",
            "saturate",
        ],
        Page::Text => &[
            "font",
            "font_size",
            "font_weight",
            "font_variant",
            "italic",
            "underline",
            "strikethrough",
            "letter_spacing",
            "ellipsis",
            "line_height",
            "text_align",
            "text_wrap",
            "register_font_bytes",
        ],
        Page::Media => &["Image", "Svg", "fit", "sampling", "loading"],
        Page::Icons => &["Material Symbols", "IconButton", "accessible_name"],
        Page::Pointer => &[
            "on_click",
            "on_pointer_enter",
            "on_gesture",
            "stop_propagation",
            "request_pointer_capture",
            "mouse",
            "touch",
        ],
        Page::DragDrop => &[
            "start_drag",
            "on_drag_over",
            "on_drop",
            "on_drag_end",
            "files",
        ],
        Page::Keyboard => &[
            "on_key_down",
            "Shortcut",
            "ShortcutMap",
            "focusable",
            "focus_ring",
            "tab_index",
            "roving",
            "modal",
        ],
        Page::TextEditing => &[
            "TextArea",
            "multiline",
            "read_only",
            "max_length",
            "placeholder",
            "on_render",
            "range",
            "atom",
            "highlight",
            "input",
        ],
        Page::Undo => &["UndoManager", "use_undo_manager", "history"],
        Page::Transitions => &["Transition", "duration", "delay", "timing", "easing"],
        Page::Animation => &["Animator", "Keyframe", "FillMode", "reduce_motion"],
        Page::Transform => &[
            "Rotate",
            "Scale",
            "Translate",
            "Perspective",
            "transform_origin",
            "BackfaceVisibility",
        ],
        Page::Frame => &["render", "layout", "record", "draw", "ui_channel"],
        Page::Surfaces => &["cache", "raster", "debug overlay"],
        Page::CustomGpu => &["GpuPaintSource", "GpuPaintProgram", "shader", "WGSL"],
        Page::RenderPasses => &[
            "GpuPaintPasses",
            "GraphicsPass",
            "frame graph",
            "3D",
            "depth",
            "shadow",
            "reflection",
            "glow",
            "blur",
            "Breakout",
            "game",
        ],
        Page::Performance => &[
            "RFGUI_TRACE_FPS",
            "RFGUI_TRACE_RENDER_TIME",
            "slow",
            "speed",
        ],
        Page::Inputs => &[
            "Button",
            "IconButton",
            "Checkbox",
            "Switch",
            "Select",
            "Slider",
            "ColorPicker",
            "ColorWheel",
            "ColorField",
            "Radio",
            "RadioGroup",
            "TextField",
            "NumberField",
            "ToggleButton",
        ],
        Page::Feedback => &[
            "Tooltip",
            "Alert",
            "Snackbar",
            "ProgressBar",
            "Spinner",
            "Dialog",
            "Context menus",
            "Menu",
            "right click",
        ],
        Page::Containers => &["Tabs", "Table", "Accordion", "TreeView", "Window", "sort"],
        Page::Licenses => &["crates"],
    }
}

/// The field to type in. The arrow keys move through the hits, Enter opens the
/// chosen one, and Escape goes back to the chapters.
#[component]
pub fn SearchField(
    field: &NodeRef,
    query: &Binding<String>,
    chosen: &Binding<usize>,
    open: &Callback<Hit>,
) -> RsxNode {
    let (theme, _) = use_theme();
    let keys = use_viewport().default_shortcut();
    let on_key_down = {
        let (query, chosen, open) = (query.clone(), chosen.clone(), open.clone());
        move |event: &mut KeyDownEvent<'_>| {
            // Keys may come faster than frames, so this reads what the ones
            // before have changed.
            let hits = find(&query.snapshot().get());
            let last = hits.len().saturating_sub(1);
            match event.key.key {
                Key::ArrowDown => chosen.update(move |index| *index = (*index + 1).min(last)),
                Key::ArrowUp => chosen.update(|index| *index = index.saturating_sub(1)),
                Key::Enter | Key::NumberPadEnter => {
                    if let Some(&hit) = hits.get(chosen.snapshot().get()) {
                        open.call(hit);
                    }
                }
                Key::Escape if !query.snapshot().get().is_empty() => query.set(String::new()),
                _ => return,
            }
            event.meta.prevent_default();
        }
    };
    let [red, green, blue, alpha] = theme.color.primary.base.to_rgba_u8();
    let ring = FocusRing::new(Color::rgba(red, green, blue, alpha), 2);
    let chosen = chosen.clone();
    rsx! {
        <Element
            focus_within_ring={ring}
            style={{
                width: Length::percent(100.0),
                layout: Layout::flex().row().align(Align::Center),
                gap: theme.spacing.sm,
                padding: Padding::uniform(theme.spacing.xs).x(theme.spacing.sm),
                background: theme.color.background.base.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                border_radius: theme.radius.md,
            }}
        >
            <Element style={{ color: theme.color.text.secondary.clone() }}>
                <SearchIcon />
            </Element>
            <TextArea
                node_ref={field.clone()}
                focus_ring={FocusRing::NONE}
                style={{ flex: flex().grow(1.0) }}
                semantics={Semantics::new(AriaRole::TextBox).label("Search the pages")}
                binding={query.clone()}
                multiline={false}
                placeholder={format!("Search ({})", Shortcut::primary(KEY).label(&keys))}
                on_key_down={on_key_down}
                on_change={move |_| chosen.set(0)}
            />
        </Element>
    }
}

/// The hits in place of the chapters.
#[component]
pub fn SearchResults(hits: &Vec<Hit>, chosen: usize, open: &Callback<Hit>) -> RsxNode {
    let (theme, _) = use_theme();
    if hits.is_empty() {
        return rsx! {
            <Element style={{
                padding: Padding::uniform(theme.spacing.sm).x(theme.spacing.md),
                color: theme.color.text.secondary.clone(),
            }}>
                <Text>No page is about that.</Text>
            </Element>
        };
    }
    let rows = hits
        .iter()
        .enumerate()
        .map(|(index, &hit)| {
            let background: Box<dyn ColorLike> = if index == chosen {
                theme.color.state.active.clone()
            } else {
                Box::new(Color::transparent())
            };
            let open = open.clone();
            // Sections are aligned with the title of their page.
            let icon = (hit.section.is_none()).then(|| hit.page.icon());
            let term = hit.term.map(|term| {
                rsx! {
                    <Text style={{
                        color: theme.color.text.secondary.clone(),
                        font_size: theme.typography.size.xs,
                    }}>{term}</Text>
                }
            });
            let color = match hit.section {
                _ if index == chosen => theme.color.primary.base.clone(),
                None => theme.color.text.primary.clone(),
                Some(_) => theme.color.text.secondary.clone(),
            };
            rsx! {
                <Element
                    key={index}
                    style={{
                        width: Length::percent(100.0),
                        layout: Layout::flex().row().align(Align::Center),
                        gap: theme.spacing.sm,
                        padding: Padding::uniform(Length::px(3.0)).x(theme.spacing.md),
                        border_radius: theme.radius.md,
                        background: background,
                        color: color,
                        cursor: Cursor::Pointer,
                        hover: { background: theme.color.state.hover.clone() },
                    }}
                    on_click={move |_| open.call(hit)}
                >
                    <Element style={{
                        width: Length::px(ICON_SIZE),
                        flex: flex().shrink(0.0),
                        font_size: theme.typography.size.lg,
                    }}>
                        {icon}
                    </Element>
                    <Element style={{
                        flex: flex().grow(1.0).shrink(1.0),
                        min_width: Length::Zero,
                        layout: Layout::flow().column().no_wrap(),
                    }}>
                        <Text>{hit.section.unwrap_or(hit.page.title())}</Text>
                        {term}
                    </Element>
                </Element>
            }
        })
        .collect::<Vec<_>>();
    RsxNode::fragment(rows)
}

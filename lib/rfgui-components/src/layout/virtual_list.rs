//! Virtual lists with fixed or measured row heights.
use rfgui::style::{Layout, Length, Position, ScrollDirection, flex};
use rfgui::ui::{AriaRole, RsxNode, Semantics, component, rsx, use_state};
use rfgui::view::Element;
use std::{collections::HashSet, ops::Range, rc::Rc};

/// Builds one logical row. The list never collects the entire data source.
pub type VirtualRowBuilder = Rc<dyn Fn(usize) -> RsxNode>;

/// Persistent identity for a record. Use unique keys within one list.
pub type VirtualRowKey = Rc<dyn Fn(usize) -> u64>;

// A keyed component boundary scopes hooks in the builder and its descendants.
// A key on a plain Element only identifies the host node during reconciliation.
#[component]
fn VirtualRow(
    index: usize,
    count: usize,
    active: bool,
    pitch: &Option<f32>,
    role: AriaRole,
    render_row: &VirtualRowBuilder,
) -> RsxNode {
    let child = render_row(index);
    let semantics = Semantics::new(role).item(index, count);
    let marker = active.then(|| {
        let color = crate::use_theme().0.color.state.focus.clone();
        rsx! { <Element style={{
            position: Position::absolute().left(Length::Zero).top(Length::Zero),
            width: Length::px(2.), height: Length::percent(100.), background: color,
        }}/> }
    });
    if let Some(pitch) = *pitch {
        let y = index as f32 * pitch;
        rsx! {
            <Element active_descendant={active} semantics={semantics} style={{
                position: Position::absolute().left(Length::px(0.)).top(Length::px(y)),
                width: Length::percent(100.), height: Length::px(pitch),
            }}>{child}{marker}</Element>
        }
    } else {
        rsx! {
            <Element active_descendant={active} semantics={semantics} style={{
                width: Length::percent(100.), min_height: Length::px(1.),
                layout: Layout::flow().column().no_wrap(),
            }}>{child}{marker}</Element>
        }
    }
}

pub(super) fn build_rows(
    indices: Range<usize>,
    count: usize,
    active: Option<usize>,
    pitch: Option<f32>,
    role: AriaRole,
    row_key: &Option<VirtualRowKey>,
    render_row: &VirtualRowBuilder,
) -> Vec<RsxNode> {
    let mut keys = HashSet::new();
    indices.map(|index| {
        let key = if let Some(key_of) = row_key {
            let key = key_of(index);
            assert!(keys.insert(key), "duplicate virtual row key {key}");
            key
        } else {
            index as u64
        };
        rsx! {<VirtualRow key={key} index={index} count={count} active={active==Some(index)} pitch={pitch} role={role} render_row={render_row.clone()}/>}
    }).collect()
}

// Focus stays on this list when scrolling unmounts its active row.
// A request serial also allows Home or End to reveal the same row again.
pub(super) struct Navigation {
    pub active: Option<usize>,
    pub reveal: Option<(usize, u64)>,
    pub key: rfgui::ui::KeyDownHandlerProp,
    pub focus: rfgui::ui::FocusHandlerProp,
    pub blur: rfgui::ui::BlurHandlerProp,
}

pub(super) fn use_navigation(count: usize, height: f32, pitch: f32) -> Navigation {
    use rfgui::platform::Key;
    use rfgui::ui::{on_blur, on_focus, on_key_down};
    // None means blurred. Some(false) still exposes an active row,
    // while leaving the current scroll offset to the pointer.
    let state = use_state(|| (0usize, 0u64, None::<bool>)).binding();
    let (index, serial, focus_state) = state.get();
    let active = (focus_state.is_some() && count > 0).then(|| index.min(count - 1));
    let reveal = active
        .filter(|_| focus_state == Some(true))
        .map(|i| (i, serial));
    let on_enter = state.clone();
    let focus = on_focus(move |e| {
        if e.meta.target_id() == e.meta.current_target_id() {
            // A pointer press may begin a pan before the next build.
            let reveal = !matches!(
                e.reason,
                rfgui::ui::FocusReason::Pointer
                    | rfgui::ui::FocusReason::WindowActivation
                    | rfgui::ui::FocusReason::Restoration
            );
            let restoring = e.reason == rfgui::ui::FocusReason::Restoration;
            on_enter.update(move |(_, _, focused)| {
                // A structural remount preserves the same logical focus and
                // the already-consumed row serial. Do not schedule a rebuild.
                if !restoring || focused.is_none() {
                    *focused = Some(reveal);
                }
            });
        }
    });
    let on_leave = state.clone();
    let blur = on_blur(move |e| {
        if e.meta.target_id() == e.meta.current_target_id() {
            on_leave.update(|(_, _, focused)| *focused = None);
        }
    });
    let page = (height / pitch).floor().max(1.) as usize;
    let key = on_key_down(move |e| {
        let Some(key) = crate::keyboard::control_key(e) else {
            return;
        };
        if count == 0
            || !matches!(
                key,
                Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::ArrowUp | Key::ArrowDown
            )
        {
            return;
        }
        state.update(move |(index, serial, focused)| {
            let i = (*index).min(count - 1);
            *index = match key {
                Key::Home => 0,
                Key::End => count - 1,
                Key::ArrowUp => i.saturating_sub(1),
                Key::ArrowDown => i.saturating_add(1).min(count - 1),
                Key::PageUp => i.saturating_sub(page),
                _ => i.saturating_add(page).min(count - 1),
            };
            *serial = serial.wrapping_add(1);
            *focused = Some(true);
        });
        e.meta.mark_handled();
        e.meta.stop_propagation();
    });
    Navigation {
        active,
        reveal,
        key,
        focus,
        blur,
    }
}

/// Vertically scrolling list. Heights are logical pixels. Overscan defaults
/// to two rows on either side. Rows default to index keys. Supply `row_key` for mutable data.
/// Keep values that must survive unmounting in the data model.
#[component]
pub fn VirtualList(
    item_count: usize,
    row_height: f32,
    height: f32,
    overscan: &Option<usize>,
    row_key: &Option<VirtualRowKey>,
    render_row: &VirtualRowBuilder,
) -> RsxNode {
    let nav = use_navigation(item_count, height, row_height);
    let (indices, window) = rfgui::ui::use_fixed_rows(
        item_count,
        row_height,
        height,
        overscan.unwrap_or(2),
        nav.reveal,
    );
    let items = build_rows(
        indices,
        item_count,
        nav.active,
        Some(row_height),
        AriaRole::ListItem,
        row_key,
        render_row,
    );
    let extent = row_height * item_count as f32;
    rsx! {
        <Element focusable={item_count>0} on_focus={nav.focus} on_blur={nav.blur} on_key_down={nav.key}
            scroll_window={window} semantics={Semantics::new(AriaRole::List).collection(item_count)} style={{
            layout: Layout::flow().column().no_wrap(), scroll_direction: ScrollDirection::Vertical,
            width: Length::percent(100.), height: Length::px(height), flex: flex().shrink(0.),
        }}>
            <Element style={{
                width: Length::percent(100.), height: Length::px(extent), flex: flex().shrink(0.),
            }}>
                {items}
            </Element>
        </Element>
    }
}

/// A virtual list whose rows measure their contents at the available width.
/// Use a typical positive row height for the first visit. Increment
/// `revision` after editing unmounted rows or reordering the data.
#[component]
pub fn DynamicVirtualList(
    item_count: usize,
    estimated_row_height: f32,
    height: f32,
    overscan: &Option<usize>,
    row_key: &Option<VirtualRowKey>,
    revision: &Option<u64>,
    render_row: &VirtualRowBuilder,
) -> RsxNode {
    let nav = use_navigation(item_count, height, estimated_row_height);
    let (indices, window) = rfgui::ui::use_measured_rows(
        item_count,
        estimated_row_height,
        height,
        overscan.unwrap_or(2),
        revision.unwrap_or(0),
        nav.reveal,
    );
    let items = build_rows(
        indices,
        item_count,
        nav.active,
        None,
        AriaRole::ListItem,
        row_key,
        render_row,
    );
    rsx! {
        <Element focusable={item_count>0} on_focus={nav.focus} on_blur={nav.blur} on_key_down={nav.key}
            scroll_window={window} semantics={Semantics::new(AriaRole::List).collection(item_count)} style={{
            layout: Layout::flow().column().no_wrap(), scroll_direction: ScrollDirection::Vertical,
            width: Length::percent(100.), height: Length::px(height), flex: flex().shrink(0.),
        }}>
            {items}
        </Element>
    }
}

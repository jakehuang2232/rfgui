use super::*;
use crate::platform::{HeadlessBackend, Key, PlatformServices};
use crate::style::Length;
use crate::ui::{
    NodeRef, Shortcut, ShortcutMap, UndoContext, UndoKeys, UndoManager, UndoResult,
    batch_state_updates, component, render_root, rsx, use_context_expect,
};
use crate::view::base_component::{Element, TextArea};
use crate::view::{Element as Host, TextArea as Editor};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

/// Writes down what runs. Adjacent letters merge.
struct Note {
    text: String,
    log: Log,
    result: Rc<Cell<UndoResult>>,
}

impl Note {
    fn new(text: &str, log: &Log) -> Self {
        Self::answering(text, log, &Rc::new(Cell::new(UndoResult::Done)))
    }

    fn answering(text: &str, log: &Log, result: &Rc<Cell<UndoResult>>) -> Self {
        Self {
            text: text.into(),
            log: log.clone(),
            result: result.clone(),
        }
    }

    fn write(&self, sign: char) -> UndoResult {
        self.log.borrow_mut().push(format!("{sign}{}", self.text));
        self.result.get()
    }
}

impl UndoCommand for Note {
    fn undo(&mut self, _: &mut UndoContext<'_, '_>) -> UndoResult {
        self.write('-')
    }

    fn redo(&mut self, _: &mut UndoContext<'_, '_>) -> UndoResult {
        self.write('+')
    }

    fn can_merge(&self, next: &dyn UndoCommand) -> bool {
        let letters = |note: &Self| note.text.chars().all(char::is_alphabetic);
        let next: &dyn Any = next;
        next.downcast_ref::<Self>()
            .is_some_and(|next| letters(self) && letters(next))
    }

    fn merge(&mut self, next: Box<dyn UndoCommand>) {
        let next: Box<dyn Any> = next;
        if let Ok(next) = next.downcast::<Self>() {
            self.text.push_str(&next.text);
        }
    }

    fn name(&self) -> Option<&str> {
        Some(&self.text)
    }
}

fn commit(view: &mut Viewport, tree: RsxNode) {
    let tree = view.with_ui_runtime(|| render_root(|| tree));
    view.render_rsx(&tree).unwrap();
    view.run_layout_pass();
}

fn mount(tree: RsxNode) -> Viewport {
    let mut view = Viewport::new();
    view.set_size(240, 200);
    commit(&mut view, tree);
    view
}

fn node(view: &Viewport, node: &NodeRef) -> NodeId {
    view.node_arena().resolve_node_ref(node).unwrap()
}

fn undo(view: &mut Viewport, manager: &UndoManager) {
    let _batch = view.runtime.begin_batch();
    manager.undo();
    view.run_undo_requests();
}

fn redo(view: &mut Viewport, manager: &UndoManager) {
    let _batch = view.runtime.begin_batch();
    manager.redo();
    view.run_undo_requests();
}

fn chord(view: &mut Viewport, key: Key, extra: Modifiers, typed: Option<&str>) -> bool {
    let input = PlatformKeyEvent {
        key,
        modifiers: Modifiers::PRIMARY | extra,
        characters: typed.map(Into::into),
        repeat: false,
        pressed: true,
        is_composing: false,
        timestamp: Instant::now(),
    };
    view.dispatch_platform_key_event_outcome(&input).handled
}

fn taken(log: &Log) -> String {
    std::mem::take(&mut *log.borrow_mut()).join(" ")
}

#[test]
fn one_event_is_one_step() {
    let mut view = mount(rsx! { <Host/> });
    let (manager, log) = (UndoManager::new(), Log::default());
    batch_state_updates(|| {
        manager.push(Note::new("1", &log));
        manager.push(Note::new("2", &log));
    });
    manager.push(Note::new("3", &log));
    undo(&mut view, &manager);
    undo(&mut view, &manager);
    undo(&mut view, &manager);
    assert_eq!(taken(&log), "-3 -2 -1");
    assert_eq!(
        (manager.undo_name(), manager.redo_name()),
        (None, Some("2".into()))
    );
    redo(&mut view, &manager);
    redo(&mut view, &manager);
    assert_eq!(taken(&log), "+1 +2 +3");
    undo(&mut view, &manager);
    manager.push(Note::new("4", &log));
    assert!(manager.can_undo() && !manager.can_redo());
}

#[test]
fn steps_merge_when_all_their_commands_agree() {
    let mut view = mount(rsx! { <Host/> });
    let (manager, log) = (UndoManager::new(), Log::default());
    let step = |texts: &[&str]| {
        batch_state_updates(|| {
            for text in texts {
                manager.push(Note::new(text, &log));
            }
        });
    };
    step(&["a", "x"]);
    step(&["b", "y"]);
    step(&["c", "1"]);
    step(&["d"]);
    undo(&mut view, &manager);
    undo(&mut view, &manager);
    undo(&mut view, &manager);
    assert_eq!(taken(&log), "-d -1 -c -xy -ab");
    assert!(!manager.can_undo());

    // What follows an undo is a step of its own.
    step(&["a"]);
    step(&["b"]);
    step(&["1"]);
    undo(&mut view, &manager);
    step(&["c"]);
    undo(&mut view, &manager);
    undo(&mut view, &manager);
    assert_eq!(taken(&log), "-1 -c -ab");
}

#[test]
fn the_oldest_steps_are_dropped() {
    let mut view = mount(rsx! { <Host/> });
    let (manager, log) = (UndoManager::with_limit(2), Log::default());
    for text in ["1", "2", "3"] {
        manager.push(Note::new(text, &log));
    }
    for _ in 0..3 {
        undo(&mut view, &manager);
    }
    assert_eq!(taken(&log), "-3 -2");
}

#[test]
fn replaying_does_not_record() {
    let mut view = mount(rsx! { <Host/> });
    let (manager, log) = (UndoManager::new(), Log::default());
    let record = {
        let (manager, log) = (manager.clone(), log.clone());
        move || manager.push(Note::new("again", &log))
    };
    manager.register("Move", record.clone(), record);
    assert_eq!(manager.undo_name().as_deref(), Some("Move"));
    undo(&mut view, &manager);
    assert!(!manager.can_undo() && manager.can_redo());
    redo(&mut view, &manager);
    assert_eq!(manager.undo_name().as_deref(), Some("Move"));
}

#[test]
fn a_blocked_step_is_kept_as_it_was() {
    let mut view = mount(rsx! { <Host/> });
    let (manager, log) = (UndoManager::new(), Log::default());
    let result = Rc::new(Cell::new(UndoResult::Blocked));
    batch_state_updates(|| {
        manager.push(Note::new("1", &log));
        manager.push(Note::answering("2", &log, &result));
        manager.push(Note::new("3", &log));
    });
    undo(&mut view, &manager);
    assert_eq!(taken(&log), "-3 -2 +3");
    assert!(manager.can_undo() && !manager.can_redo());
    result.set(UndoResult::Done);
    undo(&mut view, &manager);
    assert_eq!(taken(&log), "-3 -2 -1");
    redo(&mut view, &manager);
    assert_eq!(taken(&log), "+1 +2 +3");
}

#[test]
fn a_panicking_command_is_dropped() {
    let mut view = mount(rsx! { <Host/> });
    let (manager, log) = (UndoManager::new(), Log::default());
    manager.push(Note::new("1", &log));
    manager.register("Broken", || panic!("broken command"), || {});
    undo(&mut view, &manager);
    assert_eq!(taken(&log), "-1");
    assert!(!manager.can_undo());
}

#[test]
fn dropped_commands_may_use_the_manager() {
    struct Dropped(UndoManager, Rc<Cell<bool>>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            self.1.set(self.0.can_undo());
        }
    }
    let (manager, log) = (UndoManager::with_limit(1), Log::default());
    let could = Rc::new(Cell::new(false));
    let held = Dropped(manager.clone(), could.clone());
    manager.register("First", move || _ = &held, || {});
    manager.push(Note::new("2", &log));
    assert!(could.get());
}

#[test]
fn removing_nodes_drops_their_commands_only() {
    let (manager, log) = (UndoManager::new(), Log::default());
    let (first, second) = (NodeRef::new(), NodeRef::new());
    let tree = |both: bool| {
        let second = both.then(|| rsx! { <Host node_ref={second.clone()}/> });
        rsx! {
            <Host>
                <UndoManager manager={manager.clone()}>
                    <Host node_ref={first.clone()}/>
                    {second}
                </UndoManager>
            </Host>
        }
    };
    let mut view = mount(tree(true));
    let (kept, removed) = (node(&view, &first), node(&view, &second));
    let mut control = ViewportControl::new(&mut view);
    control.push_undo(kept, Note::new("1", &log));
    batch_state_updates(|| {
        control.push_undo(removed, Note::new("2", &log));
        manager.push(Note::new("3", &log));
    });
    control.push_undo(removed, Note::new("4", &log));
    commit(&mut view, tree(false));
    assert_eq!(manager.undo_name().as_deref(), Some("3"));
    undo(&mut view, &manager);
    undo(&mut view, &manager);
    assert_eq!(taken(&log), "-3 -1");
    // A node that is gone has nothing to record.
    ViewportControl::new(&mut view).push_undo(removed, Note::new("5", &log));
    assert!(!manager.can_undo());
}

#[test]
fn a_stale_command_takes_the_others_of_its_node_along() {
    let (manager, log) = (UndoManager::new(), Log::default());
    let editor = NodeRef::new();
    let mut view = mount(rsx! {
        <UndoManager manager={manager.clone()}><Host node_ref={editor.clone()}/></UndoManager>
    });
    let key = node(&view, &editor);
    let stale = Rc::new(Cell::new(UndoResult::Stale));
    let mut control = ViewportControl::new(&mut view);
    control.push_undo(key, Note::new("1", &log));
    manager.push(Note::new("2", &log));
    control.push_undo(key, Note::answering("3", &log, &stale));
    undo(&mut view, &manager);
    assert_eq!(taken(&log), "-3 -2");
    assert!(!manager.can_undo());
}

struct SelectAll;

impl UndoCommand for SelectAll {
    fn undo(&mut self, cx: &mut UndoContext<'_, '_>) -> UndoResult {
        assert!(cx.with_element(|_: &mut Element, _, _| ()).is_none());
        cx.with_element(|area: &mut TextArea, _, _| area.select_all())
            .map_or(UndoResult::Stale, |_| UndoResult::Done)
    }

    fn redo(&mut self, _: &mut UndoContext<'_, '_>) -> UndoResult {
        UndoResult::Done
    }
}

#[test]
fn a_node_without_a_manager_has_its_own() {
    let editor = NodeRef::new();
    let mut view = mount(rsx! {
        <Host><Editor node_ref={editor.clone()} content="text" auto_focus/></Host>
    });
    let key = node(&view, &editor);
    ViewportControl::new(&mut view).push_undo(key, SelectAll);
    assert!(chord(&mut view, Key::KeyZ, Modifiers::empty(), None));
    let selected = view.node_arena().get(key).unwrap();
    let area = selected.element.as_any().downcast_ref::<TextArea>();
    let area = area.map(|area| (area.selection_anchor_char, area.selection_focus_char));
    assert_eq!(area, Some((Some(0), Some(4))));
    drop(selected);
    commit(&mut view, rsx! { <Host/> });
    assert!(view.undo.own.is_empty());
}

#[test]
fn a_node_ref_undoes_what_the_keys_would_on_that_node() {
    let (alone, inside, log) = (NodeRef::new(), NodeRef::new(), Log::default());
    let manager = UndoManager::new();
    let mut view = mount(rsx! {
        <Host>
            <Editor node_ref={alone.clone()}/>
            <UndoManager manager={manager.clone()}><Editor node_ref={inside.clone()}/></UndoManager>
        </Host>
    });
    for (field, text) in [(&alone, "1"), (&inside, "2")] {
        let key = node(&view, field);
        ViewportControl::new(&mut view).push_undo(key, Note::new(text, &log));
    }
    for (field, seen) in [(&alone, "-1 +1"), (&inside, "-2 +2")] {
        let _batch = view.runtime.begin_batch();
        field.undo();
        field.redo();
        assert_eq!(taken(&log), "");
        view.run_undo_requests();
        assert_eq!(taken(&log), seen);
    }
}

#[test]
fn keys_use_the_nearest_manager_and_then_what_is_around_it() {
    let (outer, inner, log) = (UndoManager::new(), UndoManager::new(), Log::default());
    let outside = Rc::new(Cell::new(0));
    let shortcuts = {
        let outside = outside.clone();
        ShortcutMap::new().bind(Shortcut::primary(Key::KeyZ), move |_| {
            outside.set(outside.get() + 1)
        })
    };
    let mut view = mount(rsx! {
        <UndoManager manager={outer.clone()}>
            <Host shortcuts={shortcuts}>
                <UndoManager manager={inner.clone()}><Editor auto_focus/></UndoManager>
            </Host>
        </UndoManager>
    });
    outer.push(Note::new("0", &log));
    for text in ["1", "2"] {
        inner.push(Note::new(text, &log));
    }
    let none = Modifiers::empty();
    assert!(chord(&mut view, Key::KeyZ, none, None));
    // Holding the key goes on, and stops at the end of the history.
    for _ in 0..3 {
        let input = PlatformKeyEvent {
            key: Key::KeyZ,
            modifiers: Modifiers::PRIMARY,
            characters: None,
            repeat: true,
            pressed: true,
            is_composing: false,
            timestamp: Instant::now(),
        };
        assert!(view.dispatch_platform_key_event_outcome(&input).handled);
    }
    assert_eq!((taken(&log).as_str(), outside.get()), ("-2 -1", 0));
    assert!(chord(&mut view, Key::KeyZ, Modifiers::SHIFT, Some("Z")));
    // The letter decides when a layout moved it.
    assert!(chord(&mut view, Key::KeyY, Modifiers::SHIFT, Some("Z")));
    assert_eq!(taken(&log), "+1 +2");
    assert!(chord(&mut view, Key::KeyY, none, Some("z")));
    assert!(chord(&mut view, Key::KeyZ, none, None));
    assert_eq!(taken(&log), "-2 -1");
    assert!(chord(&mut view, Key::KeyZ, none, None));
    assert_eq!((taken(&log).as_str(), outside.get()), ("", 1));
}

#[test]
fn the_viewport_decides_which_keys_undo() {
    let (manager, log) = (UndoManager::new(), Log::default());
    let mut view = mount(rsx! {
        <UndoManager manager={manager.clone()}><Editor auto_focus/></UndoManager>
    });
    manager.push(Note::new("1", &log));
    let none = Modifiers::empty();
    ViewportControl::new(&mut view).set_undo_keys(UndoKeys {
        undo: vec![Shortcut::primary(Key::KeyU)],
        redo: vec![Shortcut::primary(Key::KeyU).with_shift()],
    });
    assert!(!chord(&mut view, Key::KeyZ, none, None));
    assert!(chord(&mut view, Key::KeyU, none, None));
    assert!(chord(&mut view, Key::KeyU, Modifiers::SHIFT, None));
    assert_eq!(taken(&log), "-1 +1");

    ViewportControl::new(&mut view).set_undo_keys(UndoKeys {
        undo: Vec::new(),
        redo: Vec::new(),
    });
    assert!(!chord(&mut view, Key::KeyU, none, None));
    assert!(manager.can_undo());
}

#[test]
fn requests_run_after_the_event_or_with_the_next_frame() {
    let (manager, log) = (UndoManager::new(), Log::default());
    let seen = Rc::new(Cell::new(None));
    let press = {
        let (manager, log, seen) = (manager.clone(), log.clone(), seen.clone());
        move |_: &mut PointerDownEvent| {
            manager.undo();
            seen.set(Some(log.borrow().len()));
        }
    };
    let tree = rsx! {
        <UndoManager manager={manager.clone()}>
            <Host on_pointer_down={press}
                style={{width: Length::px(100.), height: Length::px(20.)}}/>
        </UndoManager>
    };
    let mut view = mount(tree.clone());
    manager.push(Note::new("1", &log));
    view.set_pointer_position_viewport(5., 5.);
    view.set_pointer_button_pressed(PointerButton::Left, true);
    view.dispatch_pointer_down_event(PointerButton::Left);
    assert_eq!((seen.get(), taken(&log).as_str()), (Some(0), "-1"));
    // A menu of the host is outside of any viewport.
    manager.redo();
    assert_eq!(taken(&log), "");
    commit(&mut view, tree);
    assert_eq!(taken(&log), "+1");
}

#[component]
fn Recorder(log: &Log) -> RsxNode {
    let manager = use_context_expect::<UndoManager>();
    let log = log.clone();
    let press = move |_: &mut PointerDownEvent| manager.push(Note::new("1", &log));
    rsx! {
        <Host on_pointer_down={press}
            style={{width: Length::px(100.), height: Length::px(20.)}}/>
    }
}

#[test]
fn a_tag_without_a_manager_keeps_one() {
    struct Page(Log);
    impl App for Page {
        fn build(&mut self, _: &mut crate::app::AppContext<'_>) -> RsxNode {
            rsx! { <UndoManager><Recorder log={self.0.clone()}/></UndoManager> }
        }
    }
    let log = Log::default();
    let mut view = Viewport::new();
    view.set_size(240, 200);
    view.set_app(Box::new(Page(log.clone())));
    let mut host = HeadlessBackend::default();
    let mut frame = |view: &mut Viewport| {
        view.needs_rebuild = true;
        view.render_frame(PlatformServices {
            clipboard: &mut host.clipboard,
            cursor: &mut host.cursor,
            redraw: &host.redraw,
        });
        view.run_layout_pass();
    };
    frame(&mut view);
    view.set_pointer_position_viewport(5., 5.);
    view.set_pointer_button_pressed(PointerButton::Left, true);
    view.dispatch_pointer_down_event(PointerButton::Left);
    frame(&mut view);
    assert!(chord(&mut view, Key::KeyZ, Modifiers::empty(), None));
    assert_eq!(taken(&log), "-1");
}

#[component]
fn UndoButton(seen: &Log) -> RsxNode {
    let manager = use_context_expect::<UndoManager>();
    let (undo, redo) = (manager.can_undo(), manager.can_redo());
    seen.borrow_mut()
        .push(format!("{undo} {redo} {:?}", manager.undo_name()));
    rsx! { <Host disabled={!undo}/> }
}

#[test]
fn what_a_render_read_is_kept_current() {
    struct Page {
        manager: UndoManager,
        seen: Log,
        editor: NodeRef,
        shown: Rc<Cell<bool>>,
    }
    impl App for Page {
        fn build(&mut self, _: &mut crate::app::AppContext<'_>) -> RsxNode {
            let editor = self.editor.clone();
            let editor = self.shown.get().then(|| rsx! { <Host node_ref={editor}/> });
            rsx! {
                <Host>
                    <UndoManager manager={self.manager.clone()}>
                        <UndoButton seen={self.seen.clone()}/>
                        {editor}
                    </UndoManager>
                </Host>
            }
        }
    }
    let (manager, editor) = (UndoManager::new(), NodeRef::new());
    let (seen, log, shown) = (Log::default(), Log::default(), Rc::new(Cell::new(true)));
    let mut view = Viewport::new();
    view.set_size(240, 200);
    view.set_app(Box::new(Page {
        manager: manager.clone(),
        seen: seen.clone(),
        editor: editor.clone(),
        shown: shown.clone(),
    }));
    let mut host = HeadlessBackend::default();
    let mut frame = |view: &mut Viewport| {
        view.render_frame(PlatformServices {
            clipboard: &mut host.clipboard,
            cursor: &mut host.cursor,
            redraw: &host.redraw,
        });
        taken(&seen)
    };
    assert_eq!(frame(&mut view), "false false None");
    // Outside of any render of the viewport, like a menu of the host.
    manager.push(Note::new("1", &log));
    assert_eq!(frame(&mut view), "true false Some(\"1\")");
    manager.push(Note::new("1", &log));
    assert_eq!(frame(&mut view), "", "nothing it read has changed");
    manager.undo();
    assert_eq!(frame(&mut view), "true true Some(\"1\")");
    manager.clear();
    assert_eq!(frame(&mut view), "false false None");
    // The commands of a removed node go with it, one frame later.
    let editor = node(&view, &editor);
    ViewportControl::new(&mut view).push_undo(editor, Note::new("2", &log));
    assert_eq!(frame(&mut view), "true false Some(\"2\")");
    shown.set(false);
    view.needs_rebuild = true;
    frame(&mut view);
    assert_eq!(frame(&mut view), "false false None");
}

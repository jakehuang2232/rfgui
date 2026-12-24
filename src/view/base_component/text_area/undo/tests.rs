use super::*;
use crate::platform::{Key, Modifiers, PlatformKeyEvent};
use crate::ui::{
    Binding, NodeRef, RsxNode, TextChangeEvent, UndoManager, batch_state_updates, render_root, rsx,
};
use crate::view::viewport::Viewport;
use crate::view::{Element as Host, TextArea as Editor};
use std::cell::RefCell;
use std::rc::Rc;

/// A field with `first`, and an empty one, that share an undo manager.
struct Form {
    view: Viewport,
    fields: [NodeRef; 2],
    text: Binding<String>,
    manager: UndoManager,
    /// The cause and the value of every change the second field told.
    changes: Rc<RefCell<Vec<(TextChangeCause, String)>>>,
    read_only: bool,
}

impl Form {
    fn new(first: &str) -> Self {
        let mut form = Self {
            view: Viewport::new(),
            fields: [NodeRef::new(), NodeRef::new()],
            text: Binding::new(first.to_string()),
            manager: UndoManager::new(),
            changes: Rc::default(),
            read_only: false,
        };
        form.view.set_size(240, 200);
        form.commit();
        form.focus(0);
        form
    }

    fn tree(&self) -> RsxNode {
        let changes = self.changes.clone();
        let on_change = move |event: &mut TextChangeEvent| {
            changes
                .borrow_mut()
                .push((event.cause, event.value.clone()))
        };
        rsx! {
            <UndoManager manager={self.manager.clone()}>
                <Host>
                    <Editor node_ref={self.fields[0].clone()} binding={self.text.snapshot()}
                        read_only={self.read_only}/>
                    <Editor node_ref={self.fields[1].clone()} on_change={on_change}/>
                </Host>
            </UndoManager>
        }
    }

    fn commit(&mut self) {
        let tree = self.view.with_ui_runtime(|| render_root(|| self.tree()));
        self.view.render_rsx(&tree).unwrap();
    }

    fn key(&self, field: usize) -> NodeKey {
        let arena = self.view.node_arena();
        arena.resolve_node_ref(&self.fields[field]).unwrap()
    }

    fn focus(&mut self, field: usize) {
        let key = self.key(field);
        self.view.set_focused_node_id(Some(key));
    }

    fn area<R>(&mut self, field: usize, f: impl FnOnce(&mut TextArea) -> R) -> R {
        let key = self.key(field);
        let arena = self.view.node_arena();
        arena
            .with_element_taken_ref(key, |element, _| {
                f(element.as_any_mut().downcast_mut::<TextArea>().unwrap())
            })
            .unwrap()
    }

    fn content(&mut self, field: usize) -> String {
        self.area(field, |area| area.content.clone())
    }

    fn state(&mut self) -> (String, Caret) {
        self.area(0, |area| (area.content.clone(), area.caret()))
    }

    fn select(&mut self, anchor: usize, focus: usize) {
        self.area(0, |area| area.select_range(anchor, focus));
    }

    fn typed(&mut self, text: &str) {
        for letter in text.chars() {
            assert!(self.view.dispatch_text_input_event(letter.to_string()));
        }
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) -> bool {
        let input = PlatformKeyEvent {
            key,
            modifiers,
            characters: None,
            repeat: false,
            pressed: true,
            is_composing: false,
            timestamp: Instant::now(),
        };
        self.view
            .dispatch_platform_key_event_outcome(&input)
            .handled
    }

    fn undo(&mut self) {
        assert!(self.press(Key::KeyZ, Modifiers::PRIMARY));
    }

    fn redo(&mut self) {
        assert!(self.press(Key::KeyZ, Modifiers::PRIMARY | Modifiers::SHIFT));
    }
}

#[test]
fn every_edit_is_undone_and_redone_with_its_caret() {
    type Edit = fn(&mut Form);
    let word = if cfg!(target_os = "macos") {
        Modifiers::ALT
    } else {
        Modifiers::CTRL
    };
    let edits: [(&str, Edit); 9] = [
        ("type", |form| form.typed("字")),
        ("paste", |form| {
            assert!(form.view.dispatch_paste_event("a\r\nb".into()))
        }),
        ("cut", |form| assert!(form.view.dispatch_cut_event())),
        ("compose", |form| {
            form.view.dispatch_ime_preedit_event("ㄓ".into(), None);
            assert!(form.view.dispatch_ime_commit_event("中文".into()));
        }),
        ("backspace", |form| {
            assert!(form.press(Key::Backspace, Modifiers::empty()))
        }),
        ("delete", |form| {
            assert!(form.press(Key::Delete, Modifiers::empty()))
        }),
        ("enter", |form| {
            assert!(form.press(Key::Enter, Modifiers::empty()))
        }),
        ("indent", |form| {
            assert!(form.press(Key::Tab, Modifiers::empty()))
        }),
        ("outdent", |form| {
            assert!(form.press(Key::Tab, Modifiers::SHIFT))
        }),
    ];
    let words: [(&str, Key); 2] = [("word back", Key::Backspace), ("word on", Key::Delete)];
    for selection in [(9, 4), (9, 9)] {
        let run = |name: &str, edit: &dyn Fn(&mut Form)| {
            if name == "cut" && selection.0 == selection.1 {
                return;
            }
            let mut form = Form::new("  文字\n  two\n  three");
            match selection.0 == selection.1 {
                true => form.area(0, |area| area.cursor_char = selection.0),
                false => form.select(selection.0, selection.1),
            }
            let before = form.state();
            edit(&mut form);
            let after = form.state();
            assert_ne!(before.0, after.0, "{name}");
            form.undo();
            assert_eq!(form.state(), before, "{name} {selection:?}");
            assert_eq!(form.text.get_committed(), before.0, "{name}");
            assert!(!form.manager.can_undo(), "{name} is one step");
            form.redo();
            assert_eq!(form.state(), after, "{name} {selection:?}");
        };
        for (name, edit) in edits {
            run(name, &edit);
        }
        for (name, key) in words {
            run(name, &move |form| assert!(form.press(key, word)));
        }
    }
}

#[test]
fn a_run_of_typing_or_deleting_is_one_step() {
    let mut form = Form::new("");
    form.typed("one");
    // Going elsewhere and typing on there starts another step.
    form.area(0, |area| area.move_cursor_to(0));
    form.typed("ab");
    for _ in 0..2 {
        form.press(Key::Backspace, Modifiers::empty());
    }
    for _ in 0..2 {
        form.press(Key::Delete, Modifiers::empty());
    }
    let mut seen = vec![form.content(0)];
    while form.manager.can_undo() {
        form.undo();
        seen.push(form.content(0));
    }
    assert_eq!(seen, ["e", "one", "abone", "one", ""]);
    while form.manager.can_redo() {
        form.redo();
        assert_eq!(Some(form.content(0)), {
            seen.pop();
            seen.last().cloned()
        });
    }
}

#[test]
fn a_pause_ends_a_run_of_typing() {
    let mut area = TextArea::new();
    area.insert_text("a", EditKind::Typing);
    area.insert_text("b", EditKind::Typing);
    let mut edits = std::mem::take(&mut area.unrecorded_edits);
    let mut second = edits.pop().unwrap();
    let first = edits.pop().unwrap();
    assert!(first.can_merge(&second));
    second.made = first.made + TYPING_PAUSE + Duration::from_millis(1);
    assert!(!first.can_merge(&second));
}

#[test]
fn undoing_moves_to_the_field_and_tells_it() {
    let mut form = Form::new("first");
    form.focus(1);
    form.typed("x");
    form.focus(0);
    form.typed("y");
    form.undo();
    assert_eq!(form.view.focused_node_id(), Some(form.key(0)));
    form.undo();
    assert_eq!(form.view.focused_node_id(), Some(form.key(1)));
    form.redo();
    use TextChangeCause::{Edit, Redo, Undo};
    let changes = [(Edit, "x"), (Undo, ""), (Redo, "x")];
    assert_eq!(
        *form.changes.borrow(),
        changes.map(|(cause, value)| (cause, value.to_string()))
    );
}

#[test]
fn a_field_that_cannot_change_or_was_rewritten_is_left_alone() {
    let mut form = Form::new("");
    form.typed("abc");
    form.read_only = true;
    form.commit();
    form.undo();
    assert_eq!(form.content(0), "abc");
    assert!(form.manager.can_undo(), "a read-only field keeps its steps");

    form.read_only = false;
    batch_state_updates(|| form.text.set("xyz".into()));
    form.commit();
    form.undo();
    assert_eq!(form.content(0), "xyz");
    assert!(!form.manager.can_undo(), "the steps no longer fit the text");
}

#[test]
fn text_an_app_command_put_back_is_there_before_the_next_frame() {
    let mut form = Form::new("");
    form.typed("abc");
    let text = form.text.clone();
    batch_state_updates(|| text.set(String::new()));
    form.commit();
    let (cleared, restored) = (text.clone(), text);
    form.manager.register(
        "Clear",
        move || restored.set("abc".into()),
        move || cleared.set(String::new()),
    );
    form.undo();
    form.undo();
    assert_eq!(form.text.get_committed(), "");
    form.redo();
    assert_eq!(form.text.get_committed(), "abc");
}

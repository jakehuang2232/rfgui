//! Logical lines of committed editor text. AccessKit positions index
//! characters within a run, whereas RFGUI uses whole-document indices.
use accesskit::{Action, Node, NodeId, Role, TextPosition, TextSelection};
use rfgui::view::SemanticEditor;

pub(super) struct Run {
    id: NodeId,
    start: usize,
    len: usize,
}

pub(super) fn encode(value: &str, next: &mut u64, nodes: &mut Vec<(NodeId, Node)>) -> Vec<Run> {
    let mut start = 0;
    let mut runs = Vec::new();
    let last_empty = (value.is_empty() || value.ends_with('\n')).then_some("");
    for line in value.split_inclusive('\n').chain(last_empty) {
        *next += 1;
        let id = NodeId(*next);
        let mut node = Node::new(Role::TextRun);
        node.set_value(line);
        let mut lengths: Vec<_> = line.chars().map(|c| c.len_utf8() as u8).collect();
        // TextArea normalizes input to LF. Preserve the byte offsets of a
        // CRLF supplied directly as initial content too.
        let scalar_count = lengths.len();
        if line.ends_with("\r\n") {
            lengths.pop();
            *lengths.last_mut().unwrap() = 2;
        }
        let len = lengths.len();
        node.set_character_lengths(lengths);
        runs.push(Run { id, start, len });
        nodes.push((id, node));
        start += scalar_count;
    }
    runs
}

fn position(runs: &[Run], index: usize) -> TextPosition {
    let run = &runs[runs
        .partition_point(|run| run.start <= index)
        .saturating_sub(1)];
    TextPosition {
        node: run.id,
        character_index: (index - run.start).min(run.len),
    }
}

pub(super) fn offset(runs: &[Run], position: TextPosition) -> Option<usize> {
    let index = runs.iter().position(|r| r.id == position.node)?;
    let run = &runs[index];
    if position.character_index == run.len
        && let Some(next) = runs.get(index + 1)
    {
        return Some(next.start);
    }
    (position.character_index <= run.len).then(|| run.start + position.character_index)
}

pub(super) fn attach(node: &mut Node, runs: &[Run], editor: &SemanticEditor) {
    for run in runs {
        node.push_child(run.id);
    }
    node.set_text_selection(TextSelection {
        anchor: position(runs, editor.anchor),
        focus: position(runs, editor.focus),
    });
    if node.supports_action(Action::Focus) {
        node.add_action(Action::SetTextSelection);
    }
}

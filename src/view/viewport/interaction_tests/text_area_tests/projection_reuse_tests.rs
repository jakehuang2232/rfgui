//! What an edit leaves alone of the ranges that `on_render` styles.

use super::*;
use crate::style::Color;

/// Boxes what goes from each `#` to the next space or line break.
fn tags(content: &str, clickable: bool) -> Viewport {
    let content = content.to_string();
    let on_render = move |render: &mut TextAreaRenderString| {
        let chars: Vec<_> = render.content().chars().collect();
        for start in (0..chars.len()).filter(|&at| chars[at] == '#') {
            let tag = chars[start..].iter().take_while(|ch| !ch.is_whitespace());
            let range = start..start + tag.count();
            let range = render
                .range(range)
                .style(crate::style! { background: Color::hex("#ff0000") });
            if clickable {
                range.on_click(|_: &mut crate::ui::ClickEvent| {});
            }
        }
    };
    let mut view = mount(rsx! { <TextArea content={content} on_render={on_render} /> });
    view.run_layout_pass();
    view
}

/// The node of each range, its chars and what tells whether it was touched.
fn ranges(view: &Viewport) -> Vec<(NodeId, std::ops::Range<usize>, Option<u64>)> {
    let arena = view.node_arena();
    editor(view, |area| {
        std::iter::zip(&area.children, &area.child_char_ranges)
            .map(|(&key, chars)| (key, chars.clone(), arena.subtree_mutation_revision(key)))
            .collect()
    })
}

#[test]
fn an_edit_touches_only_the_range_it_is_in() {
    let mut view = tags("#a x\n#b y\n#c z", false);
    let before = ranges(&view);
    select(&mut view, 7, 7);
    enter(&mut view, "k");
    view.run_layout_pass();
    let after = ranges(&view);
    assert_eq!(after[0], before[0]);
    assert_eq!((after[1].0, after[1].1.clone()), (before[1].0, 5..8));
    assert_ne!(after[1].2, before[1].2);
    assert_eq!(after[2], (before[2].0, 11..13, before[2].2));
}

#[test]
fn a_new_range_leaves_those_behind_it_the_ones_they_are() {
    for clickable in [false, true] {
        let mut view = tags("#a x\n#b y", clickable);
        let before = ranges(&view);
        select(&mut view, 0, 0);
        enter(&mut view, "#n ");
        view.run_layout_pass();
        let after = ranges(&view);
        assert_eq!(after.len(), 3);
        assert_eq!([after[1].0, after[2].0], [before[0].0, before[1].0]);
        assert_eq!([after[1].1.clone(), after[2].1.clone()], [3..5, 8..10]);
    }
}

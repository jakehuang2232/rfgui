use super::*;
use crate::view::ElementDescriptor;

/// A column of colored rows, recorded with a cache.
struct Column {
    arena: NodeArena,
    root: NodeKey,
    properties: PropertyTrees,
    generations: PaintGenerationTracker,
    recording: RecordingCache,
}

fn column_style() -> Style {
    let mut style = Style::new();
    style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().into()),
    );
    style.insert(PropertyId::Width, ParsedValue::Length(Length::px(200.0)));
    style.insert(PropertyId::Height, ParsedValue::Length(Length::px(220.0)));
    style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(240, 240, 240)),
    );
    style.insert(
        PropertyId::Position,
        ParsedValue::position(
            Position::absolute()
                .left(Length::px(4.0))
                .top(Length::px(6.0)),
        ),
    );
    style
}

fn row(id: u64, shade: u8) -> ElementDescriptor {
    let mut style = Style::new();
    style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().into()),
    );
    style.insert(PropertyId::Width, ParsedValue::Length(Length::px(150.0)));
    style.insert(PropertyId::Height, ParsedValue::Length(Length::px(10.25)));
    style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(shade, 40, 255 - shade)),
    );
    let mut element = Element::new_with_id(id, 0.0, 0.0, 0.0, 0.0);
    element.apply_style(style);
    ElementDescriptor::leaf(Box::new(element))
}

impl Column {
    fn new(rows: u64) -> Self {
        let mut arena = new_test_arena();
        let mut root = Element::new_with_id(0xfeed_a000, 0.0, 0.0, 0.0, 0.0);
        root.apply_style(column_style());
        let root = commit_element(&mut arena, Box::new(root));
        for index in 0..rows {
            crate::view::renderer_adapter::arena_insert_child(
                &mut arena,
                root,
                index as usize,
                row(0xfeed_a100 + index, (index * 20) as u8),
            );
        }
        Self {
            arena,
            root,
            properties: PropertyTrees::default(),
            generations: PaintGenerationTracker::default(),
            recording: RecordingCache::default(),
        }
    }

    fn reorder(&mut self, order: impl FnOnce(&mut Vec<NodeKey>)) {
        let mut children = self.arena.children_of(self.root);
        order(&mut children);
        self.arena.set_children(self.root, children.clone());
        self.arena
            .mutate_element_with_invalidation(self.root, |element, cx| {
                let element = element.as_any_mut().downcast_mut::<Element>().unwrap();
                let _previous = element.replace_children(cx.arena(), children);
                cx.invalidate(DirtyFlags::ALL);
            });
    }

    /// Records one frame, the same with the cache as without, and returns how
    /// many nodes were recorded anew.
    fn frame(&mut self, label: &str) -> usize {
        let (measure, place) = constraints();
        measure_and_place(&mut self.arena, self.root, measure, place);
        crate::view::viewport::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty(
            &mut self.arena,
            self.root,
            DirtyFlags::ALL,
        );
        let roots = [self.root];
        self.properties.sync(&self.arena, &roots);
        self.generations.sync(&self.arena, &roots, &self.properties);
        take_full_artifact_record_count();
        let cached = record_surface_dag_frame_artifact_cached(
            &self.arena,
            &roots,
            &self.properties,
            &self.generations,
            &mut self.recording,
        );
        let recorded = take_full_artifact_record_count();
        let fresh = record_surface_dag_frame_artifact(
            &self.arena,
            &roots,
            &self.properties,
            &self.generations,
        );
        assert_eq!(format!("{cached:?}"), format!("{fresh:?}"), "{label}");
        recorded
    }
}

#[test]
fn a_changed_list_of_children_records_only_what_changed() {
    let mut column = Column::new(8);
    assert_eq!(column.frame("cold"), 9);
    assert_eq!(column.frame("unchanged"), 0);

    crate::view::test_support::get_element_mut::<Element>(
        &column.arena,
        column.arena.children_of(column.root)[3],
    )
    .set_background_color(Color::rgb(10, 200, 10));
    assert_eq!(column.frame("one row changed"), 1);

    // The column itself is recorded again whenever its children change.
    crate::view::renderer_adapter::arena_insert_child(
        &mut column.arena,
        column.root,
        2,
        row(0xfeed_a1ff, 7),
    );
    assert_eq!(column.frame("inserted"), 2);

    crate::view::renderer_adapter::arena_remove_child(&mut column.arena, column.root, 5);
    assert_eq!(column.frame("removed"), 1);

    column.reorder(|children| children.swap(1, 6));
    assert_eq!(column.frame("reordered"), 1);
    column.reorder(|children| children.reverse());
    assert_eq!(column.frame("reversed"), 1);
}

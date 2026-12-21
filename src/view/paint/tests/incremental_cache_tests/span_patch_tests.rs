use super::*;
use crate::view::ElementDescriptor;

/// A positioned column of colored rows, all in one scene-root span, recorded
/// through the recording cache and planned with and without the planning
/// cache.
struct Column {
    arena: NodeArena,
    root: NodeKey,
    properties: PropertyTrees,
    generations: PaintGenerationTracker,
    recording: RecordingCache,
    planning: PlanningCache,
}

fn column_style(left: f32, top: f32) -> Style {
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
                .left(Length::px(left))
                .top(Length::px(top)),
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
        root.apply_style(column_style(4.0, 6.0));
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
            planning: PlanningCache::default(),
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

    fn move_to(&mut self, left: f32, top: f32) {
        let style = column_style(left, top);
        let change = self
            .arena
            .with_element_taken_ref_classified(self.root, |element, _| {
                let change = element
                    .as_any_mut()
                    .downcast_mut::<Element>()
                    .unwrap()
                    .apply_placement_style(&style);
                (change, None)
            })
            .unwrap();
        assert_eq!(change, crate::view::node_arena::NodeChange::Move);
        self.arena.mark_moved_dirty(self.root, DirtyFlags::RUNTIME);
    }

    /// Plans one frame with the cache and from scratch, requires them equal
    /// and returns how many chunks the cached plan prepared one by one.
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
        let recorded = record_surface_dag_frame_artifact_cached(
            &self.arena,
            &roots,
            &self.properties,
            &self.generations,
            &mut self.recording,
        );
        let context = ArtifactSurfaceRasterContext::new(
            1.,
            wgpu::TextureFormat::Rgba8Unorm,
            [0., 0.],
            None,
            [4096, 4096],
            8192,
            128 * 1024 * 1024,
        )
        .unwrap();
        let cached = prepare_artifact_surface_raster_plan_cached(
            recorded.clone(),
            context,
            &mut self.planning,
        )
        .unwrap();
        let fresh = prepare_artifact_surface_raster_plan(recorded, context).unwrap();
        assert_eq!(format!("{cached:?}"), format!("{fresh:?}"), "{label}");
        assert_eq!(
            seal_prepared_artifact_surface_frame(cached)
                .unwrap()
                .residents(),
            seal_prepared_artifact_surface_frame(fresh)
                .unwrap()
                .residents(),
            "{label}"
        );
        self.planning.content_hits + self.planning.content_misses
    }
}

/// A span whose chunks are the previous frame's but for a few prepares only
/// those few, after a change, an insert, a removal and a reorder, and still
/// equals a span prepared from scratch.
#[test]
fn patched_span_prepares_only_chunks_it_did_not_hold() {
    let mut column = Column::new(8);
    assert_eq!(column.frame("cold"), 9);
    // The cold recording is not yet in recorder blocks; its chunks are kept
    // in place.
    assert_eq!(column.frame("recorded in blocks"), 0);
    assert_eq!(column.frame("unchanged"), 0);
    assert_eq!(column.planning.raster_span_hits(), 1);

    crate::view::test_support::get_element_mut::<Element>(
        &column.arena,
        column.arena.children_of(column.root)[3],
    )
    .set_background_color(Color::rgb(10, 200, 10));
    assert_eq!(column.frame("one chunk changed"), 1);

    // Changing its children re-records the column's own fill under a new
    // revision, which then comes from the chunk content cache.
    crate::view::renderer_adapter::arena_insert_child(
        &mut column.arena,
        column.root,
        2,
        row(0xfeed_a1ff, 7),
    );
    assert_eq!(column.frame("inserted"), 2);
    assert_eq!(column.planning.content_misses, 1);

    crate::view::renderer_adapter::arena_remove_child(&mut column.arena, column.root, 5);
    assert_eq!(column.frame("removed"), 1);
    assert_eq!(column.planning.content_misses, 0);

    column.reorder(|children| children.swap(1, 6));
    assert_eq!(column.frame("reordered"), 1);
    column.reorder(|children| children.reverse());
    assert_eq!(column.frame("reversed"), 1);
    assert_eq!(column.planning.content_misses, 0);
}

/// A frame where only placement changed refills where each chunk lands and
/// prepares none of them again, and equals a span prepared from scratch.
#[test]
fn moved_span_refills_placement_without_preparing_chunks() {
    let mut column = Column::new(6);
    assert_eq!(column.frame("cold"), 7);
    for (frame, (left, top)) in [(9.5, 3.25), (12.0, 3.25), (-2.0, 40.125)]
        .into_iter()
        .enumerate()
    {
        column.move_to(left, top);
        assert_eq!(column.frame(&format!("move {frame}")), 0);
        assert_eq!(column.planning.raster_span_hits(), 0, "move {frame}");
    }
}

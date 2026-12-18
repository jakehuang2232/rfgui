//! Grid layout through the normal app build, reconciliation and layout paths.
use rfgui::{
    app::{App, AppContext},
    platform::HeadlessBackend,
    style::{CrossSize, Layout, Length, ScrollDirection},
    ui::{RsxNode, profile_ui_work, rsx},
    view::layout::{ChildSpace, CustomLayout, LayoutChildren, LayoutPolicy, LayoutSpace, Size},
    view::{Element, ElementStylePropSchema, Text, Viewport},
};
use rfgui_components::{Grid, GridCell, GridColumn, GridRowAlign};

struct Scene(Box<dyn Fn() -> RsxNode>);

impl App for Scene {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        (self.0)()
    }
}

fn mount(view: &mut Viewport, scene: impl Fn() -> RsxNode + 'static) {
    view.set_app(Box::new(Scene(Box::new(scene))));
    view.render_frame(HeadlessBackend::default().services());
    view.layout_for_test();
}

fn viewport() -> Viewport {
    let mut view = Viewport::new();
    view.set_size(640, 480);
    view
}

/// `(x, y, width, height)` of each child of the root's `path` descendant.
fn cells(view: &Viewport, path: &[usize]) -> Vec<(f32, f32, f32, f32)> {
    let arena = view.node_arena();
    let mut key = arena.roots()[0];
    for &index in path {
        key = arena.children_of(key)[index];
    }
    arena
        .children_of(key)
        .iter()
        .map(|&child| {
            let b = arena.get(child).unwrap().element.box_model_snapshot();
            (b.x, b.y, b.width, b.height)
        })
        .collect()
}

fn sized(width: f32) -> Option<ElementStylePropSchema> {
    Some(ElementStylePropSchema {
        width: Some(Length::px(width)),
        ..Default::default()
    })
}

fn text_table(width: f32, second: &'static str) -> RsxNode {
    rsx! {
        <Grid columns={vec![GridColumn::fit(), GridColumn::fit()]} column_gap={10.0}
              style={sized(width)}>
            <Text>"Name"</Text>
            <Text>{second}</Text>
            <Text>"Second"</Text>
            <Text>"x"</Text>
        </Grid>
    }
}

#[test]
fn grid_columns_line_up_across_rows_and_narrowing_wraps_and_stretches_the_row() {
    const LONG: &str = "a long description that wraps once the table gets narrow";
    let mut view = viewport();
    mount(&mut view, || text_table(600.0, LONG));
    let wide = cells(&view, &[]);
    for (top, bottom) in [(0, 2), (1, 3)] {
        assert_eq!(wide[top].0, wide[bottom].0);
        assert_eq!(wide[top].2, wide[bottom].2);
    }
    assert_eq!(wide[1].0, wide[0].0 + wide[0].2 + 10.0);

    mount(&mut view, || text_table(120.0, LONG));
    let narrow = cells(&view, &[]);
    assert!(narrow[1].2 < wide[1].2);
    assert!(narrow[1].0 + narrow[1].2 <= narrow[0].0 + 120.0 + 0.01);
    assert!(narrow[1].3 > wide[1].3, "the long text wraps");
    assert_eq!(narrow[0].3, narrow[1].3, "the row's other cell stretches");
    assert_eq!(narrow[2].1, narrow[1].1 + narrow[1].3);
}

#[test]
fn grid_changing_one_cell_resizes_its_whole_column() {
    let mut view = viewport();
    mount(&mut view, || text_table(600.0, "b"));
    let before = cells(&view, &[]);
    mount(&mut view, || text_table(600.0, "a much longer second cell"));
    let after = cells(&view, &[]);
    assert!(after[1].2 > before[1].2);
    assert_eq!(after[3].2, after[1].2);
}

fn bar() -> RsxNode {
    rsx! { <Element style={{ height: Length::px(10.0) }} /> }
}

#[test]
fn grid_spanning_cells_cover_their_columns_and_stop_at_the_row_end() {
    let mut view = viewport();
    mount(&mut view, || {
        rsx! {
            <Grid columns={vec![GridColumn::px(40.0), GridColumn::px(60.0), GridColumn::px(30.0)]}
                  column_gap={5.0} row_gap={2.0}>
                {bar()}{bar()}{bar()}
                <GridCell column_span={2}>{bar()}</GridCell>
                {bar()}
                {bar()}
                <GridCell column_span={5}>{bar()}</GridCell>
            </Grid>
        }
    });
    let c = cells(&view, &[]);
    let (x0, y0) = (c[0].0, c[0].1);
    let relative: Vec<_> = c.iter().map(|r| (r.0 - x0, r.1 - y0, r.2, r.3)).collect();
    assert_eq!(relative[3], (0.0, 12.0, 105.0, 10.0));
    assert_eq!(relative[4], (110.0, 12.0, 30.0, 10.0));
    assert_eq!(relative[5], (0.0, 24.0, 40.0, 10.0));
    assert_eq!(relative[6], (45.0, 24.0, 95.0, 10.0));
}

#[test]
fn grid_flex_columns_follow_the_width_a_flex_parent_settles() {
    // Scrolling sideways, the grid measures without a width bound, so its
    // flexible column is content-sized; the parent then stretches it to its
    // widest sibling and the columns must follow the final width.
    let mut view = viewport();
    mount(&mut view, || {
        rsx! {
            <Element style={{
                width: Length::px(400.0),
                layout: Layout::flex().column().cross_size(CrossSize::Stretch),
                scroll_direction: ScrollDirection::Horizontal,
            }}>
                <Element style={{ width: Length::px(300.0), height: Length::px(10.0) }} />
                <Grid columns={vec![GridColumn::px(50.0), GridColumn::flex(1.0)]}>
                    {bar()}{bar()}
                </Grid>
            </Element>
        }
    });
    let grid = cells(&view, &[])[1];
    assert_eq!(grid.2, 300.0);
    let c = cells(&view, &[1]);
    assert_eq!((c[0].0 - grid.0, c[0].2), (0.0, 50.0));
    assert_eq!((c[1].0 - grid.0, c[1].2), (50.0, 250.0));
}

#[test]
fn grid_narrow_content_columns_keep_their_longest_word() {
    let mut view = viewport();
    mount(&mut view, || text_table(600.0, "extraordinarily"));
    let word = cells(&view, &[])[1].2;
    // Too narrow for the long text; an even share of the 160 left after the
    // gap would cut its first word.
    mount(&mut view, || {
        text_table(170.0, "extraordinarily long text that wraps")
    });
    let narrow = cells(&view, &[]);
    assert!(narrow[1].2 >= word - 0.01, "{narrow:?} < {word}");
    assert!(narrow[1].0 + narrow[1].2 <= narrow[0].0 + 170.0 + 0.01);
    assert!(narrow[1].3 > narrow[3].3, "the long text wraps");
}

/// Stacks its children; reports neither content widths nor a baseline.
#[derive(PartialEq)]
struct Opaque;

impl LayoutPolicy for Opaque {
    type Cache = ();

    fn measure(&self, children: &mut LayoutChildren<'_>, space: LayoutSpace, _: &mut ()) -> Size {
        children.iter().fold(Size::ZERO, |size, child| {
            let child = child.measure(ChildSpace::new(space.width(), f32::INFINITY));
            Size::new(size.width.max(child.width), size.height + child.height)
        })
    }

    fn place(&self, children: &mut LayoutChildren<'_>, _: Size, _: &mut ()) {
        for child in children.iter() {
            child.place_at(0.0, 0.0);
        }
    }
}

const LONG: &str = "extraordinarily long text that wraps once the table gets narrow";

fn table_holding(width: f32, cell: RsxNode) -> RsxNode {
    rsx! {
        <Grid columns={vec![GridColumn::fit(), GridColumn::fit()]} column_gap={10.0}
              style={sized(width)}>
            <Text>"Name"</Text>
            {cell}
        </Grid>
    }
}

#[test]
fn grid_columns_of_cells_that_cannot_report_widths_grow_back() {
    // The cell's last width is not its natural width: its column must not
    // keep the narrow width it was last measured at.
    let opaque = |width: f32| {
        table_holding(
            width,
            rsx! { <Element custom_layout={CustomLayout::new(Opaque)}><Text>{LONG}</Text></Element> },
        )
    };
    let mut view = viewport();
    mount(&mut view, move || opaque(600.0));
    let wide = cells(&view, &[])[1].2;
    mount(&mut view, move || opaque(150.0));
    assert!(cells(&view, &[])[1].2 < wide);
    mount(&mut view, move || opaque(600.0));
    assert_eq!(cells(&view, &[])[1].2, wide);
}

#[test]
fn grid_nested_in_a_cell_reports_its_columns_to_the_outer_grid() {
    let nested = |width: f32| {
        table_holding(
            width,
            rsx! { <Grid columns={vec![GridColumn::fit()]}><Text>{LONG}</Text></Grid> },
        )
    };
    let mut view = viewport();
    mount(&mut view, || text_table(600.0, "extraordinarily"));
    let word = cells(&view, &[])[1].2;
    // An even share of the 160 left after the gap would cut the first word
    // of the nested grid's column.
    mount(&mut view, move || nested(170.0));
    let narrow = cells(&view, &[])[1].2;
    assert!(narrow >= word - 0.01 && narrow < 160.0, "{narrow} {word}");
}

fn row_table(edited: &'static str) -> RsxNode {
    let cells = (0..10).flat_map(|row| {
        let value = if row == 0 {
            edited.to_owned()
        } else {
            format!("value {row}")
        };
        [
            rsx! { <GridCell><Text>{format!("Row {row}")}</Text></GridCell> },
            rsx! { <GridCell><Text>{value}</Text></GridCell> },
        ]
    });
    rsx! {
        <Grid columns={vec![GridColumn::fit(), GridColumn::fit()]} style={sized(600.0)}>
            {cells.collect::<Vec<_>>()}
        </Grid>
    }
}

#[test]
fn grid_editing_one_cell_reuses_the_other_cells_measurements() {
    let mut view = viewport();
    mount(&mut view, || row_table("first"));
    let before = cells(&view, &[]);
    let (_, work) = profile_ui_work(|| mount(&mut view, || row_table("other")));
    let after = cells(&view, &[]);
    assert_eq!(after[1..], before[1..], "the columns keep their widths");
    // Every other cell is asked once and reuses its measurement.
    assert!(work.measure_reuses >= 19, "{work:?}");
    assert!(work.measure_calls <= 4, "{work:?}");
}

#[test]
fn grid_baseline_rows_line_up_first_lines_of_text() {
    let mut view = viewport();
    mount(&mut view, || {
        rsx! {
            <Grid columns={vec![GridColumn::fit(), GridColumn::fit(), GridColumn::fit()]}
                  row_align={GridRowAlign::Baseline}>
                <Text style={{ font_size: 32.0 }}>"Big"</Text>
                <Text style={{ font_size: 12.0 }}>"small"</Text>
                <Element style={{ width: Length::px(10.0), height: Length::px(4.0) }} />
            </Grid>
        }
    });
    let arena = view.node_arena();
    let keys = arena.children_of(arena.roots()[0]);
    let baseline = |index: usize| {
        let node = arena.get(keys[index]).unwrap();
        let b = node.element.box_model_snapshot();
        (b.y, b.height, node.element.first_baseline(arena).unwrap())
    };
    let ((big_y, big_h, big), (small_y, small_h, small)) = (baseline(0), baseline(1));
    assert!(big > small);
    assert!((big_y + big - (small_y + small)).abs() < 0.01);
    let block = cells(&view, &[])[2];
    assert_eq!(block.1, big_y, "a cell without text sits at the top");
    assert_eq!(block.3, 4.0, "and keeps its height");
    let grid = cells(&view, &[]);
    let row = (big_y + big_h).max(small_y + small_h) - big_y;
    assert!((row - (big + (small_h - small).max(big_h - big))).abs() < 0.01);
    assert!(grid.iter().all(|cell| cell.1 >= big_y));
}

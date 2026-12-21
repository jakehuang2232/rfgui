# Custom layouts

This guide shows component authors how to lay out children with their own algorithm, such as a grid, a masonry wall or a dock, without writing an `ElementTrait` host. The algorithm is a `LayoutPolicy` attached to an ordinary `Element`, which keeps doing everything else: padding, border, background, scrolling, clipping, hit testing and painting.

## The pieces

Everything lives in `rfgui::view::layout`:

- `LayoutPolicy` is the algorithm: `measure` sizes the content, `place` positions the children. Its `Cache` carries results from one to the other.
- `CustomLayout` wraps a policy value for the `custom_layout` prop of `Element`.
- `LayoutData` wraps a value for the `layout_data` prop of a child, such as a column span. The policy reads it through `LayoutChild::data`.
- `LayoutChildren` and `LayoutChild` are the policy's only view of the children: measure, read the size, place, read `layout_data`, ask whether a size is automatic, and ask about the content (its narrowest and natural widths and its first baseline).
- `LayoutSpace` is the room the container offers during `measure`; `ChildSpace` is the room the policy offers one child.

The policy cannot reach the node arena or the children's styles. Use `layout_data` for per-child input and the policy's own fields for everything else.

## A minimal policy: even columns

The example lays its children out in equal columns, left to right, wrapping after the last column. A child marked with `WholeRow` starts its own row and spans every column.

```rust
use rfgui::ui::{Rect, RsxNode, component, rsx};
use rfgui::view::Element;
use rfgui::view::layout::{
    ChildSpace, CustomLayout, LayoutChildren, LayoutData, LayoutPolicy, LayoutSpace, Size,
};

/// Equal columns with `gap` between columns and rows.
#[derive(PartialEq)]
struct EvenColumns {
    columns: usize,
    gap: f32,
}

/// `layout_data` marker: the child takes a row of its own.
#[derive(PartialEq)]
struct WholeRow;

#[derive(Default)]
struct EvenColumnsCache {
    /// The column width the cells were measured at.
    column: f32,
    row_heights: Vec<f32>,
    /// Per child: row, first column and width.
    cells: Vec<(usize, usize, f32)>,
}

impl EvenColumns {
    fn columns(&self) -> usize {
        self.columns.max(1)
    }

    fn gaps(&self) -> f32 {
        self.gap * (self.columns() - 1) as f32
    }

    /// Assigns rows and columns and measures every child at its width.
    fn lay_out(
        &self,
        children: &LayoutChildren<'_>,
        column: f32,
        max_height: f32,
        cache: &mut EvenColumnsCache,
    ) {
        let columns = self.columns();
        cache.column = column;
        cache.row_heights.clear();
        cache.cells.clear();
        let (mut row, mut next) = (0, 0);
        for child in children.iter() {
            let whole = child.data::<WholeRow>().is_some();
            if whole && next > 0 {
                row += 1;
                next = 0;
            }
            let span = if whole { columns } else { 1 };
            let width = column * span as f32 + self.gap * (span - 1) as f32;
            let height = child.measure(ChildSpace::new(width, max_height)).height;
            if cache.row_heights.len() <= row {
                cache.row_heights.push(0.0);
            }
            cache.row_heights[row] = cache.row_heights[row].max(height);
            cache.cells.push((row, next, width));
            next += span;
            if next == columns {
                row += 1;
                next = 0;
            }
        }
    }
}

impl LayoutPolicy for EvenColumns {
    type Cache = EvenColumnsCache;

    fn measure(
        &self,
        children: &mut LayoutChildren<'_>,
        space: LayoutSpace,
        cache: &mut EvenColumnsCache,
    ) -> Size {
        let columns = self.columns() as f32;
        let column = if space.width().is_finite() {
            ((space.width() - self.gaps()) / columns).max(0.0)
        } else {
            // No width bound: columns as wide as the widest child.
            children
                .iter()
                .map(|child| child.measure(space.child_space()).width)
                .fold(0.0, f32::max)
        };
        self.lay_out(children, column, space.height(), cache);
        let rows = cache.row_heights.len();
        Size::new(
            column * columns + self.gaps(),
            cache.row_heights.iter().sum::<f32>() + self.gap * rows.saturating_sub(1) as f32,
        )
    }

    fn place(&self, children: &mut LayoutChildren<'_>, bounds: Size, cache: &mut EvenColumnsCache) {
        // A parent can stretch or shrink the container without measuring it
        // again; measure the children at the final width before placing.
        let column = ((bounds.width - self.gaps()) / self.columns() as f32).max(0.0);
        if (column - cache.column).abs() > 0.01 {
            self.lay_out(children, column, f32::INFINITY, cache);
        }
        let mut row_y = Vec::with_capacity(cache.row_heights.len());
        let mut y = 0.0;
        for height in &cache.row_heights {
            row_y.push(y);
            y += height + self.gap;
        }
        for (child, &(row, first, width)) in children.iter().zip(&cache.cells) {
            let x = first as f32 * (cache.column + self.gap);
            let size = child.size();
            let width = if child.width_is_auto() { width } else { size.width };
            let height = if child.height_is_auto() {
                cache.row_heights[row]
            } else {
                size.height
            };
            child.place(Rect::new(x, row_y[row], width, height));
        }
    }
}

/// Children in `columns` equal columns.
#[component]
pub fn EvenGrid(columns: usize, gap: Option<f32>, children: Vec<RsxNode>) -> RsxNode {
    let layout = CustomLayout::new(EvenColumns {
        columns,
        gap: gap.unwrap_or(0.0),
    });
    rsx! {
        <Element custom_layout={layout}>
            {children}
        </Element>
    }
}

/// A child of `EvenGrid` that takes a row of its own.
#[component]
pub fn WholeRowCell(children: Vec<RsxNode>) -> RsxNode {
    rsx! {
        <Element layout_data={LayoutData::new(WholeRow)}>
            {children}
        </Element>
    }
}
```

The rest of this guide walks through what each part does and why.

### `measure`

`measure` receives the content box the container offers, without padding and border, and returns the size of the content. The result becomes the container's size only on an axis whose `width` or `height` is automatic; explicit sizes and `min_*`/`max_*` follow the usual element rules.

Measure a child with `LayoutChild::measure(ChildSpace)`. A child can be measured more than once, for example first at its natural width and then at a column width so its text wraps; the latest measurement counts, and the engine reuses the previous result when nothing changed. A child the policy does not measure is measured afterwards against the whole space.

### Unbounded axes

`LayoutSpace::width()` and `height()` are `f32::INFINITY` on an axis with no bound, such as a scrolling one. Dividing infinity among columns gives infinite columns, so branch on `is_finite()` as `measure` does above: without a width bound, size the columns from the content. Passing infinity on in a `ChildSpace` is fine; the child sees an unbounded axis. `width_is_definite()` tells a size to fill (an explicit width that does not scroll) from an upper bound (an automatic width).

### `place` and the final bounds

`place` positions every child in content-box coordinates. The engine adds padding, border, scrolling and the container's own position.

`bounds` is the final size of the content box, which can differ from what `measure` saw: a flex parent can stretch, grow or shrink the container without measuring it again. Keep what `measure` was based on in the cache (here the column width) and compare it with `bounds`. When they differ, measure the affected children again inside `place` before placing them, as `lay_out` does above. The container's size is settled by then: a child that grows does not grow the container, so a taller row can overflow it.

Measure a child before placing it, not after: measuring resets the size a placement assigned.

### Stretching: check `width_is_auto()` first

`LayoutChild::place(Rect)` gives the child the rect's size, and that size replaces the child's own `width`, `height`, `min_*` and `max_*` for the placement. Stretch only children whose size is automatic, so a child with an explicit `width` keeps it:

```rust
let width = if child.width_is_auto() { width } else { size.width };
```

Text and elements without an explicit size are automatic; images are not. `LayoutChild::place_at(x, y)` places a child at its measured size.

### `Cache`

`Cache` carries intermediate results from `measure` to `place`, such as column widths, row heights and cell positions. It lives on the container across frames, so vectors can keep their allocations. `measure` must overwrite everything `place` reads: `place` sees the cache written by the most recent `measure` of the same container. Fields `place` rewrites when it measures again, like `column` above, must stay consistent with the measurements.

### `layout_data`

A child carries per-child input in its `layout_data` prop. Wrap any `PartialEq + 'static` value in `LayoutData::new` and read it with `LayoutChild::data::<T>()`, which returns `None` when the child has no data or data of another type. Keeping the data type private, as `WholeRow` is here, and exposing a wrapper component keeps other policies from misreading it.

Only `Element` accepts `layout_data`; wrap a `Text` or an `Image` in an `Element` to give it data.

## Content queries

`measure` tells you how big a child is at one width. Three queries tell you about its content without measuring it again:

- `min_content_width()`: the narrowest width before the content overflows, such as the longest word.
- `max_content_width()`: the width when nothing wraps.
- `first_baseline()`: the distance from the top of the child to the baseline of its first line of text.

All three include the child's padding and border, like `size()`, and follow its latest measurement but not the width it was measured at: a child measured into a narrow column still reports its natural width. Use them when a decision depends on the content rather than on one measurement, for example to size table columns, to keep a column from cutting a word, or to line text up across cells. During `measure`, a child not measured yet is measured against the whole space first. Asking never measures again or changes the child.

**`None` means the child cannot tell.** Both content widths are `None` together: a container whose own layout policy does not report them, a custom host, or any container holding such a child. When you need the natural width of such a child, measure it against a wide enough space and read `size()`; this costs a second measurement each time. `first_baseline()` is `None` for a child without text as well, so align such a child some other way, for example at the top.

**Answering for your own policy.** When your container sits inside another custom layout, such as a cell of a `Grid`, implement `LayoutPolicy::content_widths` and `LayoutPolicy::first_baseline` so the parent can ask. Both receive only the cache, so record what they need while measuring: the children's own content widths, not their measured sizes, and where the first line of text ends up. Return widths for the content box; the engine adds the container's padding and border. Return `None` when one of the children you depend on reported `None`.

Aligning a row of children on their first baselines:

```rust
fn place_row(children: &LayoutChildren<'_>) {
    let ascent = children
        .iter()
        .filter_map(|child| child.first_baseline())
        .fold(0.0, f32::max);
    let mut x = 0.0;
    for child in children.iter() {
        // Children without text sit at the top of the row.
        let y = child.first_baseline().map_or(0.0, |baseline| ascent - baseline);
        child.place_at(x, y);
        x += child.size().width;
    }
}
```

## The `Grid` component

`rfgui_components::Grid` is a complete policy built on these queries:

- `GridColumn::fit()` is as wide as its widest cell when the row fits. When it does not, content-sized columns share the width the other columns leave and their text wraps, but a column never gets narrower than its longest unbreakable piece of content, such as its longest word.
- `GridColumn::flex(weight)` shares the width the other columns leave. When the row does not fit, it shrinks to its minimum.
- `GridColumn::px(width)` keeps its width.
- `.min(width)` gives a `fit` or `flex` column an explicit minimum width; it has no effect on `px` columns.
- When even the minimums do not fit, every column takes its minimum and the grid is wider than the space it was offered.

`row_align` sets where cells sit in their row; each row is as tall as its tallest cell:

- `GridRowAlign::Fill` (the default) stretches cells with an automatic height to the row.
- `Top`, `Middle` and `Bottom` keep each cell's height and put it at the top, center or bottom.
- `Baseline` keeps each cell's height and lines up the first baselines of their text; cells without text sit at the top.

Cells with an automatic width fill their columns in every mode. Unchanged cells are not measured again from one frame to the next: each one is measured at the width it had last time, which lets the engine reuse its measurement.

## Purity and equality

The engine skips `measure` or `place` when nothing they read has changed, and may call `measure` more than once before a `place`. Both methods must depend only on the policy value, the children's measurements and the space or bounds they are given. Do not count calls or read clocks, globals or interior mutability.

The engine compares a new policy value with the previous one through `PartialEq`. An equal value keeps the current layout, so compare every field that affects the result; a value that never compares equal re-measures every frame. Changed children, a changed `layout_data` value or a changed child size re-runs the layout as well.

## Misuse

Misuse never panics at runtime. In debug builds the first four kinds below are logged once each:

- A child left unplaced goes to the content origin at its measured size.
- A child placed twice keeps the second placement.
- Placing a child during `measure` is ignored.
- A size returned from `measure` that is NaN or negative counts as zero on that axis; an infinite or very large one is capped at the engine's unbounded extent (1e6), not zeroed.
- A NaN or negative extent in a `ChildSpace` or in the rect given to `place(Rect)` counts as zero. An infinite `ChildSpace` extent means unbounded; an infinite size in `place(Rect)` is capped at 1e6.
- A NaN or infinite coordinate counts as zero.

Not caught by the engine, but a mistake: when a child's content widths are `None`, do not use its last `size().width` as its natural width. That width follows the space the child was last measured in, so a column sized from it stays as narrow as it once was after the container grows. Measure the child against a wide enough space instead.

Absolutely positioned children bypass the policy entirely and keep their usual positioning.

## Verification checklist

- Lay the container out at several widths, including an unbounded one inside a horizontal scroller.
- Put it in a flex parent that stretches it, and check that `place` follows the final bounds.
- Give one child an explicit `width` and check that it keeps it.
- Change one child's content and check that the layout updates.
- Re-render with an equal policy value and check that the layout is reused.

## Further reading

- [`Grid` source](../lib/rfgui-components/src/layout/grid.rs): a full policy with content-sized, flexible and fixed columns, column minimums, column spans, row alignment including baselines, and re-measuring at the final width.

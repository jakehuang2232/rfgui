//! Tables laid out in columns, built on the custom layout protocol.
//!
//! ```ignore
//! rsx! {
//!     <Grid columns={vec![GridColumn::fit(), GridColumn::flex(1.0).min(120.0), GridColumn::px(80.0)]}
//!           column_gap={8.0} row_gap={4.0} row_align={GridRowAlign::Baseline}>
//!         <Text>"Name"</Text> <Text>"Description"</Text> <Text>"Size"</Text>
//!         <GridCell column_span={3}><Text>"A note across the whole row"</Text></GridCell>
//!     </Grid>
//! }
//! ```
use rfgui::ui::{Rect, RsxNode, component, rsx};
use rfgui::view::layout::{
    ChildSpace, ContentWidths, CustomLayout, LayoutChildren, LayoutData, LayoutPolicy, LayoutSpace,
    Size,
};
use rfgui::view::{Element, ElementStylePropSchema};

/// How wide one grid column is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridColumn {
    track: Track,
    /// The explicit lower bound from [`GridColumn::min`].
    min: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Track {
    Fit,
    Flex(f32),
    Px(f32),
}

impl GridColumn {
    /// As wide as the widest cell in the column when the row fits. When it
    /// does not, content-sized columns share the width the other columns
    /// leave and their cells wrap to it, but never below the column's
    /// longest unbreakable piece of content, such as its longest word.
    pub fn fit() -> Self {
        Self::new(Track::Fit)
    }

    /// A share of the width the other columns leave, in proportion to
    /// `weight`. When the grid's width has no bound, it is content-sized
    /// like [`Self::fit`]; when the row does not fit, it shrinks to its
    /// [`Self::min`] (0 by default).
    pub fn flex(weight: f32) -> Self {
        Self::new(Track::Flex(finite_non_negative(weight)))
    }

    /// Exactly `width` logical pixels; never shrinks.
    pub fn px(width: f32) -> Self {
        Self::new(Track::Px(finite_non_negative(width)))
    }

    /// The column never gets narrower than `width` logical pixels. Applies
    /// to [`Self::fit`] and [`Self::flex`] columns; a [`Self::px`] column
    /// keeps its width. A negative or non-finite `width` counts as 0.
    pub fn min(self, width: f32) -> Self {
        Self {
            min: finite_non_negative(width),
            ..self
        }
    }

    const fn new(track: Track) -> Self {
        Self { track, min: 0.0 }
    }

    fn is_px(&self) -> bool {
        matches!(self.track, Track::Px(_))
    }
}

/// How cells sit vertically in a row of a [`Grid`]. Each row is as tall as
/// its tallest cell (with [`GridRowAlign::Baseline`], its tallest aligned
/// cells).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridRowAlign {
    /// Cells with an automatic height stretch to the row's height; cells
    /// with an explicit height sit at its top.
    #[default]
    Fill,
    /// Cells keep their height at the top of the row.
    Top,
    /// Cells keep their height, centered in the row.
    Middle,
    /// Cells keep their height at the bottom of the row.
    Bottom,
    /// Cells keep their height and the baselines of their first lines of
    /// text line up. Cells without text sit at the top of the row.
    Baseline,
}

/// The [`LayoutPolicy`] behind [`Grid`]: children fill the columns left to
/// right and wrap to a new row after the last column. Each row is as tall as
/// its tallest cell; cells with an automatic width stretch to their columns,
/// and [`GridRowAlign`] sets where cells sit in their row.
#[derive(Clone, Debug, PartialEq)]
pub struct GridPolicy {
    columns: Vec<GridColumn>,
    column_gap: f32,
    row_gap: f32,
    row_align: GridRowAlign,
}

impl GridPolicy {
    /// A grid with these columns and the space between columns and rows.
    /// Rows align with [`GridRowAlign::Fill`].
    pub fn new(columns: Vec<GridColumn>, column_gap: f32, row_gap: f32) -> Self {
        Self {
            columns,
            column_gap: finite_non_negative(column_gap),
            row_gap: finite_non_negative(row_gap),
            row_align: GridRowAlign::Fill,
        }
    }

    /// The same grid with cells aligned in their rows by `align`.
    pub fn row_align(self, align: GridRowAlign) -> Self {
        Self {
            row_align: align,
            ..self
        }
    }

    fn gaps(&self) -> f32 {
        self.column_gap * self.columns.len().saturating_sub(1) as f32
    }

    /// Solves the column widths for `available` and measures every cell at
    /// the width it spans, with no height bound. A cell last measured at
    /// that width is not measured again.
    fn lay_out_rows(
        &self,
        children: &LayoutChildren<'_>,
        available: Option<f32>,
        cache: &mut GridCache,
    ) {
        cache.widths = solve_columns(&self.columns, &cache.content, available);
        cache.solved_for = available;
        for (index, cell) in cache.cells.iter().enumerate() {
            let Some(child) = children.get(index) else {
                continue;
            };
            let width = span_width(&cache.widths, self.column_gap, cell);
            let current = cache.cell_widths[index]
                .is_some_and(|measured| (measured - width).abs() <= EPSILON);
            if !current {
                child.measure(ChildSpace::new(width, f32::INFINITY));
                cache.cell_widths[index] = Some(width);
            }
        }
        self.size_rows(children, cache);
    }

    /// Row heights, and for [`GridRowAlign::Baseline`] where each row's
    /// baseline sits, from the cells' latest measurement.
    fn size_rows(&self, children: &LayoutChildren<'_>, cache: &mut GridCache) {
        cache.rows.clear();
        cache.rows.resize(cache.row_count, 0.0);
        cache.ascents.clear();
        cache.ascents.resize(cache.row_count, 0.0);
        let mut descents = vec![0.0_f32; cache.row_count];
        for (index, cell) in cache.cells.iter().enumerate() {
            let Some(child) = children.get(index) else {
                continue;
            };
            let height = child.size().height;
            let baseline = match self.row_align {
                GridRowAlign::Baseline => child.first_baseline(),
                _ => None,
            };
            if let Some(baseline) = baseline {
                cache.ascents[cell.row] = cache.ascents[cell.row].max(baseline);
                descents[cell.row] = descents[cell.row].max(height - baseline);
            } else {
                cache.rows[cell.row] = cache.rows[cell.row].max(height);
            }
        }
        for ((row, ascent), descent) in cache.rows.iter_mut().zip(&cache.ascents).zip(descents) {
            *row = row.max(ascent + descent);
        }
        cache.first_baseline = cache
            .cells
            .iter()
            .enumerate()
            .take_while(|(_, cell)| cell.row == 0)
            .find_map(|(index, _)| {
                let child = children.get(index)?;
                let baseline = child.first_baseline()?;
                // Cells with text keep their measured height where they sit;
                // `Fill` stretches them down from the top of the row.
                let offset = self.row_offset(
                    cache.rows[0],
                    cache.ascents[0],
                    child.size().height,
                    Some(baseline),
                );
                Some(offset + baseline)
            });
    }

    /// Where a cell of `height`, with `baseline` when it has one, sits below
    /// the top of its row.
    fn row_offset(&self, row: f32, ascent: f32, height: f32, baseline: Option<f32>) -> f32 {
        match self.row_align {
            GridRowAlign::Fill | GridRowAlign::Top => 0.0,
            GridRowAlign::Middle => (row - height) / 2.0,
            GridRowAlign::Bottom => row - height,
            GridRowAlign::Baseline => baseline.map_or(0.0, |baseline| ascent - baseline),
        }
    }
}

/// What [`GridPolicy`] carries from measuring to placing, and from one
/// measurement to the next.
#[derive(Debug, Default)]
pub struct GridCache {
    cells: Vec<GridSlot>,
    row_count: usize,
    /// Content widths per column, from its single-column cells.
    content: Vec<ColumnContent>,
    /// Whether every cell behind `content` reported its content widths, so
    /// `content` does not follow the space the grid was measured in.
    content_known: bool,
    /// The first row's baseline below the top of the grid: that of its
    /// first cell with text, where its row puts it.
    first_baseline: Option<f32>,
    widths: Vec<f32>,
    rows: Vec<f32>,
    /// Per row, the largest distance from a cell's top to its baseline;
    /// only with [`GridRowAlign::Baseline`].
    ascents: Vec<f32>,
    /// Per cell, the width it was last measured at.
    cell_widths: Vec<Option<f32>>,
    /// The width, gaps excluded, the columns were solved for; `None` when
    /// unbounded.
    solved_for: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
struct GridSlot {
    row: usize,
    column: usize,
    span: usize,
}

/// The column span a [`GridCell`] asks for.
#[derive(Clone, Copy, PartialEq)]
struct GridSpan(usize);

/// How wide the content of a column's cells is: `natural` when nothing
/// wraps, `min` for its longest unbreakable piece.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ColumnContent {
    pub(crate) natural: f32,
    pub(crate) min: f32,
}

impl LayoutPolicy for GridPolicy {
    type Cache = GridCache;

    fn measure(
        &self,
        children: &mut LayoutChildren<'_>,
        space: LayoutSpace,
        cache: &mut GridCache,
    ) -> Size {
        assign_slots(children, self.columns.len(), cache);
        cache.cell_widths.resize(cache.cells.len(), None);
        cache.content.clear();
        cache
            .content
            .resize(self.columns.len(), ColumnContent::default());
        cache.content_known = true;
        if self.columns.is_empty() {
            cache.widths.clear();
            cache.rows.clear();
            cache.ascents.clear();
            cache.first_baseline = None;
            cache.solved_for = None;
            return Size::ZERO;
        }
        // Content widths do not depend on the width a cell is measured at;
        // measuring at the last width lets an unchanged cell reuse its
        // measurement.
        for (index, cell) in cache.cells.iter().enumerate() {
            let Some(child) = children.get(index) else {
                continue;
            };
            if cell.span != 1 || self.columns[cell.column].is_px() {
                // Not measured yet in this pass: measured below.
                cache.cell_widths[index] = None;
                continue;
            }
            let width = *cache.cell_widths[index].get_or_insert(space.width());
            child.measure(ChildSpace::new(width, f32::INFINITY));
            let (natural, min) = match child.min_content_width().zip(child.max_content_width()) {
                Some((min, max)) => (max, min),
                None => {
                    // The cell cannot tell: its width at the whole space is
                    // its natural width, with no content minimum.
                    let natural = child.measure(ChildSpace::new(space.width(), f32::INFINITY));
                    cache.cell_widths[index] = Some(space.width());
                    cache.content_known = false;
                    (natural.width, 0.0)
                }
            };
            let content = &mut cache.content[cell.column];
            content.natural = content.natural.max(natural);
            content.min = content.min.max(min);
        }
        let available = space
            .width()
            .is_finite()
            .then(|| (space.width() - self.gaps()).max(0.0));
        self.lay_out_rows(children, available, cache);
        Size::new(
            total(&cache.widths, self.column_gap),
            total(&cache.rows, self.row_gap),
        )
    }

    fn place(&self, children: &mut LayoutChildren<'_>, bounds: Size, cache: &mut GridCache) {
        if self.columns.is_empty() {
            for child in children.iter() {
                child.place_at(0.0, 0.0);
            }
            return;
        }
        // A parent can settle a width other than the one measured; columns
        // then follow the final width.
        let available = (bounds.width - self.gaps()).max(0.0);
        let solved = cache.solved_for.unwrap_or(total(&cache.widths, 0.0));
        if (solved - available).abs() > EPSILON
            && !same_widths(
                &solve_columns(&self.columns, &cache.content, Some(available)),
                &cache.widths,
            )
        {
            self.lay_out_rows(children, Some(available), cache);
        }

        let mut y = 0.0;
        let mut row_y = Vec::with_capacity(cache.rows.len());
        for height in &cache.rows {
            row_y.push(y);
            y += height + self.row_gap;
        }
        for (index, cell) in cache.cells.iter().enumerate() {
            let Some(child) = children.get(index) else {
                continue;
            };
            let x = total(&cache.widths[..cell.column], self.column_gap)
                + if cell.column > 0 {
                    self.column_gap
                } else {
                    0.0
                };
            let size = child.size();
            let width = if child.width_is_auto() {
                span_width(&cache.widths, self.column_gap, cell)
            } else {
                size.width
            };
            let row = cache.rows[cell.row];
            let height = if self.row_align == GridRowAlign::Fill && child.height_is_auto() {
                row
            } else {
                size.height
            };
            let baseline = match self.row_align {
                GridRowAlign::Baseline => child.first_baseline(),
                _ => None,
            };
            let offset = self.row_offset(row, cache.ascents[cell.row], height, baseline);
            child.place(Rect::new(x, row_y[cell.row] + offset, width, height));
        }
    }

    /// The columns' natural widths and lower bounds added up with the
    /// gaps. Cells that span several columns do not widen the grid, as
    /// they do not widen its columns.
    fn content_widths(&self, cache: &GridCache) -> Option<ContentWidths> {
        if !cache.content_known || self.columns.is_empty() {
            return None;
        }
        let natural = solve_columns(&self.columns, &cache.content, None);
        // No width fits every column: each takes its lower bound.
        let lower = solve_columns(&self.columns, &cache.content, Some(0.0));
        Some(ContentWidths::new(
            total(&lower, self.column_gap),
            total(&natural, self.column_gap),
        ))
    }

    fn first_baseline(&self, cache: &GridCache) -> Option<f32> {
        cache.first_baseline
    }
}

/// Fills the columns left to right, wrapping after the last one. A span
/// past the end of the row is cut at the row's end; a span of 0 counts as 1.
fn assign_slots(children: &LayoutChildren<'_>, columns: usize, cache: &mut GridCache) {
    cache.cells.clear();
    cache.row_count = 0;
    if columns == 0 {
        return;
    }
    let (mut row, mut column) = (0, 0);
    for child in children.iter() {
        let wanted = child.data::<GridSpan>().map_or(1, |span| span.0.max(1));
        let span = wanted.min(columns - column);
        cache.cells.push(GridSlot { row, column, span });
        column += span;
        if column == columns {
            row += 1;
            column = 0;
        }
    }
    cache.row_count = row + usize::from(column > 0);
}

/// Column widths for the columns' `content` within `available` (gaps
/// excluded; `None` for no bound).
///
/// Fixed columns keep their width. A content-sized column's lower bound is
/// its content minimum or its explicit minimum, whichever is larger; a
/// flexible column's is its explicit minimum. If everything fits,
/// content-sized columns get their natural width (never below their lower
/// bound) and flexible columns share the rest by weight, none below its
/// lower bound. If not, flexible columns get their lower bound and
/// content-sized columns share what is left: an even share, clamped to
/// their lower bound and natural width. If even the lower bounds do not
/// fit, every column gets its lower bound. Without a bound, flexible
/// columns are content-sized.
pub(crate) fn solve_columns(
    columns: &[GridColumn],
    content: &[ColumnContent],
    available: Option<f32>,
) -> Vec<f32> {
    let content_of = |index: usize| content.get(index).copied().unwrap_or_default();
    // Per column: (lower bound, natural width).
    let bounds: Vec<(f32, f32)> = columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let content = content_of(index);
            let fit = column.min.max(content.min);
            match column.track {
                Track::Px(width) => (width, width),
                Track::Fit => (fit, content.natural.max(fit)),
                Track::Flex(_) if available.is_none() => (fit, content.natural.max(fit)),
                Track::Flex(_) => (column.min, column.min),
            }
        })
        .collect();
    let Some(available) = available else {
        return bounds.iter().map(|&(_, natural)| natural).collect();
    };
    let flexes: Vec<usize> = (0..columns.len())
        .filter(|&index| matches!(columns[index].track, Track::Flex(_)))
        .collect();
    let fits: Vec<usize> = (0..columns.len())
        .filter(|&index| columns[index].track == Track::Fit)
        .collect();
    let mut widths: Vec<f32> = bounds.iter().map(|&(_, natural)| natural).collect();
    // Within the tolerance counts as fitting: the engine adds and removes
    // insets around the measured width, which can lose a rounding error.
    let remaining = available - widths.iter().sum::<f32>();
    if remaining > -EPSILON {
        let lower: Vec<f32> = bounds.iter().map(|&(lower, _)| lower).collect();
        let weight = |index: usize| match columns[index].track {
            Track::Flex(weight) => weight,
            _ => 0.0,
        };
        // The flexible columns' lower bounds are already in `widths`.
        let pool = remaining.max(0.0) + flexes.iter().map(|&index| lower[index]).sum::<f32>();
        let shares = share_out(&flexes, pool, &weight, &lower, None);
        for (index, width) in shares {
            widths[index] = width;
        }
        return widths;
    }
    let lower_total: f32 = bounds.iter().map(|&(lower, _)| lower).sum();
    if lower_total >= available {
        return bounds.iter().map(|&(lower, _)| lower).collect();
    }
    for &index in &flexes {
        widths[index] = bounds[index].0;
    }
    let others: f32 = (0..columns.len())
        .filter(|index| !fits.contains(index))
        .map(|index| widths[index])
        .sum();
    let lower: Vec<f32> = bounds.iter().map(|&(lower, _)| lower).collect();
    let natural: Vec<f32> = bounds.iter().map(|&(_, natural)| natural).collect();
    let shares = share_out(&fits, available - others, &|_| 1.0, &lower, Some(&natural));
    for (index, width) in shares {
        widths[index] = width;
    }
    widths
}

/// Splits `pool` among `columns` in proportion to `weight`, each between
/// its `lower` bound and, when given, its `upper` bound. Columns whose
/// share breaks a bound are fixed at that bound and the rest is split
/// again, until every share is within its bounds. Each round fixes at
/// least one column, so it ends.
fn share_out(
    columns: &[usize],
    pool: f32,
    weight: &dyn Fn(usize) -> f32,
    lower: &[f32],
    upper: Option<&[f32]>,
) -> Vec<(usize, f32)> {
    let mut fixed: Vec<Option<f32>> = vec![None; columns.len()];
    loop {
        let open: Vec<usize> = (0..columns.len()).filter(|&i| fixed[i].is_none()).collect();
        if open.is_empty() {
            break;
        }
        let left = pool - fixed.iter().flatten().sum::<f32>();
        let total_weight: f32 = open.iter().map(|&i| weight(columns[i])).sum();
        let share = |i: usize| {
            if total_weight > 0.0 {
                left.max(0.0) * weight(columns[i]) / total_weight
            } else {
                0.0
            }
        };
        let clamp = |i: usize, width: f32| {
            let column = columns[i];
            let width = upper.map_or(width, |upper| width.min(upper[column]));
            width.max(lower[column])
        };
        // Fix the side that is broken more: raising columns to their lower
        // bound takes width from the others, lowering them gives it back.
        let violation: f32 = open.iter().map(|&i| clamp(i, share(i)) - share(i)).sum();
        if violation.abs() <= f32::EPSILON {
            for &i in &open {
                fixed[i] = Some(clamp(i, share(i)));
            }
            break;
        }
        for &i in &open {
            let clamped = clamp(i, share(i));
            let broken = if violation > 0.0 {
                clamped > share(i)
            } else {
                clamped < share(i)
            };
            if broken {
                fixed[i] = Some(clamped);
            }
        }
    }
    columns
        .iter()
        .zip(fixed)
        .map(|(&column, width)| (column, width.unwrap_or(0.0)))
        .collect()
}

/// Widths closer than this are the same, as in flex line fitting.
const EPSILON: f32 = 0.01;

fn same_widths(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= EPSILON)
}

fn span_width(widths: &[f32], gap: f32, cell: &GridSlot) -> f32 {
    total(&widths[cell.column..cell.column + cell.span], gap)
}

/// The extent of `sizes` laid end to end with `gap` between them.
fn total(sizes: &[f32], gap: f32) -> f32 {
    sizes.iter().sum::<f32>() + gap * sizes.len().saturating_sub(1) as f32
}

fn finite_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// A table of `columns`. Children fill the columns left to right and wrap
/// after the last column; wrap a child in [`GridCell`] to span columns.
///
/// `column_gap` and `row_gap` (default 0) are the space between columns and
/// rows. `row_align` sets where cells sit in their row (default
/// [`GridRowAlign::Fill`]). `style` styles the grid's own box; its `layout`
/// and `gap` do not apply.
#[component]
pub fn Grid(
    columns: &Vec<GridColumn>,
    column_gap: Option<f32>,
    row_gap: Option<f32>,
    row_align: Option<GridRowAlign>,
    style: &Option<ElementStylePropSchema>,
    children: Vec<RsxNode>,
) -> RsxNode {
    let layout = CustomLayout::new(
        GridPolicy::new(
            columns.clone(),
            column_gap.unwrap_or(0.0),
            row_gap.unwrap_or(0.0),
        )
        .row_align(row_align.unwrap_or_default()),
    );
    rsx! {
        <Element custom_layout={layout} style={style.clone()}>
            {children}
        </Element>
    }
}

/// A grid cell that spans `column_span` columns (default 1). A span past
/// the end of the row stops at the row's end. A spanning cell takes the
/// combined width of its columns but does not size content-sized columns.
///
/// `style` styles the cell's own box, such as its padding or background.
/// With an automatic width the cell fills its columns, and with an
/// automatic height and [`GridRowAlign::Fill`] its row; set one to keep the
/// cell at that size instead.
#[component]
pub fn GridCell(
    column_span: Option<usize>,
    style: &Option<ElementStylePropSchema>,
    children: Vec<RsxNode>,
) -> RsxNode {
    let span = LayoutData::new(GridSpan(column_span.unwrap_or(1)));
    rsx! {
        <Element layout_data={span} style={style.clone()}>
            {children}
        </Element>
    }
}

#[cfg(test)]
mod tests;

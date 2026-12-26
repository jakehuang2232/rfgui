use super::virtual_list::{VirtualRowBuilder, VirtualRowKey, build_rows, use_navigation};
use crate::material_symbol::{ArrowDownwardIcon, ArrowUpwardIcon};
use crate::use_theme;
use rfgui::style::{
    Align, Border, Color, Cursor, Flex, FontVariant, FontWeight, JustifyContent, Layout, Length,
    Padding, Position, ScrollDirection, TextWrap, flex,
};
use rfgui::ui::{
    AriaRole, Binding, KeyboardActivation, PointerCancelEvent, PointerCancelHandler, RsxComponent,
    RsxNode, Semantics, component, on_click, on_pointer_down, on_pointer_move, on_pointer_up,
    props, rsx, use_memo, use_state,
};
use rfgui::view::{Element, Text};
use std::cmp::Ordering;
use std::rc::Rc;

type Compare<T> = Rc<dyn Fn(&T, &T) -> Ordering>;

/// A column of a [`Table`] whose rows are of type `T`.
///
/// ```ignore
/// TableColumn::text("Size", |file: &File| format!("{} KB", file.size))
///     .width(90.0)
///     .align_end()
///     .sort_by(|a, b| a.size.cmp(&b.size))
/// ```
pub struct TableColumn<T> {
    title: String,
    cell: Rc<dyn Fn(&T) -> RsxNode>,
    width: ColumnWidth,
    min_width: f32,
    align_end: bool,
    compare: Option<Compare<T>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ColumnWidth {
    Px(f32),
    Share(f32),
}

impl<T> Clone for TableColumn<T> {
    fn clone(&self) -> Self {
        Self {
            title: self.title.clone(),
            cell: self.cell.clone(),
            compare: self.compare.clone(),
            ..*self
        }
    }
}

impl<T> TableColumn<T> {
    /// `cell` builds what the column shows of a row. It runs for the rows on
    /// screen only.
    pub fn new(title: impl Into<String>, cell: impl Fn(&T) -> RsxNode + 'static) -> Self {
        Self {
            title: title.into(),
            cell: Rc::new(cell),
            width: ColumnWidth::Share(1.0),
            min_width: 48.0,
            align_end: false,
            compare: None,
        }
    }

    /// Shows one line of text, cut short with an ellipsis where it does not
    /// fit.
    pub fn text(title: impl Into<String>, text: impl Fn(&T) -> String + 'static) -> Self {
        Self::new(title, move |row| rsx! { <Text>{text(row)}</Text> })
    }

    /// Starts out `width` logical pixels wide. Without this, the column gets
    /// an equal part of what the others leave.
    pub fn width(mut self, width: f32) -> Self {
        self.width = ColumnWidth::Px(at_least(width, 0.0));
        self
    }

    /// Gets a part of the width that the others leave, in proportion to
    /// `weight`. Without this, the weight is 1.
    pub fn share(mut self, weight: f32) -> Self {
        self.width = ColumnWidth::Share(at_least(weight, 0.0));
        self
    }

    /// The column never gets narrower than this, which is 48 by default. The
    /// table scrolls sideways once the columns need more than it has.
    pub fn min_width(mut self, width: f32) -> Self {
        self.min_width = at_least(width, 0.0);
        self
    }

    /// Puts the cells at the right, as for numbers.
    pub fn align_end(mut self) -> Self {
        self.align_end = true;
        self
    }

    /// Lets the user sort the rows by this column with a click on its title.
    /// Rows that compare equal keep their order.
    pub fn sort_by(mut self, compare: impl Fn(&T, &T) -> Ordering + 'static) -> Self {
        self.compare = Some(Rc::new(compare));
        self
    }
}

fn at_least(value: f32, least: f32) -> f32 {
    if value.is_finite() {
        value.max(least)
    } else {
        least
    }
}

/// How the rows of a [`Table`] are sorted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableSort {
    /// The place of the column in [`TableProps::columns`].
    pub column: usize,
    pub descending: bool,
}

/// Rows of data in columns that the user can sort and resize, under titles
/// that stay in place. It is as wide as its parent.
///
/// Only the rows on screen are built, so a table can have very many. A click
/// on a title sorts by that column, a second one turns the order around, and a
/// third one restores the order of `rows`. Dragging the right edge of a title
/// resizes its column.
pub struct Table<T: 'static>(std::marker::PhantomData<T>);

#[props]
pub struct TableProps<T: 'static> {
    /// The data. It counts as changed when this is another `Rc`.
    pub rows: Rc<Vec<T>>,
    pub columns: Vec<TableColumn<T>>,
    /// Of the whole table with its titles, in logical pixels.
    pub height: f32,
    /// In logical pixels, also of the titles. Defaults to 32.
    pub row_height: Option<f32>,
    /// Tells rows apart by something other than their place in `rows`, so that
    /// what a cell keeps in its state follows its row when `rows` change. Each
    /// row needs a key of its own.
    pub row_key: Option<Rc<dyn Fn(&T) -> u64>>,
    /// Holds how the rows are sorted: the table reads it and writes each
    /// click on a title to it. Without it the table keeps this itself.
    pub sort: Option<Binding<Option<TableSort>>>,
    /// Whether the user can resize the columns. Defaults to true.
    pub resizable: Option<bool>,
    /// Names the table for assistive technology. Not shown.
    pub accessible_name: Option<String>,
}

impl<T> Clone for TableProps<T> {
    fn clone(&self) -> Self {
        Self {
            rows: self.rows.clone(),
            columns: self.columns.clone(),
            row_key: self.row_key.clone(),
            sort: self.sort.clone(),
            accessible_name: self.accessible_name.clone(),
            ..*self
        }
    }
}

/// Compares by identity, so that a new `Rc` sorts again.
struct Same<T>(Rc<Vec<T>>);

impl<T> PartialEq for Same<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The places in `rows` in the order to show them.
fn sorted<T>(rows: &[T], compare: Option<&Compare<T>>, descending: bool) -> Rc<[usize]> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    if let Some(compare) = compare {
        order.sort_by(|&a, &b| {
            let ordering = compare(&rows[a], &rows[b]);
            if descending {
                ordering.reverse()
            } else {
                ordering
            }
        });
    }
    order.into()
}

/// The size of a column as all of its cells have it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CellSize {
    flex: Flex,
    min_width: f32,
    align_end: bool,
}

impl CellSize {
    fn new<T>(column: &TableColumn<T>, resized: Option<f32>) -> Self {
        let width = resized.map_or(column.width, ColumnWidth::Px);
        let (flex, min_width) = match width {
            ColumnWidth::Px(width) => {
                let width = width.max(column.min_width);
                let flex = flex().grow(0.0).shrink(0.0).basis(Length::px(width));
                (flex, width)
            }
            ColumnWidth::Share(weight) => {
                let flex = flex().grow(weight).shrink(1.0).basis(Length::Zero);
                (flex, column.min_width)
            }
        };
        Self {
            flex,
            min_width,
            align_end: column.align_end,
        }
    }

    fn justify(&self) -> JustifyContent {
        if self.align_end {
            JustifyContent::End
        } else {
            JustifyContent::Start
        }
    }
}

impl<T: 'static> RsxComponent<TableProps<T>> for Table<T> {
    fn render(props: &TableProps<T>, _children: Vec<RsxNode>) -> RsxNode {
        let theme = use_theme().0;
        let rows = props.rows.clone();
        let count = rows.len();
        let row_height = at_least(props.row_height.unwrap_or(32.0), 1.0);
        let body_height = at_least(props.height - row_height, 0.0);

        let own_sort = use_state(|| None::<TableSort>);
        let sort_binding = match &props.sort {
            Some(sort) => sort.snapshot(),
            None => own_sort.binding(),
        };
        let compare = |sort: &TableSort| props.columns.get(sort.column)?.compare.as_ref();
        // A column that is gone or cannot be sorted sorts nothing.
        let sort = sort_binding.get().filter(|sort| compare(sort).is_some());
        let order = use_memo((Same(rows.clone()), sort), || {
            let descending = sort.is_some_and(|sort| sort.descending);
            sorted(&rows, sort.as_ref().and_then(compare), descending)
        });

        // The widths the user gave to columns, by their place.
        let resized = use_state(Vec::<Option<f32>>::new);
        let widths = resized.get();
        let sizes: Vec<CellSize> = (props.columns.iter().enumerate())
            .map(|(index, column)| CellSize::new(column, widths.get(index).copied().flatten()))
            .collect();
        let min_width: f32 = sizes.iter().map(|size| size.min_width).sum();

        let resizable = props.resizable.unwrap_or(true);
        let titles: Vec<RsxNode> = (props.columns.iter().zip(&sizes).enumerate())
            .map(|(index, (column, size))| {
                let sorted = sort.filter(|sort| sort.column == index);
                rsx! {
                    <TitleCell
                        key={index}
                        index={index}
                        title={column.title.clone()}
                        size={*size}
                        min_width={column.min_width}
                        sorted={sorted.map(|sort| sort.descending)}
                        sort={column.compare.is_some().then(|| sort_binding.clone())}
                        resized={resizable.then(|| resized.binding())}
                    />
                }
            })
            .collect();

        let render_row: VirtualRowBuilder = {
            let (rows, order, columns) = (rows.clone(), order.clone(), props.columns.clone());
            let theme = theme.clone();
            Rc::new(move |place| {
                let row = &rows[order[place]];
                let cells: Vec<RsxNode> = (columns.iter().zip(&sizes).enumerate())
                    .map(|(index, (column, size))| {
                        rsx! {
                            <Element key={index} semantics={Semantics::new(AriaRole::Cell)} style={{
                                flex: size.flex,
                                min_width: Length::px(size.min_width),
                                height: Length::percent(100.0),
                                padding: Padding::uniform(Length::Zero).x(theme.spacing.md),
                                layout: Layout::flex().row().align(Align::Center).justify_content(size.justify()),
                            }}>{(column.cell)(row)}</Element>
                        }
                    })
                    .collect();
                let line = Border::uniform(Length::Zero, theme.color.divider.as_ref())
                    .bottom(Some(Length::px(1.0)), Some(theme.color.divider.as_ref()));
                rsx! {
                    <Element style={{
                        width: Length::percent(100.0),
                        height: Length::percent(100.0),
                        layout: Layout::flex().row(),
                        border: line,
                        text_wrap: TextWrap::NoWrap,
                        font_variant: FontVariant::new().ellipsis(),
                        hover: { background: theme.color.state.hover.clone() },
                    }}>{cells}</Element>
                }
            })
        };
        let row_key: VirtualRowKey = {
            let (rows, order, key) = (rows, order, props.row_key.clone());
            Rc::new(move |place| match &key {
                Some(key) => key(&rows[order[place]]),
                None => order[place] as u64,
            })
        };
        let nav = use_navigation(count, body_height, row_height);
        let (indices, window) =
            rfgui::ui::use_fixed_rows(count, row_height, body_height, 2, nav.reveal);
        let built = build_rows(
            indices,
            count,
            nav.active,
            Some(row_height),
            AriaRole::Row,
            &Some(row_key),
            &render_row,
        );

        let line = Border::uniform(Length::Zero, theme.color.border.as_ref())
            .bottom(Some(Length::px(1.0)), Some(theme.color.border.as_ref()));
        let semantics = Semantics {
            label: props.accessible_name.clone(),
            ..Semantics::new(AriaRole::Table).collection(count)
        };
        rsx! {
            <Element semantics={semantics} style={{
                width: Length::percent(100.0),
                height: Length::px(props.height),
                layout: Layout::flow().column().no_wrap(),
                scroll_direction: ScrollDirection::Horizontal,
                font_size: theme.typography.size.sm,
                color: theme.color.text.primary.clone(),
            }}>
                <Element style={{
                    width: Length::percent(100.0),
                    min_width: Length::px(min_width),
                    layout: Layout::flow().column().no_wrap(),
                }}>
                    <Element semantics={Semantics::new(AriaRole::Row)} style={{
                        width: Length::percent(100.0),
                        height: Length::px(row_height),
                        layout: Layout::flex().row(),
                        border: line,
                        text_wrap: TextWrap::NoWrap,
                        font_variant: FontVariant::new().ellipsis(),
                        font_weight: FontWeight::medium(),
                        color: theme.color.text.secondary.clone(),
                    }}>{titles}</Element>
                    <Element
                        focusable={count > 0}
                        on_focus={nav.focus}
                        on_blur={nav.blur}
                        on_key_down={nav.key}
                        scroll_window={window}
                        semantics={Semantics::new(AriaRole::Group)}
                        style={{
                            width: Length::percent(100.0),
                            height: Length::px(body_height),
                            layout: Layout::flow().column().no_wrap(),
                            scroll_direction: ScrollDirection::Vertical,
                        }}
                    >
                        <Element style={{
                            width: Length::percent(100.0),
                            height: Length::px(row_height * count as f32),
                        }}>{built}</Element>
                    </Element>
                </Element>
            </Element>
        }
    }
}

#[rfgui::ui::component]
impl<T: 'static> rfgui::ui::RsxTag for Table<T> {
    type Props = __TablePropsInit<T>;
    type StrictProps = TableProps<T>;
    const ACCEPTS_CHILDREN: bool = false;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> RsxNode {
        <Self as RsxComponent<TableProps<T>>>::render(&props, children)
    }
}

/// The title of a column. A click sorts, and its right edge resizes.
/// `sorted` is whether it sorts in descending order, if it sorts at all.
#[component]
fn TitleCell(
    index: usize,
    title: &str,
    size: CellSize,
    min_width: f32,
    sorted: Option<bool>,
    sort: &Option<Binding<Option<TableSort>>>,
    resized: &Option<Binding<Vec<Option<f32>>>>,
) -> RsxNode {
    let theme = use_theme().0;
    let click = sort.clone().map(|sort| {
        on_click(move |_| {
            sort.update(move |sort| {
                let descending = sort
                    .filter(|sort| sort.column == index)
                    .map(|s| s.descending);
                *sort = match descending {
                    None => Some(TableSort {
                        column: index,
                        descending: false,
                    }),
                    Some(false) => Some(TableSort {
                        column: index,
                        descending: true,
                    }),
                    Some(true) => None,
                };
            });
        })
    });
    let sortable = click.is_some();
    let arrow = sorted.map(|descending| {
        let color = theme.color.primary.base.clone();
        let size = theme.typography.size.sm;
        if descending {
            rsx! { <ArrowDownwardIcon style={{ font_size: size, color: color, flex: flex().shrink(0.0) }} /> }
        } else {
            rsx! { <ArrowUpwardIcon style={{ font_size: size, color: color, flex: flex().shrink(0.0) }} /> }
        }
    });
    let edge = resized.clone().map(|resized| {
        rsx! { <ResizeEdge index={index} min_width={min_width} resized={resized} /> }
    });
    let order = sorted.map(|descending| {
        if descending {
            "Sorted in descending order"
        } else {
            "Sorted in ascending order"
        }
    });
    let semantics = Semantics {
        description: order.map(str::to_owned),
        ..Semantics::new(AriaRole::ColumnHeader).label(title)
    };
    rsx! {
        <Element
            focusable={sortable}
            keyboard_activation={sortable.then_some(KeyboardActivation::Button)}
            semantics={semantics}
            on_click={click}
            style={{
                flex: size.flex,
                min_width: Length::px(size.min_width),
                height: Length::percent(100.0),
                cursor: if sortable { Cursor::Pointer } else { Cursor::Default },
            }}
        >
            // The edge is placed against the title without this padding.
            <Element style={{
                width: Length::percent(100.0),
                height: Length::percent(100.0),
                padding: Padding::uniform(Length::Zero).x(theme.spacing.md),
                gap: theme.spacing.xs,
                layout: Layout::flex().row().align(Align::Center).justify_content(size.justify()),
            }}>
                <Text>{title}</Text>
                {arrow}
            </Element>
            {edge}
        </Element>
    }
}

#[component]
fn ResizeEdge(index: usize, min_width: f32, resized: &Binding<Vec<Option<f32>>>) -> RsxNode {
    let theme = use_theme().0;
    // Where the pointer went down, and how wide the column was then.
    let drag = use_state(|| None::<(f32, f32)>).binding();
    let dragging = drag.get().is_some();
    let start = {
        let drag = drag.clone();
        on_pointer_down(move |event| {
            let Some(cell) = event.meta.current_target().parent() else {
                return;
            };
            drag.set(Some((event.pointer.viewport_x, cell.bounds.width)));
            event.meta.request_pointer_capture();
            event.meta.suppress_focus_change();
            event.meta.stop_propagation();
        })
    };
    let resize = {
        let (drag, resized) = (drag.clone(), resized.clone());
        on_pointer_move(move |event| {
            let Some((from, width)) = drag.get_committed() else {
                return;
            };
            let width = (width + event.pointer.viewport_x - from).max(min_width);
            resized.update(move |widths| {
                if widths.len() <= index {
                    widths.resize(index + 1, None);
                }
                widths[index] = Some(width);
            });
        })
    };
    let end = {
        let drag = drag.clone();
        on_pointer_up(move |_| drag.set(None))
    };
    let cancel = PointerCancelHandler::new(move |_: &mut PointerCancelEvent| drag.set(None));
    let line = if dragging {
        theme.color.primary.base.clone()
    } else {
        theme.color.divider.clone()
    };
    rsx! {
        <Element
            on_pointer_down={start}
            on_pointer_move={resize}
            on_pointer_up={end}
            on_pointer_cancel={cancel}
            // The click that ends a drag does not sort.
            on_click={on_click(|event| event.meta.stop_propagation())}
            style={{
                position: Position::absolute().right(Length::Zero).top(Length::Zero),
                width: Length::px(8.0),
                height: Length::percent(100.0),
                padding: Padding::uniform(Length::px(6.0)).x(Length::Zero),
                layout: Layout::flex().row().justify_content(JustifyContent::End),
                background: Color::transparent(),
                cursor: Cursor::EwResize,
            }}
        >
            <Element style={{ width: Length::px(1.0), height: Length::percent(100.0), background: line }} />
        </Element>
    }
}

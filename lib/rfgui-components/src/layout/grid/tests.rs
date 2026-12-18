use super::{ColumnContent, GridColumn, solve_columns};

/// Natural widths without content minimums.
fn natural(widths: &[f32]) -> Vec<ColumnContent> {
    widths
        .iter()
        .map(|&natural| content(natural, 0.0))
        .collect()
}

#[test]
fn columns_that_fit_keep_content_widths_and_flex_shares_by_weight() {
    let columns = [
        GridColumn::fit(),
        GridColumn::px(30.0),
        GridColumn::flex(1.0),
        GridColumn::flex(3.0),
    ];
    let natural = natural(&[20.0, 0.0, 5.0, 5.0]);
    // Exactly enough for the content: flexible columns get nothing extra.
    assert_eq!(
        solve_columns(&columns, &natural, Some(50.0)),
        [20.0, 30.0, 0.0, 0.0]
    );
    assert_eq!(
        solve_columns(&columns, &natural, Some(130.0)),
        [20.0, 30.0, 20.0, 60.0]
    );
    // Without a bound, flexible columns are content-sized.
    assert_eq!(
        solve_columns(&columns, &natural, None),
        [20.0, 30.0, 5.0, 5.0]
    );
}

#[test]
fn overflow_shrinks_content_columns_to_an_even_share_and_keeps_fixed_ones() {
    let columns = [
        GridColumn::fit(),
        GridColumn::fit(),
        GridColumn::fit(),
        GridColumn::px(40.0),
        GridColumn::flex(1.0),
    ];
    let natural = natural(&[10.0, 80.0, 200.0, 0.0, 0.0]);
    // 100 left after the fixed column: 10 fits a third, the others split 90.
    assert_eq!(
        solve_columns(&columns, &natural, Some(140.0)),
        [10.0, 45.0, 45.0, 40.0, 0.0]
    );
    assert_eq!(
        solve_columns(&columns, &natural, Some(20.0)),
        [0.0, 0.0, 0.0, 40.0, 0.0]
    );
}

#[test]
fn a_rounding_shortfall_still_fits() {
    let columns = [GridColumn::fit(), GridColumn::fit()];
    let natural = natural(&[40.0, 60.0]);
    assert_eq!(
        solve_columns(&columns, &natural, Some(100.0 - 1e-4)),
        [40.0, 60.0]
    );
}

fn content(natural: f32, min: f32) -> ColumnContent {
    ColumnContent { natural, min }
}

#[test]
fn flex_columns_below_their_minimum_hold_it_and_the_rest_reshare() {
    let columns = [
        GridColumn::fit(),
        GridColumn::flex(1.0).min(50.0),
        GridColumn::flex(3.0),
    ];
    let content = [content(20.0, 5.0), content(0.0, 0.0), content(0.0, 0.0)];
    // 80 to share: 20 / 60 by weight, so the first flexible column holds 50
    // and the other gets the remaining 30.
    assert_eq!(
        solve_columns(&columns, &content, Some(100.0)),
        [20.0, 50.0, 30.0]
    );
}

#[test]
fn overflowing_content_columns_never_go_below_their_longest_word_or_minimum() {
    let columns = [
        GridColumn::fit(),
        GridColumn::fit().min(40.0),
        GridColumn::fit(),
        GridColumn::flex(1.0).min(10.0),
    ];
    let content = [
        content(10.0, 10.0),
        content(30.0, 5.0),
        content(300.0, 70.0),
        content(50.0, 50.0),
    ];
    // 130 for the content columns after the flexible one's minimum. An even
    // share would put the third below its longest word; the first keeps its
    // natural 10 and the second its minimum 40 (above its natural width), so
    // the third gets the remaining 80.
    assert_eq!(
        solve_columns(&columns, &content, Some(140.0)),
        [10.0, 40.0, 80.0, 10.0]
    );
    // When even the lower bounds overflow, each column takes its bound.
    assert_eq!(
        solve_columns(&columns, &content, Some(50.0)),
        [10.0, 40.0, 70.0, 10.0]
    );
}

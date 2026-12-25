use super::use_render_count;
use crate::doc::{Amount, Choice, Example, Settings, pick};
use crate::rfgui::ui::{RsxNode, component, rsx, use_memo, use_state};
use crate::rfgui::view::Text;
use crate::rfgui_components::use_theme;
use std::cell::Cell;
use std::rc::Rc;

fn count_primes(limit: u32) -> usize {
    (2..=limit)
        .filter(|n| (2..).take_while(|d| d * d <= *n).all(|d| n % d != 0))
        .count()
}

/// A calculation that depends on one of two settings.
#[component]
pub fn Computing() -> RsxNode {
    let (theme, _) = use_theme();
    let renders = use_render_count();
    let limit = use_state(|| 1000.0_f64);
    let color = use_state(|| 0_usize);
    let calculations = use_state(|| Rc::new(Cell::new(0_u32))).get();
    let up_to = limit.get().round() as u32;
    let primes = use_memo(up_to, || {
        calculations.set(calculations.get() + 1);
        count_primes(up_to)
    });
    let shown = [&theme.color.primary.base, &theme.color.secondary.base][color.get()].clone();
    rsx! {
        <Example>
            <Settings>
                <Amount property="limit" unit="" min={10.0} max={5000.0} binding={limit.binding()} />
                <Choice property="color" options={vec!["primary", "secondary"]} selected={color.get()} on_pick={pick(&color)} />
            </Settings>
            <Text style={{ font_size: theme.typography.size.lg, color: shown }}>
                {format!("{primes} prime numbers up to {up_to}")}
            </Text>
            <Text style={{ color: theme.color.text.secondary.clone() }}>
                {format!("Rendered {renders}×, calculated {}×", calculations.get())}
            </Text>
        </Example>
    }
}

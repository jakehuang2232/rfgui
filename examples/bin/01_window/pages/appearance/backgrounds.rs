use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{Angle, Background, Gradient, Layout, Length};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::Element;
use crate::rfgui_components::use_theme;

const KINDS: [&str; 4] = ["color", "linear", "radial", "conic"];
const REPEATS: [&str; 3] = ["off", "repeating", "mirrored"];

#[component]
pub fn Backgrounds() -> RsxNode {
    let (theme, _) = use_theme();
    let kind = use_state(|| 1_usize);
    let repeat = use_state(|| 0_usize);
    let angle = use_state(|| 90.0_f64);
    let turn = Angle::deg(angle.get().round() as f32);
    let repeats = repeat.get() != 0;
    // A repeating gradient needs an end to start over from.
    let end = Length::percent(if repeats { 25.0 } else { 100.0 });
    let colors = &theme.color.atom;
    let middle = Length::percent(if repeats { 12.5 } else { 50.0 });
    let stops = [
        (colors.blue.clone(), Some(Length::percent(0.0))),
        (colors.purple.clone(), Some(middle)),
        (colors.orange.clone(), Some(end)),
    ];
    let background = match kind.get() {
        0 => Background::from(colors.blue.clone()),
        1 => {
            let gradient = Gradient::linear(turn).stops(stops);
            Background::from(match repeat.get() {
                0 => gradient.build(),
                1 => gradient.repeating().build(),
                _ => gradient.mirrored().build(),
            })
        }
        2 => {
            let gradient = Gradient::radial().circle().stops(stops);
            Background::from(match repeat.get() {
                0 => gradient.build(),
                1 => gradient.repeating().build(),
                _ => gradient.mirrored().build(),
            })
        }
        _ => {
            let gradient = Gradient::conic(turn).stops(stops);
            Background::from(match repeat.get() {
                0 => gradient.build(),
                1 => gradient.repeating().build(),
                _ => gradient.mirrored().build(),
            })
        }
    };
    let turns = matches!(kind.get(), 1 | 3);
    rsx! {
        <Example>
            <Settings>
                <Choice property="background" options={KINDS.to_vec()} selected={kind.get()} on_pick={pick(&kind)} />
                {(kind.get() != 0).then(|| rsx! {
                    <Choice property="repeat" options={REPEATS.to_vec()} selected={repeat.get()} on_pick={pick(&repeat)} />
                })}
                {turns.then(|| rsx! {
                    <Amount property="angle" unit="°" min={0.0} max={360.0} binding={angle.binding()} />
                })}
            </Settings>
            <Container layout={Layout::flow().row()}>
                <Element style={{
                    width: Length::percent(100.0),
                    height: Length::px(160.0),
                    background: background,
                    border_radius: theme.radius.md,
                }} />
            </Container>
        </Example>
    }
}

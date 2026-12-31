use crate::doc::{Amount, Example, Settings};
use crate::rfgui::style::{
    Angle, Backdrop, BorderRadius, BoxShadow, Color, Cursor, Glass, Layout, Length, Padding,
    Position,
};
use crate::rfgui::ui::{
    PointerDownEvent, PointerMoveEvent, PointerUpEvent, RsxNode, component, rsx, use_state,
};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const PAPER: [f32; 2] = [620.0, 300.0];
const LENS: [f32; 2] = [230.0, 130.0];
const LETTER: &str = "Dear reader, light changes its way when it enters glass, and once more when it leaves. In the flat middle both turns cancel out, so these words stay where they are. At the round edge they do not, and the letters bend, stretch, and lose a little of their color on the way. Take the glass and move it along the lines to see it happen.";

/// The left and the top, the size and the color of the marks on the paper.
const MARKS: [([f32; 2], f32, &str); 5] = [
    ([24.0, 196.0], 74.0, "#ef476f"),
    ([142.0, 214.0], 56.0, "#ffb703"),
    ([260.0, 190.0], 84.0, "#06d6a0"),
    ([402.0, 216.0], 52.0, "#118ab2"),
    ([506.0, 194.0], 78.0, "#8338ec"),
];

#[component]
pub fn Lens() -> RsxNode {
    let (theme, _) = use_theme();
    let depth = use_state(|| 36.0_f64);
    let refraction = use_state(|| 100.0_f64);
    let dispersion = use_state(|| 40.0_f64);
    let highlight = use_state(|| 80.0_f64);
    let light = use_state(|| -45.0_f64);
    let blur = use_state(|| 0.0_f64);
    let position = use_state(|| (150.0_f32, 58.0_f32));
    // From the corner of the glass to the pointer, while it is held.
    let held = use_state(|| None::<(f32, f32)>);
    let (x, y) = position.get();
    let (grab, holding, release) = (held.clone(), held.binding(), held.clone());
    let part = |percent: f64| percent as f32 / 100.0;
    let glass = Glass::new()
        .depth(Length::px(depth.get() as f32))
        .refraction(part(refraction.get()))
        .dispersion(part(dispersion.get()))
        .highlight(part(highlight.get()))
        .light(Angle::deg(light.get() as f32));
    let marks = MARKS.map(|([left, top], size, color)| {
        rsx! {
            <Element key={color} style={{
                position: Position::absolute().left(Length::px(left)).top(Length::px(top)),
                width: Length::px(size),
                height: Length::px(size),
                background: Color::hex(color),
                border_radius: BorderRadius::uniform(Length::percent(50.0)),
            }} />
        }
    });
    rsx! {
        <Example>
            <Settings>
                <Amount property="depth" unit=" px" min={0.0} max={65.0} binding={depth.binding()} />
                <Amount property="refraction" unit=" %" min={0.0} max={150.0} binding={refraction.binding()} />
                <Amount property="dispersion" unit=" %" min={0.0} max={100.0} binding={dispersion.binding()} />
                <Amount property="highlight" unit=" %" min={0.0} max={100.0} binding={highlight.binding()} />
                <Amount property="light" unit="°" min={-180.0} max={180.0} binding={light.binding()} />
                <Amount property="Backdrop::blur" unit=" px" min={0.0} max={20.0} binding={blur.binding()} />
            </Settings>
            <Element style={{
                width: Length::px(PAPER[0]),
                max_width: Length::percent(100.0),
                height: Length::px(PAPER[1]),
                background: Color::hex("#fbf6ea"),
                border_radius: theme.radius.md,
                color: Color::hex("#22304a"),
                font_size: 18,
            }}>
                <Element style={{
                    width: Length::percent(100.0),
                    layout: Layout::flow().column(),
                    padding: Padding::uniform(theme.spacing.lg),
                }}>
                    <Text>{LETTER}</Text>
                </Element>
                {marks.to_vec()}
                <Element
                    style={{
                        position: Position::absolute().left(Length::px(x)).top(Length::px(y)),
                        width: Length::px(LENS[0]),
                        height: Length::px(LENS[1]),
                        border_radius: BorderRadius::uniform(Length::px(LENS[1] / 2.0)),
                        box_shadow: vec![
                            BoxShadow::new().color(Color::rgba(20, 30, 60, 70)).offset_y(8.0).blur(22.0),
                        ],
                        backdrop: [
                            Backdrop::blur(Length::px(blur.get() as f32)),
                            Backdrop::glass(glass),
                        ],
                        cursor: if held.get().is_some() { Cursor::Grabbing } else { Cursor::Grab },
                    }}
                    on_pointer_down={move |event: &mut PointerDownEvent| {
                        let pointer = &event.pointer;
                        grab.set(Some((pointer.viewport_x - x, pointer.viewport_y - y)));
                        event.meta.request_pointer_capture();
                    }}
                    on_pointer_move={move |event: &mut PointerMoveEvent| {
                        let pointer = &event.pointer;
                        let Some((dx, dy)) = holding.get_committed().filter(|_| pointer.buttons.left) else {
                            return;
                        };
                        position.set((
                            (pointer.viewport_x - dx).clamp(0.0, PAPER[0] - LENS[0]),
                            (pointer.viewport_y - dy).clamp(0.0, PAPER[1] - LENS[1]),
                        ));
                    }}
                    on_pointer_up={move |_: &mut PointerUpEvent| release.set(None)}
                />
            </Element>
        </Example>
    }
}

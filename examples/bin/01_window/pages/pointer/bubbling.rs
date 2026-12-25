use crate::doc::{Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{Border, Color, ColorLike, Cursor, Layout, Length, Padding};
use crate::rfgui::ui::{ClickEvent, RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const BOXES: [&str; 3] = ["Outer", "Middle", "Inner"];

/// Three boxes inside each other that say who heard the last click.
#[component]
pub fn Bubbling() -> RsxNode {
    let (theme, _) = use_theme();
    let stops = use_state(|| 0_usize);
    // The last click, and the boxes that heard it.
    let heard = use_state(|| (0_u64, Vec::<&'static str>::new()));
    let stops_at_middle = stops.get() == 1;
    let names = heard.get().1;

    // From the innermost to the outermost.
    let boxes = BOXES.iter().rev().fold(None, |inner, &name| {
        let log = heard.clone();
        let ring: Box<dyn ColorLike> = if names.contains(&name) {
            theme.color.primary.base.clone()
        } else {
            Box::new(Color::transparent())
        };
        Some(rsx! {
            <Element
                style={{
                    layout: Layout::flow().column().no_wrap(),
                    gap: theme.spacing.sm,
                    padding: Padding::uniform(theme.spacing.md).x(theme.spacing.lg),
                    background: theme.color.state.hover.clone(),
                    border: Border::uniform(Length::px(2.0), ring.as_ref()),
                    border_radius: theme.radius.md,
                    cursor: Cursor::Pointer,
                }}
                on_click={move |event: &mut ClickEvent| {
                    let click = event.meta.event_id();
                    log.update(move |(last, names)| {
                        if *last != click {
                            *last = click;
                            names.clear();
                        }
                        names.push(name);
                    });
                    if name == "Middle" && stops_at_middle {
                        event.meta.stop_propagation();
                    }
                }}
            >
                <Text>{name}</Text>
                {inner}
            </Element>
        })
    });
    let summary = match names.as_slice() {
        [] => String::from("Nothing was clicked yet"),
        names => format!("Heard by: {}", names.join(", then ")),
    };
    rsx! {
        <Example>
            <Settings>
                <Choice property="stop_propagation in the middle box" options={vec!["off", "on"]} selected={stops.get()} on_pick={pick(&stops)} />
            </Settings>
            <Container layout={Layout::flow().row()}>
                {boxes}
            </Container>
            <Text>{summary}</Text>
        </Example>
    }
}

use crate::doc::{Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{Layout, Length};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Image, ImageFit, ImageSampling, ImageSource};

const SAMPLINGS: [(&str, ImageSampling); 2] = [
    ("Linear", ImageSampling::Linear),
    ("Nearest", ImageSampling::Nearest),
];

const INVADER: [&str; 8] = [
    "...##...", "..####..", ".######.", "##.##.##", "########", "..#..#..", ".#.##.#.", "#.#..#.#",
];

/// Four bytes per pixel, row by row.
fn invader() -> ImageSource {
    let pixels = INVADER.iter().flat_map(|row| row.bytes()).flat_map(|it| {
        if it == b'#' {
            [80, 200, 120, 255]
        } else {
            [24, 28, 36, 255]
        }
    });
    ImageSource::Rgba {
        width: 8,
        height: 8,
        pixels: pixels.collect(),
    }
}

#[component]
pub fn Pixels() -> RsxNode {
    let sampling = use_state(|| 1_usize);
    let source = use_state(invader).get();
    rsx! {
        <Example>
            <Settings>
                <Choice property="sampling" options={SAMPLINGS.map(|it| it.0).to_vec()} selected={sampling.get()} on_pick={pick(&sampling)} />
            </Settings>
            <Container layout={Layout::flow().row()}>
                <Image
                    source={source}
                    fit={ImageFit::Contain}
                    sampling={SAMPLINGS[sampling.get()].1}
                    style={{ width: Length::px(160.0), height: Length::px(160.0) }}
                />
            </Container>
        </Example>
    }
}

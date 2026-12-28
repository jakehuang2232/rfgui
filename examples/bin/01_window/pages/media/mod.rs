mod drawing;
mod failing;
mod fitting;
mod pixels;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use drawing::Drawing;
use failing::Failing;
use fitting::Fitting;
use pixels::Pixels;

pub const OUTLINE: [&str; 6] = [
    "Filling a box",
    "Until it is there",
    "Pictures from memory",
    "Drawings",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn MediaPage() -> RsxNode {
    rsx! {
        <Paragraph>
            "Use "
            <Code text="Image" />
            " for photos and screenshots, and "
            <Code text="Svg" />
            " for logos and diagrams. Both take the same style as any other element, so they can have borders, rounded corners and shadows."
        </Paragraph>
        <Section title="Filling a box">
            <Paragraph>
                <Code text="fit" />
                " says what to do when the box has other proportions than the picture. "
                <Code text="Contain" />
                " shows all of it, "
                <Code text="Cover" />
                " fills the box and cuts off the rest, and "
                <Code text="Fill" />
                " stretches it."
            </Paragraph>
            <Fitting />
            <Paragraph>
                "Given only a width or only a height, an image takes the other one from its own proportions."
            </Paragraph>
        </Section>
        <Section title="Until it is there">
            <Paragraph>
                "Files are read and decoded in the background, and the window stays responsive. Until then the image shows what is in its "
                <Code text="loading" />
                " prop, and if the file cannot be read, what is in "
                <Code text="error" />
                "."
            </Paragraph>
            <Failing />
        </Section>
        <Section title="Pictures from memory">
            <Paragraph>
                "An image can also be made from pixels that your program computed. This one has eight by eight of them. "
                <Code text="sampling" />
                " says how they are enlarged: blended into each other, or as sharp squares."
            </Paragraph>
            <Pixels />
        </Section>
        <Section title="Drawings">
            <Paragraph>
                "An SVG is drawn anew for the size it is shown at, so its edges stay sharp at any size and on any display. Text in it uses the same fonts as "
                <Code text="Text" />
                "."
            </Paragraph>
            <Drawing />
        </Section>
        <Section title="Things to watch for">
            <Note title="Say how large it will be">
                <Paragraph>
                    "Without a size, an image has its own size in pixels. It is not known before the file is loaded, and everything around the image moves when it arrives."
                </Paragraph>
            </Note>
            <Note title="A source is a file, not an address">
                <Paragraph>
                    "The engine does not download images. Fetch them yourself, and hand over the pixels."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Icons} />
                " has the small pictures for buttons and menus. "
                <PageLink page={Page::CustomGpu} />
                " draws with a shader of your own."
            </Paragraph>
        </Section>
    }
}

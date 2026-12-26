mod aligning;
mod emphasis;
mod reading;
mod wrapping;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};
use aligning::Aligning;
use emphasis::Emphasis;
use reading::Reading;
use wrapping::Wrapping;

pub const OUTLINE: [&str; 7] = [
    "Try it",
    "Italic, lines and spacing",
    "Where lines break",
    "Left, center and right",
    "Fonts",
    "Things to watch for",
    "Related pages",
];

#[component]
pub fn TextPage() -> RsxNode {
    rsx! {
        <Paragraph>
            "Use "
            <Code text="Text" />
            " for what the user reads: labels, headings, whole paragraphs. It shows one run of text in one style, in any script. Several of them in an inline container make up a paragraph with different styles."
        </Paragraph>
        <Section title="Try it">
            <Paragraph>
                <Code text="line_height" />
                " is a multiple of the font size. Around 1.2 suits labels, and 1.5 is easier to read in long paragraphs."
            </Paragraph>
            <Reading />
        </Section>
        <Section title="Italic, lines and spacing">
            <Paragraph>
                <Code text="font_variant" />
                " makes text italic, draws a line under or through it, and moves its letters apart. A "
                <Code text="FontVariant" />
                " holds all of these, and replaces the one the text would inherit as a whole."
            </Paragraph>
            <Emphasis />
        </Section>
        <Section title="Where lines break">
            <Paragraph>
                "Text breaks where its container ends, at the places its script allows: between words in English, between almost any two characters in Chinese and Japanese. An emoji made of several parts stays whole. With "
                <Code text="TextWrap::NoWrap" />
                " everything stays on one line, and what does not fit is cut off. Add "
                <Code text="FontVariant::ellipsis" />
                " to end that line with an ellipsis."
            </Paragraph>
            <Wrapping />
        </Section>
        <Section title="Left, center and right">
            <Paragraph>
                <Code text="text_align" />
                " says where the lines of a paragraph start and end."
            </Paragraph>
            <Aligning />
        </Section>
        <Section title="Fonts">
            <Paragraph>
                <Code text="font" />
                " takes the names of font families, the preferred one first. A character that is missing in one is taken from the next, and in the end from the fonts of the system. "
                <Code text="register_font_bytes" />
                " adds a font that comes with your app."
            </Paragraph>
        </Section>
        <Section title="Things to watch for">
            <Note title="Text is as large as its lines">
                <Paragraph>
                    "It has no size, no background and no padding of its own. Put it into an element for those."
                </Paragraph>
            </Note>
            <Note title="Alignment needs a box">
                <Paragraph>
                    "Inside an inline container, which is the default, the container lays out the lines, and "
                    <Code text="text_align" />
                    " does nothing. Give the container a flow or flex layout."
                </Paragraph>
            </Note>
            <Note title="The container decides about the ellipsis">
                <Paragraph>
                    "It ends a line, and in an inline container the lines are those of the container. Set "
                    <Code text="text_wrap" />
                    " and the ellipsis there, not on a text in it."
                </Paragraph>
            </Note>
            <Note title="Text cannot be selected">
                <Paragraph>
                    "For something that people will want to copy, use a "
                    <Code text="TextArea" />
                    " that is read-only."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::Inline} />
                " mixes text with elements in one paragraph. "
                <PageLink page={Page::TextEditing} />
                " is about text that the user can change."
            </Paragraph>
        </Section>
    }
}

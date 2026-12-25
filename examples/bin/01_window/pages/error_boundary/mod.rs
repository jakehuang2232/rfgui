#[cfg(not(target_arch = "wasm32"))]
mod handler_panic;
#[cfg(not(target_arch = "wasm32"))]
mod render_panic;

use crate::doc::{Code, Note, PageLink, Paragraph, Section};
use crate::page::Page;
use crate::rfgui::ui::{RsxNode, component, rsx};

pub const OUTLINE: [&str; 4] = [
    "When a render fails",
    "When a handler fails",
    "Things to watch for",
    "Related pages",
];

#[cfg(not(target_arch = "wasm32"))]
fn examples() -> (RsxNode, RsxNode) {
    use handler_panic::HandlerPanic;
    use render_panic::RenderPanic;
    (rsx! { <RenderPanic /> }, rsx! { <HandlerPanic /> })
}

/// A panic aborts a WebAssembly build, so trying these would stop the app.
#[cfg(target_arch = "wasm32")]
fn examples() -> (RsxNode, RsxNode) {
    let desktop_only = || {
        rsx! {
            <Note title="Only in the desktop app">
                <Paragraph>
                    "This example panics on purpose, which would end the whole app in a browser. Run "
                    <Code text="cargo run -r -p examples --bin 01_window" />
                    " to try it."
                </Paragraph>
            </Note>
        }
    };
    (desktop_only(), desktop_only())
}

#[component]
pub fn ErrorBoundaryPage() -> RsxNode {
    let (render, handler) = examples();
    rsx! {
        <Paragraph>
            Put an error boundary around a part that may fail, such as a chart of data you do not control. If that part panics while rendering, the rest of the window stays as it is.
        </Paragraph>
        <Section title="When a render fails">
            <Paragraph>
                "The boundary takes the part that panicked out of the window and shows its "
                <Code text="fallback" />
                " there. The fallback can read the message of the panic, and reset the boundary to try again."
            </Paragraph>
            {render}
        </Section>
        <Section title="When a handler fails">
            <Paragraph>
                "Event handlers, timers and state updates do not need a boundary. One that panics is cut short and reported in the terminal, and the window carries on."
            </Paragraph>
            {handler}
        </Section>
        <Section title="Things to watch for">
            <Note title="Fix the cause before trying again">
                <Paragraph>
                    "A reset renders the same part once more. If it is given the same data, it fails the same way. With a "
                    <Code text="reset_key" />
                    " the boundary resets by itself when the data changes."
                </Paragraph>
            </Note>
            <Note title="State inside is lost">
                <Paragraph>
                    "The components that failed are removed, and their state with them. After a reset they start over."
                </Paragraph>
            </Note>
            <Note title="Not in the browser">
                <Paragraph>
                    "A boundary catches a panic by unwinding the stack. WebAssembly builds abort on a panic instead, and so does any build with "
                    <Code text="panic = abort" />
                    "."
                </Paragraph>
            </Note>
        </Section>
        <Section title="Related pages">
            <Paragraph>
                <PageLink page={Page::State} />
                " explains how long state lasts. "
                <PageLink page={Page::Lifecycle} />
                " shows how to clean up when a component leaves."
            </Paragraph>
        </Section>
    }
}

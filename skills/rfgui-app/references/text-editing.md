# Text that is edited

For one line of input, use `TextField` of `rfgui-components`. `TextArea` is for longer text, and for text of which parts look different.

- `binding` takes the state of a `String`. The control changes it by itself.
- It takes several lines and wraps them. `multiline={false}` and `auto_wrap={false}` turn that off.
- Its `style` is that of the text, with the `flex` of the box. Put a size limit, a background, a border and padding on an `Element` around it.
- It scrolls by itself once it is higher than the room it has: `flex: flex().grow(1.0)` in a flex column with a height.
- Copying, undo and composing with an input method work without any code.

## Parts with a look of their own

`on_render` gets the text and says how parts of it are shown. It never changes the text.

| Want | Use |
| --- | --- |
| Color, highlight, underline or make text clickable | `text.range(from..to).style(style! { ... })` |
| Show something else in place of text, such as a chip or an icon | `text.atom(from..to, rsx! { ... })` |

```rust
use rfgui::style;
use rfgui::style::{BorderRadius, Length, Padding};
use rfgui::ui::{RsxNode, component, on_text_area_render, rsx, use_state};
use rfgui::view::base_component::TextAreaRenderString;
use rfgui::view::{Element, Text, TextArea};
use rfgui_components::use_theme;

/// The words of `text`, with the characters that each takes.
fn words(text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut at = 0;
    text.split(char::is_whitespace)
        .map(|word| {
            let from = at;
            at += word.chars().count() + 1;
            (from..at - 1, word.to_string())
        })
        .filter(|(_, word)| !word.is_empty())
        .collect()
}

/// Colors every `#tag` and shows every `@name` as a chip.
#[component]
fn Message() -> RsxNode {
    let (theme, _) = use_theme();
    let text = use_state(|| "Ask @kim about the #garden".to_string());
    let tag = theme.color.primary.base.clone();
    let chip = theme.color.layer.raised.clone();
    let show = on_text_area_render(move |text: &mut TextAreaRenderString| {
        for (range, word) in words(text.content()) {
            if word.starts_with('#') {
                text.range(range).style(style! { color: tag.clone() });
            } else if let Some(name) = word.strip_prefix('@') {
                text.atom(range, rsx! {
                    <Element style={{
                        background: chip.clone(),
                        border_radius: BorderRadius::uniform(Length::px(4.0)),
                        padding: Padding::uniform(Length::Zero).x(Length::px(4.0)),
                    }}>
                        <Text>{name.to_string()}</Text>
                    </Element>
                });
            }
        }
    });
    rsx! { <TextArea binding={text.binding()} on_render={show} /> }
}
```

- **Positions count characters, not bytes.** Do not pass what `str::find` or a regex returns. Convert it with `text[..byte].chars().count()`, or in one pass over the text if there are many.
- A `range` always shows the text as it is. The caret goes through it, and it can be edited. An `atom` counts as one character: the caret stops before and after it, and deleting takes all of it.
- Both may hold line breaks. A `range` goes on over the lines as one element. Everything in an `atom` is one thing on one line.
- Where two overlap, the first one added wins. The other stays plain text, with a warning in the output.
- An `atom` may hold `Element`, `Text` and the other tags of `rfgui::view`, but no components. The handler runs during layout, so it cannot call hooks. Take what it needs, such as the colors of the theme, into the closure.
- A `range` with only a color, font, font size, weight, variant or line height costs little more than plain text, also thousands of them. A background, padding, a size, a `hover` style or a handler gives it a box, which is a real element. Use those where the look needs them, not for every word of a long text.
- `on_render` runs again at least for each change of the text. Go through the text once in it, not once for each range.

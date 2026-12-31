//! The color as text and numbers.
use super::edit::Edit;
use super::entry::{Entry, EntryUse};
use super::hsv::Hsv;
use crate::{Select, use_theme};
use rfgui::style::{Color, Layout, Length};
use rfgui::ui::{RsxNode, component, rsx, use_state};
use rfgui::view::Element;
use std::rc::Rc;

/// How a [`ColorPicker`](crate::ColorPicker) writes the color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ColorFormat {
    /// Such as `#409CD9`. Typing or pasting also takes 3, 4 and 8 digits, and
    /// goes without the `#`.
    Hex,
    /// Red, green and blue, from 0 to 255.
    Rgb,
    /// Hue in degrees, saturation and lightness in percent.
    Hsl,
    /// Hue in degrees, saturation and brightness in percent.
    Hsv,
}

impl ColorFormat {
    pub(super) const ALL: [Self; 4] = [Self::Hex, Self::Rgb, Self::Hsl, Self::Hsv];

    fn name(self) -> &'static str {
        match self {
            Self::Hex => "HEX",
            Self::Rgb => "RGB",
            Self::Hsl => "HSL",
            Self::Hsv => "HSV",
        }
    }

    fn channels(self) -> &'static [Channel] {
        const HUE: Channel = Channel::new("H", "Hue", 360.0);
        const SATURATION: Channel = Channel::new("S", "Saturation", 100.0);
        match self {
            Self::Hex => &[],
            Self::Rgb => {
                const {
                    &[
                        Channel::new("R", "Red", 255.0),
                        Channel::new("G", "Green", 255.0),
                        Channel::new("B", "Blue", 255.0),
                    ]
                }
            }
            Self::Hsl => const { &[HUE, SATURATION, Channel::new("L", "Lightness", 100.0)] },
            Self::Hsv => const { &[HUE, SATURATION, Channel::new("V", "Brightness", 100.0)] },
        }
    }

    fn read(self, color: Hsv) -> [f32; 3] {
        match self {
            Self::Hex | Self::Rgb => color.rgb().map(|channel| channel * 255.0),
            Self::Hsl => {
                let [saturation, lightness] = color.hsl();
                [color.hue, saturation * 100.0, lightness * 100.0]
            }
            Self::Hsv => [color.hue, color.saturation * 100.0, color.value * 100.0],
        }
    }

    /// `color` with one of the channels changed.
    fn write(self, color: Hsv, channel: usize, value: f32) -> Hsv {
        let mut channels = self.read(color);
        channels[channel] = value;
        let [a, b, c] = channels;
        let (hue, share) = (a.rem_euclid(360.0), [b / 100.0, c / 100.0]);
        match self {
            Self::Hex | Self::Rgb => {
                let [r, g, b] = channels.map(|channel| channel.round() as u8);
                color.following(Color::rgb(r, g, b))
            }
            Self::Hsl => Hsv { hue, ..color }.with_hsl(share),
            Self::Hsv => Hsv {
                hue,
                saturation: share[0],
                value: share[1],
            },
        }
    }
}

#[derive(Clone, Copy)]
struct Channel {
    caption: &'static str,
    name: &'static str,
    max: f32,
}

impl Channel {
    const fn new(caption: &'static str, name: &'static str, max: f32) -> Self {
        Self { caption, name, max }
    }
}

/// As the hex format writes it.
pub(super) fn hex(color: Color) -> String {
    let [r, g, b, _] = color.to_rgba_u8();
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// The channels, and the alpha if there is one.
fn parse_hex(text: &str) -> Option<([u8; 3], Option<u8>)> {
    let digits = text.trim();
    let digits = digits.strip_prefix('#').unwrap_or(digits);
    let nibbles: Option<Vec<u8>> = (digits.chars())
        .map(|digit| digit.to_digit(16).map(|digit| digit as u8))
        .collect();
    match nibbles?[..] {
        [r, g, b] => Some(([r, g, b].map(|digit| digit * 17), None)),
        [r, g, b, a] => Some(([r, g, b].map(|digit| digit * 17), Some(a * 17))),
        [r, s, g, h, b, c] => Some(([r * 16 + s, g * 16 + h, b * 16 + c], None)),
        [r, s, g, h, b, c, a, d] => Some(([r * 16 + s, g * 16 + h, b * 16 + c], Some(a * 16 + d))),
        _ => None,
    }
}

fn parse_number(text: &str, max: f32) -> Option<f32> {
    let digits = text.trim().trim_end_matches(['%', '°']);
    let number: f32 = digits.trim_end().parse().ok()?;
    number.is_finite().then(|| number.clamp(0.0, max))
}

fn format_name(format: &ColorFormat, _: usize) -> String {
    format.name().into()
}

fn format_value(format: &ColorFormat, _: usize) -> ColorFormat {
    *format
}

#[component]
pub(super) fn Fields(edit: &Edit, formats: &[ColorFormat], alpha: bool) -> RsxNode {
    let theme = use_theme().0;
    let first = formats.first().copied().unwrap_or(ColorFormat::Hex);
    let chosen = use_state(|| first).binding();
    let format = Some(chosen.get()).filter(|format| formats.contains(format));
    let format = format.unwrap_or(first);
    let with_alpha = alpha;

    let mut entries = Vec::new();
    if format == ColorFormat::Hex {
        let writing = edit.clone();
        entries.push(EntryUse {
            caption: "Hex",
            name: "Hex",
            text: hex(edit.color),
            write: Rc::new(move |text, done| {
                let Some(([r, g, b], alpha)) = parse_hex(text) else {
                    return;
                };
                // The first digits of a longer one are one as well.
                if !done && text.trim().trim_start_matches('#').len() < 6 {
                    return;
                }
                match alpha.filter(|_| with_alpha) {
                    Some(alpha) => writing.set(Color::rgba(r, g, b, alpha)),
                    None => writing.change(|color| color.following(Color::rgb(r, g, b))),
                }
            }),
            step: None,
        });
    }
    let values = format.read(edit.hsv);
    for (index, channel) in format.channels().iter().copied().enumerate() {
        let (writing, stepping) = (edit.clone(), edit.clone());
        entries.push(EntryUse {
            caption: channel.caption,
            name: channel.name,
            text: values[index].round().to_string(),
            write: Rc::new(move |text, _| {
                if let Some(value) = parse_number(text, channel.max) {
                    writing.change(|color| format.write(color, index, value));
                }
            }),
            step: Some(Rc::new(move |by| {
                stepping.change(|color| {
                    let value = format.read(color)[index].round() + by;
                    format.write(color, index, value.clamp(0.0, channel.max))
                });
                stepping.end();
            })),
        });
    }
    if with_alpha {
        let percent = |alpha: u8| (f32::from(alpha) / 2.55).round();
        let of_percent = |percent: f32| (percent.clamp(0.0, 100.0) * 2.55).round() as u8;
        let (writing, stepping) = (edit.clone(), edit.clone());
        entries.push(EntryUse {
            caption: "A %",
            name: "Opacity in percent",
            text: percent(edit.alpha()).to_string(),
            write: Rc::new(move |text, _| {
                if let Some(value) = parse_number(text, 100.0) {
                    writing.change_alpha(|_| of_percent(value));
                }
            }),
            step: Some(Rc::new(move |by| {
                stepping.change_alpha(|alpha| of_percent(percent(alpha) + by));
                stepping.end();
            })),
        });
    }
    let entries: Vec<_> = (entries.into_iter())
        .map(|of| {
            let grow = if of.name == "Hex" { 3.0 } else { 1.0 };
            let key = format!("{} {}", format.name(), of.name);
            rsx! { <Entry key={key} edit={edit.clone()} of={of} grow={grow} /> }
        })
        .collect();

    let choice = (formats.len() > 1).then(|| {
        rsx! {
            <Element disabled={edit.disabled} style={{ width: Length::px(84.0) }}>
                <Select::<ColorFormat, ColorFormat>
                    accessible_name="Format"
                    data={formats.to_vec()}
                    to_label={format_name as fn(&ColorFormat, usize) -> String}
                    to_value={format_value as fn(&ColorFormat, usize) -> ColorFormat}
                    value={chosen}
                />
            </Element>
        }
    });
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            layout: Layout::flex().row(),
            gap: theme.spacing.xs,
            font_size: theme.typography.size.sm,
            color: theme.color.text.primary.clone(),
        }}>
            {choice}
            {entries}
        </Element>
    }
}

#[cfg(test)]
mod tests;

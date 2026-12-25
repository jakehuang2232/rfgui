//! Reads what a Linux or BSD desktop says about the user's settings.
use rfgui::app::WindowTheme;
use rfgui::platform::PlatformInfo;
use rfgui::style::Color;

/// Without an entry the desktop did not say.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct DesktopSettings {
    dark: Option<bool>,
    reduce_motion: Option<bool>,
    more_contrast: Option<bool>,
    accent: Option<Color>,
}

impl DesktopSettings {
    /// Takes the answer of the settings portal as `dbus-send` prints it: a key
    /// on a line of its own, then its value with the types in front.
    pub(crate) fn parse(answer: &str) -> Self {
        let mut settings = Self::default();
        let mut key = "";
        let mut accent = Vec::new();
        for line in answer.lines() {
            let line = line.trim();
            if let Some(name) = line.strip_prefix("string \"") {
                key = name.trim_end_matches('"');
                continue;
            }
            let value = line.rsplit(' ').next().unwrap_or_default();
            match key {
                "color-scheme" if line.contains("uint32") => {
                    settings.dark = Some(value == "1");
                }
                "contrast" if line.contains("uint32") => {
                    settings.more_contrast = Some(value == "1");
                }
                "reduced-motion" if line.contains("uint32") => {
                    settings.reduce_motion = Some(value == "1");
                }
                // Older portals only have what GNOME calls it.
                "enable-animations" if line.contains("boolean") => {
                    settings.reduce_motion.get_or_insert(value == "false");
                }
                "accent-color" if line.contains("double") => {
                    accent.extend(value.parse::<f64>().ok());
                }
                _ => {}
            }
        }
        // Numbers outside of the range mean that there is none.
        if let [red, green, blue] = accent[..]
            && accent.iter().all(|part| (0. ..=1.).contains(part))
        {
            let [red, green, blue] = [red, green, blue].map(|part| (part * 255.).round() as u8);
            settings.accent = Some(Color::rgb(red, green, blue));
        }
        settings
    }

    pub(crate) fn store(&self, info: &mut PlatformInfo) {
        if let Some(dark) = self.dark {
            info.theme = if dark {
                WindowTheme::Dark
            } else {
                WindowTheme::Light
            };
        }
        info.reduce_motion = self.reduce_motion.unwrap_or_default();
        info.high_contrast = self.more_contrast.unwrap_or_default();
        info.accent_color = self.accent;
    }
}

/// The languages for messages, in the order that gettext tries them.
pub(crate) fn languages(variable: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let set = |name| variable(name).filter(|value| !value.is_empty());
    let Some(locale) = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(set) else {
        return Vec::new();
    };
    let list = set("LANGUAGE").unwrap_or_default();
    let mut languages = Vec::new();
    for name in list.split(':').chain([&*locale]) {
        // As in `zh_TW.UTF-8` or `ca_ES@valencia`.
        let name = name.split(['.', '@']).next().unwrap_or_default();
        let name = name.replace('_', "-");
        if !matches!(&*name, "" | "C" | "POSIX") && !languages.contains(&name) {
            languages.push(name);
        }
    }
    languages
}

#[cfg(test)]
mod tests;

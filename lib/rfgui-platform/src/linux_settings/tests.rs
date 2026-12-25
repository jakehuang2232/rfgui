use super::*;

const ANSWER: &str = r#"method return time=1766700000.1 sender=:1.30 -> destination=:1.200 serial=100 reply_serial=2
   array [
      dict entry(
         string "org.freedesktop.appearance"
         array [
            dict entry(
               string "color-scheme"
               variant                   uint32 1
            )
            dict entry(
               string "accent-color"
               variant                   struct {
                     double 0.2
                     double 0.4
                     double 1
                  }
            )
            dict entry(
               string "contrast"
               variant                   uint32 0
            )
         ]
      )
      dict entry(
         string "org.gnome.desktop.interface"
         array [
            dict entry(
               string "enable-animations"
               variant                   boolean false
            )
         ]
      )
   ]
"#;

#[test]
fn the_desktop_tells_its_settings() {
    let mut info = PlatformInfo::default();
    DesktopSettings::parse(ANSWER).store(&mut info);
    assert_eq!(info.theme, WindowTheme::Dark);
    assert_eq!(info.accent_color, Some(Color::rgb(51, 102, 255)));
    assert!(info.reduce_motion && !info.high_contrast);
    let none = ANSWER.replace("double 0.2", "double -1");
    assert_eq!(DesktopSettings::parse(&none).accent, None);
}

#[test]
fn languages_follow_gettext() {
    let read = |variables: &[(&str, &str)]| {
        languages(|name| {
            let mut found = variables.iter().filter(|(key, _)| *key == name);
            found.next().map(|(_, value)| value.to_string())
        })
    };
    let set = [("LANG", "zh_TW.UTF-8"), ("LANGUAGE", "zh_TW:en_US:en")];
    assert_eq!(read(&set), ["zh-TW", "en-US", "en"]);
    assert_eq!(read(&[("LANG", "de_DE@euro"), ("LC_ALL", "")]), ["de-DE"]);
    assert!(read(&[("LANG", "C.UTF-8")]).is_empty());
}

use super::*;

#[test]
fn hex_takes_every_common_length() {
    let orange = [255, 136, 0];
    assert_eq!(parse_hex(" #F80 "), Some((orange, None)));
    assert_eq!(parse_hex("f808"), Some((orange, Some(136))));
    assert_eq!(parse_hex("#ff8800"), Some((orange, None)));
    assert_eq!(parse_hex("FF880080"), Some((orange, Some(128))));
    for wrong in ["", "#", "#ff88", "#ff880", "#gg8800", "tomato"] {
        let taken = parse_hex(wrong).is_some();
        assert_eq!(taken, wrong == "#ff88", "{wrong}");
    }
}

#[test]
fn every_format_reads_what_it_wrote() {
    let color = Hsv {
        hue: 210.0,
        saturation: 0.6,
        value: 0.8,
    };
    for format in ColorFormat::ALL {
        for (index, channel) in format.channels().iter().enumerate() {
            let value = (channel.max * 0.4).round();
            let read = format.read(format.write(color, index, value));
            assert!((read[index] - value).abs() < 0.01, "{format:?} {read:?}");
        }
    }
    // Black and white have less to say than the numbers that led there.
    let black = ColorFormat::Hsl.write(color, 2, 0.0);
    assert_eq!((black.hue, black.value), (210.0, 0.0));
    let back = ColorFormat::Hsv.write(black, 2, 80.0);
    assert!((back.saturation - 0.6).abs() < 1e-4);
    assert_eq!(
        ColorFormat::Hsl.read(Hsv::of(Color::rgb(255, 0, 0))),
        [0.0, 100.0, 50.0]
    );
}

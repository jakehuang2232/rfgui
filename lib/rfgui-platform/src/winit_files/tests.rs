use super::*;

fn reports(drag: &mut FileDrag, x: f32) -> Vec<String> {
    let reports = drag.take_reports((x, 0.)).into_iter();
    let names = |files: Vec<FileHandle>| {
        let names: Vec<_> = files.iter().map(|file| file.name().to_owned()).collect();
        names.join(" ")
    };
    reports
        .map(|report| match report {
            PlatformFileDrag::Over { position, files } => {
                format!("over {} {}", position.0, names(files))
            }
            PlatformFileDrag::Leave => "leave".into(),
            PlatformFileDrag::Drop { position, files } => {
                format!("drop {} {}", position.0, names(files))
            }
        })
        .collect()
}

#[test]
fn files_of_one_drag_arrive_together() {
    let mut drag = FileDrag::default();
    for name in ["/tmp/a", "/tmp/b"] {
        drag.event(&WindowEvent::HoveredFile(name.into()));
    }
    assert_eq!(reports(&mut drag, 1.), ["over 1 a b"]);
    assert!(reports(&mut drag, 1.).is_empty());
    assert_eq!(reports(&mut drag, 2.), ["over 2 a b"]);
    for name in ["/tmp/a", "/tmp/b"] {
        drag.event(&WindowEvent::DroppedFile(name.into()));
    }
    assert_eq!(reports(&mut drag, 3.), ["drop 3 a b"]);
    assert!(!drag.has_news());

    drag.event(&WindowEvent::HoveredFile("/tmp/c".into()));
    assert_eq!(reports(&mut drag, 4.), ["over 4 c"]);
    drag.event(&WindowEvent::HoveredFileCancelled);
    assert_eq!(reports(&mut drag, 4.), ["leave"]);
    assert!(!drag.has_news());
}

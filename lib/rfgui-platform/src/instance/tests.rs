use super::*;
use std::sync::mpsc;

#[test]
fn a_second_start_reaches_the_first_process() {
    let id = plain(&format!("rfgui test/{}", std::process::id()));
    let dir = std::env::temp_dir();
    let file = dir.join(format!("rfgui-instance-{}.txt", std::process::id()));
    std::fs::write(&file, "").unwrap();
    let start = Start::new(
        vec!["--flag".into(), "".into(), file.file_name().unwrap().into()],
        dir,
    );
    assert_eq!(start.files, std::slice::from_ref(&file));

    let Claim::Only(listener) = claim(&id, &start).unwrap() else {
        panic!("the name was free")
    };
    let (sender, received) = mpsc::channel();
    let name = serve(id.clone(), listener, move |start| {
        sender.send(start).unwrap()
    });
    for _ in 0..2 {
        assert!(matches!(claim(&id, &start), Ok(Claim::HandedOver)));
        assert_eq!(received.try_recv().unwrap(), start);
    }
    drop(name);
    assert!(matches!(claim(&id, &start), Ok(Claim::Only(_))));
    let _ = std::fs::remove_file(file);
}

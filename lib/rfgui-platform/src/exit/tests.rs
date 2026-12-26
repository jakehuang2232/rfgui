use crate::RunConfig;
use crate::instance::{self, is_answered};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LOG: &str = "RFGUI_TEST_RESTART_LOG";

/// Runs in processes of its own, which are this test again.
#[test]
fn a_restarted_app_takes_over_its_name() {
    if let Some(log) = std::env::var_os(LOG) {
        return run_app(log.into());
    }
    let log = std::env::temp_dir().join(format!("rfgui-restart-{}.txt", std::process::id()));
    let test = "exit::tests::a_restarted_app_takes_over_its_name";
    let first = Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact"])
        .env(LOG, &log)
        .stdout(Stdio::null())
        .status();
    assert!(first.unwrap().success());
    let expected = "start\nexit\nstart\nexit\n";
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut lines = String::new();
    while lines != expected && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
        lines = std::fs::read_to_string(&log).unwrap();
    }
    let _ = std::fs::remove_file(log);
    assert_eq!(lines, expected);
}

fn run_app(log: PathBuf) {
    let id = log.file_stem().unwrap().to_str().unwrap().to_owned();
    let write = move |line: &str| {
        let file = OpenOptions::new().create(true).append(true).open(&log);
        writeln!(file.unwrap(), "{line}").unwrap();
        std::fs::read_to_string(&log).unwrap().lines().count() == 1
    };
    let (name, on_exit) = (id.clone(), write.clone());
    let mut config = RunConfig {
        single_instance: Some(id),
        on_exit: Some(Box::new(move || {
            // A start would be lost now.
            assert!(!is_answered(&name));
            on_exit("exit");
        })),
        ..Default::default()
    };
    let (_, exit) = instance::enter(&mut config, || {}).expect("no other process has the name");
    exit.finish(write("start"));
}

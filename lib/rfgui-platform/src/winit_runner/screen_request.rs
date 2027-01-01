//! Keeps the screen on.
use std::process::{Child, Command, Stdio};

/// A tool of the desktop holds the request for as long as the program it starts
/// runs. That is `cat`, which ends when our side of its input closes, so also
/// when this process dies.
pub(crate) struct ScreenRequest(Option<Child>);

const REASON: &str = "The user watches the screen";

/// GNOME does not listen to what the others do.
fn with_gnome() -> Command {
    let mut command = Command::new("gnome-session-inhibit");
    command.args(["--inhibit", "idle", "--reason", REASON, "cat"]);
    command
}

fn with_systemd() -> Command {
    let mut command = Command::new("systemd-inhibit");
    command.args(["--what=idle", "--why", REASON, "cat"]);
    command
}

impl ScreenRequest {
    pub(crate) fn new() -> Self {
        let start = |mut command: Command| {
            let command = command.stdin(Stdio::piped());
            let command = command.stdout(Stdio::null()).stderr(Stdio::null());
            command.spawn().ok()
        };
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let is_gnome = desktop.split(':').any(|name| name == "GNOME");
        let gnome = is_gnome.then(|| start(with_gnome())).flatten();
        Self(gnome.or_else(|| start(with_systemd())))
    }
}

impl Drop for ScreenRequest {
    fn drop(&mut self) {
        if let Some(mut tool) = self.0.take() {
            drop(tool.stdin.take());
            let _ = tool.kill();
            let _ = tool.wait();
        }
    }
}

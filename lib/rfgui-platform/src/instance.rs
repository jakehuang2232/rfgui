//! What the user starts the app with, and keeping it to one process that all
//! of them reach.
use crate::config::RunConfig;
use crate::exit::Exit;
use rfgui::app::Launch;
use rfgui::platform::FileHandle;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as system;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;

/// How long a second process waits for the first, which may still start.
const PATIENCE: Duration = Duration::from_secs(3);
/// Longer than any command line.
const LONGEST: u32 = 16 << 20;

/// A start of the app, in a form that crosses threads.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Start {
    pub args: Vec<OsString>,
    pub working_dir: PathBuf,
    pub files: Vec<PathBuf>,
}

impl Start {
    fn of_this_process() -> Self {
        let dir = std::env::current_dir().unwrap_or_default();
        Self::new(std::env::args_os().skip(1).collect(), dir)
    }

    fn new(args: Vec<OsString>, working_dir: PathBuf) -> Self {
        let files = (args.iter())
            .filter(|arg| !arg.is_empty())
            .map(|arg| working_dir.join(arg))
            .filter(|path| path.exists())
            .collect();
        Self {
            args,
            working_dir,
            files,
        }
    }

    pub(crate) fn launch(self) -> Launch {
        Launch {
            args: self.args,
            working_dir: self.working_dir,
            files: self.files.into_iter().map(FileHandle::from).collect(),
        }
    }

    // No argument contains the zero that ends each part.
    fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for part in std::iter::once(self.working_dir.as_os_str())
            .chain(self.args.iter().map(OsString::as_os_str))
        {
            system::encode(part, &mut bytes);
        }
        bytes
    }

    fn decode(bytes: &[u8]) -> Self {
        let mut parts = system::decode(bytes).into_iter();
        let dir = parts.next().unwrap_or_default().into();
        Self::new(parts.collect(), dir)
    }
}

/// Starts of the app that no window has got yet.
pub(crate) type Starts = Arc<Mutex<Vec<Start>>>;

/// Returns `None` when the app runs already and has got this start.
/// `wake` runs on another thread for each later one.
pub(crate) fn enter(
    config: &mut RunConfig,
    wake: impl Fn() + Send + 'static,
) -> Option<(Starts, Exit)> {
    let start = Start::of_this_process();
    let starts = Starts::default();
    let mut name = None;
    if let Some(id) = &config.single_instance {
        let id = plain(id);
        match claim(&id, &start) {
            Ok(Claim::HandedOver) => return None,
            Ok(Claim::Only(listener)) => {
                let starts = starts.clone();
                name = serve(id, listener, move |start| {
                    starts.lock().unwrap().push(start);
                    wake();
                });
            }
            Err(error) => eprintln!("[warn] cannot tell whether {id} runs already: {error}"),
        }
    }
    if !start.args.is_empty() {
        starts.lock().unwrap().push(start);
    }
    Some((starts, Exit::new(name, config.on_exit.take())))
}

/// The part of `id` that every system takes as a name.
fn plain(id: &str) -> String {
    (id.chars())
        .map(|c| match c {
            '.' | '-' | '0'..='9' | 'A'..='Z' | 'a'..='z' => c,
            _ => '_',
        })
        .collect()
}

enum Claim {
    /// This is the one process. Others reach it once it listens.
    Only(system::Listener),
    /// Another one runs and has taken over the start of this one.
    HandedOver,
}

/// Become the one process of the app `id`, or hand `start` to the one that is.
/// On an error neither happened.
fn claim(id: &str, start: &Start) -> io::Result<Claim> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(listener) = system::listen(id)? {
            return Ok(Claim::Only(listener));
        }
        let sent = system::connect(id).and_then(|mut stream| send(&mut stream, start));
        match sent {
            Ok(()) => return Ok(Claim::HandedOver),
            Err(error) if Instant::now() >= deadline => return Err(error),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

const ANSWERS: u8 = 0;
const SILENT: u8 = 1;
const OVER: u8 = 2;

/// Being the one process of the app, which ends when this is dropped.
pub(crate) struct Name {
    id: String,
    phase: Arc<AtomicU8>,
    thread: JoinHandle<()>,
}

impl Name {
    /// Let other processes wait for the name, instead of taking over starts
    /// that no window will get.
    pub(crate) fn stop_answering(&self) {
        self.phase.store(SILENT, Ordering::Release);
    }
}

impl Drop for Name {
    fn drop(&mut self) {
        self.phase.store(OVER, Ordering::Release);
        let deadline = Instant::now() + PATIENCE;
        while !self.thread.is_finished() && Instant::now() < deadline {
            // The thread only looks when somebody connects.
            let _ = system::connect(&self.id);
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// Call `receive` on another thread for each later start of the app.
fn serve(
    id: String,
    listener: system::Listener,
    receive: impl Fn(Start) + Send + 'static,
) -> Option<Name> {
    let phase = Arc::new(AtomicU8::new(ANSWERS));
    let now = phase.clone();
    let run = move || {
        listener.serve(|stream| {
            if now.load(Ordering::Acquire) == ANSWERS
                && let Ok(start) = take(stream)
            {
                receive(start);
                let _ = stream.write_all(&[1]).and_then(|()| stream.flush());
            }
            now.load(Ordering::Acquire) != OVER
        });
    };
    let thread = std::thread::Builder::new().name("rfgui launches".into());
    match thread.spawn(run) {
        Ok(thread) => Some(Name { id, phase, thread }),
        Err(error) => {
            eprintln!("[warn] later starts of the app will not arrive: {error}");
            None
        }
    }
}

fn send(stream: &mut (impl Read + Write), start: &Start) -> io::Result<()> {
    let bytes = start.encode();
    stream.write_all(&(bytes.len() as u32).to_le_bytes())?;
    stream.write_all(&bytes)?;
    stream.flush()?;
    // The other process has it once it answers.
    stream.read_exact(&mut [0])
}

fn take(stream: &mut (impl Read + Write)) -> io::Result<Start> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    if length > LONGEST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; length as usize];
    stream.read_exact(&mut bytes)?;
    Ok(Start::decode(&bytes))
}

#[cfg(test)]
pub(crate) fn is_answered(id: &str) -> bool {
    let sent = system::connect(id).and_then(|mut stream| send(&mut stream, &Start::default()));
    sent.is_ok()
}

#[cfg(test)]
mod tests;

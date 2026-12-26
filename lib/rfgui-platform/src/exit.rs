//! What is left to do once every window has closed.
use crate::instance::Name;
use std::io;
use std::path::PathBuf;
use std::process::Command;

pub(crate) struct Exit {
    name: Option<Name>,
    on_exit: Option<Box<dyn FnOnce()>>,
    program: io::Result<PathBuf>,
}

impl Exit {
    /// Call it as the program starts, because an update can move its file.
    pub(crate) fn new(name: Option<Name>, on_exit: Option<Box<dyn FnOnce()>>) -> Self {
        Self {
            name,
            on_exit,
            program: program(),
        }
    }

    /// The process should end soon after.
    pub(crate) fn finish(self, restart: bool) {
        if let Some(name) = &self.name {
            name.stop_answering();
        }
        if let Some(on_exit) = self.on_exit {
            on_exit();
        }
        // The new process would hand its start over to this one.
        drop(self.name);
        if !restart {
            return;
        }
        let started = (self.program).and_then(|program| {
            Command::new(program)
                .args(std::env::args_os().skip(1))
                .spawn()
        });
        if let Err(error) = started {
            eprintln!("[warn] could not start the app again: {error}");
        }
    }
}

fn program() -> io::Result<PathBuf> {
    let program = std::env::current_exe()?;
    // It runs from a folder that goes away with the process. Programs started
    // from an AppImage inherit the variables.
    #[cfg(target_os = "linux")]
    if let Some(image) = std::env::var_os("APPIMAGE")
        && std::env::var_os("APPDIR").is_some_and(|dir| program.starts_with(dir))
    {
        return Ok(image.into());
    }
    Ok(program)
}

#[cfg(test)]
mod tests;

//! Files dragged in from another app. winit reports each file on its own,
//! once, and leaves out where they are.
use rfgui::platform::{FileHandle, PlatformFileDrag};
use std::path::PathBuf;
use winit::event::WindowEvent;

#[derive(Default)]
pub(crate) struct FileDrag {
    over: Vec<PathBuf>,
    dropped: Vec<PathBuf>,
    left: bool,
    /// Where the viewport last heard of them.
    reported: Option<(f32, f32)>,
}

impl FileDrag {
    pub(crate) fn event(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::HoveredFile(path) => self.over.push(path.clone()),
            WindowEvent::DroppedFile(path) => self.dropped.push(path.clone()),
            WindowEvent::HoveredFileCancelled => {
                self.over.clear();
                self.left = true;
            }
            _ => {}
        }
    }

    /// Whether to look for the pointer again soon.
    pub(crate) fn is_over(&self) -> bool {
        !self.over.is_empty()
    }

    pub(crate) fn has_news(&self) -> bool {
        self.left || self.is_over() || !self.dropped.is_empty()
    }

    /// What to tell the viewport, once all files of a batch have arrived.
    pub(crate) fn take_reports(&mut self, position: (f32, f32)) -> Vec<PlatformFileDrag> {
        let mut reports = Vec::new();
        if std::mem::take(&mut self.left) && self.reported.take().is_some() {
            reports.push(PlatformFileDrag::Leave);
        }
        if !self.dropped.is_empty() {
            self.over.clear();
            self.reported = None;
            let files = std::mem::take(&mut self.dropped);
            reports.push(PlatformFileDrag::Drop {
                position,
                files: files.into_iter().map(FileHandle::from).collect(),
            });
        } else if self.is_over() && self.reported.replace(position) != Some(position) {
            reports.push(PlatformFileDrag::Over {
                position,
                files: self.over.iter().cloned().map(FileHandle::from).collect(),
            });
        }
        reports
    }
}

#[cfg(test)]
mod tests;

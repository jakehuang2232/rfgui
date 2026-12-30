//! What DirectComposition shows in a window.
use rfgui::host::CompositionVisuals;
use std::ffi::c_void;
use std::ptr::NonNull;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows_core::{Interface, Result};

struct Tree {
    device: IDCompositionDevice,
    target: IDCompositionTarget,
}

/// The place in the window is only taken with the first visual, since a window
/// has just one, which the viewport may still be giving up.
pub(super) struct Visuals {
    window: HWND,
    tree: Option<Tree>,
    /// The last one that was created.
    visual: Option<IDCompositionVisual>,
}

impl Visuals {
    pub(super) fn new(window: HWND) -> Self {
        Self {
            window,
            tree: None,
            visual: None,
        }
    }

    fn open(window: HWND) -> Result<Tree> {
        // SAFETY: neither needs more than the window, which is an error if it
        // is gone. The pictures come from swap chains, so no device draws here.
        unsafe {
            let device: IDCompositionDevice = DCompositionCreateDevice2(None)?;
            let target = device.CreateTargetForHwnd(window, false)?;
            Ok(Tree { device, target })
        }
    }

    fn try_create(&mut self) -> Result<NonNull<c_void>> {
        let tree = match self.tree.take() {
            Some(tree) => tree,
            None => Self::open(self.window)?,
        };
        let tree = self.tree.insert(tree);
        // SAFETY: the device is valid.
        let visual = unsafe { tree.device.CreateVisual() }?;
        let visual = self.visual.insert(visual);
        Ok(NonNull::new(visual.as_raw()).expect("COM objects have an address"))
    }

    fn try_show(&self) -> Result<()> {
        let (Some(tree), Some(visual)) = (&self.tree, &self.visual) else {
            return Ok(());
        };
        // SAFETY: the visual was made by the same device.
        unsafe {
            tree.target.SetRoot(visual)?;
            tree.device.Commit()
        }
    }
}

// SAFETY: `visual` keeps what `create` returns until the next call replaces it.
unsafe impl CompositionVisuals for Visuals {
    fn create(&mut self) -> Option<NonNull<c_void>> {
        self.try_create()
            .inspect_err(|error| eprintln!("[warn] no visual for a new size: {error}"))
            .ok()
    }

    fn show(&mut self) {
        if let Err(error) = self.try_show() {
            eprintln!("[warn] could not show a new size: {error}");
        }
    }
}

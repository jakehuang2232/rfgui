use super::{CompositionVisuals, HeldSurfaces};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;

/// Numbers its visuals, which nothing looks into.
#[derive(Clone, Default)]
struct Visuals {
    created: Rc<Cell<usize>>,
    fails: Rc<Cell<bool>>,
    log: Rc<RefCell<Vec<String>>>,
}

unsafe impl CompositionVisuals for Visuals {
    fn create(&mut self) -> Option<NonNull<c_void>> {
        if self.fails.get() {
            return None;
        }
        self.created.set(self.created.get() + 1);
        NonNull::new(std::ptr::without_provenance_mut(self.created.get()))
    }

    fn show(&mut self) {
        let visual = self.created.get();
        self.log.borrow_mut().push(format!("show {visual}"));
    }
}

/// Reports when it is gone.
struct Surface(usize, Visuals);

impl Drop for Surface {
    fn drop(&mut self) {
        self.1.log.borrow_mut().push(format!("drop {}", self.0));
    }
}

fn open() -> (Visuals, Surface, HeldSurfaces<Surface>) {
    let mut visuals = Visuals::default();
    let first = visuals.create().unwrap().addr().get();
    let held = HeldSurfaces::new(Box::new(visuals.clone()));
    (visuals.clone(), Surface(first, visuals), held)
}

fn resize(visuals: &Visuals, surface: &mut Surface, held: &mut HeldSurfaces<Surface>) {
    let on_visual = |visual: NonNull<c_void>| Some(Surface(visual.addr().get(), visuals.clone()));
    held.renew(surface, on_visual);
}

fn present(visuals: &Visuals, held: &mut HeldSurfaces<Surface>) {
    held.presented(|| visuals.log.borrow_mut().push("finish".to_owned()));
}

#[test]
fn the_old_surface_stays_until_the_new_one_has_a_picture() {
    let (visuals, mut surface, mut held) = open();
    // Nobody has seen the first one.
    resize(&visuals, &mut surface, &mut held);
    present(&visuals, &mut held);
    assert_eq!(visuals.log.take(), ["finish", "show 1"]);

    // The second size comes before there is a picture of the first.
    resize(&visuals, &mut surface, &mut held);
    resize(&visuals, &mut surface, &mut held);
    assert_eq!(surface.0, 2);
    assert!(visuals.log.take().is_empty());

    present(&visuals, &mut held);
    present(&visuals, &mut held);
    assert_eq!(visuals.log.take(), ["finish", "show 2", "drop 1"]);
}

#[test]
fn without_a_new_visual_the_surface_stays_in_use() {
    let (visuals, mut surface, mut held) = open();
    present(&visuals, &mut held);
    visuals.log.take();
    visuals.fails.set(true);
    resize(&visuals, &mut surface, &mut held);
    present(&visuals, &mut held);
    assert_eq!(surface.0, 1);
    assert!(visuals.log.take().is_empty());
}

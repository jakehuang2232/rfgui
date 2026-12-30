use std::cell::RefCell;

use parley::fontique::{Blob, GenericFamily};
use parley::{FontContext as ParleyFontContext, LayoutContext as ParleyLayoutContext};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The fonts of `register_font_bytes`, in order. A font is never removed.
static RUNTIME_FONTS: Mutex<Vec<Arc<Vec<u8>>>> = Mutex::new(Vec::new());
static RUNTIME_FONT_COUNT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static THREAD_FONTS: RefCell<ThreadFonts> = RefCell::new(ThreadFonts::new());
}

struct ThreadFonts {
    text: ParleyTextContext,
    /// How many of `RUNTIME_FONTS` it has.
    runtime_fonts: usize,
    #[cfg(feature = "svg-text")]
    snapshot: Option<Arc<Mutex<ParleyTextContext>>>,
}

pub(crate) struct ParleyTextContext {
    pub(crate) font: ParleyFontContext,
    /// Layouts carry no brush: text color is paint, resolved after shaping.
    pub(crate) layout: ParleyLayoutContext<()>,
}

impl ThreadFonts {
    fn new() -> Self {
        #[cfg_attr(
            not(all(test, not(feature = "system-fonts"))),
            expect(unused_mut, reason = "only the fonts for tests change it")
        )]
        let mut text = ParleyTextContext {
            font: ParleyFontContext::new(),
            layout: ParleyLayoutContext::new(),
        };
        #[cfg(all(test, not(feature = "system-fonts")))]
        test_fonts::install(&mut text);
        Self {
            text,
            runtime_fonts: 0,
            #[cfg(feature = "svg-text")]
            snapshot: None,
        }
    }

    /// Adds the fonts that any thread has registered since the last call.
    fn update(&mut self) {
        if RUNTIME_FONT_COUNT.load(Ordering::Acquire) == self.runtime_fonts {
            return;
        }
        let Ok(fonts) = RUNTIME_FONTS.lock() else {
            return;
        };
        for font in &fonts[self.runtime_fonts..] {
            let collection = &mut self.text.font.collection;
            collection.register_fonts(Blob::new(font.clone()), None);
        }
        self.runtime_fonts = fonts.len();
        #[cfg(feature = "svg-text")]
        {
            self.snapshot = None;
        }
    }
}

#[cfg(all(test, not(feature = "system-fonts")))]
mod test_fonts;

fn with_thread_fonts<R>(f: impl FnOnce(&mut ThreadFonts) -> R) -> R {
    THREAD_FONTS.with_borrow_mut(|fonts| {
        fonts.update();
        f(fonts)
    })
}

pub(crate) fn with_shared_parley_context<R>(f: impl FnOnce(&mut ParleyTextContext) -> R) -> R {
    with_thread_fonts(|fonts| f(&mut fonts.text))
}

/// The fonts of this thread, for work that runs on another one.
///
/// Every thread has its own font context, and the one of a new thread knows
/// no default families. The snapshot is kept until the fonts change, so that
/// asking for it costs nothing.
#[cfg(feature = "svg-text")]
pub(crate) fn font_snapshot() -> Arc<Mutex<ParleyTextContext>> {
    with_thread_fonts(|fonts| {
        let font = &fonts.text.font;
        let snapshot = fonts.snapshot.get_or_insert_with(|| {
            Arc::new(Mutex::new(ParleyTextContext {
                font: font.clone(),
                layout: ParleyLayoutContext::new(),
            }))
        });
        snapshot.clone()
    })
}

/// Changes the fonts of this thread.
fn change_fonts(change: impl FnOnce(&mut ParleyTextContext)) {
    with_thread_fonts(|fonts| {
        change(&mut fonts.text);
        #[cfg(feature = "svg-text")]
        {
            fonts.snapshot = None;
        }
    });
}

pub fn register_font_bytes(bytes: &[u8]) -> bool {
    let Ok(mut fonts) = RUNTIME_FONTS.lock() else {
        return false;
    };
    if fonts.iter().any(|font| font.as_slice() == bytes) {
        return false;
    }
    fonts.push(Arc::new(bytes.to_vec()));
    RUNTIME_FONT_COUNT.store(fonts.len(), Ordering::Release);
    true
}

/// Update the default font family mappings on the shared font system.
///
/// On WASM this is essential after loading custom fonts so that generic
/// family names (sans-serif, serif, monospace) resolve to the newly
/// registered typefaces.
pub fn set_default_font_families(sans_serif: &str, serif: &str, monospace: &str) {
    change_fonts(|ctx| {
        set_parley_default_font_families(ctx, sans_serif, serif, monospace);
    });
}

/// Sets the font family that draws emoji the fonts of a text do not have.
///
/// The system's fonts bring one. Without them, call this after registering a
/// font with emoji. It does nothing when no such family is registered.
pub fn set_emoji_font_family(family: &str) {
    change_fonts(|ctx| {
        let fonts = &mut ctx.font.collection;
        if let Some(id) = fonts.family_id(family) {
            fonts.set_generic_families(GenericFamily::Emoji, std::iter::once(id));
        }
    });
}

fn set_parley_default_font_families(
    ctx: &mut ParleyTextContext,
    sans_serif: &str,
    serif: &str,
    monospace: &str,
) {
    if let Some(id) = ctx.font.collection.family_id(sans_serif) {
        ctx.font
            .collection
            .set_generic_families(GenericFamily::SansSerif, [id].into_iter());
    }
    if let Some(id) = ctx.font.collection.family_id(serif) {
        ctx.font
            .collection
            .set_generic_families(GenericFamily::Serif, [id].into_iter());
    }
    if let Some(id) = ctx.font.collection.family_id(monospace) {
        ctx.font
            .collection
            .set_generic_families(GenericFamily::Monospace, [id].into_iter());
    }
}

#[cfg(test)]
mod tests;

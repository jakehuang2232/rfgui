use std::cell::RefCell;

use parley::fontique::{Blob, GenericFamily};
use parley::{FontContext as ParleyFontContext, LayoutContext as ParleyLayoutContext};
use std::sync::Arc;
use std::sync::Mutex;

static RUNTIME_FONTS: Mutex<Vec<Arc<Vec<u8>>>> = Mutex::new(Vec::new());

thread_local! {
    static SHARED_PARLEY_CONTEXT: RefCell<ParleyTextContext> =
        RefCell::new(create_parley_text_context());
}

#[cfg(feature = "svg-text")]
thread_local! {
    static FONT_SNAPSHOT: RefCell<Option<Arc<Mutex<ParleyTextContext>>>> =
        const { RefCell::new(None) };
}

pub(crate) struct ParleyTextContext {
    pub(crate) font: ParleyFontContext,
    /// Layouts carry no brush: text color is paint, resolved after shaping.
    pub(crate) layout: ParleyLayoutContext<()>,
}

fn create_parley_text_context() -> ParleyTextContext {
    let mut ctx = ParleyTextContext {
        font: ParleyFontContext::new(),
        layout: ParleyLayoutContext::new(),
    };
    if let Ok(runtime_fonts) = RUNTIME_FONTS.lock() {
        for font in runtime_fonts.iter() {
            ctx.font
                .collection
                .register_fonts(Blob::new(font.clone()), None);
        }
    }
    #[cfg(all(test, not(feature = "system-fonts")))]
    test_fonts::install(&mut ctx);
    ctx
}

#[cfg(all(test, not(feature = "system-fonts")))]
mod test_fonts;

pub(crate) fn with_shared_parley_context<R>(f: impl FnOnce(&mut ParleyTextContext) -> R) -> R {
    SHARED_PARLEY_CONTEXT.with(|slot| {
        let mut ctx = slot.borrow_mut();
        f(&mut ctx)
    })
}

/// The fonts of this thread, for work that runs on another one.
///
/// Every thread has its own font context, and the one of a new thread knows
/// no default families. The snapshot is kept until the fonts change, so that
/// asking for it costs nothing.
#[cfg(feature = "svg-text")]
pub(crate) fn font_snapshot() -> Arc<Mutex<ParleyTextContext>> {
    FONT_SNAPSHOT.with_borrow_mut(|snapshot| {
        snapshot
            .get_or_insert_with(|| {
                with_shared_parley_context(|ctx| {
                    Arc::new(Mutex::new(ParleyTextContext {
                        font: ctx.font.clone(),
                        layout: ParleyLayoutContext::new(),
                    }))
                })
            })
            .clone()
    })
}

/// Changes the fonts of this thread.
fn change_fonts(change: impl FnOnce(&mut ParleyTextContext)) {
    with_shared_parley_context(change);
    #[cfg(feature = "svg-text")]
    FONT_SNAPSHOT.set(None);
}

pub fn register_font_bytes(bytes: &[u8]) -> bool {
    let font = Arc::new(bytes.to_vec());
    let inserted = {
        let Ok(mut fonts) = RUNTIME_FONTS.lock() else {
            return false;
        };
        if fonts.iter().any(|font| font.as_slice() == bytes) {
            false
        } else {
            fonts.push(font.clone());
            true
        }
    };

    if inserted {
        change_fonts(|ctx| {
            ctx.font
                .collection
                .register_fonts(Blob::new(font.clone()), None);
        });
    }

    inserted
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

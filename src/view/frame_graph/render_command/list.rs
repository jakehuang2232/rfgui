use std::cell::Cell;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use rustc_hash::FxHashMap;

use super::backdrop::Backdrops;
use super::composite_layer::CompositeLayers;
use super::held_texts::HeldTexts;
use super::rect::{Rects, mask_change};
use super::text::Texts;
use super::texture_composite::{TextureComposites, samples};
use super::*;
#[cfg(test)]
use crate::view::frame_graph::execution_failure_test_support::{Stage, enter};
use crate::view::frame_graph::frame_graph::panic_message;
use crate::view::frame_graph::schedule::input::{ListEntry, MaskChange, TargetClear, TargetId};
use crate::view::render_pass::draw_rect_pass::{DrawRectPass, RunRect};
use crate::view::render_pass::texture_composite_pass::{PreparedComposite, TextureCompositePass};

/// A target and the commands drawn into it, in drawing order.
///
/// Every command draws into the list's target. Targets and clears set on the
/// parameters themselves have no effect.
pub(crate) struct CommandList {
    pub(crate) color: TextureHandle,
    /// What the target holds before the first command, premultiplied.
    pub(crate) clear: [f64; 4],
    /// Attached for every command, once settled, if any of them needs it.
    pub(crate) depth_stencil: Option<TextureHandle>,
    commands: Vec<Command>,
    pub(super) rects: Vec<RunRect>,
    texts: Vec<DrawText>,
    composites: Vec<TextureCompositePass>,
    layers: Vec<DrawCompositeLayer>,
    backdrops: Vec<DrawBackdrop>,
    next_opaque_depth_order: u32,
    /// Opaque rectangles came or went without the later ones moving up.
    is_misnumbered: bool,
    /// Holds every command that was drawn into it.
    pub(crate) is_whole: bool,
    /// Which commands may have a defect: all, or only those at `replaced`.
    is_checked: bool,
    replaced: Vec<usize>,
    /// How the scheduler sees the list, as long as that stays the same.
    pub(crate) entries: Cell<Option<ListEntries>>,
    revision: Option<Revision>,
}

/// A list as the scheduler sees it, and what else that depends on.
pub(crate) struct ListEntries {
    pub(crate) clear: TargetClear,
    /// Not about the graph the list is in.
    pub(crate) is_lasting: bool,
    pub(crate) entries: Rc<[ListEntry]>,
}

/// Drawing takes the place of commands, instead of adding to the list.
struct Revision {
    /// The commands not replaced yet.
    left: Range<usize>,
    /// Every command so far is of the kind of the one it replaced.
    fits: bool,
}

#[derive(Clone, Copy)]
struct Command {
    kind: Kind,
    /// Into the parameters of its kind.
    index: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Rect,
    Text,
    TextureComposite,
    CompositeLayer,
    Backdrop,
}

/// Of parameters, in the array of their kind.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    End,
    /// Of others, which they replace.
    Of(usize),
    /// There is no command to replace.
    Nowhere,
}

fn put<T>(array: &mut Vec<T>, place: Place, params: T) {
    match place {
        Place::End => array.push(params),
        Place::Of(index) => array[index] = params,
        Place::Nowhere => {}
    }
}

/// Consecutive commands of one kind that were prepared together.
pub(crate) struct PreparedRun {
    /// Into the parameters of the kind.
    range: Range<usize>,
    prepared: PreparedCommands,
}

enum PreparedCommands {
    Rects(<Rects as RenderCommandKind>::Prepared),
    Texts(<Texts as RenderCommandKind>::Prepared),
    TextureComposites(<TextureComposites as RenderCommandKind>::Prepared),
    CompositeLayers(<CompositeLayers as RenderCommandKind>::Prepared),
    Backdrops(<Backdrops as RenderCommandKind>::Prepared),
}

/// Evaluates `$body` with `$Kind` bound to the kind's implementation and
/// `$params` to the list's parameters of that kind.
macro_rules! with_kind {
    ($list:expr, $kind:expr, |$Kind:ident, $params:ident| $body:expr) => {
        match $kind {
            Kind::Rect => {
                type $Kind = Rects;
                let $params = &$list.rects;
                $body
            }
            Kind::Text => {
                type $Kind = Texts;
                let $params = &$list.texts;
                $body
            }
            Kind::TextureComposite => {
                type $Kind = TextureComposites;
                let $params = &$list.composites;
                $body
            }
            Kind::CompositeLayer => {
                type $Kind = CompositeLayers;
                let $params = &$list.layers;
                $body
            }
            Kind::Backdrop => {
                type $Kind = Backdrops;
                let $params = &$list.backdrops;
                $body
            }
        }
    };
}

impl CommandList {
    pub(crate) fn new(color: TextureHandle, clear: [f64; 4]) -> Self {
        Self {
            color,
            clear,
            depth_stencil: None,
            commands: Vec::new(),
            rects: Vec::new(),
            texts: Vec::new(),
            composites: Vec::new(),
            layers: Vec::new(),
            backdrops: Vec::new(),
            next_opaque_depth_order: 0,
            is_misnumbered: false,
            is_whole: true,
            is_checked: false,
            replaced: Vec::new(),
            entries: Cell::new(None),
            revision: None,
        }
    }

    /// Goes on with the commands `last` had when a graph took it apart. What
    /// they name of that graph has to be revised.
    pub(crate) fn resume(&mut self, last: Self) {
        *self = Self {
            color: self.color,
            clear: self.clear,
            depth_stencil: None,
            ..last
        };
    }

    /// Removes the commands. The arrays stay, which spares growing them anew.
    pub(crate) fn clear(&mut self) {
        self.commands.clear();
        self.rects.clear();
        self.texts.clear();
        self.composites.clear();
        self.layers.clear();
        self.backdrops.clear();
        self.next_opaque_depth_order = 0;
        self.is_misnumbered = false;
        self.is_whole = true;
        self.is_checked = false;
        self.replaced.clear();
        self.entries.take();
        self.revision = None;
    }

    /// Frees what the arrays have too much of for the commands there are.
    pub(crate) fn trim(&mut self) {
        fn trim<T>(array: &mut Vec<T>) {
            if array.len() < array.capacity() / 4 {
                array.shrink_to(array.len() * 2);
            }
        }
        trim(&mut self.commands);
        trim(&mut self.rects);
        trim(&mut self.texts);
        trim(&mut self.composites);
        trim(&mut self.layers);
        trim(&mut self.backdrops);
    }

    /// Has the commands drawn from now on replace those at `positions`.
    pub(crate) fn begin_revision(&mut self, positions: Range<usize>) {
        self.revision = Some(Revision {
            left: positions,
            fits: true,
        });
    }

    /// Returns whether as many commands of the same kinds were drawn. If not,
    /// the list is of no use until it is cleared.
    pub(crate) fn end_revision(&mut self) -> bool {
        let revision = self.revision.take();
        revision.is_some_and(|revision| revision.fits && revision.left.is_empty())
    }

    /// Numbers the opaque rectangles as drawing the list anew would. Needed
    /// once revisions are over.
    pub(crate) fn number_opaque_rects(&mut self) {
        if !std::mem::take(&mut self.is_misnumbered) {
            return;
        }
        self.next_opaque_depth_order = 0;
        let rects = self.rects.iter_mut();
        for rect in rects.filter(|rect| rect.opaque_depth_order.is_some()) {
            rect.set_opaque_depth_order(self.next_opaque_depth_order);
            self.next_opaque_depth_order = self.next_opaque_depth_order.saturating_add(1);
        }
    }

    pub(crate) fn draw_rect(&mut self, mut rect: DrawRectPass) {
        if self.revision.is_some() {
            return self.replace_rect(rect);
        }
        if rect.is_opaque_candidate() {
            rect.set_opaque_depth_order(self.next_opaque_depth_order);
            self.next_opaque_depth_order = self.next_opaque_depth_order.saturating_add(1);
        }
        let mut rect = rect.into_run_rect();
        rect.inherit_stencil_clip_if_needed();
        self.place(Kind::Rect);
        self.rects.push(rect);
    }

    fn replace_rect(&mut self, mut rect: DrawRectPass) {
        let Place::Of(index) = self.place(Kind::Rect) else {
            return;
        };
        let order = self.rects[index].opaque_depth_order;
        let is_opaque = rect.is_opaque_candidate();
        self.is_misnumbered |= order.is_some() != is_opaque;
        if is_opaque {
            rect.set_opaque_depth_order(order.unwrap_or_default());
        }
        let mut rect = rect.into_run_rect();
        rect.inherit_stencil_clip_if_needed();
        let seen = |rect: &RunRect| (Rects::access(rect), mask_change(rect));
        if seen(&self.rects[index]) != seen(&rect) {
            self.entries.take();
        }
        self.rects[index] = rect;
    }

    pub(crate) fn draw_text(&mut self, text: DrawText) {
        let place = self.place(Kind::Text);
        put(&mut self.texts, place, text);
    }

    pub(crate) fn draw_texture(&mut self, composite: TextureCompositePass) {
        let place = self.place(Kind::TextureComposite);
        put(&mut self.composites, place, composite);
    }

    pub(crate) fn draw_layer(&mut self, layer: DrawCompositeLayer) {
        let place = self.place(Kind::CompositeLayer);
        put(&mut self.layers, place, layer);
    }

    pub(crate) fn draw_backdrop(&mut self, backdrop: DrawBackdrop) {
        let place = self.place(Kind::Backdrop);
        put(&mut self.backdrops, place, backdrop);
    }

    /// Where the parameters of the next command go. Unless it replaces one, a
    /// new command is there for them already.
    fn place(&mut self, kind: Kind) -> Place {
        let Some(revision) = &mut self.revision else {
            let index = with_kind!(self, kind, |_K, params| params.len());
            self.commands.push(Command { kind, index });
            // Until it was checked there are no entries either.
            if std::mem::take(&mut self.is_checked) {
                self.entries.take();
            }
            return Place::End;
        };
        let position = revision.left.next();
        self.replaced.extend(position);
        match position.and_then(|position| self.commands.get(position)) {
            Some(command) if command.kind == kind => Place::Of(command.index),
            _ => {
                revision.fits = false;
                Place::Nowhere
            }
        }
    }

    /// Commands still in the list. Positions shift when one is removed.
    pub(crate) fn len(&self) -> usize {
        self.commands.len()
    }

    #[cfg(test)]
    pub(crate) fn rect(&self, position: usize) -> Option<&RunRect> {
        let Command { kind, index } = self.commands[position];
        (kind == Kind::Rect).then(|| &self.rects[index])
    }

    pub(crate) fn name(&self, position: usize) -> &'static str {
        with_kind!(self, self.commands[position].kind, |K, _params| K::NAME)
    }

    /// For a command that uses nothing but its target, the access it needs to
    /// depth and stencil, and what it does to masks. The scheduler can do without the rest of what
    /// [`Self::describe`] returns.
    pub(crate) fn plain_access(
        &self,
        position: usize,
    ) -> Option<(TextureAspectState, TextureAspectState, Option<MaskChange>)> {
        let Command { kind, index } = self.commands[position];
        match kind {
            Kind::Rect => {
                let rect = &self.rects[index];
                let (depth, stencil) = Rects::access(rect);
                Some((depth, stencil, mask_change(rect)))
            }
            Kind::Text => {
                let (depth, stencil) = Texts::access(&self.texts[index]);
                Some((depth, stencil, None))
            }
            Kind::TextureComposite | Kind::CompositeLayer | Kind::Backdrop => None,
        }
    }

    pub(crate) fn describe(&self, position: usize) -> RenderCommandDesc {
        let Command { kind, index } = self.commands[position];
        let depth_stencil = self.depth_stencil.is_some();
        with_kind!(self, kind, |K, params| K::describe(
            &params[index],
            depth_stencil
        ))
    }

    /// The textures of the graph a command samples.
    pub(crate) fn sampled(&self, position: usize) -> impl Iterator<Item = TextureHandle> + use<> {
        let Command { kind, index } = self.commands[position];
        let sampled = match kind {
            Kind::Rect | Kind::Text => [None, None],
            Kind::TextureComposite => samples(&self.composites[index]),
            Kind::CompositeLayer => [self.layers[index].input.layer.handle(), None],
            Kind::Backdrop => self.backdrops[index].samples(),
        };
        sampled.into_iter().flatten()
    }

    /// The list whose target a command draws.
    pub(crate) fn child(
        &self,
        position: usize,
        targets: &FxHashMap<TextureHandle, TargetId>,
    ) -> Option<TargetId> {
        self.sampled(position)
            .find_map(|texture| targets.get(&texture).copied())
    }

    pub(crate) fn needs_depth_stencil(&self) -> bool {
        self.commands.iter().any(|&Command { kind, index }| {
            with_kind!(self, kind, |K, params| K::needs_depth_stencil(
                &params[index]
            ))
        })
    }

    /// Removes the commands for which `reason` returns why, and reports them.
    pub(crate) fn leave_out(
        &mut self,
        viewport: &mut Viewport,
        mut reason: impl FnMut(&Self, usize) -> Option<&'static str>,
    ) -> bool {
        // Nearly always there is none, and nothing to collect.
        if !(0..self.len()).any(|position| reason(self, position).is_some()) {
            return false;
        }
        let reasons: Vec<_> = (0..self.len())
            .map(|position| Some((self.name(position), reason(self, position)?)))
            .collect();
        for (name, reason) in reasons.iter().flatten() {
            report_left_out(viewport, name, reason);
        }
        let before = self.len();
        let mut reasons = reasons.into_iter();
        self.commands.retain(|_| reasons.next().flatten().is_none());
        let any = self.len() != before;
        self.is_whole &= !any;
        self.entries.take();
        any
    }

    /// Like [`Self::leave_out`], for commands with a [defect](Self::defect).
    pub(crate) fn leave_out_defects(
        &mut self,
        viewport: &mut Viewport,
        textures: &[TextureDesc],
        targets: &FxHashMap<TextureHandle, TargetId>,
    ) -> bool {
        let replaced = std::mem::take(&mut self.replaced);
        let defect = |list: &Self, position| list.defect(position, textures, targets);
        if std::mem::replace(&mut self.is_checked, true)
            && replaced
                .iter()
                .all(|&position| defect(self, position).is_none())
        {
            return false;
        }
        self.leave_out(viewport, defect)
    }

    /// Why a command cannot be drawn, whatever else the graph contains.
    pub(crate) fn defect(
        &self,
        position: usize,
        textures: &[TextureDesc],
        targets: &FxHashMap<TextureHandle, TargetId>,
    ) -> Option<&'static str> {
        let Command { kind, index } = self.commands[position];
        if self.sampled(position).any(|texture| texture == self.color) {
            return Some("it samples the target it draws into");
        }
        let mut drawn = self
            .sampled(position)
            .filter_map(|texture| targets.get(&texture));
        if let Some(first) = drawn.next()
            && drawn.any(|other| other != first)
        {
            return Some("it samples the targets of two other lists");
        }
        with_kind!(self, kind, |K, params| K::defect(&params[index], textures))
    }

    /// Splits the commands at `positions`, which are in drawing order, into
    /// runs of one kind. Texts move behind what does not overlap them, to join
    /// later ones. Commands of one kind keep their order.
    fn runs(
        &self,
        positions: impl IntoIterator<Item = usize>,
        margin: f32,
    ) -> Vec<(Kind, Range<usize>)> {
        let mut runs: Vec<(Kind, Range<usize>)> = Vec::new();
        let mut held = HeldTexts::default();
        for position in positions {
            let Command { kind, index } = self.commands[position];
            let releases = match kind {
                Kind::Text => held.is_full(),
                _ if held.is_empty() => false,
                _ => with_kind!(self, kind, |K, params| held
                    .is_touched_by(K::bounds(&params[index]), margin)),
            };
            if releases {
                runs.extend(held.release().map(|range| (Kind::Text, range)));
            }
            if kind == Kind::Text {
                held.hold(index, Texts::bounds(&self.texts[index]));
                continue;
            }
            match runs.last_mut() {
                Some((open, range)) if *open == kind && range.end == index => range.end += 1,
                _ => runs.push((kind, index..index + 1)),
            }
        }
        runs.extend(held.release().map(|range| (Kind::Text, range)));
        runs
    }

    /// Prepares the commands at `positions`, which are in drawing order. A
    /// run that fails is left out.
    pub(crate) fn prepare(
        &self,
        positions: impl IntoIterator<Item = usize>,
        target: &DrawTarget,
        ctx: &mut PrepareContext<'_, '_>,
    ) -> Vec<PreparedRun> {
        // No kind draws further than a physical pixel outside its bounds.
        let runs = self.runs(positions, 1.0 / target.scale.max(0.0001));
        let prepare = |(kind, range): (Kind, Range<usize>)| {
            let prepared = catch_unwind(AssertUnwindSafe(|| {
                #[cfg(test)]
                enter(Stage::Prepare);
                match kind {
                    Kind::Rect => PreparedCommands::Rects(Rects::prepare(
                        &self.rects[range.clone()],
                        target,
                        ctx,
                    )),
                    Kind::Text => PreparedCommands::Texts(Texts::prepare(
                        &self.texts[range.clone()],
                        target,
                        ctx,
                    )),
                    Kind::TextureComposite => PreparedCommands::TextureComposites(
                        TextureComposites::prepare(&self.composites[range.clone()], target, ctx),
                    ),
                    Kind::CompositeLayer => PreparedCommands::CompositeLayers(
                        CompositeLayers::prepare(&self.layers[range.clone()], target, ctx),
                    ),
                    Kind::Backdrop => PreparedCommands::Backdrops(Backdrops::prepare(
                        &self.backdrops[range.clone()],
                        target,
                        ctx,
                    )),
                }
            }));
            match prepared {
                Ok(prepared) => Some(PreparedRun { range, prepared }),
                Err(payload) => {
                    let name = with_kind!(self, kind, |K, _params| K::NAME);
                    report_failed(ctx.viewport, name, panic_message(&*payload));
                    None
                }
            }
        };
        runs.into_iter().filter_map(prepare).collect()
    }

    /// Makes prepared commands draw nothing if they sample a missing texture.
    /// Returns whether there was any.
    pub(crate) fn leave_out_prepared(
        &self,
        runs: &mut [PreparedRun],
        is_missing: impl Fn(TextureHandle) -> bool,
        viewport: &mut Viewport,
    ) -> bool {
        const REASON: &str = "what it samples could not be drawn";
        let mut any = false;
        for PreparedRun { range, prepared } in runs {
            let params = range.clone();
            match prepared {
                PreparedCommands::Rects(_) | PreparedCommands::Texts(_) => {}
                PreparedCommands::TextureComposites(prepared) => {
                    for (composite, prepared) in self.composites[params].iter().zip(prepared) {
                        if samples(composite).into_iter().flatten().any(&is_missing) {
                            *prepared = Some(PreparedComposite::Empty);
                            report_left_out(viewport, TextureComposites::NAME, REASON);
                            any = true;
                        }
                    }
                }
                PreparedCommands::CompositeLayers(prepared) => {
                    for (layer, prepared) in self.layers[params].iter().zip(prepared) {
                        if layer.input.layer.handle().is_some_and(&is_missing) {
                            *prepared = None;
                            report_left_out(viewport, CompositeLayers::NAME, REASON);
                            any = true;
                        }
                    }
                }
                PreparedCommands::Backdrops(prepared) => {
                    let backdrops = self.backdrops[params].iter();
                    for (index, backdrop) in backdrops.enumerate() {
                        if backdrop.samples().into_iter().flatten().any(&is_missing) {
                            prepared.leave_out(index);
                            report_left_out(viewport, Backdrops::NAME, REASON);
                            any = true;
                        }
                    }
                }
            }
        }
        any
    }

    /// Records runs this list prepared. What of a run is not drawn when it
    /// fails is left out.
    pub(crate) fn execute(
        &self,
        runs: &[PreparedRun],
        target: &DrawTarget,
        ctx: &mut GraphicsCtx<'_, '_, '_, '_>,
    ) {
        for PreparedRun { range, prepared } in runs {
            let params = range.clone();
            let name = match prepared {
                PreparedCommands::Rects(_) => Rects::NAME,
                PreparedCommands::Texts(_) => Texts::NAME,
                PreparedCommands::TextureComposites(_) => TextureComposites::NAME,
                PreparedCommands::CompositeLayers(_) => CompositeLayers::NAME,
                PreparedCommands::Backdrops(_) => Backdrops::NAME,
            };
            let complete = catch_unwind(AssertUnwindSafe(|| {
                #[cfg(test)]
                enter(Stage::Record);
                match prepared {
                    PreparedCommands::Rects(prepared) => {
                        Rects::execute(&self.rects[params], prepared, target, ctx)
                    }
                    PreparedCommands::Texts(prepared) => {
                        Texts::execute(&self.texts[params], prepared, target, ctx)
                    }
                    PreparedCommands::TextureComposites(prepared) => {
                        TextureComposites::execute(&self.composites[params], prepared, target, ctx)
                    }
                    PreparedCommands::CompositeLayers(prepared) => {
                        CompositeLayers::execute(&self.layers[params], prepared, target, ctx)
                    }
                    PreparedCommands::Backdrops(prepared) => {
                        Backdrops::execute(&self.backdrops[params], prepared, target, ctx)
                    }
                }
            }));
            match complete {
                Ok(true) => {}
                Ok(false) => {
                    report_left_out(ctx.viewport(), name, "something it draws with is missing");
                }
                Err(payload) => {
                    report_failed(ctx.viewport(), name, panic_message(&*payload));
                    // It may have stopped halfway through binding.
                    ctx.forget_buffer_bindings();
                }
            }
        }
    }
}

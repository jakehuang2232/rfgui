use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};

use rustc_hash::FxHashMap;

use super::composite_layer::CompositeLayers;
use super::held_texts::HeldTexts;
use super::rect::Rects;
use super::text::Texts;
use super::texture_composite::{TextureComposites, samples};
use super::*;
#[cfg(test)]
use crate::view::frame_graph::execution_failure_test_support::{Stage, enter};
use crate::view::frame_graph::frame_graph::panic_message;
use crate::view::frame_graph::schedule::input::TargetId;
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
    next_opaque_depth_order: u32,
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
        }
    };
}

impl CommandList {
    /// `rects` is empty, and spares growing an array anew.
    pub(crate) fn new(color: TextureHandle, clear: [f64; 4], rects: Vec<RunRect>) -> Self {
        Self {
            color,
            clear,
            depth_stencil: None,
            commands: Vec::new(),
            rects,
            texts: Vec::new(),
            composites: Vec::new(),
            layers: Vec::new(),
            next_opaque_depth_order: 0,
        }
    }

    pub(crate) fn draw_rect(&mut self, mut rect: DrawRectPass) {
        if rect.is_opaque_candidate() {
            rect.set_opaque_depth_order(self.next_opaque_depth_order);
            self.next_opaque_depth_order = self.next_opaque_depth_order.saturating_add(1);
        }
        let mut rect = rect.into_run_rect();
        rect.inherit_stencil_clip_if_needed();
        self.rects.push(rect);
        self.push(Kind::Rect, self.rects.len() - 1);
    }

    pub(crate) fn draw_text(&mut self, text: DrawText) {
        self.texts.push(text);
        self.push(Kind::Text, self.texts.len() - 1);
    }

    pub(crate) fn draw_texture(&mut self, composite: TextureCompositePass) {
        self.composites.push(composite);
        self.push(Kind::TextureComposite, self.composites.len() - 1);
    }

    pub(crate) fn draw_layer(&mut self, layer: DrawCompositeLayer) {
        self.layers.push(layer);
        self.push(Kind::CompositeLayer, self.layers.len() - 1);
    }

    fn push(&mut self, kind: Kind, index: usize) {
        self.commands.push(Command { kind, index });
    }

    /// Commands still in the list. Positions shift when one is removed.
    pub(crate) fn len(&self) -> usize {
        self.commands.len()
    }

    pub(crate) fn name(&self, position: usize) -> &'static str {
        with_kind!(self, self.commands[position].kind, |K, _params| K::NAME)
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
        self.len() != before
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

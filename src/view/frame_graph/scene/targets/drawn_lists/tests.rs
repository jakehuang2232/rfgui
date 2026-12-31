use super::*;
use crate::view::compositor::property_tree::{EffectNodeId, LayoutPositionNodeId};
use crate::view::frame_graph::FrameGraph;
use crate::view::frame_graph::scene::CommandId;
use crate::view::frame_graph::scene::targets::Targets;
use crate::view::frame_graph::scene::targets::backdrops::Backdrops;
use crate::view::frame_graph::scene::targets::draw::{Brush, SceneCommand, draw};
use crate::view::frame_graph::scene::targets::formats::{TargetFormats, WideTargets};
use crate::view::frame_graph::scene::targets::retain::TargetUse;
use crate::view::frame_graph::scene::tests::world::{Style, VIEW, World, faded, moved_by};
use crate::view::frame_graph::schedule::command::ContentVersion;
use crate::view::frame_graph::slot::InSlot;
use crate::view::frame_graph::texture_resource::{TextureDesc, TextureHandle};
use crate::view::node_arena::NodeKey;
use crate::view::paint::tests::scene_tests::Random;
use crate::view::render_pass::DrawRectPass;
use crate::view::render_pass::draw_rect_pass::{DrawRectInput, DrawRectOutput, RectPassParams};
use crate::view::render_pass::texture_composite_pass::{
    TextureCompositeInput, TextureCompositeOutput, TextureCompositeParams, TextureCompositePass,
};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const NAMES: [&str; 6] = ["solid", "solid", "sheer", "sheer", "framed", "generated"];

fn texture() -> TextureDesc {
    TextureDesc::new(800, 600, FORMAT, wgpu::TextureDimension::D2)
}

impl SceneCommand for &'static str {
    fn is_self_contained(&self) -> bool {
        *self != "generated"
    }

    fn draw(&self, graph: &mut FrameGraph, brush: &Brush, _backdrops: &mut Backdrops) {
        if !self.is_self_contained() {
            let source = graph.declare_texture::<()>(texture()).handle().unwrap();
            let composite = TextureCompositePass::new(
                TextureCompositeParams::default(),
                TextureCompositeInput::from_render_target(
                    InSlot::with_handle(source),
                    Default::default(),
                    brush.pass_context(),
                ),
                TextureCompositeOutput::default(),
            );
            graph.draw_texture(brush.target, composite);
            return;
        }
        for _ in 0..if *self == "framed" { 2 } else { 1 } {
            let params = RectPassParams {
                position: brush.translation().apply([0.0; 2]),
                size: [30.0, 20.0],
                fill_color: [1.0, 1.0, 1.0, if *self == "sheer" { 0.5 } else { 1.0 }],
                opacity: brush.state.opacity,
                ..Default::default()
            };
            let input = DrawRectInput {
                pass_context: brush.pass_context(),
                ..Default::default()
            };
            let rect = DrawRectPass::new(params, input, DrawRectOutput::default());
            graph.draw_rect(brush.target, rect);
        }
    }
}

/// What a list draws, with the lists it composites.
fn outline(lists: &[CommandList], by_color: &FxHashMap<TextureHandle, TargetId>) -> Vec<String> {
    fn add(
        lists: &[CommandList],
        by_color: &FxHashMap<TextureHandle, TargetId>,
        TargetId(id): TargetId,
        lines: &mut Vec<String>,
    ) {
        let list = &lists[id as usize];
        for position in 0..list.len() {
            lines.push(match list.rect(position) {
                Some(rect) => format!(
                    "{:?} {:?} {:?} {:?}",
                    rect.params, rect.pass_context, rect.stencil_mode, rect.opaque_depth_order
                ),
                None => list.name(position).to_owned(),
            });
            if let Some(child) = list.child(position, by_color) {
                lines.push("[".to_owned());
                add(lists, by_color, child, lines);
                lines.push("]".to_owned());
            }
        }
    }
    let mut lines = Vec::new();
    add(lists, by_color, TargetId(0), &mut lines);
    lines
}

struct Frames {
    drawn: DrawnLists,
}

impl Frames {
    fn draw(&mut self, world: &World, targets: &Targets) -> Vec<String> {
        let mut graph = FrameGraph::new();
        let color = graph.declare_texture::<()>(texture()).handle().unwrap();
        let root = graph.add_target(color, [0.0; 4]);
        let uses = vec![TargetUse::Draw(None); targets.targets.len()];
        draw(
            &mut graph,
            &world.scene,
            (targets, &uses),
            &VIEW,
            root,
            &TargetFormats::new(FORMAT, FORMAT, None, WideTargets::default()),
            (&mut self.drawn, &mut Backdrops::default()),
        );
        let lists = graph.take_command_lists();
        let by_color = (0..).map(TargetId);
        let by_color = lists.iter().map(|list| list.color).zip(by_color).collect();
        let outline = outline(&lists, &by_color);
        self.drawn.keep(lists);
        outline
    }
}

fn frames() -> Frames {
    Frames {
        drawn: DrawnLists::default(),
    }
}

/// How many entries of the root target the next frame can go on with.
fn kept(frames: &Frames, targets: &Targets) -> usize {
    let Some((_, Some(source))) = frames.drawn.kept.get(&None) else {
        return 0;
    };
    let outdated = source.outdated(&targets.root, source.surface);
    outdated.map_or(0, |outdated| targets.root.len() - outdated.len())
}

#[test]
fn lists_that_go_on_draw_what_new_ones_would() {
    let mut kept_entries = 0;
    for seed in 0..40 {
        let mut random = Random(seed);
        let mut world = World::default();
        let mut elements: Vec<NodeKey> = Vec::new();
        let mut commands: Vec<CommandId> = Vec::new();
        for index in 0..30 {
            let parent = (random.one_in(3) && index > 0).then(|| elements[random.below(index)]);
            let style = match random.below(16) {
                0 | 1 => faded(0.5),
                2 => moved_by(5.0, 3.0),
                3 if index > 0 => Style {
                    anchor: Some((elements[random.below(index)], [10.0, 5.0])),
                    ..Style::default()
                },
                _ => Style::default(),
            };
            let element = world.element(parent, style);
            elements.push(element);
            let bounds = [
                random.below(300) as f32,
                random.below(200) as f32,
                30.0,
                20.0,
            ];
            if random.one_in(10) {
                world.clip_children(element, bounds, 5.0);
            }
            commands.push(world.paint(element, NAMES[random.below(NAMES.len())], bounds));
        }
        let mut going_on = frames();
        for step in 0..30 {
            for _ in 0..random.below(3) {
                let owner = elements[random.below(elements.len())];
                let command = commands[random.below(commands.len())];
                match random.below(6) {
                    0 | 1 => {
                        if let Some(node) = world.nodes.effects.get_mut(&EffectNodeId(owner)) {
                            node.opacity = [0.5, 1.0][random.below(2)];
                        }
                    }
                    2 => {
                        let position = LayoutPositionNodeId(owner);
                        if let Some(node) = world.nodes.positions.get_mut(&position) {
                            node.translation_at_scroll_zero.x += 1.0;
                        }
                    }
                    3 => {
                        let radius = [4.0, 5.0][random.below(2)];
                        world.clip_children(owner, [20.0, 20.0, 150.0, 100.0], radius);
                    }
                    _ => {
                        let mut changed = world.scene.command(command).unwrap().clone();
                        changed.params = NAMES[random.below(NAMES.len())];
                        changed.content = ContentVersion(1000 + step);
                        world.scene.update_content(command, changed).unwrap();
                    }
                }
            }
            let targets = world.targets(&VIEW);
            kept_entries += kept(&going_on, &targets);
            let lines = going_on.draw(&world, &targets);
            assert_eq!(
                lines,
                frames().draw(&world, &targets),
                "seed {seed} step {step}"
            );
        }
    }
    assert!(kept_entries > 5000, "{kept_entries}");
}

/// A list that something was left out of does not say what it lacks.
#[test]
fn a_list_that_lost_a_command_is_drawn_anew() {
    let mut world = World::default();
    let element = world.element(None, Style::default());
    for _ in 0..MIN_LENGTH + 1 {
        world.paint(element, "solid", [0.0, 0.0, 30.0, 20.0]);
    }
    let targets = world.targets(&VIEW);
    let mut frames = frames();
    let whole = frames.draw(&world, &targets);
    assert_eq!(kept(&frames, &targets), MIN_LENGTH + 1);

    let (mut list, source) = frames.drawn.take(None).unwrap();
    let mut viewport = crate::view::viewport::Viewport::new();
    assert!(list.leave_out(&mut viewport, |_, position| {
        (position == 1).then_some("test")
    }));
    frames.drawn.note(TargetId(0), None, source.unwrap());
    frames.drawn.keep(vec![list]);
    assert_eq!(kept(&frames, &targets), 0);
    assert_eq!(frames.draw(&world, &targets), whole);
}

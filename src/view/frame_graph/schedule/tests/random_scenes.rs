//! Pseudo-random scenes that change a little from frame to frame.
//!
//! Every scene is valid: a target composites only targets with a higher
//! number, each list starts by clearing its color, and nothing but the root's
//! color, which is declared first, is read without the scheduler placing its
//! writer. Broken frames are made on purpose, from a copy.

use super::rewrite_tests::cleared;
use super::*;

const TARGETS: usize = 5;
const OUTPUTS: usize = 3;
const PRESENT: u64 = 0;

/// SplitMix64.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % limit as u64) as usize
    }

    fn one_in(&mut self, chances: usize) -> bool {
        self.below(chances) == 0
    }

    /// A position in a list, other than its first.
    fn after_first(&mut self, len: usize) -> usize {
        1 + self.below(len - 1)
    }
}

pub(super) struct Frame {
    pub(super) input: ScheduleInput,
    /// Has no schedule. The frame after it does.
    pub(super) is_broken: bool,
}

pub(super) struct RandomScene {
    random: Random,
    scene: Scene,
    /// Whether anything but the present may read the root, which rules out
    /// drawing it into the surface.
    root_is_read: bool,
    colors: Vec<ResourceId>,
    depths: Vec<ResourceId>,
    /// Written by generators.
    masks: Vec<ResourceId>,
    outputs: Vec<ResourceId>,
    buffers: Vec<ResourceId>,
    unwritten: ResourceId,
    last_id: u64,
}

impl RandomScene {
    pub(super) fn new(seed: u64) -> Self {
        let mut scene = Scene::new();
        let samples = |target: usize| if target % 2 == 1 { 4 } else { 1 };
        let colors: Vec<_> = (0..TARGETS)
            .map(|target| scene.transient(color_desc().with_sample_count(samples(target))))
            .collect();
        let depths = (0..TARGETS)
            .map(|target| scene.transient(depth_stencil_desc().with_sample_count(samples(target))))
            .collect();
        let masks = (0..2).map(|_| scene.transient(color_desc())).collect();
        let outputs = (0..OUTPUTS)
            .map(|output| match output {
                0 => scene.transient(color_desc()),
                _ => scene.persistent(color_desc()),
            })
            .collect();
        let buffers = (0..2).map(|_| scene.buffer()).collect();
        let unwritten = scene.transient(color_desc());
        let mut built = Self {
            random: Random(seed),
            scene,
            root_is_read: seed % 2 == 1,
            colors,
            depths,
            masks,
            outputs,
            buffers,
            unwritten,
            last_id: PRESENT,
        };
        built.fill();
        built
    }

    fn fill(&mut self) {
        for target in 0..TARGETS {
            let clear = if target % 2 == 0 {
                cleared(1.0)
            } else {
                TargetClear {
                    color: Some([0.0; 4]),
                    ..TargetClear::default()
                }
            };
            let mut entries = vec![ListEntry::Clear(clear)];
            for _ in 0..3 + self.random.below(6) {
                entries.push(self.entry(target));
            }
            let id = TargetId(target as u32);
            let (color, depth) = (self.colors[target], self.depths[target]);
            self.scene.target(id, color, Some(depth), entries);
        }
        for mask in self.masks.clone() {
            let work = color_pass(self.new_id(), mask, clear());
            let source = self.buffers[0];
            let generator = work.reads(source, ResourceUsage::StorageRead);
            self.scene.input.generators.push(generator);
        }
        self.scene.sequence(vec![
            SequenceItem::Target(ROOT),
            SequenceItem::Pass(present(PRESENT, self.colors[0])),
        ]);
    }

    /// The scene after a change or two.
    pub(super) fn next_frame(&mut self) -> Frame {
        for _ in 0..1 + self.random.below(2) {
            self.change();
        }
        let is_broken = self.random.one_in(8);
        let mut input = self.scene.input.clone();
        if is_broken {
            self.break_input(&mut input);
        }
        Frame { input, is_broken }
    }

    fn break_input(&mut self, input: &mut ScheduleInput) {
        match self.random.below(3) {
            0 => input.sequence.push(SequenceItem::Target(TargetId(99))),
            1 => {
                let reader = compute(self.new_id());
                let reader = reader.reads(self.unwritten, ResourceUsage::SampledRead);
                input.sequence.push(SequenceItem::Pass(reader.requested()));
            }
            // Only the sizes are wrong, which is found last.
            _ => {
                let target = self.random.below(TARGETS);
                resize(input, self.depths[target], 1000);
            }
        }
    }

    fn new_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    fn entry(&mut self, target: usize) -> ListEntry {
        let sampled = ResourceUsage::SampledRead;
        let command = match self.random.below(12) {
            0 => {
                let mut clear = cleared(1.0);
                clear.color = clear.color.filter(|_| self.random.one_in(2));
                clear.depth = clear.depth.filter(|_| self.random.one_in(2));
                clear.stencil = clear.stencil.filter(|_| self.random.one_in(2));
                return ListEntry::Clear(clear);
            }
            1 | 2 if target + 1 < TARGETS => {
                let child = target + 1 + self.random.below(TARGETS - target - 1);
                return ListEntry::Composite {
                    child: TargetId(child as u32),
                    work: Box::new(self.draw()),
                };
            }
            3 => {
                let mask = self.masks[self.random.below(self.masks.len())];
                self.draw().reads(mask, sampled)
            }
            4 => self.own_pass(),
            5 | 6 if self.root_is_read && target > 0 => self.draw().reads(self.colors[0], sampled),
            _ => self.draw(),
        };
        ListEntry::Command(Box::new(command))
    }

    fn draw(&mut self) -> Work {
        let accesses = [READ, WRITE, None];
        let (depth, stencil) = match self.random.below(6) {
            0 => (
                accesses[self.random.below(3)],
                accesses[self.random.below(3)],
            ),
            1 | 2 => (
                accesses[self.random.below(2)],
                accesses[self.random.below(2)],
            ),
            _ => (None, None),
        };
        let work = draw(self.new_id(), depth, stencil);
        self.vary(work)
    }

    fn own_pass(&mut self) -> Work {
        let id = self.new_id();
        let mut work = if self.random.one_in(2) {
            let read = self.random.below(2);
            let access = WriteAccess::Storage {
                keeps_contents: self.random.one_in(2),
            };
            compute(id)
                .reads(self.buffers[read], ResourceUsage::StorageRead)
                .writes(self.buffers[1 - read], access)
        } else {
            let ops = [load(), clear()];
            let output = self.random.below(OUTPUTS);
            let work = color_pass(id, self.outputs[output], ops[self.random.below(2)]);
            if self.random.one_in(3) {
                let second = self.outputs[(output + 1) % OUTPUTS];
                work.writes(second, WriteAccess::Color(ops[self.random.below(2)]))
            } else {
                work
            }
        };
        if self.root_is_read && self.random.one_in(2) {
            work = work.reads(self.colors[0], ResourceUsage::SampledRead);
        }
        self.vary(work)
    }

    fn vary(&mut self, mut work: Work) -> Work {
        work.desc.permits = match self.random.below(16) {
            0 => Permits::empty(),
            1 => Permits::MERGE,
            2 | 3 => Permits::ORDER_BY_RESOURCES,
            // Dropped, because no bounds are declared.
            4 => FREE | Permits::CULL,
            _ => FREE,
        };
        if self.random.one_in(5) {
            work = work.requested();
            work.request_pending = !self.random.one_in(4);
        }
        if self.random.one_in(16) {
            work.alpha_effect = ColorAlphaEffect::Unknown;
        }
        work
    }

    fn change(&mut self) {
        let position = self.random.below(TARGETS);
        let list = &self.scene.input.targets[position];
        let (target, len) = (list.id.0 as usize, list.entries.len());
        match self.random.below(17) {
            0 | 1 => {
                let entry = self.entry(target);
                let at = self.random.after_first(len + 1);
                let insert = |entries: &mut Vec<ListEntry>| entries.insert(at, entry);
                self.scene.change_entries(position, insert);
            }
            2 if len > 1 => {
                let at = self.random.after_first(len);
                self.scene.change_entries(position, |entries| {
                    entries.remove(at);
                });
            }
            3 if len > 1 => {
                let first = self.random.after_first(len);
                let second = self.random.after_first(len);
                let swap = |entries: &mut Vec<ListEntry>| entries.swap(first, second);
                self.scene.change_entries(position, swap);
            }
            4 | 5 => {
                let permits = [Permits::MERGE, Permits::ORDER_BY_RESOURCES];
                let permit = permits[self.random.below(2)];
                self.change_work(position, |work| work.desc.permits ^= permit);
            }
            6 => self.change_work(position, |work| {
                work.desc.side_effects = SideEffects::EXTERNAL_OUTPUT;
                work.request_pending = !work.request_pending;
            }),
            7 => self.change_work(position, |work| work.desc.content.0 += 1),
            // Equal entries in a new allocation.
            8 => self.scene.change_entries(position, |_| {}),
            9 => {
                let alpha = [1.0, 0.5][self.random.below(2)];
                let mut lists = self.scene.input.targets.iter();
                let root = lists.position(|list| list.id == ROOT).unwrap();
                let clear = ListEntry::Clear(cleared(alpha));
                self.scene
                    .change_entries(root, |entries| entries[0] = clear);
            }
            10 => {
                let side = self.side();
                for resource in [self.colors[target], self.depths[target]] {
                    resize(&mut self.scene.input, resource, side);
                }
            }
            11 => {
                let output = self.outputs[self.random.below(OUTPUTS)];
                let side = self.side();
                resize(&mut self.scene.input, output, side);
            }
            12 => {
                let side = self.side();
                let input = &mut self.scene.input;
                if let Some(surface) = &mut input.surface {
                    surface.width = side;
                }
                for resource in self.colors.iter().chain(&self.depths) {
                    resize(input, *resource, side);
                }
            }
            13 => self.scene.input.resources.reverse(),
            14 => {
                let other = self.random.below(TARGETS);
                self.scene.input.targets.swap(position, other);
            }
            15 => self.change_sequence(),
            _ => {
                let conversions = [
                    None,
                    Some(CopyConversion::Identity),
                    Some(CopyConversion::Unpremultiply),
                ];
                let conversion = conversions[self.random.below(3)];
                let source = self.colors[0];
                if let Some(SequenceItem::Pass(present)) = self.scene.input.sequence.last_mut() {
                    present.full_target_copy =
                        conversion.map(|conversion| TargetCopy { source, conversion });
                }
            }
        }
    }

    fn side(&mut self) -> u32 {
        [64, 48][self.random.below(2)]
    }

    /// Changes one of the list's entries, if the one picked holds work.
    fn change_work(&mut self, position: usize, change: impl FnOnce(&mut Work)) {
        let random = &mut self.random;
        self.scene.change_entries(position, |entries| {
            let picked = random.below(entries.len());
            if let ListEntry::Command(work) | ListEntry::Composite { work, .. } =
                &mut entries[picked]
            {
                change(work);
            }
        });
    }

    /// Adds or removes a pass between the root and the present.
    fn change_sequence(&mut self) {
        let len = self.scene.input.sequence.len();
        if len > 2 && self.random.one_in(2) {
            let at = self.random.after_first(len - 1);
            self.scene.input.sequence.remove(at);
            return;
        }
        let work = if self.random.one_in(4) {
            color_pass(self.new_id(), ResourceId::SurfaceColor, load())
        } else {
            self.own_pass()
        };
        let at = self.random.after_first(len);
        let item = SequenceItem::Pass(work);
        self.scene.input.sequence.insert(at, item);
    }
}

fn resize(input: &mut ScheduleInput, resource: ResourceId, width: u32) {
    let mut resources = input.resources.iter_mut();
    let decl = resources.find(|decl| ResourceId::Declared(decl.id) == resource);
    if let Some(ResourceDecl {
        desc: ResourceDesc::Texture(desc),
        ..
    }) = decl
    {
        *desc = TextureDesc::new(width, 64, desc.format(), wgpu::TextureDimension::D2)
            .with_sample_count(desc.sample_count());
    }
}

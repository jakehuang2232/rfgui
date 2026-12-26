use super::Viewport;
use crate::app::{App, AppContext};
use crate::platform::{AssetLoader, AssetRequest, HeadlessBackend};
use crate::style::{Color, Length};
use crate::ui::{NodeRef, Provider, RsxNode, component, render_root, rsx, use_context, use_state};
use crate::view::{Element, Image, ImageSource, Svg, SvgSource, Text};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Copy, Debug)]
enum Host {
    Image,
    Svg,
}

#[derive(Clone, Copy, Debug)]
enum Slot {
    Loading,
    Error,
}

const CASES: [(Host, Slot); 4] = [
    (Host::Image, Slot::Loading),
    (Host::Image, Slot::Error),
    (Host::Svg, Slot::Loading),
    (Host::Svg, Slot::Error),
];

/// A viewport whose assets stay in the state that shows `slot`.
fn viewport(slot: Slot) -> Viewport {
    let held = RefCell::new(Vec::<AssetRequest>::new());
    let loader = AssetLoader::new(move |_, request| match slot {
        Slot::Loading => held.borrow_mut().push(request),
        Slot::Error => request.fail("missing"),
    });
    let mut view = Viewport::with_platform(HeadlessBackend::with_asset_loader(loader));
    view.set_size(240, 200);
    view
}

fn host(host: Host, slot: Slot, content: RsxNode) -> RsxNode {
    let (loading, error) = match slot {
        Slot::Loading => (Some(content), None),
        Slot::Error => (None, Some(content)),
    };
    match host {
        Host::Image => rsx! {
            <Image source={ImageSource::Path("slot.png".into())} loading={loading} error={error} />
        },
        Host::Svg => rsx! {
            <Svg source={SvgSource::Path("slot.svg".into())} loading={loading} error={error} />
        },
    }
}

fn commit(view: &mut Viewport, build: impl FnOnce() -> RsxNode) {
    let tree = view.with_ui_runtime(|| render_root(build));
    view.render_rsx(&tree).unwrap();
    view.run_layout_pass();
}

#[component]
fn Probe(node: &NodeRef, seen: &Rc<RefCell<Vec<Option<u8>>>>) -> RsxNode {
    seen.borrow_mut().push(use_context::<u8>());
    rsx! { <Element node_ref={node.clone()} /> }
}

#[test]
fn a_component_in_a_slot_renders_with_the_context_around_its_host() {
    for (kind, slot) in CASES {
        let (node, sibling) = (NodeRef::new(), NodeRef::new());
        let seen = Rc::default();
        let mut view = viewport(slot);
        commit(&mut view, || {
            let content = rsx! { <Probe node={node.clone()} seen={Rc::clone(&seen)} /> };
            rsx! {
                <Element>
                    <Element node_ref={sibling.clone()} />
                    <Provider::<u8> value={7}>{host(kind, slot, content)}</Provider>
                </Element>
            }
        });
        let arena = view.node_arena();
        assert!(
            arena.resolve_node_ref(&sibling).is_some(),
            "{kind:?} {slot:?}: the rest of the window is drawn"
        );
        assert_eq!(*seen.borrow(), [Some(7)], "{kind:?} {slot:?}");
        assert!(arena.resolve_node_ref(&node).is_some(), "{kind:?} {slot:?}");
    }
}

type Mounts = Rc<RefCell<Vec<String>>>;

/// Reports each time its state starts anew.
#[component]
fn Stateful(name: &String, node: &NodeRef, height: f32, mounts: &Mounts) -> RsxNode {
    use_state(|| mounts.borrow_mut().push(name.clone()));
    rsx! { <Element node_ref={node.clone()} style={{ width: Length::px(5.0), height: Length::px(height) }} /> }
}

#[derive(Clone)]
struct Page {
    kind: Host,
    source: Rc<Cell<&'static str>>,
    height: Rc<Cell<f32>>,
    slots: Rc<Cell<bool>>,
    mounts: Mounts,
    loading: NodeRef,
    error: NodeRef,
    beside: NodeRef,
}

impl App for Page {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let slot = |name: &str, node: &NodeRef| {
            self.slots.get().then(|| {
                rsx! {
                    <Stateful name={name.to_string()} node={node.clone()} height={self.height.get()} mounts={self.mounts.clone()} />
                }
            })
        };
        let (loading, error) = (slot("loading", &self.loading), slot("error", &self.error));
        let path = self.source.get().into();
        let picture = match self.kind {
            Host::Image => rsx! {
                <Image source={ImageSource::Path(path)} loading={loading} error={error} />
            },
            Host::Svg => rsx! {
                <Svg source={SvgSource::Path(path)} loading={loading} error={error} />
            },
        };
        rsx! {
            <Element>
                {picture}
                <Stateful name={"beside".to_string()} node={self.beside.clone()} height={3.0} mounts={self.mounts.clone()} />
            </Element>
        }
    }
}

#[test]
fn a_component_lives_as_long_as_its_slot_shows() {
    for kind in [Host::Image, Host::Svg] {
        let requests = Rc::new(RefCell::new(Vec::<AssetRequest>::new()));
        let held = requests.clone();
        let loader = AssetLoader::new(move |_, request| held.borrow_mut().push(request));
        let mut view = Viewport::with_platform(HeadlessBackend::with_asset_loader(loader));
        view.set_size(240, 200);
        let page = Page {
            kind,
            source: Rc::new(Cell::new("first")),
            height: Rc::new(Cell::new(10.0)),
            slots: Rc::new(Cell::new(true)),
            mounts: Mounts::default(),
            loading: NodeRef::new(),
            error: NodeRef::new(),
            beside: NodeRef::new(),
        };
        view.set_app(Box::new(page.clone()));
        let frame = |view: &mut Viewport| {
            view.render_frame();
            // Without a GPU a frame ends before it reads the assets.
            let (_reader, _) = view.resource_redraw.begin_frame();
            view.run_layout_pass();
            [&page.loading, &page.error, &page.beside]
                .map(|node| view.node_arena().resolve_node_ref(node))
        };

        let [loading, error, beside] = frame(&mut view);
        assert!(loading.is_some() && error.is_none() && beside.is_some());
        assert_eq!(*page.mounts.borrow(), ["loading", "beside"], "{kind:?}");

        page.height.set(20.0);
        view.needs_rebuild = true;
        assert_eq!(frame(&mut view), [loading, None, beside], "{kind:?}");
        let height = {
            let arena = view.node_arena();
            arena
                .get(loading.unwrap())
                .unwrap()
                .element
                .measured_size()
                .1
        };
        assert_eq!(height, 20.0, "{kind:?}: what changed is laid out");
        assert_eq!(page.mounts.borrow().len(), 2, "{kind:?}: state is kept");

        // The very frame that finds the asset missing shows the error.
        requests.borrow_mut().remove(0).fail("missing");
        let [loading, error, after] = frame(&mut view);
        assert!(loading.is_none() && error.is_some() && after == beside);
        assert_eq!(page.mounts.borrow()[2..], ["error"], "{kind:?}");

        page.source.set("second");
        view.needs_rebuild = true;
        let [loading, error, _] = frame(&mut view);
        assert!(loading.is_some() && error.is_none(), "{kind:?}");
        assert_eq!(page.mounts.borrow()[3..], ["loading"], "{kind:?}");

        page.slots.set(false);
        view.needs_rebuild = true;
        assert_eq!(frame(&mut view), [None, None, beside], "{kind:?}");
        page.slots.set(true);
        view.needs_rebuild = true;
        assert!(frame(&mut view)[0].is_some(), "{kind:?}");
        assert_eq!(page.mounts.borrow()[4..], ["loading"], "{kind:?}");
    }
}

/// Its props never change, so it only renders again when told to.
#[component]
fn Picture(svg: bool, error: &NodeRef, renders: &Rc<Cell<u32>>) -> RsxNode {
    renders.set(renders.get() + 1);
    let kind = if svg { Host::Svg } else { Host::Image };
    let content = rsx! {
        <Stateful name={"error".to_string()} node={error.clone()} height={1.0} mounts={Mounts::default()} />
    };
    host(kind, Slot::Error, content)
}

struct Gallery(bool, NodeRef, Rc<Cell<u32>>);

impl App for Gallery {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        rsx! { <Element><Picture svg={self.0} error={self.1.clone()} renders={self.2.clone()} /></Element> }
    }
}

#[test]
fn a_slot_shows_up_inside_a_component_that_has_not_changed() {
    for svg in [false, true] {
        let requests = Rc::new(RefCell::new(Vec::<AssetRequest>::new()));
        let held = requests.clone();
        let loader = AssetLoader::new(move |_, request| held.borrow_mut().push(request));
        let mut view = Viewport::with_platform(HeadlessBackend::with_asset_loader(loader));
        view.set_size(240, 200);
        let (error, renders) = (NodeRef::new(), Rc::new(Cell::new(0)));
        view.set_app(Box::new(Gallery(svg, error.clone(), renders.clone())));
        let frame = |view: &mut Viewport| {
            view.render_frame();
            let (_reader, _) = view.resource_redraw.begin_frame();
            view.run_layout_pass();
            view.needs_rebuild = true;
            (
                view.node_arena().resolve_node_ref(&error).is_some(),
                renders.get(),
            )
        };
        assert_eq!(frame(&mut view), (false, 1));
        assert_eq!(frame(&mut view), (false, 1));
        requests.borrow_mut().remove(0).fail("missing");
        assert_eq!(frame(&mut view), (true, 2));
        assert_eq!(frame(&mut view), (true, 2));
    }
}

#[test]
fn a_hidden_slot_follows_the_text_style_around_its_host() {
    for (kind, slot) in CASES {
        // A slot that is not the one that shows.
        let mut view = viewport(match slot {
            Slot::Loading => Slot::Error,
            Slot::Error => Slot::Loading,
        });
        let text = NodeRef::new();
        let mut render = |color: &str| {
            commit(&mut view, || {
                let content = rsx! { <Text node_ref={text.clone()}>{"hidden"}</Text> };
                rsx! { <Element style={{ color: Color::hex(color) }}>{host(kind, slot, content)}</Element> }
            });
            let arena = view.node_arena();
            let key = arena.resolve_node_ref(&text).unwrap();
            let node = arena.get(key).unwrap();
            let text = node
                .element
                .as_any()
                .downcast_ref::<crate::view::base_component::Text>();
            text.unwrap().drawn_color().to_rgba_u8()
        };
        assert_eq!(render("#ff0000"), [255, 0, 0, 255], "{kind:?} {slot:?}");
        assert_eq!(render("#00ff00"), [0, 255, 0, 255], "{kind:?} {slot:?}");
    }
}

use super::{PictureError, Viewport};
use crate::app::{App, AppContext};
use crate::platform::{
    AssetLoader, AssetRequest, HeadlessBackend, ImageData, PlatformPointerButton,
    PlatformPointerEvent, PlatformPointerEventKind as Pointer, Screen,
};
use crate::style::{Color, Layout, Length, Transition, TransitionProperty, Transitions};
use crate::time::{Duration, Instant};
use crate::ui::{
    AriaRole, RsxElementNode, RsxNode, Semantics, component, rsx, use_interval, use_state,
    use_timeout,
};
use crate::view::base_component::{
    AnimationFrameRequest, BoxModelSnapshot, ElementTrait, EventTarget, LayoutConstraints,
    LayoutPlacement, Layoutable, PaintResourcePreparationContext,
};
use crate::view::viewport::SemanticNode;
use crate::view::{
    BuildCtx, Element, ElementDescriptor, HostBuilder, Image, ImageFit, ImageSampling, ImageSource,
    NodeArena, PixelFormat, Text, host_builder_node,
};
use std::cell::RefCell;
use std::rc::Rc;

struct Built<F>(F);

impl<F: FnMut() -> RsxNode> App for Built<F> {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        (self.0)()
    }
}

fn open(build: impl FnMut() -> RsxNode + 'static) -> Viewport {
    open_with(HeadlessBackend::default(), build)
}

fn open_with(platform: HeadlessBackend, build: impl FnMut() -> RsxNode + 'static) -> Viewport {
    let mut view = Viewport::with_platform(platform);
    view.set_size(100, 50);
    view.set_app(Box::new(Built(build)));
    view.render_frame();
    view
}

fn named(view: &Viewport, name: &str) -> Option<SemanticNode> {
    let tree = view.semantic_tree();
    let mut nodes = tree.nodes().iter();
    nodes
        .find(|node| node.properties.label.as_deref() == Some(name))
        .cloned()
}

fn click(view: &mut Viewport, x: f32, y: f32) {
    let left = PlatformPointerButton::Left;
    for kind in [
        Pointer::Move { x, y },
        Pointer::Down(left),
        Pointer::Up(left),
        Pointer::Click(left),
    ] {
        view.dispatch_platform_pointer_event(&PlatformPointerEvent::mouse(kind));
    }
}

/// Two boxes next to each other. A click widens the first one within 200 ms.
#[component]
fn Boxes() -> RsxNode {
    let wide = use_state(|| false);
    let widen = {
        let wide = wide.clone();
        move |_: &mut crate::ui::ClickEvent| wide.set(true)
    };
    let width = Length::px(if wide.get() { 60. } else { 20. });
    let transition = Transition::new(TransitionProperty::Width, 200);
    rsx! {
        <Element style={{ layout: Layout::flow().row(), width: Length::px(100.), height: Length::px(50.) }}>
            <Element
                on_click={widen}
                semantics={Semantics::new(AriaRole::Image).label("first")}
                style={{
                    width: width,
                    height: Length::px(50.),
                    background: Color::hex("#ff0000"),
                    transition: Transitions::single(transition),
                }}
            />
            <Element
                semantics={Semantics::new(AriaRole::Image).label("second")}
                style={{ width: Length::px(20.), height: Length::px(50.), background: Color::hex("#0000ff") }}
            />
        </Element>
    }
}

fn left_of(view: &Viewport, name: &str) -> f32 {
    named(view, name).unwrap().bounds.x
}

#[test]
fn an_app_without_a_window_is_laid_out_and_moves_with_the_time_it_is_given() {
    let mut view = open(|| rsx! { <Boxes /> });
    assert_eq!(left_of(&view, "second"), 20.);
    view.advance(Duration::ZERO);
    assert!(!view.redraw_was_requested, "nothing is left to do");
    click(&mut view, 10., 10.);
    view.advance(Duration::from_millis(100));
    let halfway = left_of(&view, "second");
    assert!(20. < halfway && halfway < 60., "{halfway}");
    std::thread::sleep(Duration::from_millis(5));
    view.render_frame();
    assert_eq!(left_of(&view, "second"), halfway);
    view.advance(Duration::from_millis(200));
    assert_eq!(left_of(&view, "second"), 60.);
}

#[component]
fn Clock() -> RsxNode {
    let ticks = use_state(|| 0);
    let late = use_state(|| false);
    let count = ticks.clone();
    use_interval(true, Duration::from_secs(1), move || {
        count.update(|n| *n += 1)
    });
    // Starts after three ticks, so long after the clock has stopped.
    let set = late.clone();
    use_timeout(ticks.get() >= 3, Duration::from_secs(2), move || {
        set.set(true)
    });
    rsx! { <Text>{format!("{} {}", ticks.get(), late.get())}</Text> }
}

#[test]
fn timers_fire_at_their_own_time() {
    let mut view = open(|| rsx! { <Clock /> });
    view.advance(Duration::from_millis(4500));
    assert!(named(&view, "4 false").is_some());
    assert_eq!(crate::ui::next_timer_deadline(), None);
    view.advance(Duration::from_secs(1));
    assert!(named(&view, "5 true").is_some());
}

fn pixel(picture: &ImageData, x: u32, y: u32) -> [u8; 4] {
    let start = ((y * picture.width() + x) * 4) as usize;
    picture.pixels()[start..start + 4].try_into().unwrap()
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_picture_shows_what_the_app_does_now() {
    let mut view = open(|| rsx! { <Boxes /> });
    view.set_clear_color(Box::new(Color::rgba(0, 255, 0, 128)));
    let picture = view.picture().unwrap();
    assert_eq!((picture.width(), picture.height()), (100, 50));
    assert_eq!(pixel(&picture, 10, 25), RED);
    assert_eq!(pixel(&picture, 30, 25), BLUE);
    assert_eq!(pixel(&picture, 90, 25), [0, 255, 0, 128]);
    assert_eq!(view.picture().unwrap(), picture);

    // The frames in between are laid out, but not drawn.
    click(&mut view, 10., 10.);
    view.advance(Duration::from_secs(1));
    let picture = view.picture().unwrap();
    assert_eq!(pixel(&picture, 50, 25), RED);
    assert_eq!(pixel(&picture, 70, 25), BLUE);

    view.set_scale_factor(2.);
    view.set_size(200, 100);
    let picture = view.picture().unwrap();
    assert_eq!((picture.width(), picture.height()), (200, 100));
    assert_eq!(pixel(&picture, 100, 50), RED);
    assert_eq!(pixel(&picture, 140, 50), BLUE);

    view.set_size(1_000_000, 10);
    assert!(matches!(view.picture(), Err(PictureError::TooLarge(_))));
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_picture_waits_for_images() {
    let requests = Rc::new(RefCell::new(Vec::<AssetRequest>::new()));
    let loader = {
        let requests = requests.clone();
        AssetLoader::new(move |_, request| requests.borrow_mut().push(request))
    };
    let mut view = open_with(HeadlessBackend::with_asset_loader(loader), || {
        rsx! {
            <Image
                source={ImageSource::Path("red.png".into())}
                style={{ width: Length::px(100.), height: Length::px(50.) }}
            />
        }
    });
    let file = ImageData::new(1, 1, RED).unwrap().to_png();
    let request = requests.borrow_mut().pop().expect("the image is wanted");
    let answer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        request.complete(file);
    });
    assert_eq!(pixel(&view.picture().unwrap(), 50, 25), RED);
    answer.join().unwrap();
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn pixels_of_display_p3_show_their_colors() {
    // What P3 calls sRGB's own red, then half of the light of P3's own red.
    let pixels: [[u8; 4]; 2] = [[234, 51, 35, 255], [188, 0, 0, 255]];
    let source = ImageSource::Pixels {
        width: 2,
        height: 1,
        pixels: pixels.as_flattened().into(),
        format: PixelFormat::DisplayP3,
    };
    let mut view = open(move || {
        rsx! {
            <Image
                source={source.clone()}
                fit={ImageFit::Fill}
                sampling={ImageSampling::Nearest}
                style={{ width: Length::px(100.), height: Length::px(50.) }}
            />
        }
    });
    let picture = view.picture().unwrap();
    let is_near = |x, color: [u8; 4]| {
        let drawn = pixel(&picture, x, 25);
        let mut parts = drawn.iter().zip(color);
        assert!(
            parts.all(|(a, b)| a.abs_diff(b) <= 1),
            "{drawn:?} {color:?}"
        );
    };
    is_near(25, RED);
    is_near(75, [205, 0, 0, 255]);
}

/// The linear colors of the last picture, in 16-bit output.
fn extended_pixels(view: &Viewport) -> Vec<[f32; 4]> {
    let texture = view.frame.offscreen_texture.as_ref().unwrap();
    assert_eq!(texture.format(), wgpu::TextureFormat::Rgba16Float);
    let (device, queue) = (view.device().unwrap(), view.queue().unwrap());
    let row = (texture.width() * 8).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * texture.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |result| result.unwrap());
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("the copy finishes");
    let data = buffer.get_mapped_range(..).unwrap();
    let width = texture.width() as usize * 8;
    let rows = data.chunks_exact(row as usize).map(|row| &row[..width]);
    let part = |bytes: &[u8]| from_half(u16::from_le_bytes([bytes[0], bytes[1]]));
    rows.flat_map(|row| row.chunks_exact(8))
        .map(|texel| [0, 2, 4, 6].map(|at| part(&texel[at..])))
        .collect()
}

fn from_half(bits: u16) -> f32 {
    let sign = if bits >> 15 == 1 { -1. } else { 1. };
    let (exponent, fraction) = (i32::from(bits >> 10 & 31), f32::from(bits & 1023) / 1024.);
    sign * match exponent {
        0 => fraction * 2f32.powi(-14),
        _ => (1. + fraction) * 2f32.powi(exponent - 15),
    }
}

/// Next to each other: red of Display P3, and an sRGB color at half opacity
/// with a border, on a gray background.
fn wide_and_usual() -> RsxNode {
    let source = ImageSource::Pixels {
        width: 1,
        height: 1,
        pixels: [255, 0, 0, 255].into(),
        format: PixelFormat::DisplayP3,
    };
    rsx! {
        <Element style={{
            layout: Layout::flex().row(),
            width: Length::px(100.),
            height: Length::px(50.),
            background: Color::rgb(90, 90, 90),
        }}>
            <Image
                source={source}
                fit={ImageFit::Fill}
                style={{ width: Length::px(50.), height: Length::px(50.) }}
            />
            <Element style={{
                width: Length::px(50.),
                height: Length::px(50.),
                background: Color::rgb(20, 200, 120),
                opacity: 0.5,
            }}>
                <Text style={{ color: Color::rgb(255, 255, 255) }}>Text</Text>
            </Element>
        </Element>
    }
}

/// Once the screen allows it, the output gets the whole color, and everything
/// else looks as before. Going back draws the first picture again.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn extended_output_shows_all_colors_and_leaves_the_others_alone() {
    let mut view = open(wide_and_usual);
    let usual = view.picture().unwrap();
    assert_eq!(pixel(&usual, 25, 25), RED);

    view.gpu.output.can_extend = true;
    let screen = |hdr, white_level| {
        Some(Screen {
            hdr,
            white_level,
            ..Screen::default()
        })
    };
    view.set_screen(screen(true, 1.));
    view.draw_picture().unwrap();
    // Pipelines may still be on their way.
    while view.extended_format().is_none() {
        std::thread::sleep(Duration::from_millis(5));
        view.draw_picture().unwrap();
    }
    let extended = extended_pixels(&view);
    let wide = extended[25 * 100 + 25];
    let expected = [1.2249, -0.0421, -0.0196, 1.];
    let mut parts = wide.iter().zip(expected);
    assert!(parts.all(|(a, b)| (a - b).abs() < 0.002), "{wide:?}");
    for (index, color) in extended.iter().enumerate() {
        let (x, y) = (index as u32 % 100, index as u32 / 100);
        if x > 50 {
            let [r, g, b, _] = *color;
            let shown =
                [r, g, b].map(|part| (crate::style::linear_to_srgb_f32(part) * 255.).round() as u8);
            let before = pixel(&usual, x, y);
            let mut parts = shown.iter().zip(before);
            assert!(
                parts.all(|(a, b)| a.abs_diff(b) <= 1),
                "{x} {y}: {shown:?} {before:?}"
            );
        }
    }

    // Where white has another number, so has everything.
    view.set_screen(screen(true, 2.5));
    view.draw_picture().unwrap();
    for (now, before) in extended_pixels(&view).iter().zip(&extended) {
        let mut parts = now.iter().zip(before).take(3);
        assert!(
            parts.all(|(a, b)| (a - b * 2.5).abs() < 0.01),
            "{now:?} {before:?}"
        );
        assert_eq!(now[3], before[3]);
    }

    view.set_screen(screen(false, 1.));
    assert!(view.picture().unwrap() == usual);
}

thread_local! {
    static PREPARED_AT: RefCell<Vec<Instant>> = const { RefCell::new(Vec::new()) };
}

/// Moves on while its picture is prepared, as a small game does.
struct Simulation(BoxModelSnapshot);

impl Layoutable for Simulation {
    fn requires_paint_resource_preparation(&self) -> bool {
        true
    }
    fn prepare_paint_resources(&mut self, context: PaintResourcePreparationContext) {
        PREPARED_AT.with_borrow_mut(|times| times.push(context.now));
    }
    fn measure(&mut self, _: LayoutConstraints, _: &mut NodeArena) {}
    fn place(&mut self, _: LayoutPlacement, _: &mut NodeArena) {}
    fn measured_size(&self) -> (f32, f32) {
        (self.0.width, self.0.height)
    }
    fn set_layout_width(&mut self, _: f32) {}
    fn set_layout_height(&mut self, _: f32) {}
}

impl EventTarget for Simulation {
    fn animation_frame_request(&self, _: Instant) -> AnimationFrameRequest {
        AnimationFrameRequest::NextFrame
    }
}

impl ElementTrait for Simulation {
    fn stable_id(&self) -> u64 {
        self.0.node_id
    }
    fn box_model_snapshot(&self) -> BoxModelSnapshot {
        self.0
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl HostBuilder for Simulation {
    fn build_descriptor(
        _: &RsxElementNode,
        _: &[u64],
        _: &BuildCtx,
    ) -> Result<ElementDescriptor, String> {
        let snapshot = BoxModelSnapshot {
            node_id: 7,
            parent_id: None,
            x: 0.,
            y: 0.,
            width: 10.,
            height: 10.,
            border_radius: 0.,
            should_render: true,
        };
        Ok(ElementDescriptor::leaf(Box::new(Self(snapshot))))
    }
}

#[test]
fn custom_elements_get_every_frame_of_the_time_that_passes() {
    let mut view = open(|| host_builder_node::<Simulation>("Simulation"));
    let start = view.now();
    PREPARED_AT.take();
    view.advance(Duration::from_secs(1));
    let times = PREPARED_AT.take();
    assert!((59..=62).contains(&times.len()), "{} frames", times.len());
    assert!(times.is_sorted() && *times.last().unwrap() >= start + Duration::from_secs(1));
}

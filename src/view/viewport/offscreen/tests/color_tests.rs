//! What reaches a screen that shows more colors than sRGB has.
use super::*;
use crate::platform::Screen;
use crate::style::{
    Backdrop, Border, BoxShadow, Gradient, OklchColor, Opacity, Position, SideOrCorner,
};
use crate::view::TextArea;
use crate::view::gpu_paint::{GpuPaintProgram, GpuPaintSource, GpuPaintSourceId};
use std::sync::Arc;

fn screen(hdr: bool, white_level: f32) -> Option<Screen> {
    Some(Screen {
        hdr,
        white_level,
        ..Screen::default()
    })
}

/// Draws on a screen that supports HDR, until the output is extended.
fn draw_extended(view: &mut Viewport) {
    // Opens the graphics device.
    view.picture().unwrap();
    view.gpu.output.can_extend = true;
    view.set_screen(screen(true, 1.));
    view.draw_picture().unwrap();
    // Pipelines may still be on their way.
    for _ in 0..2000 {
        if view.extended_format().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
        view.draw_picture().unwrap();
    }
    panic!("nothing asks for extended output");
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

    draw_extended(&mut view);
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

/// The pure red of Display P3 in linear sRGB.
const P3_RED: [f32; 3] = [1.2249, -0.0421, -0.0196];

fn is_p3_red(color: &[f32; 4]) -> bool {
    let mut parts = color.iter().zip(P3_RED);
    parts.all(|(a, b)| (a - b).abs() < 0.002)
}

/// A picture of one color that sRGB does not have, drawn on the GPU.
struct Glow {
    snapshot: BoxModelSnapshot,
    source: Option<GpuPaintSource>,
}

impl Layoutable for Glow {
    fn requires_paint_resource_preparation(&self) -> bool {
        true
    }
    fn prepare_paint_resources(&mut self, context: PaintResourcePreparationContext) {
        const SHADER: &str = "
            struct Uniform { color: vec4<f32> }
            @group(0) @binding(0) var<uniform> u: Uniform;
            @vertex fn vs_main(@location(0) p: vec2<f32>) -> @builtin(position) vec4<f32> {
                return vec4(p, 0., 1.);
            }
            @fragment fn fs_main() -> @location(0) vec4<f32> { return u.color; }";
        let position = wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 0,
            shader_location: 0,
        };
        let step = wgpu::VertexStepMode::Vertex;
        let program = GpuPaintProgram::new(SHADER.into(), 8, step, [position].into()).unwrap();
        let [r, g, b] = P3_RED;
        let corners = [[-1f32, -1.], [3., -1.], [-1., 3.]];
        let extent = [self.snapshot.width, self.snapshot.height];
        let source = GpuPaintSource::new(
            GpuPaintSourceId::new(),
            1,
            extent.map(|size| (size * context.device_scale).ceil() as u32),
            context.device_scale,
            program,
            Arc::from(bytemuck::cast_slice(&[r, g, b, 1.])),
            Arc::from(bytemuck::cast_slice(&corners)),
            3,
            1,
        );
        self.source = Some(source.unwrap().with_extended_output());
    }
    fn measure(&mut self, _: LayoutConstraints, _: &mut NodeArena) {}
    fn place(&mut self, _: LayoutPlacement, _: &mut NodeArena) {}
    fn measured_size(&self) -> (f32, f32) {
        (self.snapshot.width, self.snapshot.height)
    }
    fn set_layout_width(&mut self, _: f32) {}
    fn set_layout_height(&mut self, _: f32) {}
}

impl EventTarget for Glow {}

impl ElementTrait for Glow {
    fn stable_id(&self) -> u64 {
        self.snapshot.node_id
    }
    fn box_model_snapshot(&self) -> BoxModelSnapshot {
        self.snapshot
    }
    fn prepared_gpu_paint_source(&self) -> Option<&GpuPaintSource> {
        self.source.as_ref()
    }
    fn retained_paint_signature_is_complete(&self) -> bool {
        true
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl HostBuilder for Glow {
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
            width: 100.,
            height: 50.,
            border_radius: 0.,
            should_render: true,
        };
        let source = None;
        Ok(ElementDescriptor::leaf(Box::new(Self { snapshot, source })))
    }
}

/// Whatever draws a color that sRGB does not have asks for the output that
/// shows it, and the color gets there.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn everything_that_has_a_color_shows_all_of_it() {
    const RED: fn() -> Color = || Color::display_p3(1., 0., 0.);
    let contents: [(&str, fn() -> RsxNode); 8] = [
        ("background", || {
            rsx! { <Element style={{ width: Length::px(40.), height: Length::px(40.), background: RED() }} /> }
        }),
        ("OKLCH", || {
            let red = OklchColor::from_linear_rgba([P3_RED[0], P3_RED[1], P3_RED[2], 1.]);
            rsx! { <Element style={{ width: Length::px(40.), height: Length::px(40.), background: red }} /> }
        }),
        ("border", || {
            let border = Border::uniform(Length::px(10.), &RED());
            rsx! { <Element style={{ width: Length::px(40.), height: Length::px(40.), border: border }} /> }
        }),
        ("gradient", || {
            let gradient = Gradient::linear(SideOrCorner::Right)
                .stop(RED(), None)
                .stop(RED(), None)
                .build();
            rsx! {
                <Element style={{
                    width: Length::px(40.),
                    height: Length::px(40.),
                    background_image: gradient,
                }} />
            }
        }),
        ("shadow", || {
            let shadow = BoxShadow::new().color(RED()).offset_x(50.);
            rsx! {
                <Element style={{
                    width: Length::px(40.),
                    height: Length::px(40.),
                    box_shadow: vec![shadow],
                }} />
            }
        }),
        ("text", || {
            rsx! { <Text style={{ color: RED(), font_size: 40 }}>MMMM</Text> }
        }),
        ("text field", || {
            rsx! {
                <TextArea
                    content="MMMM"
                    style={{ width: Length::px(100.), color: RED(), font_size: 40 }}
                />
            }
        }),
        ("passes of its own", || host_builder_node::<Glow>("Glow")),
    ];
    for (name, content) in contents {
        let mut view = open(content);
        draw_extended(&mut view);
        let shown = extended_pixels(&view);
        assert!(shown.iter().any(is_p3_red), "{name}");
    }

    let mut view = open(|| rsx! { <Element /> });
    view.set_clear_color(Box::new(RED()));
    draw_extended(&mut view);
    assert!(extended_pixels(&view).iter().all(is_p3_red));
}

/// Both look the same in sRGB.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_change_outside_of_srgb_is_drawn() {
    #[component]
    fn Changing() -> RsxNode {
        let changed = use_state(|| false);
        let green = if changed.get() { 0.1 } else { 0. };
        let color = Color::display_p3(1., green, 0.);
        assert_eq!(color.to_rgba_u8(), RED);
        rsx! {
            <Element
                style={{ width: Length::px(100.), height: Length::px(50.), background: color }}
                on_click={move |_: &mut crate::ui::ClickEvent| changed.set(true)}
            />
        }
    }
    let mut view = open(|| rsx! { <Changing /> });
    draw_extended(&mut view);
    let shown = extended_pixels(&view)[25 * 100 + 50];
    assert!(is_p3_red(&shown), "{shown:?}");
    click(&mut view, 50., 25.);
    view.draw_picture().unwrap();
    let [r, g, ..] = extended_pixels(&view)[25 * 100 + 50];
    assert!(
        (r - 1.2226).abs() < 0.002 && (g + 0.0316).abs() < 0.002,
        "{r} {g}"
    );
}

/// Two pixels of a picture: one brighter than white, and a gray one.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn what_is_brighter_than_white_is_fitted_to_the_screen() {
    let content = || {
        let pixels = [[4., 4., 4., 1.], [0.25, 0.25, 0.25, 1.]];
        let parts = pixels.as_flattened().iter();
        let bytes = parts.flat_map(|part| half::f16::from_f32(*part).to_le_bytes());
        let source = ImageSource::Pixels {
            width: 2,
            height: 1,
            pixels: bytes.collect(),
            format: PixelFormat::LinearSrgbF16,
        };
        rsx! {
            <Image
                source={source}
                fit={ImageFit::Fill}
                sampling={ImageSampling::Nearest}
                style={{ width: Length::px(100.), height: Length::px(50.) }}
            />
        }
    };
    let mut view = open(content);
    // The brightest part becomes white, and not more of the picture does.
    let usual = view.picture().unwrap();
    assert_eq!(pixel(&usual, 25, 25), [255; 4]);
    assert_eq!(pixel(&usual, 75, 25), [137, 137, 137, 255]);

    draw_extended(&mut view);
    let bright = Screen {
        max_brightness: 8.,
        ..screen(true, 1.).unwrap()
    };
    view.set_screen(Some(bright.clone()));
    let shows = |view: &mut Viewport, expected: [f32; 2]| {
        view.draw_picture().unwrap();
        let shown = extended_pixels(view);
        for (x, expected) in [25, 75].into_iter().zip(expected) {
            let color = shown[25 * 100 + x];
            assert!((color[1] - expected).abs() < 0.01, "{color:?} {expected}");
        }
    };
    shows(&mut view, [4., 0.25]);
    let limited = |limit| crate::app::ColorConfig {
        max_brightness: Some(limit),
        ..Default::default()
    };
    view.set_color_config(limited(2.));
    shows(&mut view, [2., 0.25]);
    // The app cannot ask for more than the screen has.
    view.set_color_config(limited(100.));
    shows(&mut view, [4., 0.25]);
    view.set_screen(Some(Screen {
        max_brightness: 3.,
        ..bright
    }));
    shows(&mut view, [3., 0.25]);
}

/// One in a group that is kept, and one behind a glass whose picture is.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn what_is_kept_follows_the_brightness_of_the_screen() {
    let pixels: Vec<u8> = [4_f32, 4., 4., 1.]
        .iter()
        .flat_map(|part| half::f16::from_f32(*part).to_le_bytes())
        .collect();
    let source = ImageSource::Pixels {
        width: 1,
        height: 1,
        pixels: pixels.into(),
        format: PixelFormat::LinearSrgbF16,
    };
    let red = Rc::new(std::cell::Cell::new(0));
    let next_red = Rc::clone(&red);
    let mut view = open(move || {
        let (width, height) = (Length::px(50.), Length::px(50.));
        let bright = |opacity: f32, backdrop: Vec<Backdrop>| {
            rsx! {
                <Element style={{ width: width, height: height, opacity: Opacity::new(opacity) }}>
                    <Image source={source.clone()} style={{ width: width, height: height }} />
                    <Element style={{
                        position: Position::absolute(),
                        width: width,
                        height: height,
                        backdrop: backdrop,
                    }} />
                </Element>
            }
        };
        rsx! {
            <Element style={{ layout: Layout::flow().row(), width: Length::px(100.) }}>
                {bright(0.5, Vec::new())}
                {bright(1., vec![Backdrop::blur(Length::px(1.))])}
                <Element style={{
                    position: Position::absolute(),
                    width: Length::px(3.),
                    height: Length::px(3.),
                    background: Color::rgb(red.get(), 0, 0),
                }} />
            </Element>
        }
    });
    draw_extended(&mut view);
    for limit in [8., 8., 8., 3., 2.] {
        // Something is drawn again with every frame.
        next_red.set(next_red.get() + 40);
        view.needs_rebuild = true;
        view.set_screen(Some(Screen {
            max_brightness: limit,
            ..screen(true, 1.).unwrap()
        }));
        view.draw_picture().unwrap();
        let shown = extended_pixels(&view);
        let [faded, blurred] = [25, 75].map(|x| shown[25 * 100 + x][1]);
        let most = limit.min(4.);
        assert!((faded - most * 0.5).abs() < 0.01, "{faded} at {limit}");
        assert!((blurred - most).abs() < 0.01, "{blurred} at {limit}");
    }
}

/// A screen whose colors are those of Display P3, for which the system does
/// nothing.
#[cfg(feature = "screen-correction")]
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn colors_are_turned_into_those_of_the_screen() {
    use moxcms::{ColorProfile, Layout};
    let content = || {
        let gradient = |from: Color, to: Color| {
            Gradient::linear(SideOrCorner::Right)
                .stop(from, None)
                .stop(to, None)
                .build()
        };
        rsx! {
            <Element>
                <Element style={{
                    width: Length::px(100.),
                    height: Length::px(25.),
                    background_image: gradient(Color::rgb(255, 0, 0), Color::rgb(0, 255, 255)),
                }} />
                <Element style={{
                    width: Length::px(100.),
                    height: Length::px(25.),
                    background_image: gradient(Color::rgb(20, 60, 200), Color::rgba(250, 200, 0, 0)),
                }} />
            </Element>
        }
    };
    let mut view = open(content);
    view.set_clear_color(Box::new(Color::rgba(0, 0, 0, 0)));
    let usual = view.picture().unwrap();
    let profile = ColorProfile::new_display_p3();
    let own = Screen {
        color_profile: crate::platform::ColorProfile::new(profile.encode().unwrap()),
        ..Screen::default()
    };
    // A picture is no window.
    view.set_screen(Some(own.clone()));
    assert!(view.picture().unwrap() == usual);

    view.gpu.output.can_correct = true;
    view.set_color_config(Default::default());
    view.set_screen(Some(Screen {
        name: "another".into(),
        ..own.clone()
    }));
    let shown = view.picture().unwrap();
    let mut expected = vec![0; usual.pixels().len()];
    ColorProfile::new_srgb()
        .create_transform_8bit(Layout::Rgba, &profile, Layout::Rgba, Default::default())
        .unwrap()
        .transform(usual.pixels(), &mut expected)
        .unwrap();
    assert!(expected != usual.pixels());
    let pairs = shown.pixels().chunks(4).zip(expected.chunks(4));
    for (index, (shown, expected)) in pairs.enumerate() {
        // The transparent ones have hardly any color to compare.
        let mut parts = shown.iter().zip(expected);
        let is_right = parts.all(|(a, b)| a.abs_diff(*b) <= 2);
        assert!(
            shown[3] == expected[3] && (is_right || shown[3] < 128),
            "{index}: {shown:?} {expected:?}"
        );
    }

    // Not if the system does it, nor if the app says no.
    view.set_screen(Some(Screen {
        color_managed: true,
        ..own.clone()
    }));
    assert!(view.picture().unwrap() == usual);
    view.set_screen(Some(own));
    assert!(view.picture().unwrap() == shown);
    view.set_color_config(crate::app::ColorConfig {
        screen_correction: false,
        ..Default::default()
    });
    assert!(view.picture().unwrap() == usual);
}

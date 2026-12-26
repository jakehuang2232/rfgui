use super::Viewport;
use crate::platform::{AssetLoader, AssetRequest, HeadlessBackend};
use crate::ui::rsx;
use crate::view::image_resource::{ImageSnapshot, acquire_image_resource, snapshot_image};
use crate::view::svg_resource::{
    SvgDocumentSnapshot, acquire_svg_document, release_svg_document, snapshot_svg_document,
};
use crate::view::{Element, Image, ImageSource, Svg, SvgSource};
use std::{cell::RefCell, rc::Rc};

fn with_loader(loader: AssetLoader) -> Viewport {
    Viewport::with_platform(HeadlessBackend::with_asset_loader(loader))
}

fn png(color: u8) -> Vec<u8> {
    let mut file = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(2, 1, image::Rgba([color, 0, 0, 255]))
        .write_to(&mut file, image::ImageFormat::Png)
        .unwrap();
    file.into_inner()
}

#[test]
fn rsx_mount_uses_the_owning_loader_and_keeps_exact_paths() {
    let paths = Rc::new(RefCell::new(Vec::new()));
    let record = paths.clone();
    let mut view = with_loader(AssetLoader::new(move |path, request| {
        record.borrow_mut().push(path.as_os_str().to_owned());
        if path.extension().unwrap() == "svg" {
            request.complete(
                br#"<svg xmlns="http://www.w3.org/2000/svg" width="7" height="4"/>"#.to_vec(),
            );
        } else {
            request.complete(png(77));
        }
    }));
    let tree = rsx! {<Element>
        <Image source={ImageSource::Path("a//b.png".into())}/>
        <Image source={ImageSource::Path("a/b.png".into())}/>
        <Svg source={SvgSource::Path("a/test.svg".into())}/>
    </Element>};
    view.render_rsx(&tree).unwrap();
    view.render_rsx(&tree).unwrap();
    assert_eq!(
        paths.borrow().as_slice(),
        ["a//b.png", "a/b.png", "a/test.svg"]
    );
    let id = view.with_ui_runtime(|| acquire_svg_document(&SvgSource::Path("a/test.svg".into())));
    assert!(matches!(
        snapshot_svg_document(id),
        Some(SvgDocumentSnapshot::Ready {
            intrinsic_width: 7.,
            intrinsic_height: 4.
        })
    ));
    release_svg_document(id);
    assert_eq!(paths.borrow().len(), 3);
}

#[test]
fn only_clones_share_pending_images_and_completion_wakes_current_readers() {
    let held = Rc::new(RefCell::new(None::<AssetRequest>));
    let slot = held.clone();
    let loader = AssetLoader::new(move |_, request| {
        assert!(slot.replace(Some(request)).is_none());
    });
    let a = with_loader(loader.clone());
    let b = with_loader(loader);
    let c = with_loader(AssetLoader::new(|_, request| request.complete(png(91))));
    let acquire = || acquire_image_resource(&ImageSource::Path("test.png".into()));
    let first = a.with_ui_runtime(|| {
        let other = c.with_ui_runtime(acquire);
        let Some(ImageSnapshot::Ready(image)) = snapshot_image(other.asset_id()) else {
            panic!()
        };
        assert_eq!(image.pixels[0], 91);
        acquire()
    });
    let second = b.with_ui_runtime(acquire);
    assert_eq!(first.asset_id(), second.asset_id());
    for view in [&a, &b] {
        let (_reader, _) = view.resource_redraw.begin_frame();
        assert!(matches!(
            snapshot_image(first.asset_id()),
            Some(ImageSnapshot::Loading)
        ));
    }
    let request = held.take().unwrap();
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(move || request.complete(png(55)))
        .join()
        .unwrap();
    #[cfg(target_arch = "wasm32")]
    request.complete(png(55));
    assert!(a.resource_redraw.take_request() && b.resource_redraw.take_request());
    assert!(!c.resource_redraw.requested());
    let Some(ImageSnapshot::Ready(image)) = snapshot_image(second.asset_id()) else {
        panic!()
    };
    assert_eq!(image.pixels[0], 55);
}

#[test]
fn svg_loaders_with_the_same_path_cannot_replace_each_others_result() {
    let held = Rc::new(RefCell::new(None));
    let slot = held.clone();
    let a = with_loader(AssetLoader::new(move |_, request| {
        slot.replace(Some(request));
    }));
    let b = with_loader(AssetLoader::new(|_, request| request.fail("missing")));
    let acquire = || acquire_svg_document(&SvgSource::Path("shared.svg".into()));
    let x = a.with_ui_runtime(acquire);
    let y = b.with_ui_runtime(acquire);
    assert_ne!(x, y);
    {
        let (_reader, _) = a.resource_redraw.begin_frame();
        assert!(matches!(
            snapshot_svg_document(x),
            Some(SvgDocumentSnapshot::Loading)
        ));
    }
    drop(held.take());
    assert!(a.resource_redraw.take_request());
    assert!(
        matches!(snapshot_svg_document(x), Some(SvgDocumentSnapshot::Error(s)) if &*s == "asset request cancelled")
    );
    assert!(
        matches!(snapshot_svg_document(y), Some(SvgDocumentSnapshot::Error(s)) if &*s == "missing")
    );
    release_svg_document(x);
    release_svg_document(y);
}

#[test]
fn inline_assets_bypass_the_host_and_late_completion_does_not_retain_it() {
    let held = Rc::new(RefCell::new(None));
    let slot = held.clone();
    let loader = AssetLoader::new(move |_, request| {
        assert!(slot.replace(Some(request)).is_none());
    });
    let view = with_loader(loader);
    let image = view.with_ui_runtime(|| {
        let _inline = acquire_image_resource(&ImageSource::Rgba {
            width: 1,
            height: 1,
            pixels: [0u8; 4].into(),
        });
        let svg = acquire_svg_document(&SvgSource::Content("<svg/>".into()));
        release_svg_document(svg);
        assert!(held.borrow().is_none());
        acquire_image_resource(&ImageSource::Path("pending".into()))
    });
    view.resource_redraw
        .set_callback(|| panic!("retired reader was woken"));
    {
        let (_reader, _) = view.resource_redraw.begin_frame();
        assert!(matches!(
            snapshot_image(image.asset_id()),
            Some(ImageSnapshot::Loading)
        ));
    }
    drop(view);
    assert_eq!(Rc::strong_count(&held), 1);
    held.take().unwrap().complete(vec![1, 2, 3]);
    assert!(matches!(
        snapshot_image(image.asset_id()),
        Some(ImageSnapshot::Error(_))
    ));
}

#[cfg(feature = "extended-image-formats")]
#[test]
fn image_decode_preserves_extension_only_formats_and_prefers_known_bytes() {
    let mut file = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(2, 1, image::Rgba([90, 0, 0, 255]))
        .write_to(&mut file, image::ImageFormat::Tga)
        .unwrap();
    let tga = file.into_inner();
    assert!(image::guess_format(&tga).is_err());
    let view = with_loader(AssetLoader::new(move |path, request| {
        request.complete(if path.ends_with("sample.tga") {
            tga.clone()
        } else {
            png(93)
        });
    }));
    for (path, expected) in [("sample.tga", 90), ("other.tga", 93)] {
        let handle =
            view.with_ui_runtime(|| acquire_image_resource(&ImageSource::Path(path.into())));
        let Some(ImageSnapshot::Ready(image)) = snapshot_image(handle.asset_id()) else {
            panic!("failed to decode {path}")
        };
        assert_eq!(image.pixels[0], expected);
    }
}

#[cfg(all(feature = "filesystem-assets", not(target_arch = "wasm32")))]
#[test]
fn a_folder_moves_only_relative_paths() {
    let folder = std::env::temp_dir().join(format!("rfgui-assets-{}", std::process::id()));
    let loader = AssetLoader::in_folder(folder.join("unused/.."));
    let files = AssetLoader::default();
    let logo = folder.join("icons/logo.png");
    assert_eq!(loader.key("icons/logo.png".as_ref()).path(), logo);
    // The same file is loaded once, however an app names it.
    assert_eq!(loader.key("icons/logo.png".as_ref()), files.key(&logo));
    assert_eq!(loader.key(&logo), files.key(&logo));
}

#[cfg(not(feature = "filesystem-assets"))]
#[test]
fn unresolved_paths_are_terminal_when_file_access_is_disabled() {
    let view = Viewport::new();
    let handle = view.with_ui_runtime(|| {
        acquire_image_resource(&ImageSource::Path("examples/assets/test.png".into()))
    });
    let Some(ImageSnapshot::Error(message)) = snapshot_image(handle.asset_id()) else {
        panic!("expected a missing host resolver")
    };
    assert!(message.contains("AssetLoader"));
}

#[cfg(not(feature = "background-workers"))]
#[test]
fn inline_svg_is_rasterized_before_returning_on_workerless_hosts() {
    use crate::view::svg_resource::{
        SvgRasterMode, SvgRasterRequest, acquire_svg_raster, release_svg_raster,
        snapshot_svg_raster,
    };
    let doc = acquire_svg_document(&SvgSource::Content(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="red"/></svg>"#.into()));
    let raster = acquire_svg_raster(doc, SvgRasterRequest::new(8, 8, SvgRasterMode::Fill));
    let Some(ImageSnapshot::Ready(image)) = snapshot_svg_raster(raster) else {
        panic!("inline raster must be available")
    };
    assert_eq!(&image.pixels[..4], &[255, 0, 0, 255]);
    release_svg_raster(raster);
    release_svg_document(doc);
}

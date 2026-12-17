use js_sys::Uint8Array;
use rfgui::platform::AssetLoader;
use rfgui::view::register_font_bytes;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};

/// Fetch path-backed assets on the owning browser event loop.
pub fn browser_asset_loader() -> AssetLoader {
    AssetLoader::new(|path, request| {
        let url = path.to_string_lossy().replace('\\', "/");
        spawn_local(async move {
            match fetch_bytes(&url).await {
                Ok(bytes) => request.complete(bytes),
                Err(error) => request.fail(format!("Failed to fetch {url}: {error:?}")),
            }
        });
    })
}

async fn fetch_bytes(url: &str) -> Result<Vec<u8>, JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("window not available"))?;
    let response: web_sys::Response = JsFuture::from(window.fetch_with_str(url))
        .await?
        .dyn_into()?;
    if !response.ok() {
        return Err(JsValue::from_str(&format!(
            "HTTP {} for {url}",
            response.status()
        )));
    }
    let buffer = JsFuture::from(response.array_buffer()?).await?;
    Ok(Uint8Array::new(&buffer).to_vec())
}

/// Fetch a font file from `url` and register it into the engine's font
/// database. Returns `true` if a new font was added (not a duplicate).
pub async fn load_web_font_from_url(url: &str) -> Result<bool, wasm_bindgen::JsValue> {
    let bytes = fetch_bytes(url).await?;
    Ok(register_font_bytes(&bytes))
}

/// Load fonts already present in the browser's `document.fonts`
/// ([`FontFaceSet`]) by re-fetching their source URLs.
///
/// Iterates every `FontFace` whose `src` descriptor contains a `url(…)`
/// value, fetches the first URL found, and registers the binary data.
/// Fonts with only `local()` sources or unparseable descriptors are
/// silently skipped.
///
/// Returns the number of newly registered fonts.
pub async fn load_browser_fonts() -> Result<usize, wasm_bindgen::JsValue> {
    let document = web_sys::window()
        .and_then(|w| w.document())
        .ok_or_else(|| wasm_bindgen::JsValue::from_str("document not available"))?;

    let font_face_set = document.fonts();

    // FontFaceSet is iterable — use JS iteration via js_sys.
    let iterator = js_sys::try_iter(&font_face_set)?
        .ok_or_else(|| wasm_bindgen::JsValue::from_str("FontFaceSet is not iterable"))?;

    let mut urls: Vec<String> = Vec::new();
    for entry in iterator {
        let face_val = entry?;
        let face: web_sys::FontFace = face_val.dyn_into()?;
        // FontFace.src is a DOMString with the CSS src descriptor,
        // e.g. `url("https://example.com/font.woff2"), local("Arial")`
        let src: String = js_sys::Reflect::get(&face, &"src".into())?
            .as_string()
            .unwrap_or_default();
        if let Some(url) = extract_first_url(&src) {
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
    }

    let mut count = 0usize;
    for url in &urls {
        match fetch_bytes(url).await {
            Ok(bytes) => {
                if register_font_bytes(&bytes) {
                    count += 1;
                }
            }
            Err(_) => continue,
        }
    }
    Ok(count)
}

/// Extract the first `url(...)` value from a CSS `src` descriptor string.
fn extract_first_url(src: &str) -> Option<String> {
    let start = src.find("url(")?;
    let after_open = start + 4;
    let rest = src.get(after_open..)?;
    // Handle both url("...") and url('...') and url(...)
    let (url, _) = if rest.starts_with('"') {
        let inner = rest.get(1..)?;
        let end = inner.find('"')?;
        (inner.get(..end)?, end + 2)
    } else if rest.starts_with('\'') {
        let inner = rest.get(1..)?;
        let end = inner.find('\'')?;
        (inner.get(..end)?, end + 2)
    } else {
        let end = rest.find(')')?;
        (rest.get(..end)?, end + 1)
    };
    if url.is_empty() {
        return None;
    }
    Some(url.to_string())
}

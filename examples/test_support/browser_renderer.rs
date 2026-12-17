//! Browser entry point for the core's test-only renderer corpus.
#[wasm_bindgen::prelude::wasm_bindgen]
pub async fn run_renderer_acceptance() -> Result<String, wasm_bindgen::JsValue> {
    std::panic::set_hook(Box::new(|info| {
        let _ = js_sys::Reflect::set(
            &js_sys::global(),
            &"rfguiAcceptancePanic".into(),
            &info.to_string().into(),
        );
    }));
    rfgui::run_renderer_acceptance(|message| {
        let _ = js_sys::Reflect::set(
            &js_sys::global(),
            &"rfguiAcceptanceProgress".into(),
            &message.into(),
        );
    })
    .await
    .map_err(|error| wasm_bindgen::JsValue::from_str(&error))
}

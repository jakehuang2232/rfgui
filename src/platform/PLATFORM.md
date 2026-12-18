# F10 平台解耦

## F10.1 核心與 host 的分工

`rfgui` 定義輸入事件、視窗命令、資源載入介面和渲染流程。`rfgui-components` 只依賴核心。原生視窗、系統剪貼簿、瀏覽器 DOM、網路請求和輔助技術轉接由 host 管理。兩個可執行的參考實作是 [原生 runner](../../examples/src/winit_runner.rs) 與 [Web runner](../../examples/src/web_runner.rs)。

核心仍使用 wgpu 處理 GPU 裝置、表面與呈現，並透過 `crate::time` 在 WASM 使用 web-time。這些套件在特定目標上仍會間接使用平台 API。依賴檢查針對 Cargo 直接宣告的套件，涵蓋別名、選配功能和目標條件。

## F10.2 原生與 Web 轉接

`Viewport::attach` 接受實作 `platform::SurfaceTarget` 的目標。兩個 runner 都交給它一份擁有視窗的 handle。既有 `view::WindowHandle` 透過重新匯出保留。自行嵌入的應用程式可以參考下表移植需要的模組，無需讓核心依賴範例 crate。

| 原本的入口 | 新位置 |
| --- | --- |
| `platform::desktop_backend::ArboardClipboard` | [examples::desktop_backend](../../examples/src/desktop_backend.rs) |
| `platform::web::WebCanvasSurfaceTarget` | [examples::web_backend](../../examples/src/web_backend/canvas.rs) |
| `platform::web_backend::{CanvasCursorSink, cursor_to_css_name}` | [examples::web_backend](../../examples/src/web_backend.rs) |
| `platform::web_backend::InMemoryClipboard` | `rfgui::platform::NullClipboard`，每個實例保留自己的文字 |
| `view::{load_web_font_from_url, load_browser_fonts}` | [examples::web_backend](../../examples/src/web_backend/resources.rs) |

Web 以 DOM copy、cut 和 paste 事件取得使用者操作。同步剪貼簿只保存暫存文字。桌面 runner 無法開啟系統剪貼簿時也使用記憶體備援。游標回呼只更新所屬視窗。詳見 [F8 焦點與輸入](../view/viewport/FOCUS.md) 和 [F9 無障礙](../view/viewport/SEMANTICS.md)。

## F10.3 圖片、SVG 與字型

`Viewport::new()` 在原生預設設定下保留標準函式庫的背景檔案讀取，預設視窗可共用相同檔案。WASM 上請在建構時使用 `Viewport::with_asset_loader(browser_asset_loader())`。範例 Web runner 已完成設定。沒有載入器的 WASM host 會收到路徑載入失敗，仍能使用行內 RGBA 和 SVG 內容。

自訂載入器可從資料包、記憶體或非同步服務提供原始編碼資料。例如以下兩個視窗共用同一份只讀資源。

```rust
use rfgui::platform::AssetLoader;
use rfgui::view::Viewport;
use std::path::Path;

let loader = AssetLoader::new(|path, request| {
    if path == Path::new("badge.svg") {
        request.complete(br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"/>"#.to_vec());
    } else {
        request.fail("asset not found");
    }
});
let left = Viewport::with_asset_loader(loader.clone());
let right = Viewport::with_asset_loader(loader);
```

- 各次 `AssetLoader::new` 都會取得獨立的快取身分。只有複製同一個載入器才共用路徑快取與進行中的請求。自訂載入器收到原始路徑，保留 URL 中的連續斜線。預設檔案載入器會正規化本機路徑。
- 建立節點時由目前的 UI runtime 選擇載入器。自行在事件與繪製流程之外建立低階節點時，使用 `viewport.with_ui_runtime(...)`。
- 載入回呼在 UI 執行緒執行，可以立即回覆，或將 `AssetRequest` 交給背景執行緒或 future。完成時在回覆的執行緒解碼。需要延後使用路徑時先複製它。丟棄尚未完成的請求會通知讀者載入取消。
- 引擎負責圖片解碼、SVG 解析與光柵化。只通知仍在使用該資源的視窗。Host 透過 `set_resource_redraw_callback` 喚醒事件迴圈。快取包含失敗結果，更換同一路徑的內容時請改用帶版本的路徑。
- 字型在首次排版前以 `register_font_bytes` 註冊，接著用 `set_default_font_families` 設定預設字族。字型註冊仍屬共用資源，與圖片載入器的快取身分無關。Web runner 可讀取 `window.__RFGUI_FONT_URLS__`，瀏覽器未提供 FontFace 來源資訊時請明確列出 URL。

## F10.4 服務與命令

Host 為每個視窗持有剪貼簿、游標與重繪服務，在事件或繪製期間借給 App。結束後呼叫 `drain_platform_requests()` 和 `apply_services()`。同一批請求先寫入剪貼簿再讀取貼上內容。空字串不觸發貼上。已套用的請求會清除。視窗、IME 和拖曳命令保留給 host 處理。

```rust
use rfgui::{platform::HeadlessBackend, view::Viewport};

let mut host = HeadlessBackend::default();
let mut view = Viewport::new();
view.set_clipboard_text("hello");
let mut requests = view.drain_platform_requests();
if let Some(text) = requests.apply_services(host.services()) {
    view.dispatch_paste_event(text);
}
assert!(requests.is_empty());
```

## F10.5 依賴與回歸檢查

```sh
python3 scripts/check-platform-boundary.py
cargo check --locked --workspace --all-features --all-targets
cargo check --locked -p rfgui --target wasm32-unknown-unknown --lib
cargo check --locked -p examples --target wasm32-unknown-unknown --examples
cargo test --locked --workspace --lib --bins -- --test-threads=1
cargo test --locked -p examples --features accessibility --lib -- --test-threads=1
```

## F10.6 平台驗收

使用與 Cargo.lock 同版的 wasm-bindgen CLI、支援 WebSocket 的 Node.js 及支援 WebGPU 的 Chrome。瀏覽器測試先驗證 F8／F9，再切到獨立測試頁。伺服器等待畫面出現載入狀態才回覆 PNG、SVG 及 HTTP 404，最後讀取畫面像素與錯誤文字。

```sh
cargo build --locked -p examples --target wasm32-unknown-unknown --example focus_navigation --example browser_assets
wasm-bindgen target/wasm32-unknown-unknown/debug/examples/focus_navigation.wasm --target web --out-dir target/browser-focus --out-name rfgui
wasm-bindgen target/wasm32-unknown-unknown/debug/examples/browser_assets.wasm --target web --out-dir target/browser-focus --out-name browser_assets
node scripts/test-browser-focus.mjs target/browser-focus --assets
bash scripts/test-browser-renderer-acceptance.sh
cargo test --locked -p examples --test render_scheduling_tests -- --ignored --test-threads=1
cargo test --locked -p rfgui --lib native_portable_renderer_acceptance -- --ignored --nocapture --test-threads=1
cargo run --locked -p examples --features accessibility,renderer-perf --example multi_window -- --verify-routing
```

### 本輪結果

| 驗收範圍 | 結果 |
| --- | --- |
| 直接依賴 | Cargo metadata 檢查通過。以 all-features 檢查原生和 WASM 的第一層依賴，兩者都沒有直接連結桌面或瀏覽器轉接套件。 |
| CPU 與 headless | 工作區 lib 和 bin 共 1,811 項通過、109 項預設略過。另跑 21 項焦點與元件整合測試、11 項啟用 accessibility 的 examples 函式庫測試，皆通過。 |
| 精簡版 macOS host | 關閉 rfgui 預設功能，核心單元測試 1,722 項通過、92 項預設略過。另以正式函式庫通過 1 項內建字型整合測試。字型來源見 F10.7。 |
| Apple M5 Metal | 27 項指定的離屏測試通過，涵蓋延後載入、捲動、焦點、hover、控制項、IME 和跨平台渲染測試。 |
| Chrome 152 | 41 個操作、9 個組字檢查及 9 個無障礙樹階段通過，包含觸控按下、取消及點按對話框按鈕。延遲回應後，PNG 與 SVG 的中心像素分別為純紅與純藍。已確認字型請求、錯誤文字呈現及 404 分支。 |
| 共用渲染測試 | Metal 和 Chrome WebGPU 各通過 166 幀，包含 96 幀基本場景、18 幀生命週期、18 幀裝置切換、10 幀捲動樹、24 幀非作用中捲動。 |
| 雙視窗 | 啟用 AccessKit 的原生 runner 通過四階段注入事件路由。重複暫停與恢復後，兩扇視窗重建表面，保留各自的計數與焦點。取消觸控後的遲到放開事件沒有增加計數，下一次點按使第二扇視窗從 100 增至 101。 |

macOS 的原生雙視窗呈現、實體鍵盤與系統中文組字結果見 [F8 原生驗收紀錄](../view/viewport/FOCUS.md#分項驗收)。系統偏好永遠使用分頁時，需讓測試程序獨立開窗才能驗證兩個表面。本輪不測系統日文輸入法。系統剪貼簿跨應用程式操作和讀屏軟體仍須實機驗收。自動測試不會覆寫使用者的系統剪貼簿。

## F10.7 桌面、手機與嵌入式相容性

第一批嵌入式目標是可執行 Rust `std`、具備相容 wgpu 驅動的 ARM Linux。視窗範例需要 X11 或 Wayland。其他視窗系統由 host 提供 surface 和事件迴圈。裸機、`no_std`、直接寫入 framebuffer 和純軟體渲染仍在範圍外。

| 目標 | 本輪檢查範圍 | 實機仍需驗收 |
| --- | --- | --- |
| macOS | 原生預設建置、Metal 離屏、獨立雙視窗呈現、實體鍵盤與中文組字事件 | 自動分頁下的視窗行為、系統日文輸入法與輔助技術 |
| Windows x86_64 | 預設 runner 交叉編譯檢查 | 視窗、DPI、IME、剪貼簿 |
| Linux x86_64 和 ARM64 | 一般版及精簡版 runner 與 00_hello_world、精簡核心及元件庫交叉編譯檢查 | X11／Wayland、Fontconfig、GPU、觸控與記憶體用量 |
| Android ARM64、iOS ARM64 | 預設 runner 交叉編譯檢查 | App 打包、啟動、旋轉、切換前景背景、軟鍵盤與觸控 |
| 瀏覽器 | WASM 建置及 Chrome 自動驗收 | 行動瀏覽器、實體觸控與系統輸入法 |

`cargo check` 只檢查程式碼與相依套件，未驗證連結、安裝或執行。Linux 範例 host 在開啟 `system-fonts` 時透過 `fontique/fontconfig-dlopen` 於執行時載入 Fontconfig，交叉編譯檢查不需要目標系統的 Fontconfig 開發檔。自行嵌入的 host 可採用相同設定、提供目標 sysroot，或使用內建字型。

### 精簡建置

桌面預設開啟完整功能。若採用內建字型、資源包和同步解碼，可在兩條相依路徑都關閉預設功能，避免 Cargo 合併功能後重新啟用系統字型。

```toml
[dependencies]
rfgui = { path = "../rfgui", default-features = false }
rfgui-components = { path = "../rfgui/lib/rfgui-components", default-features = false }
```

| 核心 feature | 關閉時的行為 |
| --- | --- |
| `system-fonts` | 不自動探索系統字型。host 應在第一次排版前呼叫 `register_font_bytes` 與 `set_default_font_families`，提供涵蓋目標語言的字型。精簡版原生範例內建 Noto Sans。若指定字型不存在，文字排版會嘗試 host 設定的 sans-serif 字族。 |
| `filesystem-assets` | 路徑須透過 `AssetLoader` 解析，沒有載入器就回報錯誤。行內圖片和 SVG 仍可使用。 |
| `background-workers` | 核心的檔案載入、SVG 及矩形管線工作改為同步。大型資源可由 host 非同步取得。此選項不限制 GPU 驅動或其他套件開執行緒。 |
| `extended-image-formats` | 圖片解碼只保留 PNG 和 JPEG，排除 AVIF 編碼器和 Rayon。SVG 另由 resvg 處理。 |

`desktop-clipboard` 是 examples 的選項。桌面預設嘗試使用 arboard，初始化失敗時改用每個視窗獨立的記憶體剪貼簿。手機及精簡版範例預設使用記憶體剪貼簿。需要手機系統剪貼簿時由 host 提供 `Clipboard`。

### 原生非同步資源

自訂 host 先建立 `EventLoop<()>`，再用 `WindowGroup::new(&event_loop, apps)` 建立視窗群組，最後以同一個事件迴圈執行 `run_app`。建構時只建立一次 `EventLoopProxy`，每個視窗各持有一份副本。資源載入完成時，載入執行緒設定該視窗的重繪旗標並喚醒事件迴圈，由主執行緒呼叫 `Window::request_redraw`。使用 `run_windows` 或 `run_android` 時由 runner 自動處理。

### 輸入與生命週期

- [F13 鍵盤轉接](../../examples/src/winit_keyboard.rs)共用按鍵轉換、派送與預設動作判斷。自訂 host 應使用 `dispatch_platform_key_event_outcome` 的 `allows_default()` 判斷是否繼續送文字或剪貼簿動作。詳見[快捷鍵與作用域](../view/viewport/SHORTCUTS.md)。

- Android host 在 `android_main` 將系統提供的 `AndroidApp` 傳給 `examples::winit_runner::run_android`。原生 runner 在暫停時停止分派輸入、釋放按鍵與指標捕捉並呼叫 `Viewport::detach_surface()`。恢復時重新取得尺寸與縮放係數、呼叫 `attach` 並重畫。可透過 `has_surface()` 檢查建立結果。
- 原生及 Web runner 共用[觸控轉接](../../examples/src/winit_touch.rs)。每個接觸都送入所屬 Viewport。元件可用 `on_contact` 分別捕捉各指。既有指標事件與拖放仍由第一指驅動，其他手指不會遞補。詳見 [F12 輸入契約](../view/viewport/GESTURES.md)。
- F12 的 `on_gesture` 處理點按、長按、平移、縮放及旋轉，`on_pointer_cancel` 讓控制項結束未完成的按壓。觸控捲動、慣性和滾輪共用巢狀捲動規則。host 可透過 `GestureConfig` 關閉慣性及平滑滾輪。
- [滾輪轉接](../../examples/src/winit_wheel.rs) 使用 Viewport 的邏輯位置與修飾鍵，轉換後同一筆事件送至 App 及 Viewport。自訂 host 可直接傳入含位置、時間與階段的 `PlatformWheelEvent`，無需先移動游標。
- 元件接收原始指標 ID、類型、邏輯座標及 0 到 1 的壓力。既有 host 若窮舉 `PlatformPointerEventKind`，須新增 `Cancel` 分支。取消接觸不觸發放開、點擊或放置，保持鍵盤焦點與 IME 狀態。

### 重跑檢查

在安裝對應 Rust targets 與 iOS SDK 的開發機執行 [跨平台檢查](../../scripts/check-platform-targets.sh)。腳本檢查實際 Cargo 相依圖、交叉編譯及本機行為測試。

字型驗證分兩組。macOS 上的精簡版單元測試由 [測試 host](../view/font_system/test_fonts.rs) 明確載入 Helvetica 與 Hiragino Sans GB，沿用既有字形位置與中文輸入法換行基準。[獨立整合測試](../../tests/bundled_font.rs) 只註冊專案內的 Noto Sans，驗證未啟用系統字型時，找不到指定字型仍可排出有寬高的拉丁文字。產品若需繁體中文，須另提供含中文字形的字型。

```sh
bash scripts/check-platform-targets.sh
cargo check --locked -p examples --no-default-features --bin 00_hello_world --target aarch64-unknown-linux-gnu
```

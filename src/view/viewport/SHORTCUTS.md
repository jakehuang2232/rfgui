# F13 Input System

F12 已將[多點觸控、指標捕捉與手勢](GESTURES.md)放在各自的 Viewport。F13 補上鍵盤快捷鍵、作用域與 host 預設動作。兩者共用 [Focus](FOCUS.md) 的互動資格、鍵盤擷取、Modal 和 IME 狀態。

## F13.1 宣告快捷鍵

```rust
use rfgui::{
    platform::{Key, Modifiers},
    ui::{Shortcut, ShortcutMap, rsx, use_node_ref},
    view::{Element, TextArea},
};

// 此片段放在元件的 render 中。
let search = use_node_ref();
let dest = search.clone();
let commands = ShortcutMap::new()
    .bind(Shortcut::primary(Key::KeyK), move |_| dest.focus())
    .bind(Shortcut::new(Key::F3, Modifiers::SHIFT).repeatable(), |_| {
        // 移到上一筆搜尋結果。
    });

let form = rsx! {
    <Element shortcuts={commands}>
        <TextArea node_ref={search} multiline={false}/>
    </Element>
};
```

- 在元件中以 `use_node_ref()` 保留參照。若命令由 App 持有，請在建立 App 時呼叫一次 `NodeRef::new()` 並存入欄位，每次 `App::build` 綁定相同的參照。`App::build` 沒有元件的 Hook 環境。
- `Shortcut::plain` 要求沒有修飾鍵。`Shortcut::new` 精確比對實體鍵與修飾鍵，忽略 Caps Lock、Num Lock 和 Scroll Lock。字元輸入仍使用鍵盤配置產生的文字。
- `Shortcut::primary` 代表這個 viewport 的 `DefaultShortcut::primary`，見 F13.3。Ctrl 和 Cmd 同時按下不符合 primary。
- 判斷範圍是一次 KeyDown。同一份表有多個符合條件的宣告時，最後一個生效。預設會吃掉重複按下的事件，只有原目標和修飾鍵仍符合時 `repeatable()` 才會再次執行。命令若把焦點移進編輯器，原按鍵必須放開才可產生文字。KeyUp 不會執行命令。
- `ElementPropSchema` 與 `InteractionProperties` 的直接結構初始化需要補上 `shortcuts` 欄位。RSX 可省略。快捷鍵表跟隨節點更新、移除，不需要手動解除註冊。

## F13.2 作用域與 App

[鍵盤派送](keyboard.rs)和[快捷鍵查找](keyboard/shortcuts.rs)每次都從目前 Viewport 取得目標，沒有跨視窗的註冊表。

1. 視窗失焦時停止處理。原始 KeyDown 先沿鍵盤路徑冒泡。元件可透過 `mark_handled()`、`prevent_default()` 或焦點要求阻止快捷鍵。只呼叫 `stop_propagation()` 會停止快捷鍵查找，仍允許原有文字和控制項預設動作。
2. 焦點控制項的 Enter、Space 啟動和 Tab、Shift+Tab 導覽先處理，含多行文字區的縮排設定。快捷鍵不會再次啟動按鈕。
3. 從鍵盤目標開始，尋找最近的 `shortcuts`。鍵盤擷取期間只查擷取節點。分離的 Popup 經 `scope_owner` 回到自己的對話框。Modal 阻擋背景和 App 命令。
4. 一般視窗沒有符合的區域命令時，使用目前 `App::shortcuts()` 回傳的表。預設是 `None`。App 可持有 `ShortcutMap` 並在此方法回傳借用，詳見 [focus_navigation](../../../examples/examples/focus_navigation.rs)。此方法也用於瀏覽器預查，應保持唯讀。即使沒有節點，App 仍能接收命令，此時 `DispatchOutcome.handled` 可以是 true 而 `dispatched` 為 false。
5. `App::shortcuts()` 也沒有時，使用 [`App::menu_bar`](../../app.rs) 選單上顯示的按鍵。變灰的項目不使用按鍵，Modal 期間只有標準項目有效。
6. 命令自動標記為已處理。命令內的焦點要求依目前視窗解析 `NodeRef`，新目標收到 `FocusReason::Shortcut`。同一筆按鍵不會再送到新目標。

複製、剪下、貼上的按鍵只要由 Viewport 執行，也回報為已處理，host 不會再交給系統選單。

選單開啟時用 `NodeRef::capture_keyboard()` 接收全部按鍵，焦點留在原處。`release_keyboard()`、節點移除或視窗失焦時結束。單獨按放 Alt、或按 F10，會送給視窗裡角色為 `AriaRole::MenuBar` 的節點。選單鍵與 Shift+F10 沒有被使用時，對焦點元件送出 `on_context_menu`。

`App::on_event(AppEvent::Key)` 仍能觀察原始輸入。若既有程式已在該處執行命令，改用快捷鍵表時需移除重複處理。它能觀察 Modal 期間的原始事件。

## F13.3 編輯、IME 與剪貼簿

- 內建按鍵由 [`Platform::default_shortcut`](../../platform/mod.rs) 決定，建立 Viewport 時讀一次，之後用 `Viewport::default_shortcut()` 查詢。`DefaultShortcut` 包含 primary 修飾鍵、複製、剪下、貼上、全選、復原與重做，以及依字和依行移動的修飾鍵。`apple()` 用 Cmd，`standard()` 用 Ctrl。核心一律預設 `standard()`，同一份 WASM 在 Mac 瀏覽器上由平台回傳 `apple()`。復原鍵另可用 `set_undo_keys` 更換。
- host 或 Viewport 任一方標記為組字中，快捷鍵就不執行。依實際鍵盤目標判斷。可編輯文字欄位保留可能產生文字的按鍵，唯讀欄位不保留這些鍵。編輯器保留複製、剪下、貼上的按鍵，內建處理未使用的 Enter、方向鍵與 Escape 可由外層接手。多行編輯器按 Escape 會準備下一次 Tab 跳出，也會讓對話框接收 Escape。
- `Viewport::dispatch_app_key` 在 `DispatchOutcome::allows_default()` 為 true 時才輸入文字和操作剪貼簿。[共用 winit 轉接](../../../lib/rfgui-platform/src/winit_keyboard.rs)只判斷這個按鍵會打出什麼文字。Windows 與 Linux 收到 Ctrl+Alt 時，比對無修飾的鍵盤配置字元，不會將普通 Ctrl+Alt+A 插入欄位。Mac 瀏覽器以執行環境辨識 Option 輸入。轉接只使用 winit 實際送來的可列印字元。
- 貼上只讀取一次剪貼簿，按鍵重複、放開、組字及其他修飾鍵不會再讀取。Web 的 `Platform::sends_clipboard_events` 回傳 true，改用 DOM clipboard 事件，畫布會同步處理 Tab 和已宣告的快捷鍵，避免同一筆事件再由 winit 派送。瀏覽器或作業系統保留的按鍵仍可能無法到達畫布。

## F13.4 驗證

```sh
cargo test --locked -p rfgui --lib -- viewport::keyboard::tests viewport::host::tests --test-threads=1
cargo test --locked -p rfgui-platform --lib -- winit_keyboard --test-threads=1
cargo run --locked -p examples --example focus_navigation
bash scripts/check-platform-targets.sh
```

- [核心測試](keyboard/tests.rs)覆蓋區域和 App 優先序、完整及增量更新、焦點重新導向、重複綁定、卸載、視窗隔離、Popup、Modal、IME 與輸入擷取。
- [host 入口測試](host/tests.rs)檢查剪貼簿預設操作、文字輸入及 App 事件次數。[轉接測試](../../../lib/rfgui-platform/src/winit_keyboard/tests.rs)檢查按鍵會打出的文字。
- 在範例聚焦 Email，按 Cmd+K（Mac）或 Ctrl+K（其他系統），焦點應移至 Name。按 F2 後，F4 不得切換到背景表單的對話框。Escape 應回到原欄位，F4 即可開啟 Controls。
- 瀏覽器測試沿用 [焦點驗收](FOCUS.md) 的 WASM 建置方式，對包含 `rfgui.js` 和 `rfgui_bg.wasm` 的目錄執行 `node scripts/test-browser-focus.mjs target/browser-f13 --zh-only`。

### 2026-12-18 驗收紀錄

- `cargo test --locked --workspace --lib --bins -- --test-threads=1` 共 1,848 項通過、109 項略過，包含 8 項鍵盤路由測試與 3 項 winit 轉接測試。
- 元件焦點、語意、手勢和虛擬清單整合測試共 32 項通過、4 項略過。另以 Apple M5 的 Metal 離屏執行 3 項控制項回歸，皆通過。
- `cargo check --locked --workspace --all-targets --all-features` 與平台檢查腳本通過。Windows x86_64、WASM、Android ARM64、iOS ARM64、Linux ARM64 和 x86_64 通過編譯檢查。核心及元件未新增平台套件。
- Chrome 152 無頭測試完成 45 個操作、9 項中文 DOM 組字檢查與 12 個無障礙樹階段。確認 Ctrl+K 和 Cmd+K 可從 Email 移動至 Name，文字內容保留，F2 開啟說明後 F4 不會切換背景對話框。
- 本輪按鍵由測試注入。原生實體鍵盤、系統中文 IME、手機外接鍵盤及 ARM Linux 實機仍待驗收。

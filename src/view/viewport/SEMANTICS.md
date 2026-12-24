# F9 語意樹與無障礙

[焦點系統](FOCUS.md) 負責決定誰可以接收輸入。語意樹向 host 描述使用者可以閱讀與操作的內容。平台套件留在 examples，核心沒有新增依賴。

## F9.1 宣告元件語意

```rust
use rfgui::ui::{AriaRole, ClickEvent, KeyboardActivation, Semantics, rsx};
use rfgui::view::{Element, TextArea};

let form = rsx! {
    <Element semantics={Semantics::new(AriaRole::Group).label("個人資料")}>
        <TextArea multiline={false} semantics={Semantics::new(AriaRole::TextBox)
            .label("姓名").description("請輸入證件上的姓名")}/>
        <Element focusable keyboard_activation={KeyboardActivation::Button}
            semantics={Semantics::new(AriaRole::Button).label("儲存")}
            on_click={|event: &mut ClickEvent| println!("{:?}", event.meta.source())}>
            "儲存"
        </Element>
    </Element>
};
```

- `Element`、`Text`、`TextArea`、`Image` 和 `Svg` 都接受 `semantics`。明確設定的名稱優先。自訂 host 可實作 `ElementTrait::default_role`、`semantic_text` 與 `supports_activation`。事件回呼能以 `event.meta.target().role()` 查詢角色。
- 只負責排版的節點會攤平。未標註的圖片預設省略。要提供替代文字可用 `Semantics::new(AriaRole::Image).label("…")`。裝飾字形用 `AriaRole::Presentation`。可聚焦的節點仍保有語意位置。
- 按鈕、核取方塊和樹列等控制項會合併子孫的靜態文字。圖示按鈕請明確指定 `accessible_name`。一般 TextArea 可從 placeholder 取得備用名稱，建議提供固定名稱，欄位內容單獨作為值。
- `checked`、`selected`、`expanded` 可區分未指定和 false。選單使用 `active_descendant` 表示預覽項目，鍵盤焦點仍在觸發器。

### F11 虛擬集合

- 容器以 `Semantics::collection(count)` 指定總筆數，列以 `Semantics::item(index, count)` 傳入從 0 起算的資料索引。語意快照中的 `position_in_set` 和 `level` 從 1 起算，`set_size` 包含未掛載的項目。樹列回報同一父節點下的位置、兄弟節點總數及深度。
- Web 在項目上設定位置與總數。AccessKit 使用從 0 起算的位置與層級，集合大小放在容器。虛擬樹的原生容器報告目前展開後的列數。
- 清單與虛擬樹將焦點留在捲動容器。作用中的列卸載時不再引用其語意 ID。再次導覽會先掛載目標，再指向新的 ID。
- 直接以結構字面值初始化的程式須補上新增欄位，或使用 `..Semantics::new(role)`。

## F9.2 身分與樹結構

平台會在每一幀之後收到語意樹。其他用途可在排版後以 `viewport.semantic_tree()` 取得一份擁有資料的快照。從 `roots()` 和各節點的 `children` 依序走訪，使用 `get(&id)` 取得節點。`nodes()` 可用於整批列舉。跨 root 的 Popup 可能先於其擁有者列出。

- `SemanticId` 包含 arena 所有權、節點世代與角色世代。修改名稱、值、焦點或同一節點的順序可以沿用 ID。角色變更會使舊動作失效，即使稍後切回原角色。只在目前 Viewport 內使用 `by_node_id` 對照本地節點。
- 停用控制項仍可被讀取。inert、未啟用資源分支、隱藏背面、Modal 背景會被排除。跨 root Popup 接在最上層 Modal。視窗暫停時不公開作用中焦點。
- 邊界採用事件系統的邏輯像素座標，包含祖先捲動偏移。離開捲動可見區的節點仍在樹中。旋轉、透視和裁切後的精確可見輪廓不在此座標契約內。

## F9.3 動作與編輯器

平台把快照中列出的動作放進 `AccessibilityRequest`，由 Viewport 執行。也可以直接呼叫 `viewport.dispatch_semantic_action(&node.id, action)`。引擎以當下狀態重驗資格，拒絕跨視窗、已移除、角色已替換或不再可用的目標。

| 動作 | 行為 |
| --- | --- |
| Focus | 沿用 F8 焦點交易。焦點通知帶有 `EventSource::Accessibility`。 |
| Activate | 沿用 Click 冒泡，事件來源為 Accessibility。沒有實體按鍵、指標按鈕或連點次數。 |
| Increment、Decrement | 呼叫控制項的 `on_adjust`。Slider 沿用鍵盤刻度，NumberField 沿用原有步進與範圍。 |

TextArea 的值是已提交文字。選取端點以 Unicode scalar 計數，保留 anchor 和 focus 的方向。對作用中編輯器呼叫 `set_semantic_selection(&node, anchor, focus)` 可設定範圍。組字中、鍵盤擷取中、內容已變更或索引超界時拒絕。平台不會取得文字編輯器內部排版節點。

## F9.4 快照與差異

Host 保留上一份快照，第一次使用 `SemanticTree::default()`。透過 `current.changes_since(&previous)` 取得新增或變更節點、移除的 ID、根順序與焦點變化。父節點變更時帶完整子節點順序。焦點欄位的 None 表示維持原狀，Some(None) 表示清除。套用完一批變更後才替換上一份快照。

一般建樹與焦點移動不會自動產生語意快照，可用 `UiWorkProfile::semantic_observations` 檢查走訪數。啟用觀察時，每次取樣會讀取整棵樹。對平台只傳送差異。大量資料或深層樹需另量測取樣成本。

## F9.5 原生與 Web

核心透過 [`Platform::accessibility()`](../../platform/PLATFORM.md#無障礙) 與系統溝通：每一幀開始前執行系統要求的動作，之後把語意樹交給正在聽取的平台。

`rfgui-platform` 的 `accessibility` feature 在原生視窗啟用 AccessKit。每個視窗持有各自的 ID 對照、事件佇列與前次快照。作業系統要求啟用時才投影。平台回呼只排入請求並喚醒所屬視窗。下一次重繪由 UI 執行緒處理，停用後清除對照。AccessKit 的文字位置用邏輯行與行內字元索引，換行、最後空行和多位元組文字都需保留。尚未提供軟換行的逐字幾何。

Web runner 可在原有的 Canvas 上加上 `data-rfgui-semantics`。啟用後建立平行的 DOM 樹，Canvas 維持唯一的頁面 Tab 停靠點。DOM 的 focusin 和 click 會轉交引擎。文字輸入與組字仍透過 Canvas。鏡像不提供原生 HTML 編輯器的文字範圍操作。啟用時欄位值會出現在 DOM，請勿把它當成密碼遮罩。

```html
<canvas id="app-canvas" tabindex="0" data-rfgui-semantics></canvas>
```

## F9.6 驗收

```sh
cargo test --locked -p rfgui --lib viewport::semantics -- --test-threads=1
cargo test --locked -p rfgui-components --test semantics -- --test-threads=1
cargo test --locked -p rfgui-platform --features accessibility
cargo run --locked -p examples --features accessibility --example focus_navigation
# Windows 或 Linux
cargo run --locked -p examples --features accessibility,renderer-perf --example multi_window -- --verify-routing
cargo test --locked --release -p rfgui --lib semantic_tree_scale -- --ignored --nocapture --test-threads=1
```

依 [F3](FOCUS.md#f3-鍵盤導覽) 的 WASM 建置步驟執行 `node scripts/test-browser-focus.mjs`。腳本檢查 Chrome 計算出的無障礙樹、Modal 前後的中日文值、停用狀態、數值更新、DOM 啟動及焦點返回。

雙視窗可見呈現、實體鍵盤和系統輸入法的實機結果見 [F8 分項驗收](FOCUS.md#分項驗收)。另用 VoiceOver、NVDA 或 Orca 驗證各平台的名稱、焦點播報、選取、數值調整、Modal 隔離與關窗後的操作。AccessKit consumer 測試與 Chrome 自動化各自驗證資料和動作，不涵蓋實際語音播報。

### 自動化驗收紀錄

- Workspace 的 lib 與 bin 測試共 1,799 項通過，109 項標記為 ignored。另跑元件與焦點整合測試 21 項、AccessKit consumer 與轉接測試 4 項、Apple M5 上的 Metal 測試 26 項，全部通過。Workspace 的 all-features、all-targets 和 WASM examples 編譯檢查也通過。
- Chrome 152 完成 38 個操作步驟、9 項組字檢查與 8 個無障礙樹檢查階段。雙視窗 `--verify-routing` 通過四個階段，驗證注入事件的路由與關窗後剩餘視窗的操作，未驗證畫面呈現。

### 快照與差異計算成本

Apple M5 上以 release 執行 `semantic_tree_scale` 三輪。每種規模每輪移動焦點 50 次，對各輪的 p50、p95 分別取中位數。使用同層、有名稱且可聚焦的節點，只計入 `semantic_tree()` 和 `changes_since()`，不含焦點移動、平台轉換及繪製。

| 節點數 | p50 | p95 | 每次變更節點數 |
| ---: | ---: | ---: | ---: |
| 100 | 8.29 µs | 10.17 µs | 2 |
| 1,000 | 71.04 µs | 72.63 µs | 2 |
| 10,000 | 1.020 ms | 1.113 ms | 2 |

每次只有新舊焦點節點變更，沒有移除節點或重排根節點。內容不變時差異為空。這組數據反映完整取樣後計算差異的成本，深層樹和長文字需獨立量測。

### 相容性

RSX 可省略新屬性。直接使用 Rust struct literal 建構 host props、`InteractionProperties`、`UiWorkProfile` 或 Button、IconButton、ToggleButton、Select 的 props 時需補齊新增欄位。完整比對 `AriaRole` 的下游程式需要處理新增的角色。

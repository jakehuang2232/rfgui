# RFGUI 焦點與鍵盤互動

基準版本為 `7d19a363`。F0、F1 固定既有行為並整合焦點管理，F2 建立節點互動規則，F3 加入鍵盤導覽。後續階段列為設計目標，各自驗收。引擎不依賴平台套件，RSX 巨集維持通用的 props 與 trait 介面。

## F0 既有契約

- Viewport 各自擁有 UI runtime 與焦點。鍵盤目標依序為有效的 keyboard capture、焦點、第一個 root。無節點時回報事件未送達。
- Focus 與 Blur 沿祖先冒泡。A 移至 B 時，先向 A 送出 Blur，related target 為 B，再向 B 送出 Focus，related target 為 A。重複指定同一個焦點不重送事件。
- 派送期間，ViewportControl 改變的焦點必須立即反映在 DispatchScene。事件命令在冒泡結束、arena 歸還後套用。
- 同一元件重建後，新實例收到 Focus。移除元件不對失效節點送出 Blur，須釋放失效的 capture，必要時送出 IME Disable。
- 保留 TextArea 的選取、組字、剪貼簿與 Tab 縮排行為。保留失去視窗焦點時的完整重設，視窗重新啟用政策留給 F4。

## F1 焦點核心

### 所有權與身分

每個 Viewport 只持有一份 FocusManager。它管理已通知的焦點、待處理目標和原因、鍵盤擷取。DispatchScene 提供同步視圖。TextArea 只持有編輯與繪製需要的元件狀態。Pointer Capture 與 IME 平台狀態仍由各自的輸入路徑處理。

NodeKey 只在建立它的 arena 內有效，兩個 arena 可能產生完全相同的 key。舊的原始 ID 介面僅接受本地 ID，無法從數值推斷來源。跨回呼保留目標時使用 NodeRef，解析時驗證 arena 所有權、slot 世代及節點實際攜帶的 ref。重綁舊節點不得清除另一個視窗的新綁定。

重建時優先驗證原本的 ref。沒有 ref 時只允許在同一 arena 內以無歧義的非零 stable ID 與相同 host 型別恢復。移除、型別替換及身分不明時放棄恢復。一般 frame 不為此掃描整棵樹。

### 呼叫方式與相容性

在元件內用 `use_node_ref()` 建立引用，每次建構將同一份 ref 綁到目標。以下片段展示事件中的焦點請求。

```rust
let editor = use_node_ref();
let target = editor.clone();
rsx! {
    <Element>
        <TextArea node_ref={editor} />
        <Element on_click={move |event: &mut ClickEvent| {
            event.meta.viewport().request_focus(&target);
        }}>
            "回到編輯器"
        </Element>
    </Element>
}
```

- Host 直接呼叫 `viewport.request_focus(&editor)` 會回報目標是否解析成功且符合焦點資格。若回呼重新導向，以 `focused_node_id()` 查詢最終結果。
- 既有 `set_focused_node_id` 仍接受本地 ID。直接呼叫會在返回前同步通知。事件回呼則在該事件冒泡後一起處理命令。
- 公開的 `EventCommand` 新增 `FocusRef(NodeRef)`。下游若逐一比對所有變體，需補上此分支。引用只在 UI 執行緒使用。
- Host 若要依據鍵盤事件決定是否產生後續輸入，請用 `dispatch_platform_key_event_outcome` 和 `allows_default()`。既有 `dispatch_platform_key_event` 回傳事件是否送達。

### 派送順序

1. 在正確的 Viewport runtime 內驗證請求。拒絕無效目標，不清除目前焦點。
2. 同一輪尚未通知的請求只保留最後一個有效目標及其原因。讀取焦點時可看到此目標。
3. 由單一迭代流程送出 Blur。期間的重新導向不能遞迴派送。Blur 的 related target 是送出當下的預定目標。
4. 重新讀取待處理目標，僅對最終目標送出 Focus。來源仍是原先失焦的節點。Focus 回呼產生的新請求延至下一輪。重複切換形成循環時停止並診斷，保留最後已通知的焦點。
5. 完整重設期間禁止回呼重新取得焦點或擷取，確保 IME 與輸入一致。一般事件命令須在事件返回前完成同步，無須等待下一次繪製。

### 鍵盤結果

| 欄位 | 意義 |
| --- | --- |
| dispatched | 事件送達，供既有 bool API 使用 |
| handled | 處理者已承接操作 |
| default_prevented | 取消預設動作 |
| propagation_stopped | 中止傳遞，單獨使用不取消預設動作 |

Native 與 Web runner 對已承接或取消的按鍵略過自身衍生的文字與剪貼簿操作。獨立的 DOM 事件與平台 IME 訊息仍按各自流程處理。Web 原生事件取消與鍵盤出入 canvas 須在 F3 以瀏覽器驗證。

## F2 節點互動

`Element`、`Text`、`TextArea`、`Image`、`Svg` 共用以下屬性。Arena 在建樹與增量更新時取出這些引擎屬性。自訂 host 可透過 `ElementTrait::focusable_by_default` 宣告預設值。

| 屬性 | 規則 |
| --- | --- |
| `focusable` | TextArea 預設可聚焦，包含唯讀欄位。一般容器和裝飾節點預設不可聚焦。明確指定 false 優先於 tab_index。 |
| `tab_index` | 指定整數即宣告可聚焦。負值只允許直接聚焦，零與正值可參與順序導覽。未指定時，可聚焦節點的有效值為零。 |
| `disabled` | 停用控制項及其內容。子節點無法自行解除祖先的停用狀態。 |
| `inert` | 停止整個子樹的互動，保留原有排版。與 disabled 分別反映在 NodeState。 |
| `auto_focus` | 首次掛載有此需求的節點時，按 root 與子節點順序選擇第一個合格目標。每個 Viewport 只處理一次。已有鍵盤、按下指標或明確焦點請求時不搶焦點。 |

```rust
rsx! {
    <Element>
        <TextArea auto_focus multiline={false} />
        <Element focusable disabled={saving} on_click={save}>"儲存"</Element>
        <Element tab_index={-1}>"詳細說明"</Element>
    </Element>
}
```

- 點擊以原命中節點派送，預設聚焦最近的合格祖先，沒有候選者時清除焦點。明確焦點請求、`suppress_focus_change()` 與 `prevent_default()` 優先。停用區域不會穿透到後方控制項，也不會清除既有焦點。
- 透過 `viewport.node_state(id)` 或 `event.meta.target().state()` 讀取有效狀態。`visible` 表示參與目前邏輯樹且未被背面剔除。未啟用的資源插槽排除於互動，捲動區外的節點仍能聚焦。判定過程只走訪祖先。
- 節點仍在樹上但失去焦點資格時，派送一次 Blur。子樹停止互動時，同時取消無效的擷取和待處理的點擊。恢復資格後不會自動取回焦點。
- 遷移時，原先直接聚焦的普通容器需加 `focusable` 或 `tab_index={-1}`。直接撰寫 ElementDescriptor 結構字面值的測試需填入 `interaction: Default::default()`。新欄位對應的屬性名稱由引擎保留。
- `NodeState::tab_stop()` 提供順序導覽資格查詢。

## F3 鍵盤導覽

按下 Tab 後，先將事件交給目前的鍵盤目標並處理事件命令。若元件沒有取消、承接、指定焦點或持有鍵盤擷取，Viewport 才會執行預設導覽。單獨呼叫 `stop_propagation()` 仍允許預設動作。Shift+Tab 反向走訪。放開按鍵、組字中及 Ctrl、Meta、Alt 組合鍵不啟動導覽。每個 keydown 含 repeat 最多前進一次。

- 正數 tab_index 依數值由小到大，其餘依多個 root 與子節點的邏輯順序。相同正數維持樹序。負值可作為點擊後的走訪起點，不能成為 Tab 的目的地。
- 索引在首次使用時建立，結構、root 順序、焦點資格或索引值改變後才重建。背景色、hover、捲動及一般焦點切換沿用原有順序。導覽當下重新確認候選節點的有效狀態。
- 呼叫 `focus_next()`、`focus_previous()` 會使用同一個導覽策略。透過 `set_focus_navigator` 安裝自訂策略，從 `FocusNavigationContext::stops()` 選擇當前視窗內的候選者。回傳值由 Viewport 再驗證。可用 `TreeOrderNavigator` 還原預設策略。
- Native 預設使用 `FocusBoundary::Wrap`。嵌入式 host 可指定 `FocusBoundary::Release`，在邊界用未處理的結果交回上層。Web Runner 採 Release，透過 Canvas 的 DOM capture listener 在 winit 取消預設行為前派送一次 Tab。瀏覽器負責在邊界移往前後的 DOM 元素。
- 文字輸入框可指定 `tab_behavior={TabBehavior::Navigate}` 或 `tab_behavior={TabBehavior::Indent}`。單行欄位預設導覽，唯讀欄位一律導覽。多行預設由 Tab 插入四個空白，Shift+Tab 移除游標所在行或選取範圍內各行的一層縮排。按 Escape 後接 Tab 或 Shift+Tab 可離開編輯器。

### 驗證

```sh
cargo test --locked -p rfgui --lib viewport::navigation
cargo test --locked -p rfgui-components --test focus_navigation
cargo run --locked -p examples --example focus_navigation
```

Chrome 驗收需使用支援 WebSocket 的 Node.js、與 Cargo.lock 同版的 wasm-bindgen CLI，以及可用的 WebGPU 環境。可用 CHROME_BIN 指定瀏覽器。測試在暫存設定檔啟動無頭 Chrome，透過迴環位址載入正式 Web Runner。檢查網頁按鈕、Canvas、兩個可編輯欄位、停用欄位及反向退出，結果寫入 target/browser-focus/browser-result.json。

```sh
cargo build --locked -p examples --target wasm32-unknown-unknown --example focus_navigation
wasm-bindgen target/wasm32-unknown-unknown/debug/examples/focus_navigation.wasm --target web --out-dir target/browser-focus --out-name rfgui
node scripts/test-browser-focus.mjs
```

## 後續階段與驗收

| 階段 | 交付與驗收條件 |
| --- | --- |
| F4 視窗與 IME | 分離 host、logical、active focus。驗證視窗恢復、selection、組字 owner、延遲 commit、擷取釋放與 cursor rect。 |
| F5 顯示 | 驗證 focus-visible、focus-within、輸入方式與巢狀自動捲動。Legacy 與 RetainMode 在 DPR 1、2 比對像素、失效範圍與閒置提交次數。 |
| F6 Scope | 限制 Modal 背景的鍵盤、滑鼠及程式焦點。測試空與巢狀對話框、跨 root popup、關閉後恢復以及原目標已刪除。 |
| F7 元件 | Button、Checkbox、Switch、Select、Slider、NumberField、Accordion、TreeView、Toggle 群組共用啟動語意。驗證方向鍵、群組單一停靠點、重複按鍵及取消。 |
| F8 整合 | 原生雙視窗可見呈現、瀏覽器、真實鍵盤與中日文 IME 分開驗收。量測 100、1,000、10,000 節點。檢查 Accessibility、Plugin 介面與相容性文件，移除已被取代的決策路徑。 |

導覽策略與擴充邊界參照 Plugin Architecture P6 的 FocusNavigator 設計。離屏像素、注入事件、WASM 編譯均有各自的驗證範圍，實機呈現與作業系統輸入需另行取得證據。

# RFGUI 焦點與鍵盤互動

基準版本為 `7d19a363`。F0、F1 固定既有行為並整合焦點管理，F2 建立節點互動規則，F3 加入鍵盤導覽，F4 分離視窗啟用狀態、焦點與組字工作階段，F5 加入焦點提示及捲動，F6 加入 Modal 的輸入範圍。後續階段列為設計目標，各自驗收。引擎不依賴平台套件，RSX 巨集維持通用的 props 與 trait 介面。

## F0 既有契約

- Viewport 各自擁有 UI runtime 與焦點。鍵盤目標依序為有效的 keyboard capture、焦點、第一個 root。無節點時回報事件未送達。
- Focus 與 Blur 沿祖先冒泡。A 移至 B 時，先向 A 送出 Blur，related target 為 B，再向 B 送出 Focus，related target 為 A。重複指定同一個焦點不重送事件。
- 派送期間，ViewportControl 改變的焦點必須立即反映在 DispatchScene。事件命令在冒泡結束、arena 歸還後套用。
- 同一元件重建後，新實例收到 Focus。移除元件不對失效節點送出 Blur，須釋放失效的 capture，必要時送出 IME Disable。
- 保留 TextArea 的選取、組字、剪貼簿與 Tab 縮排行為。F4 起以視窗暫停與恢復取代失焦時的完整重設。

## F1 焦點核心

### 所有權與身分

每個 Viewport 只持有一份 FocusManager。它管理已通知的焦點、待處理目標和原因、鍵盤擷取。DispatchScene 提供同步視圖。TextArea 只持有編輯與繪製需要的元件狀態。F4 起由焦點管理器持有文字輸入工作階段，Pointer Capture 仍由指標輸入路徑處理。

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

## F4 視窗與 IME

### Host 契約

| 查詢 | 視窗 A 作用中 | 切到視窗 B | 回到 A，原欄位仍有效 |
| --- | --- | --- | --- |
| `has_host_focus()` | true | false | true |
| `logical_focus_node_id()` | A 的編輯器 | A 的編輯器 | A 的編輯器 |
| `focused_node_id()` | A 的編輯器 | None | A 的編輯器 |
| 鍵盤與指標擷取 | 依事件而定 | 全部解除 | 不自動恢復 |

- 新建 Viewport 預設可接收輸入。Runner 建立後依視窗實際焦點初始化。使用 App 的 host 只需呼叫 `dispatch_app_event(&AppEvent::HostFocus(active), services)`，狀態會在 App 回呼前更新。其餘 host 直接呼叫 `set_host_focus(bool)`。重複的值不重送節點通知。
- 暫停時釋放按鍵、修飾鍵、hover、拖曳、擷取及組字。焦點變更使用新增的 `FocusReason::WindowDeactivation`，下游若完整比對 enum 需補分支。背景視窗拒絕焦點請求與輸入。恢復時重驗目標，以 `WindowActivation` 通知。停用、inert、移除或身分不明會放棄恢復。首次 auto_focus 等視窗啟用後才套用。
- TextArea 暫停時保留選取範圍，取消尚未由平台確認的組字，停止游標閃爍。暫停與恢復略過編輯器的 on_blur 和 on_focus，避免提交表單或重新全選。一般欄位切換沿用原先的 Blur 語意。需要捨棄記憶目標時呼叫 `clear_input_state()`。Web 以 Tab 離開 Canvas 時會先清除欄位焦點，重新進入時依導覽方向起步。

### 輸入路徑

鍵盤擷取與 root 後備只適用於按鍵。文字、剪貼簿和 IME 送給仍符合焦點資格的作用中目標。每個 Viewport 持有獨立的組字狀態。TextArea 在 ImeCommit 插入內容一次，後續 TextInput 只供觀察。若回呼改變焦點，後續事件不會轉送新目標。

可辨識組字開始的 host 以 `begin_ime_session()` 取得 TextInputSession，更新和結束時分別呼叫 `dispatch_ime_preedit_for_session` 與 `finish_ime_session`。空結果表示取消。憑證只適用於原視窗、節點及該次組字。焦點改變、節點重建、視窗停用或已完成的憑證都會失效。

winit 原生事件缺少組字識別碼。共用轉接器使用 `dispatch_app_ime_preedit` 和 `dispatch_app_ime_commit`，在 App 回呼之前確認擁有者。空 preedit 仍保留擁有者，容許接續的 commit。中斷後會略過下一筆無法辨識來源的 commit，新的非空 preedit 可開始下一次組字。若舊 commit 在下一次組字開始後才到達，僅靠 winit 訊息無法區分。平台能保存憑證時應使用上述工作階段介面。

候選窗座標以 `focused_ime_cursor_rect()` 查詢。引擎直接使用節點與祖先捲動偏移，在畫面處理結束時同步邏輯像素座標。座標及 DPR 都相同時不重送。元件可實作 `EventTarget::ime_cursor_rect_in` 讀取子節點排版。

### 驗證

```sh
cargo test --locked -p rfgui --lib viewport::host_focus_tests -- --test-threads=1
cargo test --locked -p examples --test caret_blink_tests --test scroll_coordinate_tests -- --ignored --test-threads=1
cargo run --locked -p examples --example multi_window --features renderer-perf -- --verify-routing
```

沿用 F3 的 Chrome 命令驗證 DOM 組字中斷、過期確認、恢復後單次插入，以及順向與反向導覽。原生雙視窗測試注入 Focused 和滑鼠事件，Metal 測試使用離屏畫面。實體鍵盤、系統候選窗及輸入法仍列入 F8 驗收。

## F5 焦點顯示與自動捲動

### 查詢與輸入方式

事件處理器用 `event.meta.target().state()` 或 `event.meta.current_target().state()`，host 用 `viewport.node_state(key)`。兩者都依作用中的目標計算。視窗暫停時，保留的邏輯目標不顯示焦點。

| NodeState 欄位 | 條件 |
| --- | --- |
| `focused` | 目前作用中的鍵盤焦點 |
| `focus_visible` | 作用中焦點且目前使用鍵盤，或作用中焦點是文字輸入元件 |
| `focus_within` | 焦點在本身或邏輯子樹內，包含中間的非停靠容器 |

每個 Viewport 各自維護 `input_modality()`。起始為 `InputModality::Unspecified`。有效的指標按下會切換為 Pointer。鍵盤導覽或非組字的按鍵按下會切換為 Keyboard。只移動滑鼠、單按修飾鍵和放開按鍵都保留原有模式。程式請求、回呼重新導向、視窗暫停與恢復也會沿用原有模式。同一節點上的模式變化可更新焦點框，不重送 Focus 或 Blur。

### 焦點框

```rust
use rfgui::{style::Color, ui::{FocusRing, rsx}, view::{Element, TextArea}};

let group = FocusRing::new(Color::rgb(82, 130, 171), 1);
let field = FocusRing::new(Color::rgb(37, 99, 235), 2);
let form = rsx! {
    <Element focus_within_ring={group}>
        <TextArea focus_ring={field} />
    </Element>
};
```

- `focus_ring` 預設為 2 個邏輯像素的藍框。`focus_within_ring` 預設關閉。兩者同時成立時，節點本身的焦點框優先。使用 `FocusRing::NONE` 可讓有自訂提示的元件關閉預設框，不影響狀態查詢。
- 一般元件的框位於內側。文字輸入元件的框位於外側，保留文字、選取、游標與 IME 底線空間。可用 `ElementTrait::is_text_input_host()` 宣告自訂文字輸入元件。外框受祖先裁切，設計表單時需預留框寬。
- 框不改變排版、命中區或捲動範圍。文字編輯器即使用滑鼠取得焦點也會顯示提示。新增的兩個 host 屬性適用於內建標籤。直接建立 props 結構字面值的呼叫端要補上這兩個欄位或使用預設值。
- 焦點轉移完成後，沿最後目標的祖先鏈比對新舊框。僅框有變化的節點收到繪製失效。共用祖先和旁支維持原狀。框沿用節點的繪製屬性，在子節點後畫出，參與一般錄製、快取和合成。

### 捲動與驗收

鍵盤或程式移動焦點時，從最內層捲動區開始逐層揭露最後目標。每層用實際捲動量換算下一層的座標。目標跨越捲動區兩端時保留閱讀位置。首次排版前取得焦點會等候有效尺寸。指標取得焦點及視窗恢復不額外捲動整個元件。一般重繪不會把使用者捲回焦點，文字輸入另沿用游標跟隨機制。

原規劃包含 Legacy 對照。此版本已於 `129e9822` 移除 Legacy，`0823780f` 記錄 RetainedAuto 為唯一渲染器。DPR 1、2 的離屏驗收使用實際繪製像素，對照新建與已繪製過的 Viewport、檢查切換前後差異範圍、祖先裁切及每個 DPR 連續 20 次閒置重繪的表面取得與提交計數。元件層另驗證繪製失效旗標。實體視窗驗收保留於 F8。

```sh
cargo test --locked -p rfgui --lib viewport::focus_visual_tests -- --test-threads=1
cargo test --locked -p examples --test focus_visual_tests -- --ignored --test-threads=1
cargo test --locked -p rfgui --lib native_text_area_ime_event_lifecycle_stays_retained -- --ignored --test-threads=1
```

## F6 Modal 焦點範圍

### 宣告與所有權

在對話框容器上標記 `modal`。一般選單、工具提示及使用 viewport 裁切的浮層維持既有行為。只有跨子樹或跨 root 的 Popup 才需要用 `scope_owner` 指向同一個 Viewport 中對話框容器的 `node_ref`。例如在元件的 render 內建立兩個根節點。

```rust
use rfgui::ui::{RsxNode, rsx, use_node_ref};
use rfgui::view::{Element, TextArea};

let dialog = use_node_ref();
let roots = RsxNode::fragment(vec![
    rsx! {
        <Element modal node_ref={dialog.clone()}>
            <TextArea auto_focus multiline={false} />
        </Element>
    },
    rsx! {
        <Element scope_owner={dialog.clone()}>
            <Element focusable />
        </Element>
    },
]);
```

- `viewport.active_modal_node_id()` 回傳目前最上層的對話框。已掛載的對話框依啟用順序堆疊，最後開啟者取得輸入。關閉時移除該容器或將 `modal` 設為 false。暫時停用整個對話框仍會阻擋背景。
- Popup 的擁有者必須是目前最上層的對話框。找不到擁有者、指向一般節點或跨視窗的引用都不會取得輸入。關閉時應一併移除該 Popup。只有同一個視窗內的 root 能建立這種關係。
- `modal` 與 `scope_owner` 是 Element 的輸入屬性。版面、繪製層級、遮罩及關閉策略由應用程式決定。`PopupStack` 的命中優先順序不授予輸入資格。使用 `InteractionProperties` 結構字面值的程式需補欄位或使用預設值。因持有 NodeRef，此型別改為 Clone，原本依賴 Copy 的呼叫端需借用或明確複製。

### 焦點生命週期

1. 開啟時記住原目標，解除舊的擷取與未完成的點擊、拖曳。依序選擇範圍內有效的 `auto_focus`、第一個 Tab 停靠點、可聚焦的對話框本身。
2. Tab 和 Shift+Tab 在最上層範圍內循環，包括其跨 root Popup。即使 Web 平常使用 Release，空對話框仍會攔住 Tab。可互動的空對話框以容器接收 Escape 等按鍵，文字和剪貼簿仍需有效的欄位焦點。
3. 背景節點的 `NodeState::inert` 為 true。程式焦點、回呼重新導向、自訂導覽與擷取皆會檢查範圍。節點事件沿輸入路徑冒泡，遇到對話框就停止。跨 root Popup 的輸入父節點為對話框，`focus_within` 也沿此路徑計算。捲動只沿實際排版祖先傳遞，停在 Popup 或對話框邊界。
4. 關閉時再次驗證原目標。若已消失或不能聚焦，仍有下層對話框時使用其進入規則，否則保留空焦點。若下層先關閉，下一層接手其返回目標。視窗暫停時只更新邏輯焦點，恢復後才重新派送 Focus。
5. 視窗層級的 App 事件及全域指標觀察器仍屬 host 層。應用程式若有自行處理的全域快捷鍵，需自行決定 Modal 期間可用的命令。輸入範圍約束的是引擎的節點派送。

### 驗證

```sh
cargo test --locked -p rfgui --lib viewport::modal_tests -- --test-threads=1
cargo run --locked -p examples --example focus_navigation
```

範例中先聚焦 Email，按 F2 開啟說明。Shift+Tab 從 Back 前往 Done，Tab 再回到 Back。點擊框外的 Canvas 邊緣後，Tab 仍能前往 Done。Escape 關閉並回到 Email。沿用 F3 的 Chrome 驗收命令，另檢查關閉後的 Tab 可正常移往 Canvas 後方的 DOM 按鈕。

## 後續階段與驗收

| 階段 | 交付與驗收條件 |
| --- | --- |
| F7 元件 | Button、Checkbox、Switch、Select、Slider、NumberField、Accordion、TreeView、Toggle 群組共用啟動語意。驗證方向鍵、群組單一停靠點、重複按鍵及取消。 |
| F8 整合 | 原生雙視窗可見呈現、瀏覽器、真實鍵盤與中日文 IME 分開驗收。量測 100、1,000、10,000 節點。檢查 Accessibility、Plugin 介面與相容性文件，移除已被取代的決策路徑。 |

導覽策略與擴充邊界參照 Plugin Architecture P6 的 FocusNavigator 設計。離屏像素、注入事件、WASM 編譯均有各自的驗證範圍，實機呈現與作業系統輸入需另行取得證據。

# RFGUI 焦點與鍵盤互動

基準版本為 `7d19a363`。F0、F1 固定既有行為並整合焦點管理，F2 建立節點互動規則，F3 加入鍵盤導覽，F4 分離視窗啟用狀態、焦點與組字工作階段，F5 加入焦點提示及捲動，F6 加入 Modal 的輸入範圍，F7 將鍵盤啟動、數值輸入、選單與群組導覽整合到元件。F8 分開驗證導覽效能、擴充介面、平台輸入與畫面呈現。引擎不依賴平台套件，RSX 巨集維持通用的 props 與 trait 介面。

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
        <Element on_click={move |_: &mut ClickEvent| target.focus()}>
            "回到編輯器"
        </Element>
    </Element>
}
```

- Host 直接呼叫 `viewport.request_focus(&editor)` 會回報目標是否解析成功且符合焦點資格。若回呼重新導向，以 `focused_node_id()` 查詢最終結果。
- 既有 `set_focused_node_id` 仍接受本地 ID。直接呼叫會在返回前同步通知。事件回呼則在該事件冒泡後一起處理命令。
- `NodeRef` 與事件的 `EventTarget` 都提供 `focus`、`blur`、`scroll_to`、`scroll_by`、`scroll_into_view`、`select_all`、`select_range`、`undo` 與 `redo`。`NodeRef` 也能在計時器與 mount 回呼中使用，引用只在 UI 執行緒使用。事件中以 `event.meta.node(&node_ref)` 或 `event.meta.node(id)` 取得該節點的 `EventTarget`，用來讀取捲動位置等狀態。
- 焦點與選取在事件結束後處理。捲動等下一次版面計算完成，因此同一個處理函式新增的內容已計入範圍。尚未掛載的 `NodeRef` 保留到下一個 frame 的版面計算之後，屆時仍未掛載就放棄。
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

Native 與 Web runner 對已承接或取消的按鍵略過自身衍生的文字與剪貼簿操作。獨立的 DOM 事件與平台 IME 訊息仍按各自流程處理。Web 原生事件取消與鍵盤出入 canvas 的瀏覽器測試見 F3。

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
5. [F13 快捷鍵](SHORTCUTS.md)沿輸入父節點查找，Modal 期間會阻擋背景及 App 命令。視窗層級的原始 App 事件及全域指標觀察器仍屬 host 層，直接在這些回呼執行的命令須自行檢查範圍。

### 驗證

```sh
cargo test --locked -p rfgui --lib viewport::modal_tests -- --test-threads=1
cargo run --locked -p examples --example focus_navigation
```

範例中先聚焦 Email，按 F2 開啟說明。Shift+Tab 從 Back 前往 Done，Tab 再回到 Back。點擊框外的 Canvas 邊緣後，Tab 仍能前往 Done。Escape 關閉並回到 Email。沿用 F3 的 Chrome 驗收命令，另檢查關閉後的 Tab 可正常移往 Canvas 後方的 DOM 按鈕。

## F7.1 共用鍵盤啟動

`Element` 必須取得焦點且明確宣告 `keyboard_activation` 才有預設啟動行為。設定啟動方式不會將節點加入 Tab 順序。一般容器、文字輸入和沒有焦點的 root 保留原有按鍵處理。

```rust
use rfgui::ui::{ClickEvent, KeyboardActivation, rsx};
use rfgui::view::Element;

let button = rsx! {
    <Element focusable keyboard_activation={KeyboardActivation::Button}
        on_click={|e: &mut ClickEvent| {
            let key = e.activation_key();
            // 滑鼠點擊時 key 為 None，鍵盤啟動時為實際按鍵。
            println!("{key:?}");
        }}/>
};
```

| KeyboardActivation | Enter 和數字鍵盤 Enter | 空白鍵 | 系統重複按鍵 |
| --- | --- | --- | --- |
| Button | 按下觸發 | 放開觸發 | 忽略 |
| Space | 留給按鍵處理器 | 放開觸發 | 忽略 |
| RepeatButton | 按下觸發 | 按下觸發 | 同一次按壓才觸發 |

- 先冒泡 KeyDown 或 KeyUp，再決定預設行為。`prevent_default()`、`mark_handled()` 或明確的焦點請求可阻止啟動。只呼叫 `stop_propagation()` 仍允許預設行為。host 應依 `DispatchOutcome::allows_default()` 判斷是否衍生文字輸入。
- 每個 Viewport 同時保留一組節點、按鍵及啟動方式。`NodeState::pressed` 從接受按下後持續到放開或取消。失焦、視窗暫停、切換 Modal、取得鍵盤擷取、指標按下、Escape、Ctrl／Alt／Meta 組合、IME 組字、停用、inert、節點重建或改變啟動方式，都會取消按壓。焦點回來也不會恢復先前的按壓。
- 鍵盤 Click 沿同一條節點路徑冒泡，回呼的焦點請求帶有 `FocusReason::Keyboard`。來源為 `EventSource::Synthetic`，`click_count` 為 0，`pointer.button` 為 None，座標取節點中心。鍵盤啟動不會產生指標按下或放開事件，也不會更新連點計數。
- `cargo test --locked -p rfgui --lib viewport::activation -- --test-threads=1` 驗證事件順序、取消、按住重複、重建及視窗隔離。依 F3 步驟建置範例後執行 `node scripts/test-browser-focus.mjs`，確認 Done 在 Enter 按下時關閉，Back 在空白鍵重複按下時仍保留焦點，放開後回到 Email。

## F7.2 基本元件

| 元件 | 啟動方式 | 回呼與狀態 |
| --- | --- | --- |
| Button、IconButton | Button | 只執行一次 `on_click`。 |
| ToggleButton | Button | 沿用 `on_click`。單獨使用時由呼叫端提供 `selected`。在 ToggleButtonGroup 內由群組更新選取值並呼叫 `on_change`。 |
| Checkbox、Switch | Space | 放開空白鍵才切換值，並以新值呼叫一次 `on_change`。Enter 保留給外層按鍵處理。 |
| 帶有 `repeat` 和 `on_click` 的 Button | RepeatButton | 按下時觸發一次，之後每個系統重複按鍵各觸發一次。放開時不再觸發。 |

以上元件停用時都會跳過 Tab 並拒絕啟動。鍵盤啟動沿用元件現有的點擊處理，保留受控值、元件內部狀態和群組的更新流程。群組方向鍵及單一 Tab 停靠點見 F7.5。

長按 Button 時，鍵盤的重複速率由 host 決定。滑鼠左鍵使用獨立計時器，按下時立即觸發，持續 400 毫秒後開始重複，之後每 75 毫秒觸發一次。移過文字或圖示時繼續計時，離開按鈕時暫停。按住移回會繼續，已放開才移回或按鈕失焦則取消。

### 驗證

```sh
cargo test --locked -p rfgui-components --test keyboard_activation --test focus_navigation -- --test-threads=1
cargo test --locked -p rfgui-components --test retained_controls -- --ignored --test-threads=1
```

第一組透過 Viewport 對實際元件樹派送按鍵。第二組需要原生 GPU，驗證離屏畫面及指標長按、移出移入、放開、切換鍵盤、視窗失焦等操作。計時器由測試推進，檢查回呼次數與來源。

## F7.3 數值元件

- Slider 的右鍵與上鍵增加一格，左鍵與下鍵減少一格。Home、End 移至兩端，PageUp、PageDown 移動總格數的十分之一，無條件進位。鍵盤與拖曳共用 `option_count` 的刻度，所有值都限制在上下限內。對調的上下限會先排序。
- NumberField 以編輯區為唯一 Tab 停靠點。兩個步進按鈕保留指標操作和直接聚焦。編輯區的上、下鍵與按鈕共用步進及範圍檢查，會同步更新數值與顯示字串。左右鍵、Home、End、Shift 選取與文字編輯仍由 TextArea 處理。
- TextArea 新增 `on_key_down`。IME 組字期間略過這個回呼。其餘按鍵先交給回呼，若已 `mark_handled()` 或 `prevent_default()` 就略過內建編輯。只呼叫 `stop_propagation()` 仍會執行編輯。
- 元件的方向鍵命令只在具有焦點且沒有 Ctrl、Alt、Meta 或 Shift 時執行。按鍵回呼要求的焦點移動使用 `FocusReason::Keyboard`。

### 焦點還原與指標邊界

- 重新掛載相同目標或返回對話框開啟者使用 `FocusReason::Restoration`，避免將畫面捲回目標。下游窮舉此列舉時須補上新分支。指標自然聚焦仍使用 Pointer，事件回呼主動要求焦點使用 Programmatic，會捲動至目標。
- 切換 Modal 前先對原範圍發出 Leave 和 Cancel。視窗層的移動、放開 hook 可以結束跨越對話框範圍的操作。失效按壓的滑鼠放開只通知觀察器，不送進新對話框。
- disabled 子節點會擋下 PointerDown，避免誤觸祖先或移走焦點。懸停、移動、滾輪和未捕捉的 PointerUp 會退回最近可互動的祖先。因此祖先可能只收到 PointerUp，處理放開事件時應先確認自己曾開始按壓或拖曳。停用節點仍可被捲入畫面，隱藏與 inert 目標除外。
- 目前 `refresh_roving` 在拓撲或導覽版本改變後會重新掃描所有 roving 群組。未變動的版本直接沿用上次結果。含大量群組且經常增刪節點的頁面仍有此成本。

## F7.4 Select

焦點留在觸發器上。Tab、Shift+Tab、視窗重新啟用與對話框關閉後的焦點還原都保持選單關閉。以指標取得焦點或明確啟動才開啟。已選取且可用的項目是初始候選項，否則從第一筆可用項目開始。

| 操作 | 結果 |
| --- | --- |
| 上、下鍵 | 移動候選項並跳過停用項目。到達端點後停住。關閉時先開啟選單。 |
| Home、End | 預覽第一筆或最後一筆可用項目。 |
| Enter、數字鍵盤 Enter、空白鍵 | 關閉時開啟選單，開啟時確認候選項並關閉。空白鍵在放開時啟動。 |
| Escape | 選單開啟時取消，保留原值與焦點。選單關閉後交給外層處理。 |
| Tab、Shift+Tab、失焦 | 關閉且不提交候選項。Tab 依 Viewport 導覽規則移動。 |

空選單及全部停用時不會寫入值。`Element active_descendant` 標記新候選項。排版完成後，Viewport 檢查它仍屬於目前焦點，再捲動至可見範圍。焦點或候選項造成排版後的捲動時，須在同一幀完成位置更新，再取得繪製所需的捲動資訊。

## F7.5 群組導覽

`Element roving={RovingFocus::Group}` 管理明確標示為 `Item` 或 `Preferred` 的子孫。子群組、項目及 `Boundary` 都會停止向下收集。每組優先取最後取得焦點的有效項目，其次是有效的首選項目，再其次為第一個可用項目。其他成員的有效 `tab_index` 為 -1。群組沒有可用項目時，Tab 直接跳過。

元件透過 `EventTarget::roving_items()` 依樹序取得當次派送的成員，無法聚焦者保留空位。群組成員與焦點紀錄歸屬各自的 Viewport。方向鍵只移動焦點，選取由 Enter 或空白鍵確認。

| 元件 | 操作 |
| --- | --- |
| Accordion | Enter、空白鍵展開或收合。收合內容標為 inert。單獨使用時標題保留自己的 Tab 停靠點。 |
| AccordionGroup | 包住一組 Accordion，標題共用一個停靠點。上、下鍵循環，Home、End 跳到兩端。展開內容的控制項可獨立導覽。 |
| ToggleButtonGroup | 水平群組用左、右鍵，垂直群組用上、下鍵，循環且略過停用項目。Home、End 跳到兩端。未傳入 binding 時各組使用自己的狀態。 |
| TreeView | 上、下鍵與 Home、End 走訪可見且可用的列，不循環。右鍵展開或進入第一個可用的直接子項，左鍵收合或回到可用祖先。啟動沿用原點擊行為，選取該列，若為分支則同時切換展開狀態。 |

## F7.6 整合驗證

```sh
cargo test --locked -p rfgui --lib viewport::navigation -- --test-threads=1
cargo test --locked -p rfgui-components --test keyboard_activation --test composite_navigation --test focus_navigation -- --test-threads=1
cargo test --locked -p rfgui-components --test retained_controls -- --ignored --test-threads=1
```

依 F3 的 WASM 建置步驟執行 `node scripts/test-browser-focus.mjs`。F4 鍵開啟控制項對話框，依序操作 NumberField、Slider、Select 及 ToggleButtonGroup。Apply 讀回 `5 26 Final Right`，並檢查 Tab 在對話框內循環及 Escape 返回原欄位。原生離屏測試另驗證長清單的捲動、末列文字與反白、繪製完整性，以及取消與確認的差異。

直接使用 Rust 結構字面值建立 props 的下游需補上新增欄位，包含 Button 的 `tab_index`、TextArea 的 `on_key_down`，以及 Element 的 `keyboard_activation`、`roving` 和 `active_descendant`。使用 RSX 時可省略這些選用屬性。

## F8 整合驗收

### 擴充介面與相容性

- Host 收到輔助技術的聚焦動作時，呼叫 `viewport.request_accessibility_focus(&target)`。目標須綁定本視窗的 `NodeRef`，接受直接聚焦且在目前 Modal 範圍內。負的 `tab_index` 可以接受動作。視窗暫停、目標失效或停用時回傳 false，保留現有焦點。
- 接受請求時回傳 true。因該請求而發生的 Blur 和 Focus 帶有 `EventSource::Accessibility` 與 `FocusReason::Programmatic`，保留輸入模式。回呼重新導向視為新請求。Host 在呼叫後以 `focused_node_id()` 取得最後焦點。這個介面只處理焦點動作。F9 已加入[語意樹與平台轉接](SEMANTICS.md)，平台讀屏實測分開記錄。
- Plugin Architecture P6 的焦點走訪已提供靜態 Rust 介面 `rfgui::view::FocusNavigator`。動態 Plugin 的 NodeHandle 和 ABI 尚未實作。每個 Viewport 可換入策略，以 `FocusNavigationContext::stops()` 取得候選者，並可委派給 `TreeOrderNavigator`。只能回傳本次走訪的本地 ID。Viewport 重驗成員和停靠資格，保留 Modal 與視窗啟用限制。相同數值的 ID 不具跨視窗身分保證。外部 crate 用法見 [整合測試](../../../tests/focus_navigation.rs)。
- 原有 `set_focused_node_id` 和隱藏的 `dispatch_focus_event`、`dispatch_blur_event` 都經由焦點管理器。後兩者的 bool 表示請求是否接受。重複聚焦不重送事件，只有目前作用中的焦點能接受 Blur。原先手動送出通知的呼叫端應改用 `request_focus` 或 `set_focused_node_id(None)`。
- KeyDown、KeyUp、Focus、Blur、文字、組字及剪貼簿共用冒泡流程。事件後新增的 dirty 旗標向祖先傳遞，移除本地旗標時才重新合併子節點快取。Modal 的返回目標也透過 `logical_focus_node_id()` 取得。

### CPU 量測

```sh
cargo test --locked --release -p rfgui --lib viewport::navigation::tests::scale -- --include-ignored --nocapture --test-threads=1
```

Apple M5 上的一次 Release 量測，單位為微秒。先用小樹暖機，再為每個規模建立獨立 Viewport。節點總數含一個根節點，其餘都是同層、可聚焦的 Element。首次和重建欄各量一次。暖機後每個規模計時 10,000 次 Tab keydown，逐次核對目標。包含事件冒泡、焦點通知與繪製失效，排除建樹、版面配置、GPU 與顯示延遲。

| 節點數 | 首次 Tab | 快取命中 P50 | 快取命中 P95 | 停用首項後首次 Shift+Tab |
| ---: | ---: | ---: | ---: | ---: |
| 100 | 2.250 | 0.667 | 0.709 | 2.000 |
| 1,000 | 10.166 | 0.666 | 0.750 | 6.375 |
| 10,000 | 77.042 | 0.834 | 0.959 | 72.666 |

常規回歸檢查索引只建一次、連續 Tab 期間 dirty 快取修復走訪的子節點數為零、停用首項後索引僅再建一次，並檢查反向走訪與跨界。時間數值供同環境比較。大量負索引、隱藏候選者、深樹及自訂策略可能需要額外走訪。

### 分項驗收

| 項目 | 本次結果與範圍 |
| --- | --- |
| 瀏覽器 | Chrome 152 無頭模式，34 個 CDP 操作檢查與 9 個 DOM 組字檢查通過。含取消、遲到的確認、日文轉換與再次組字。建置與執行步驟見 F3。 |
| 原生事件 | `--verify-routing` 四階段通過。向兩個原生視窗注入 winit 焦點與指標事件，確認 A 暫停時只保留邏輯焦點、B 不繼承、A 恢復，關閉 A 後 B 可繼續操作。 |
| 組字轉接 | Viewport 工作階段與 winit 轉接測試通過。用注音與日文假名測試更新、選字確認、切換視窗與丟棄過期確認。 |
| Metal 離屏 | 焦點框、游標、捲動座標、控制項、渲染排程及 IME 生命週期等 26 項 GPU 離屏測試通過。 |
| 原生可見呈現 | macOS 分成兩個獨立視窗時通過。系統偏好為「永遠」使用分頁時，預設 `--verify` 仍會逾時。 |
| 實體鍵盤 | 已記錄 Name → Email → Name，過程跳過 Disabled。說明視窗中 Shift+Tab 從 Back 移到 Done，關閉後回到 Name。 |
| 系統中文輸入法 | 原生組字更新後收到一次長度 2 的確認，Name 更新至長度 2。再次組字時切換 App，回來後未收到額外確認，Email 沒有變更事件。 |
| 系統日文輸入法 | 本輪依使用者指定不測。 |

#### 2026-12-17 原生驗收紀錄

macOS 27.3（26C62），顯示縮放 2×。以 `renderer-perf` 執行 `multi_window`。當 `AppleWindowTabbingMode=always`，系統只列出一個可見視窗，另一個視窗兩次測試分別有 19、20 次取得表面失敗，皆停在階段 0。僅對測試程序指定手動分頁後，四階段通過，系統偏好保持不變。

| 階段 | A 計數 / present | B 計數 / present |
| --- | --- | --- |
| 0 首幀 | 0 / 1 | 100 / 1 |
| 1 更新 A | 1 / 2 | 100 / 1 |
| 2 暫停及恢復後關閉 A | 已關閉 | 100 / 2 |
| 3 取消觸控後再點按 B | 已關閉 | 101 / 3 |

最終訊息為 `two-window verification passed (routing and presentation)`。雙視窗測試透過 winit 注入輸入事件，另以 `focus_navigation` 驗收實體鍵盤和系統組字。

原生範例只記錄焦點、組字和確認長度。焦點框、空白鍵放開時機、切回 App 的選取範圍、實際使用的注音輸入法、候選窗位置與組字取消後的畫面仍待操作者確認。

```sh
cargo test --locked -p rfgui --test focus_navigation
cargo test --locked -p examples --lib winit_ime
cargo run --locked -p examples --example multi_window --features renderer-perf -- --verify-routing
cargo run --locked -p examples --example multi_window --features renderer-perf -- --verify
# macOS 自動合併分頁時，僅對本次程序指定手動分頁
cargo run --locked -p examples --example multi_window --features renderer-perf -- --verify -AppleWindowTabbingMode manual
cargo run --locked -p examples --example focus_navigation
```

1. **雙視窗呈現**　在可見桌面執行 `--verify`。兩窗都必須有首幀，A 更新時 B 的 present 次數維持不變，關閉 A 後 B 必須再呈現更新。記錄兩窗各階段計數及最終成功訊息。
2. **實體鍵盤**　在 `focus_navigation` 以 Tab、Shift+Tab 往返 Name 與 Email，確認焦點框跳過 Disabled。F2 開啟說明，Shift+Tab 至 Done，以 Enter 關閉並回到原欄位。重開後按住空白鍵，放開才關閉。切換應用程式再回來，確認原欄位及選取範圍保留。
3. **系統注音**　在空白 Name 輸入「臺灣」。檢查候選窗跟隨游標、確認後只插入一次、Email 不變。再次組字中切換視窗，回來後確認未提交文字已取消。
4. **系統日文**　在空白 Email 輸入「にほんご」，轉換成「日本語」。先取消再重做，確認只插入一次且 Name 不變。兩種輸入法都需記錄系統版本、輸入法與候選窗位置。原生範例會輸出 Host 焦點、Tab、組字及確認長度，可與欄位變更對照，不印出輸入內容。

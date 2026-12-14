# RFGUI 焦點與鍵盤互動

基準版本為 `7d19a363`。F0、F1 先固定既有行為並整合焦點管理。後續階段列為設計目標，各自驗收。引擎不依賴平台套件，RSX 巨集維持通用的 props 與 trait 介面。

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

- Host 直接呼叫 `viewport.request_focus(&editor)` 會回報目標是否解析成功。若回呼重新導向，以 `focused_node_id()` 查詢最終結果。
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

## 後續階段與驗收

| 階段 | 交付與驗收條件 |
| --- | --- |
| F2 節點互動 | 統一 focusable、tab_index、disabled、inert、auto_focus 和 NodeState。滑鼠尋找合格祖先，保留 suppress_focus_change。唯讀輸入框與捲動區外節點仍可聚焦。 |
| F3 導覽 | 依已提交的多 root 邏輯順序走訪。正數優先、零依樹序、負數跳過。接入可替換的 FocusNavigator，僅在資格與結構改變時重建索引。測試 Tab、Shift+Tab、組字保護、縮排退出、Select、Native 循環及 Web 交還焦點。 |
| F4 視窗與 IME | 分離 host、logical、active focus。驗證視窗恢復、selection、組字 owner、延遲 commit、擷取釋放與 cursor rect。 |
| F5 顯示 | 驗證 focus-visible、focus-within、輸入方式與巢狀自動捲動。Legacy 與 RetainMode 在 DPR 1、2 比對像素、失效範圍與閒置提交次數。 |
| F6 Scope | 限制 Modal 背景的鍵盤、滑鼠及程式焦點。測試空與巢狀對話框、跨 root popup、關閉後恢復以及原目標已刪除。 |
| F7 元件 | Button、Checkbox、Switch、Select、Slider、NumberField、Accordion、TreeView、Toggle 群組共用啟動語意。驗證方向鍵、群組單一停靠點、重複按鍵及取消。 |
| F8 整合 | 原生雙視窗可見呈現、瀏覽器、真實鍵盤與中日文 IME 分開驗收。量測 100、1,000、10,000 節點。檢查 Accessibility、Plugin 介面與相容性文件，移除已被取代的決策路徑。 |

導覽策略與擴充邊界參照 Plugin Architecture P6 的 FocusNavigator 設計。離屏像素、注入事件、WASM 編譯均有各自的驗證範圍，實機呈現與作業系統輸入需另行取得證據。

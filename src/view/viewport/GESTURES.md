# F12 手勢與觸控

## F12.1 輸入架構審查

以 `e6b42535` 為基準。原生與 Web runner 原本只轉送第一指。舊的 `PlatformPointerEvent` 需要 host 另外設定游標和按鍵狀態。各 Viewport 雖然已互相隔離，同一個視窗內仍只有一份位置、捕捉、點擊候選和拖曳狀態。

直接向平台入口送入交錯觸點後，曾觀察到觸點 2 的移動和放開送到觸點 1 的捕捉目標，觸點 1 隨後的取消被拒絕。另有兩個單指問題。TextArea 取消後，沒有按鍵的滑鼠移動仍會改變選取。拖曳取消時，來源收不到結束通知，而且 host 仍可取到尚未送出的拖曳要求。這些案例已收錄於[核心回歸測試](input/tests.rs)。

保留每個 Viewport 的 runtime、鍵盤焦點、IME 工作階段、Popup 與 Modal 邊界。多指狀態放在 [Viewport 的接觸路由](contacts.rs)。原生裝置識別碼與座標轉換留在 [rfgui-platform](../../../lib/rfgui-platform/src/winit_touch.rs)。

## F12.2 直接接觸與相容性

### Host 入口

- 每一筆 `PlatformContact` 透過 `Viewport::dispatch_platform_contact` 送入一次。它帶有邏輯座標、按鍵、壓力、`rfgui::time::Instant` 取樣時間和階段。回傳值表示序列是否被接受。不要對同一筆輸入再呼叫舊的 pointer dispatch 或自行合成點擊。
- `ContactId` 由 host 指派的裝置編號、指標類型、指標 ID 組成，作用域限於單一 Viewport。從 Down 起到 Up 或 Cancel 為一次接觸，直到結束才可重用該 ID。壓力限制在 0 至 1，結束時歸零。重複開始、無對應開始的事件與失焦後的輸入都會被拒絕。若結束事件的座標無效，使用最後有效位置取消。
- Web 將 winit 隨手指變化的 DeviceId 正規化為裝置 0，保留每指獨立的 pointer ID。所有接觸結束後，下一個 Down 才會成為主要觸點。若滑鼠按鍵已按住，runner 不接受一組新的直接接觸。觸控期間 `dispatch_app_pointer` 與 `dispatch_app_wheel` 不做事，避免重複派送相容事件。滑鼠多鍵、懸停及滾輪沿用舊入口。
- 觸控板的縮放與旋轉由系統辨識，沒有接觸點。host 用 `dispatch_app_gesture` 送入，整段手勢都交給開始時指標下的元件，同樣觸發 `on_gesture` 的 `Pinch` 與 `Rotate`。目前只有 macOS 會送。瀏覽器與 Windows 把觸控板縮放當成按住 Ctrl 的滾輪。
- 舊的 `dispatch_platform_pointer_event` 適用於單一指標來源。按下後由相同類型與 ID 的指標持有至最後一個按鍵放開或取消。使用多點輸入的 host 應直接傳入完整的 `PlatformContact`。

### 元件入口

```rust
use rfgui::{
    platform::ContactPhase,
    ui::{ContactEvent, rsx},
    view::Element,
};

let surface = rsx! {
    <Element on_contact={|event: &mut ContactEvent| {
        if event.sample.phase == ContactPhase::Down {
            event.meta.request_pointer_capture();
            event.meta.prevent_default();
        }
        let id = event.sample.id;
        let position = event.local_position;
        // 以 id 配對接觸。Up 或 Cancel 時結束該接觸的操作。
    }}/>
};
```

- 每一指按下時使用現有命中測試決定起始目標。事件沿輸入祖先冒泡，`sample.position` 是視窗座標，`local_position` 是目前接收者的座標。手指移出範圍後仍沿原目標傳送。祖先可在回呼中請求捕捉，後續事件改從該祖先開始。
- `active_contact_count()` 查詢此視窗尚未結束的接觸數，`contact_capture(id)` 查詢該接觸的明確捕捉。舊的 `pointer_capture_node_id()` 只反映相容路徑。直接以結構字面值建立 `ElementPropSchema` 或 `InteractionProperties` 的呼叫端需補上 `on_contact`、`on_pointer_cancel` 和 `on_gesture`，`ElementPropSchema` 另需補 `on_wheel`，RSX 可省略。
- 主要觸點預設會接續送出 `AppEvent::Pointer` 和原有的指標事件。需要自行處理輸入的元件在 Down 呼叫 `prevent_default()` 即可停用該接觸的相容序列，避免雙重啟動。停止冒泡僅限制這次事件的傳遞。次要觸點沒有預設點擊、拖曳或焦點變更。
- Up 或 Cancel 只釋放該指。視窗失焦、重設與 Modal 切換會終止整組接觸，仍可互動的目標能收到取消。卸載、停用或失去輸入資格的節點退出路由，不會將舊序列改派給新節點。程式不得依賴已卸載節點再次收到回呼。收到 Down 的祖先若仍在原輸入範圍內，原始目標被回收時會收到一次 Cancel。相容捕捉與自訂平移的接收者仍存活時可以繼續操作。
- host 偵測到遺失接觸序列時應呼叫 `cancel_platform_contacts()`，避免未結束的接觸繼續阻擋滑鼠。靜止按壓不設逾時。滑鼠離開畫布時使用 `pointer_left_viewport()` 清除懸停，真正的 Up 或 Cancel 才釋放拖曳選取。
- 取消正在拖曳的主要指標時，仍可互動的來源會收到沒有 drop effect 的 DragEnd，尚未送出的平台拖曳要求會清除。host 若已取走要求，仍需自行結束系統拖曳。取消 TextArea 拖選會保留目前選取與鍵盤焦點。

### 驗證

```sh
cargo test --locked -p rfgui --lib -- view::viewport::input::tests:: --test-threads=1
cargo test --locked -p rfgui-platform --lib -- winit_touch::tests:: --test-threads=1
```

核心測試覆蓋不同裝置使用相同 ID、跨視窗隔離、父節點捕捉、失焦與失效清理。[轉接測試](../../../lib/rfgui-platform/src/winit_touch/tests.rs) 注入 winit 事件，檢查邏輯座標、主要觸點先離開以及次要接觸。這些測試沒有使用實體觸控面板。

### 2026-12-17 驗收紀錄

- 工作區函式庫與執行檔共 1,825 項通過、109 項略過。包含 8 項核心接觸測試及 4 項 winit 轉接測試。另執行元件焦點、語意及虛擬清單共 25 項，以及 3 項 Metal 離屏控制項測試，皆通過。
- 轉接測試發現先呼叫 `set_size(300, 120)` 再設定 2 倍縮放時，待套用的尺寸會被舊表面尺寸覆蓋。修正後邏輯範圍是 150 × 60。兩指各自捕捉後，第二指移出元素，第一指取消，第二指仍收到放開事件。
- 以 Chrome 152 無頭模式執行暫存版瀏覽器測試，完成 41 個操作、9 項中文 DOM 組字檢查及 10 個無障礙樹階段。注入第二觸點並移動後確認對話框仍存在，取消後重新點按可正常關閉。獨立捕捉的直接證據來自核心與轉接測試。瀏覽器檢查未使用系統輸入法。
- examples 函式庫在 Windows x86_64、WASM、iOS ARM64、Android ARM64，以及關閉預設功能的 Linux ARM64 和 x86_64 通過交叉編譯檢查。手機和 ARM Linux 實體觸控仍待驗收。

## F12.3 手勢辨識

`Element` 的 `on_gesture` 接收邏輯視窗座標、觸點 ID、取樣時間、手勢與階段。每個 Viewport 各有一個辨識器，處理主要觸點和來自同一裝置的一對觸點。其他接觸照常走 `on_contact`。滑鼠及筆仍可使用原指標事件。

| 手勢 | 觸發與資料 |
| --- | --- |
| Tap、DoubleTap | 第一指放開時立即發出 Tap。同裝置、同一原始節點、350 ms 內且間距不超過 12 邏輯像素的下一次點按發出 DoubleTap。兩者階段為 Recognized。 |
| LongPress | 有接收者且未達移動門檻時，透過既有動畫排程在 500 ms 喚醒一次。呼叫 `mark_handled()` 或 `prevent_default()` 接受長按後不再點擊。沒有接收者接受時，對按住的元件送出 `on_context_menu`，選單開啟後取消這次按壓，不再點擊。若只觀察事件且沒有選單，仍可點按或轉為平移。 |
| Pan | 預設移動 6 邏輯像素開始。Started 帶第一段完整位移，Changed 帶後續增量，Ended 或 Cancelled 結束。位移方向跟隨手指。若主軸位移超過副軸兩倍，就鎖定主軸。 |
| Pinch、Rotate | 同一個共同祖先接收這兩種手勢。兩點相對向量的變化達到移動門檻後，同時送出縮放比與順時針弧度。兩者相對起始向量計算，角度落在 ±π，位置是兩點中點。任一指結束即終止這一對。 |

```rust
use rfgui::{ui::{Gesture, GestureEvent, GesturePhase, rsx}, view::Element};

let surface = rsx! {
    <Element on_gesture={|e: &mut GestureEvent| {
        if let Gesture::Pan { delta } = e.gesture {
            if e.phase == GesturePhase::Started {
                e.meta.prevent_default();
            }
            // 由應用程式累加 delta 來移動內容。
        }
    }}/>
};
```

## F12.4 操作競爭與取消

- `on_contact` 在 Down 自行捕捉或取消預設行為時，這一指不加入辨識。既有的指標捕捉或正在執行的拖曳也優先於尚未決定的手勢。
- 單指手勢交給最近的 `on_gesture`。在 Tap 或 DoubleTap 取消預設行為會抑制點擊，在 Pan 的 Started 取消則交由應用程式處理平移。若已有合格的第二指加入雙指手勢，就終止原本的按壓。
- 平移或捲動接手時，原本的指標接收者會收到一次 `on_pointer_cancel`。原始接觸仍可追蹤到結束。捲動期間若虛擬列卸載，捲動容器繼續處理位移，新列不會接到舊列的事件。向外移動 75 像素再返回也不會產生點擊。
- 手勢、長按期限和慣性在視窗失焦、Modal 切換或輸入重設時清除。核心測試見 [gestures/tests.rs](gestures/tests.rs)。

## F12.5 慣性與滾輪

手指按下時會停止命中節點及其捲動祖先正在進行的水平和垂直平滑捲動，保留其他分支的動畫。若這次按壓停止了慣性或平滑捲動，放開時不產生 Tap 或 Click。下一次點按可正常啟動控制項。

可由 `Viewport::gesture_config()` 取得設定，再呼叫 `set_gesture_config`。裝置可依需求關閉 `inertia`、`axis_lock` 或 `smooth_wheel`，也能調整移動門檻、長按及雙擊時間。

- 放手速度取最後一次有效移動往前 80 ms 內的淨位移除以經過時間，最多保留 32 筆。相同時間的移動合併到最後位置。明確反向超過觸控移動門檻時，從轉向處重新估算。只有壓力變化或鎖軸後的副軸移動不更新估速時間。Up 的最後位移仍套用到內容，估速只採用按下和移動樣本。
- 取樣跨度不足 8 ms，或最後一次有效移動距放手已達 80 ms，就不啟動慣性。Web 轉接在 canvas 的捕捉階段記錄 `PointerEvent.timeStamp`，同一批合併位置使用該批的時間。無法對應時與原生 winit 一樣使用收到事件的時間。
- 最高 5,000 邏輯像素／秒，速度大於 40 才開始慣性。預設每秒阻尼係數為 6，每幀以實際經過時間積分指數衰減。速度降至 10、到達捲動邊界、收到新按壓或滾輪、幀間隔超過 250 ms 時停止。取消或停住再放開不啟動慣性。接觸期間可逐軸轉交位移，放開後的慣性只留在原容器。觸碰以停止慣性時不產生 Tap 或 Click。
- host 傳入的 `PlatformWheelEvent` 自帶位置、修飾鍵和時間。呼叫 `on_wheel` 後才處理預設捲動。可呼叫 `prevent_default()` 攔截。Pixel、Line、Page 分別以邏輯像素、`Viewport::set_wheel_config` 設定的行距和視窗大小換算。
- winit 的原生和 Web 轉接共用 [winit_wheel.rs](../../../lib/rfgui-platform/src/winit_wheel.rs)，先套用 host 的行距、縮放與死區，再送 Pixel。Started、Moved、Ended 或 Cancelled 對應 Began、Changed、Ended。零位移樣本在轉接層略過。Began 和 Changed 會累加平滑捲動，直接位移只取消實際移動的容器及軸。winit 的這組事件無法區分系統慣性。macOS 原生 host 會明確傳 Momentum，直接套用而不疊加動畫。
- 手指在觸控板上時，位移可逐軸轉交外層。放開後的 Momentum 只捲動手指最後捲動的容器，到邊界就停，下一次手勢才能捲動外層。如果手指沒有捲動任何容器，由慣性第一個能捲動的容器接手。`on_wheel` 也繼續送給手指最後所在的元素，不受滑到指標下的其他元素影響。無法區分慣性的 winit 原生與 Web 轉接仍會轉交外層。

## F12.6 巢狀捲動

[scroll_chain.rs](scroll_chain.rs) 沿捲動祖先逐軸分配剩餘位移，遵守 Popup 與 Modal 邊界。內層只剩 5 像素時，向下 30 像素會把 25 像素交給外層。水平位移可同時交給外層。內容停在邊界。平滑滾輪以未完成動畫的目的地累加，不先寫入暫時位置，避免觸發虛擬清單重建。自訂捲動容器可實作 `scroll_destination` 提供預測，否則走直接捲動。見 [scroll_chain/tests.rs](scroll_chain/tests.rs)。

## F12.7 元件

[元件測試](../../../lib/rfgui-components/tests/gestures.rs) 直接送出 `PlatformContact`，再檢查元件狀態及畫面位置。

- VirtualList 與虛擬 TreeView 在指標取得焦點時不強制顯示第一列，鍵盤導覽仍可定位。TreeView 的垂直觸控滑動不啟動列拖曳。Select 在選單內滑動不提交選項。
- Slider 觸控先辨識點按或水平平移，垂直滑動交給頁面，滑鼠仍在按下時捕捉。TextArea、Window 標題及調整大小的邊緣使用指標捕捉，取消時終止操作。重複按鈕在觸控點按成立或達到重複間隔才觸發，避免手指開始捲動時立即執行動作。
- DynamicVirtualList 的觸控與放手後慣性另由 [Metal 測試](../../../lib/rfgui-components/tests/gestures/performance_touch.rs) 驗證。

## F12.8 平台整合

引擎核心未新增平台相依。Android、iOS、桌面與有作業系統的 ARM Linux 主機沿用 [平台契約](../../platform/PLATFORM.md)。Web runner 只對引擎畫布設定 `touch-action: none`。瀏覽器驗收用 `node scripts/test-browser-focus.mjs target/browser-f12 --zh-only`，目錄應含 focus_navigation 的 wasm-bindgen Web 產物 `rfgui.js` 與 `rfgui_bg.wasm`。腳本注入兩指後取消，再檢查點按和焦點。中文組字使用 DOM 事件，未變更系統輸入來源。

## F12.9 驗收與重跑

```sh
cargo test --locked --workspace --lib --bins -- --test-threads=1
cargo test --locked -p rfgui-components --test gestures --test virtual_list --test focus_navigation --test semantics -- --test-threads=1
cargo check --locked --workspace --all-targets --all-features
bash scripts/check-platform-targets.sh
cargo test --locked -p rfgui-components --test retained_controls -- --ignored --test-threads=1
cargo test --locked -p rfgui-components --test virtual_list -- --ignored --skip performance:: --test-threads=1
cargo test --locked --release -p rfgui-components --test gestures -- --ignored --nocapture --test-threads=1
```

### 2026-12-17 自動化與 Metal 結果

- 工作區函式庫與執行檔 1,837 項通過、109 項略過。元件手勢、焦點、語意與虛擬清單整合測試另有 32 項通過、4 項略過。另行執行 3 項控制項、2 項虛擬清單 GPU 測試與 1 項觸控效能測試，皆通過。各次指令可能重複涵蓋測試，未合併計算。
- 工作區所有 targets 與 features 檢查通過。平台腳本通過 Windows x86_64、WASM、iOS ARM64、Android ARM64、Linux ARM64 和 x86_64 的編譯檢查。Linux 包含預設及精簡功能組合。關閉預設功能後的核心測試 1,745 項通過、92 項略過，另有 1 項隨附字型測試通過。
- Chrome 152 無頭模式完成 41 個操作、9 項中文 DOM 組字檢查及 10 個無障礙樹階段，包含雙指操作、取消和重新點按。

Apple M5、Metal、Release，360 × 480 邏輯像素、縮放倍率 1、10 萬列混合高度清單。每輪暖機 10 次移動後計入 120 個樣本。取樣時間戳間距 16 ms，測量時間使用實際經過時間。每次滑動最多 20 次移動，放開後再按下。130 次移動後位移 2,080 像素，最後放手再經 10 幀慣性到 2,182.467 像素。每幀讀回畫面，在 x = 300 逐列檢查透明度，沒有缺列。讀回與斷言排除在計時之外。

| 停止編譯後的輪次 | 派送 P95（µs） | 輸入至 GPU 完成 P50 / P95 / P99（ms） | 程序最大 RSS（bytes） | peak memory footprint（bytes） |
| --- | ---: | ---: | ---: | ---: |
| 1 | 1.750 | 0.862 / 1.130 / 1.285 | 57,491,456 | 183,911,144 |
| 2 | 1.833 | 0.885 / 1.114 / 1.131 | 57,425,920 | 183,780,072 |
| 3 | 1.666 | 0.869 / 1.126 / 1.144 | 57,491,456 | 183,255,808 |

輸入至 GPU 完成包含事件派送、RSX 建構、排版、提交及等待 GPU。量測期間峰值 52 個節點，框架回報的紋理峰值 3,767,040 bytes。程序記憶體由 `/usr/bin/time -l` 執行 Release 測試執行檔取得，包含測試環境及讀回開銷。有背景編譯的另一輪派送 P95 為 8.750 µs，輸入至 GPU 完成 P95 為 5.769 ms。數值僅適用於這台機器和這一工作負載。

### 實機待驗收

| 裝置 | 操作與通過條件 |
| --- | --- |
| 桌面觸控板、觸控螢幕 | 連續捲動巢狀清單並反向，確認不跳動。滑動中失焦，再回視窗應能重新操作。 |
| Android、iOS 真機 | 清單快速滑動後再觸碰應立即停止。兩指縮放、旋轉、取消後點按，確認沒有殘留捕捉。暫停及恢復後重新操作。 |
| 手機瀏覽器 | 在長清單中段，以接近的距離與速度重複滑動後立即放手，確認慣性距離穩定。另測停住 100 ms 再放手應無慣性，放手前明確反向應沿最後方向滑行。記錄瀏覽器版本、更新率與實際捲動距離。 |
| ARM Linux 觸控裝置 | 在實際顯示縮放與驅動環境操作清單、滑桿和文字選取，記錄幀時間及程序記憶體。分別測量慣性開關與平滑滾輪開關。 |

手機和 ARM Linux 的交叉編譯只驗證建置，仍需部署 host 並操作實體觸控面板。離屏測試不含面板取樣、作業系統傳輸、呈現排隊與螢幕掃描時間。

## 捲動事件

`Element` 與 `TextArea` 的 `on_scroll` 在內容捲動後通知該元素，不冒泡。滾輪、手勢、捲軸、動畫、`scroll_to` 以及內容變短而退回位置都會觸發。`TextArea` 的文字跟著游標捲動時也會觸發。

```rust
use rfgui::{ui::{ScrollEvent, rsx, use_state}, view::Element};

let at_end = use_state(|| false);
let binding = at_end.binding();
let list = rsx! {
    <Element on_scroll={move |e: &mut ScrollEvent| {
        binding.set(e.offset.1 >= e.max_offset.1 - 1.);
    }}/>
};
```

- `offset` 是目前位置，`max_offset` 是最大位置，`view_size` 是可見範圍的大小，皆為邏輯像素。
- 每個元素每個 frame 最多通知一次，內容是最後的位置。通知發生在建構 App 之前，因此處理函式更新的狀態會和捲動後的內容出現在同一個畫面。動畫取樣及版面計算期間發生的捲動在下一個 frame 通知。
- 首次掛載及重新掛載時還原位置不觸發。內容大小改變但位置不變也不觸發。
- `TextArea` 的文字可用滾輪、`scroll_to` 與 `scroll_by` 捲動，捲到底後由外層容器接手。捲動後畫面停在該處，直到輸入文字、移動游標或取得焦點才回到游標。只排成一行的文字（`multiline={false}` 且 `auto_wrap={false}`）只能水平捲動。觸控拖曳仍是選取文字。
- `TextArea` 的捲軸與 `Element` 相同：捲動時出現，停止後淡出，可拖曳，深淺色由 `scrollbar_theme` 或文字顏色決定。只排成一行的文字沒有捲軸，自動換行的文字沒有水平捲軸。

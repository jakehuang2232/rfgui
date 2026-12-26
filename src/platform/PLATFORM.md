# F10 平台解耦

## F10.1 核心與 host 的分工

`rfgui` 定義輸入事件、視窗命令、資源載入介面和渲染流程。`rfgui-components` 只依賴核心。原生視窗、系統剪貼簿、瀏覽器 DOM、網路請求和輔助技術轉接由 host 管理。現成的 host 在 [`rfgui-platform`](../../lib/rfgui-platform/src/lib.rs)，各系統用同一個 `rfgui_platform::run(app, config)` 啟動。

| 系統 | 型別 | 實作 |
| --- | --- | --- |
| macOS | `PlatformMacOS` | [AppKit](../../lib/rfgui-platform/src/macos.rs)，不經過 winit |
| Windows | `PlatformWindows` | [winit](../../lib/rfgui-platform/src/winit_runner.rs) |
| Linux、BSD | `PlatformUnix` | [winit](../../lib/rfgui-platform/src/winit_runner.rs) |
| 瀏覽器 | `PlatformWeb` | [winit 與 DOM 事件](../../lib/rfgui-platform/src/web_runner.rs) |

App 用 `ctx.viewport.platform_mut::<PlatformMacOS>()` 取得該系統獨有的功能。目前沒有手機 host，核心與元件庫仍可在 iOS 和 Android 編譯。

核心仍使用 wgpu 處理 GPU 裝置、表面與呈現，並透過 `crate::time` 在 WASM 使用 web-time。這些套件在特定目標上仍會間接使用平台 API。依賴檢查針對 Cargo 直接宣告的套件，涵蓋別名、選配功能和目標條件。

## F10.2 原生與 Web 轉接

`Viewport::attach` 接受實作 `platform::SurfaceTarget` 的目標。兩個 runner 都交給它一份擁有視窗的 handle。既有 `view::WindowHandle` 透過重新匯出保留。自行嵌入的應用程式可以直接使用下表的模組。

| 原本的入口 | 新位置 |
| --- | --- |
| `platform::desktop_backend::ArboardClipboard` | [rfgui_platform::desktop_backend](../../lib/rfgui-platform/src/desktop_backend.rs)，用於 Windows、Linux 與 BSD。macOS 直接使用 NSPasteboard |
| `platform::web::WebCanvasSurfaceTarget` | [rfgui_platform::web_backend](../../lib/rfgui-platform/src/web_backend/canvas.rs) |
| `platform::web_backend::cursor_to_css_name` | [rfgui_platform::web_backend](../../lib/rfgui-platform/src/web_backend.rs)，游標由其中的 `PlatformWeb` 套用 |
| `platform::web_backend::InMemoryClipboard` | `rfgui::platform::NullClipboard`，每個實例保留自己的文字 |
| `view::{load_web_font_from_url, load_browser_fonts}` | [rfgui_platform::web_backend](../../lib/rfgui-platform/src/web_backend/resources.rs) |

Web 以 DOM copy、cut 和 paste 事件取得使用者操作。其他時候寫入會交給 `navigator.clipboard`，讀取只看得到這一頁自己寫過的內容，見[剪貼簿與拖到其他 App](#剪貼簿與拖到其他-app)。桌面 runner 無法開啟系統剪貼簿時也使用記憶體備援。游標只更新所屬視窗。詳見 [F8 焦點與輸入](../view/viewport/FOCUS.md) 和 [F9 無障礙](../view/viewport/SEMANTICS.md)。

## F10.3 圖片、SVG 與字型

`Viewport::new()` 在原生預設設定下保留標準函式庫的背景檔案讀取，預設視窗可共用相同檔案。WASM 上由 Platform 的 `asset_loader` 回傳 `browser_asset_loader()`。`PlatformWeb` 已完成設定。沒有載入器的 WASM host 會收到路徑載入失敗，仍能使用行內 RGBA 和 SVG 內容。

`AssetLoader::in_folder(folder)` 同樣讀取檔案，但從 `folder` 找相對路徑，絕對路徑不變。它需要 `filesystem-assets`，並和預設載入器共用快取。使用 `rfgui-platform` 時，把載入器交給 `RunConfig::assets`。資源的位置由打包工具決定，例如 macOS 的 `.app` 放在執行檔旁邊的 `../Resources`，因此由 App 指定，引擎不會自行尋找。

自訂載入器可從資料包、記憶體或非同步服務提供原始編碼資料。例如以下兩個視窗共用同一份只讀資源。

```rust
use rfgui::platform::{AssetLoader, HeadlessBackend};
use rfgui::view::Viewport;
use std::path::Path;

let loader = AssetLoader::new(|path, request| {
    if path == Path::new("badge.svg") {
        request.complete(br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"/>"#.to_vec());
    } else {
        request.fail("asset not found");
    }
});
let left = Viewport::with_platform(HeadlessBackend::with_asset_loader(loader.clone()));
let right = Viewport::with_platform(HeadlessBackend::with_asset_loader(loader));
```

- 各次 `AssetLoader::new` 都會取得獨立的快取身分。只有複製同一個載入器才共用路徑快取與進行中的請求。自訂載入器收到原始路徑，保留 URL 中的連續斜線。預設檔案載入器會正規化本機路徑。
- 建立節點時由目前的 UI runtime 選擇載入器。自行在事件與繪製流程之外建立低階節點時，使用 `viewport.with_ui_runtime(...)`。
- 載入回呼在 UI 執行緒執行，可以立即回覆，或將 `AssetRequest` 交給背景執行緒或 future。完成時在回覆的執行緒解碼。需要延後使用路徑時先複製它。丟棄尚未完成的請求會通知讀者載入取消。
- 引擎負責圖片解碼、SVG 解析與光柵化。只通知仍在使用該資源的視窗。完成時呼叫 Platform 的 `waker` 喚醒事件迴圈。快取包含失敗結果，更換同一路徑的內容時請改用帶版本的路徑。
- 字型在首次排版前以 `register_font_bytes` 註冊，接著用 `set_default_font_families` 設定預設字族。字型註冊仍屬共用資源，與圖片載入器的快取身分無關。Web runner 可讀取 `window.__RFGUI_FONT_URLS__`，瀏覽器未提供 FontFace 來源資訊時請明確列出 URL。

## F10.4 Platform

Host 為每個視窗實作一個 [`Platform`](mod.rs)，建立 Viewport 時交給它，之後不能更換。`default_shortcut`、`asset_loader` 和 `waker` 只在建立時各讀一次，`info` 在建立時和每一幀開始前讀取，其餘方法由 Viewport 在需要時呼叫。事件迴圈、視窗和 surface 不在介面裡，仍由 host 管理。

```rust
use rfgui::{
    app::{App, AppConfig},
    platform::{
        Clipboard, ImeCommand, NullClipboard, OpenTarget, Platform, PlatformInfo, WindowCommand,
    },
    style::Cursor,
    view::Viewport,
};
use std::sync::Arc;

struct MyPlatform {
    clipboard: NullClipboard,
}

impl Platform for MyPlatform {
    fn info(&self) -> PlatformInfo {
        PlatformInfo::default()
    }
    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| { /* 喚醒事件迴圈並排一幀 */ })
    }
    fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut self.clipboard
    }
    fn set_cursor(&mut self, _: Cursor) {}
    fn request_redraw(&mut self) { /* 排一幀 */ }
    fn apply_ime(&mut self, _: ImeCommand) {}
    fn apply_window(&mut self, _: WindowCommand) {}
    fn open(&mut self, _: OpenTarget) {}
    fn open_window(&mut self, _: Box<dyn App>, _: AppConfig) {}
}

let mut view = Viewport::with_platform(MyPlatform {
    clipboard: NullClipboard::default(),
});
view.set_clipboard_text("hello");
view.flush_platform();
assert_eq!(view.clipboard_text().as_deref(), Some("hello"));
```

`Viewport::new()` 使用 `HeadlessBackend`，剪貼簿存在記憶體，不處理視窗。App 可用 `ctx.viewport.platform_mut::<MyPlatform>()` 取得原本的型別，使用只有該平台才有的功能。

### 系統設定與視窗狀態

平台要告訴引擎的狀態分成兩類。元件只能讀取，拿不到 `Platform` 本身。

| 類別 | 內容 | 平台要做的事 | 元件怎麼讀 |
| --- | --- | --- | --- |
| 系統設定 | 深淺色、強調色、高對比、減少動態效果、語言、螢幕清單、能不能開新視窗、系統是否顯示選單列 | 由 `Platform::info()` 回答目前的值，改變時排一幀 | `use_platform()` |
| 視窗狀態 | 大小、縮放、焦點、最小化／最大化／全螢幕 | 用 `dispatch_app_event` 依發生順序通知 | `use_viewport()` 的 `size()`、`scale_factor()`、`is_focused()`、`window_mode()` |

- `info()` 每幀都會被呼叫，所以平台要先把值存好，不要每次重新查詢系統。
- 內容和上一幀不同時，Viewport 送出 `AppEvent::PlatformChanged`，並重新 render 讀過 `use_platform()` 的元件。host 不要自己送這個事件。
- 視窗狀態只重新 render 讀過該項目的元件。沒有元件讀取時，改變大小不會重新建立描述。
- `WindowModeChanged` 可以重複送，Viewport 只在模式真的改變時通知 App。
- `PlatformInfo` 以後會增加欄位。先取得 `PlatformInfo::default()` 再改個別欄位，系統無法提供的項目保留預設值。

| 系統 | 深淺色、高對比、減少動態效果 | 強調色 | 語言 | 視窗模式 | 設定改變時 |
| --- | --- | --- | --- | --- | --- |
| macOS | 有 | 有 | 有 | 有 | 立刻更新，語言除外 |
| Windows | 有 | 有 | 有 | 有 | 深淺色立刻更新，其他等視窗再次取得焦點 |
| Linux、BSD | 桌面的設定入口（`org.freedesktop.portal.Settings`）有提供才有，用 `dbus-send` 讀取 | 同左 | 看 `LANGUAGE`、`LC_ALL`、`LC_MESSAGES`、`LANG` | 有。Wayland 不提供最小化狀態 | 視窗再次取得焦點時更新 |
| 瀏覽器 | 有 | 沒有 | 有 | 只分一般與全螢幕 | 立刻更新 |

螢幕清單 `screens` 是 [`Screen`](mod.rs) 的列表，主螢幕排第一，內容是名稱、範圍、扣掉選單列與工作列的可用範圍、縮放比例。

| 系統 | 螢幕清單 | 可用範圍 | 何時更新 |
| --- | --- | --- | --- |
| macOS | 有 | 有 | 立刻 |
| Windows | 有 | 有 | 視窗取得焦點、移動或改變縮放時。winit 不通知螢幕變更 |
| Linux、BSD | 有 | 沒有，與整個螢幕相同 | 同 Windows |
| 瀏覽器 | 空的 | | |

語言依使用者偏好的順序排列，格式像 `zh-TW`。讀不到的項目維持預設值，強調色為 `None`。

### 何時執行

- `dispatch_app_*`、`dispatch_platform_contact`、`pointer_left_viewport`、`render_frame` 和 `app_on_shutdown` 結束前會自動執行這段期間的要求。
- 其他公開方法只記錄要求，例如 `set_focus`、`dispatch_semantic_action` 和 `finish_ime_session`。host 呼叫完要自己呼叫一次 `flush_platform()`。
- 順序是游標、寫入剪貼簿、重繪、視窗命令、輸入法、開啟網址或檔案、檔案對話框、開啟視窗、平台獨有的呼叫、拖曳，最後才讀取剪貼簿並送出貼上。空字串不觸發貼上。

### Platform 要遵守的事

- 方法裡不可回頭呼叫 Viewport。系統同步回報的事件要先排隊，等 Viewport 的呼叫返回後再送。
- `waker` 可能在任何執行緒、也可能在 Viewport 執行中被呼叫，只能喚醒事件迴圈並排一幀。下一幀之前不會重複通知，所以視窗被遮住或沒有 surface 時要記住這次要求，恢復後補畫。即使還不能畫，也要喚醒迴圈並呼叫 `ui::run_due_timers(now)`，背景執行緒的結果才送得到。
- `request_redraw` 只在 Viewport 所在的執行緒呼叫。
- 收到 `WindowCommand::Close` 時記下來，等呼叫返回後再關閉視窗，不要再問 App。`RequestClose`、`Quit` 和 `Restart` 也先記下來，之後像使用者按下關閉按鈕一樣先詢問。`Quit` 要問完所有視窗，任何一個拒絕就全部保留。`Restart` 做法相同，全部關閉後再啟動一次程式，有視窗拒絕就取消。
- `open_window` 也一樣先記下來。設定裡的 `relation` 是相對於這個 Platform 的視窗。只有一個視窗的 host 讓 `PlatformInfo::opens_windows` 保持 `false`，直接丟掉收到的 App。
- `StartMove` 之後由系統接手指標，Viewport 會自己取消元件的按壓，平台不必通知。
- `open` 收到的網址已檢查過開頭。`file:`、`javascript:`、`data:` 等會讀取本機檔案或執行程式碼的網址，核心會直接拒絕。
- 計時器由 host 以 `ui::next_timer_deadline()` 和 `ui::run_due_timers(now)` 驅動，整個執行緒共用。`run_due_timers` 也會交付 `ui_channel` 的內容，每次喚醒都要呼叫。之後對每個 Viewport 呼叫一次 `flush_platform()`。

### 無障礙

核心不認得各系統的無障礙服務，只透過 `Platform::accessibility()` 溝通。沒有這項功能的平台使用預設值 `None`。有的平台回傳自己實作的 [`Accessibility`](mod.rs)，host 不必另外接線。

| 方法 | Viewport 何時呼叫 | 平台要做的事 |
| --- | --- | --- |
| `take_requests` | 每一幀開始前 | 交出系統這段期間要求的動作與文字選取，依收到的順序 |
| `is_active` | 每一幀之後 | 回答是否有輔助工具在聽。沒有時不建立語意樹 |
| `update` | 每一幀之後，`is_active` 為 true 時 | 收下整棵語意樹，與上一份比較後只把差異送給系統 |

- 系統可能在其他執行緒提出要求。先放進佇列並排一幀，由 `take_requests` 取走。系統開始或停止聽取時也要排一幀。
- 對象用上一份語意樹裡的 `SemanticId` 指定。文字選取要附上計算位置時的節點，內容已變更就會被忽略。
- `SemanticTree` 附有 `logical_size()` 和 `scale_factor()`，可換算成系統座標。
- 視窗焦點、按鍵等系統專屬的通知不經過核心，由 host 直接交給平台型別。

### 關閉、背景工作、開啟檔案與接收拖放

| 功能 | App 或元件的寫法 |
| --- | --- |
| 關閉前詢問 | 實作 `App::should_close`，回傳 `false` 就留下。詢問完再送出 `WindowCommand::Close` |
| 背景執行緒回報 | 在事件或計時器裡呼叫 `ui_channel(\|value\| ...)`，把得到的 `UiSender` 交給背景執行緒。接收的函式留在 UI 執行緒，可以直接改 `State` |
| 開啟網址或檔案 | `event.meta.viewport().open(OpenTarget::Url(..))`，另有 `File` 和 `Reveal`（在檔案管理程式中顯示） |
| 接收其他 App 拖來的內容 | `on_drag_over` 裡用 `event.data.has(PayloadKind::Text)` 判斷格式，要收就呼叫 `accept`。`on_drop` 裡用 `text()`、`html()`、`image()`、`files()` 取得內容。整個視窗都要接收時，寫在最外層元件 |

`FileHandle::read` 不會卡住畫面，讀完才呼叫接收的函式。`path()` 在瀏覽器回傳 `None`。視窗關閉後送來的結果會被丟棄，`UiSender::is_closed` 可以讓背景工作提早停止。

平台只把內容原樣交給元件，不會自動插入文字、下載網址或轉換檔案，這些由 App 決定：

- 同一份內容可以有好幾種格式。`has` 不讀內容，拖曳經過時用它判斷，內容等到放開再讀。
- 內容只在事件期間讀得到，事件結束後還沒讀過的格式會回傳 `None`。
- `accept` 的作用必須是來源允許的，否則視為不接受。`effect_allowed()` 是來源允許的作用，macOS 與 Windows 會依使用者按住的按鍵縮小範圍。
- 沒有附文字的連結，`text()` 回傳它的網址。
- 檔案附帶的圖示圖片不算 `Image`。網頁裡的圖片大多以檔案送來，加上它的網址。

| 系統 | 可接收的內容 |
| --- | --- |
| macOS | 文字、HTML、圖片、檔案。不含照片、郵件等 App 放開後才產生的檔案 |
| Windows | 文字、HTML、圖片、檔案。不含只存在於 App 裡的檔案，例如壓縮檔內或郵件附件 |
| X11 | 只有檔案。winit 不送出其他格式 |
| Wayland | 沒有。winit 不送出拖放事件 |
| 瀏覽器 | 文字、HTML、檔案。放下之前只知道有哪些格式，讀不到內容 |

各系統的差異：

| 系統 | 差異 |
| --- | --- |
| macOS | 關閉按鈕、Cmd+Q 和登出都會詢問，拒絕的視窗會移到最前面 |
| X11 | winit 不提供拖曳位置，所以拖曳期間約每 16 ms 查詢一次。winit 也不讓程式決定游標，不接受的位置仍顯示可放下 |
| Linux、BSD | 使用 `xdg-open`。`Reveal` 先試 `org.freedesktop.FileManager1`，沒有時開啟所在的資料夾 |
| 瀏覽器 | 離開時只能顯示瀏覽器自己的詢問。只能開啟網址，而且要在點擊或按鍵之後。放下之前不知道檔名。分頁隱藏時，背景結果等到重新顯示才送達 |

### 剪貼簿與拖到其他 App

剪貼簿與拖曳用同一種內容 `DragPayload`：`Text`、`Html`、`Image`、`Files`，以及只在視窗內有效的 `Custom`。同一份內容可以附上好幾種格式，由接收的程式挑選。

| 功能 | App 或元件的寫法 |
| --- | --- |
| 從按鈕複製 | `event.meta.viewport().write_clipboard_items(vec![...])`，只有文字時用 `write_clipboard` |
| 回應使用者的複製、剪下、貼上 | `<Element focusable on_copy on_cut on_paste>`。事件送給取得焦點的元件再往外傳，用 `event.data` 的 `set_html`、`set_image`、`text()`、`html()`、`image()`、`files()` 存取 |
| 拖到其他 App | 照常在事件裡呼叫 `start_drag`。滑鼠離開視窗後由系統接手，拖回來又變成視窗內的拖曳。結束時來源元件收到 `on_drag_end`，`effect` 是對方做的事，取消時為 `None` |

- 圖片用 `ImageData`，內容是 RGBA。`decode` 讀取 PNG 和 JPEG，`to_png` 輸出 PNG。
- 貼上時若已有文字就不附圖片，因為試算表等程式會同時放一張文字的截圖。
- 平台的 `Clipboard` 實作 `read` 與 `write`。只實作 `get` 與 `set` 時只支援文字。
- 平台能接手拖曳時，在 `start_drag` 回傳 `true`，之後用 `dispatch_app_drag` 回報。回傳 `false` 時拖曳留在視窗內。

| 系統 | 剪貼簿 | 拖到其他 App |
| --- | --- | --- |
| macOS | 全部格式，可同時存在 | 有 |
| Windows | 文字加 HTML、檔案或一張圖片，三者取一 | 有。在視窗外拖曳時，自己的畫面會停住 |
| Linux、BSD | 同 Windows | 沒有。winit 不提供這項功能 |
| 瀏覽器 | 文字、HTML 與圖片。寫入要在點擊或按鍵之後，而且網頁要用 https。從按鈕貼上只拿得到這一頁自己寫過的內容 | 沒有 |

### 開啟視窗

App 和元件用同一個方法開新視窗，事件處理完才真的開啟。每個視窗有自己的 App 與 Viewport，彼此不共用狀態。

```rust,ignore
// 各系統共用
event.meta.viewport().open_window(Settings::new(), AppConfig {
    title: "偏好設定".into(),
    relation: WindowRelation::Dialog,
    ..Default::default()
});

// 平台獨有。在 App 裡則用 ctx.viewport.platform_mut::<PlatformMacOS>()
event.meta.viewport().with_platform(|mac: &mut PlatformMacOS| {
    mac.open_window(Palette::new(), WindowConfigMacOS {
        app: AppConfig { title: "色彩".into(), ..Default::default() },
        panel: true,
        ..Default::default()
    });
});
```

`run`、`run_windows` 和 `run_with` 的第一批視窗也接受平台獨有的設定。

| 型別 | 獨有的設定 |
| --- | --- |
| `WindowConfigMacOS` | 標題列透明、隱藏標題、內容延伸到標題列、紅黃綠按鈕的位置與顯示、毛玻璃背景、面板、分頁、陰影、「文件已編輯」標記 |
| `WindowConfigWindows` | Mica 與壓克力背景、圓角、邊框與標題列顏色、工作列圖示、不顯示在工作列、無邊框時的陰影 |
| `WindowConfigUnix` | 應用程式識別名稱、X11 視窗類型 |
| `WindowConfigWeb` | canvas 的 id、是否攔截瀏覽器預設行為。瀏覽器不能開新視窗，只在主控台顯示警告 |

`AppConfig::relation` 決定新視窗和開啟它的視窗之間的關係。

| 關係 | macOS | Windows | Linux、BSD |
| --- | --- | --- | --- |
| `Attached` | 疊在上面，跟著移動、最小化與關閉 | 疊在上面，跟著最小化與關閉 | 跟著關閉，不保證疊在上面 |
| `Dialog` | 同上，主視窗不接受操作 | 同上，主視窗不接受操作 | 主視窗的內容不接受操作，標題列仍可使用 |

使用者關閉主視窗時，也會詢問附屬視窗的 App，任何一個拒絕就全部留下。

### 控制視窗

對視窗的要求都是 `WindowCommand`，事件處理完才執行。

| 對象 | 寫法 |
| --- | --- |
| 元件所在的視窗，在事件裡 | `event.meta.viewport().window_command(..)` |
| 同一個視窗，在計時器或非同步結果裡 | 先取得 `use_viewport()`，再呼叫它的 `window_command(..)` |
| `App` 的視窗 | `ctx.viewport.window_command(..)` |
| 自己開的另一個視窗 | `open_window` 回傳的 `WindowRef`，呼叫 `command(..)` |
| 開啟自己的那個視窗 | 開啟時把 `use_viewport()` 的結果交給新的 App |

```rust,ignore
let palette = use_state(|| None::<WindowRef>);
let toggle = move |event: &mut ClickEvent| match palette.get().filter(WindowRef::is_open) {
    Some(window) => window.command(WindowCommand::BringToFront),
    None => palette.set(Some(event.meta.viewport().open_window(Palette, config()))),
};
```

- `WindowRef` 不會讓視窗一直開著。視窗關閉後 `is_open()` 回傳 `false`，再送指令不會有作用。
- 程式啟動時的視窗用 `WindowRef::link(app)` 取得，再把回傳的 App 交給 `run_windows`。
- 位置和大小都是邏輯像素。所有螢幕在同一個平面上，主螢幕的左上角是原點。`AppConfig::position`、`SetPosition`、`AppEvent::Moved` 和 `Screen` 使用相同座標，可以直接存下來還原。
- Windows 與 X11 的系統座標是實體像素。平台依每個螢幕的縮放換算，讓相鄰的螢幕仍然相鄰、不重疊。

| 指令 | 差異 |
| --- | --- |
| `SetSize`、`SetPosition`、`Center` | 全螢幕時沒有作用。改變大小時左上角不動 |
| `SetPosition`、`Center`、`SetVisible`、`SetAlwaysOnTop` | Wayland 不允許 |
| `BringToFront` | 也會顯示隱藏或最小化的視窗。使用者正在用其他程式時，有些系統只會在工作列提示 |
| `SetVisible(false)` | App 繼續執行，不再繪製，收到 `AppEvent::Occluded(true)`。macOS 上所有視窗都隱藏時，點 Dock 圖示會重新顯示最前面的視窗 |
| 瀏覽器 | 只有 `SetTitle` 和 `SetFullscreen` 有作用 |

完整寫法見 [window_control](../../examples/examples/window_control.rs)。

沒有邊框的視窗（`decorations: false`）仍可從邊緣調整大小。標題列用元件庫的 `TitleBar` 包住要當成標題列的內容，可以拖動視窗與雙擊縮放，裡面的按鈕照常使用。自己做時送出 `WindowCommand::StartMove` 和 `WindowCommand::TitleBarDoubleClick`。

### 選單

App 用 `App::menu_bar` 描述視窗的選單列，右鍵選單用同一個 `Menu` 型別。

```rust,ignore
fn menu_bar(&mut self, _: &mut AppContext<'_>) -> Option<Menu> {
    let file = Menu::new()
        .item(MenuItem::new("開啟…").shortcut(Shortcut::primary(Key::KeyO)).on_select(open))
        .separator()
        .item(MenuItem::standard(StandardItem::Close));
    Some(Menu::new().submenu("檔案", file))
}
```

- 每次 `build` 之前呼叫一次。讀過的 `State` 改變時，選單跟著更新。
- 選單上的快捷鍵直接生效，不要在 `App::shortcuts` 再綁一次。焦點元件與 `App::shortcuts` 有相同按鍵時由它們優先，選單項目不會再執行。
- 標準項目（復原、剪下、複製、貼上、全選、關閉、最小化、縮放、全螢幕、結束）由引擎執行，不能用時自動變灰。顯示的文字是英文，用 `with_label` 換成其他語言。

| 系統 | 選單列在哪裡 |
| --- | --- |
| macOS | 畫面最上方，跟著目前的視窗切換。App 選單固定存在。選單裡沒有「複製」時補上 Edit，沒有「最小化」時補上 Window |
| 其他 | 在標題列放元件庫的 `MenuBar`。按 Alt 或 F10 開啟，方向鍵移動，Esc 關閉。在 macOS 上這個元件不顯示內容，同一份畫面可以共用 |

右鍵選單用元件庫的 `ContextMenu` 包住內容，把選單交給 `menu`。不給 `menu` 時，在文字欄位上提供剪下、複製、貼上、全選。想自己處理時用元件的 `on_context_menu`。右鍵、選單鍵、Shift+F10、觸控長按都會觸發，macOS 還有 Ctrl+點擊。選單目前畫在視窗裡，靠近邊緣時換方向。完整寫法見 [menus](../../examples/examples/menus.rs)。

host 自己顯示選單列時：讓 `PlatformInfo::shows_menu_bar` 為 `true`，在 `set_menu_bar` 收下選單。按鍵先交給 `dispatch_app_key`，沒有被使用才交給系統選單。使用者選了項目就呼叫 `dispatch_app_menu`，host 自己加的標準項目則呼叫 `dispatch_app_standard_item`。開啟選單時用 `menu_item_enabled` 和 `standard_item_enabled` 決定是否變灰。

### 檔案對話框

```rust,ignore
let dialog = FileDialog::open().filter("圖片", ["png", "jpg"]);
event.meta.viewport().show_file_dialog(dialog, move |files| {
    // 取消時 files 是空的。用 FileHandle::read 讀內容
});
```

`FileDialog` 有 `open`、`open_many`、`folder` 和 `save`，可再設定標題、檔案類型與開始的資料夾。畫面不會停住，選完才在 UI 執行緒呼叫接收的函式。儲存時用 `FileHandle::write` 寫入得到的檔案。App 裡用 `ctx.viewport.show_file_dialog`。

| 系統 | 差異 |
| --- | --- |
| macOS | 系統面板，從視窗滑出。沒有切換檔案類型的清單，全部類型一起顯示 |
| Windows、Linux、BSD | 使用 `rfd` 套件，由 `file-dialogs` 選項控制，預設開啟。關閉後直接回覆沒有檔案。Linux 需要 XDG Desktop Portal，沒有時改用 `zenity` |
| 瀏覽器 | 只能在點擊或按鍵之後開啟，拿不到路徑，不能選資料夾。`save` 不詢問位置，寫入的內容直接下載成檔案 |

### 多開與留在 Dock

`run_with` 的 `RunConfig` 決定整個程式的行為。預設每次啟動各自獨立，關閉最後一個視窗就結束。

| 設定 | 作用 |
| --- | --- |
| `single_instance` | 給一個不會和其他 App 重複的名稱，每位使用者只保留一份。再次啟動時，把參數與檔案交給正在執行的那份，然後從 `run_with` 返回 |
| `assets` | 所有視窗的圖片與 SVG 從哪裡讀取。預設從工作目錄找相對路徑，使用者開啟安裝好的 App 時，工作目錄不是 App 的資料夾，因此要用 `AssetLoader::in_folder` 指定打包工具放置資源的資料夾，見[圖片、SVG 與字型](#f103-圖片svg-與字型) |
| `stay_in_dock` | 只有 macOS 使用。關閉最後一個視窗後留在 Dock，並提供點擊圖示時要開啟的視窗 |
| `on_exit` | 所有視窗關閉、每個 App 都執行過 `on_shutdown` 之後，在最後呼叫一次。macOS 結束程式時不會從 `run_with` 返回，所以各平台共通的收尾工作放在這裡，見[更新與重新開啟](#更新與重新開啟) |

App 實作 `on_launch` 接收參數與檔案。第一次啟動有參數時、再次啟動時，以及在 macOS 上用這個 App 開啟檔案或網址時，由最前面的視窗收到。參數裡存在的檔案會一併放進 `files`。macOS 要在 `Info.plist` 登記能開啟的檔案類型或網址，系統才會送來。Wayland 不讓程式把自己的視窗移到最前面。

### 更新與重新開啟

`WindowCommand::Restart` 先像 `Quit` 一樣詢問每個視窗，全部關閉後以相同參數再啟動一次程式。有視窗在 `should_close` 拒絕時就取消，App 處理完要再送一次。

RFGUI 不負責檢查、下載或驗證更新，這些由 App 選用的更新套件處理。安裝要放在 `on_exit`，因為有些套件在 Windows 上會直接結束程式，在事件裡安裝就會跳過 `should_close` 和 `on_shutdown`，未儲存的內容會遺失。

```rust
// `update` 是背景執行緒下載好、經由 ui_channel 交給 App 的更新。
let update = Rc::new(RefCell::new(None));

let ready = update.clone();
let config = RunConfig {
    on_exit: Some(Box::new(move || {
        if let Some(update) = ready.take() {
            install(update);
        }
    })),
    ..Default::default()
};

// 使用者按下「重新開啟以更新」時，先放入 update，再送出命令。
viewport.window_command(WindowCommand::Restart);
```

- 執行順序是詢問每個視窗、各自 `on_shutdown`、`on_exit`、重新開啟。如果安裝程式會結束這個程式並自己開啟新版，就不會執行到最後一步。
- `on_exit` 執行時已經沒有視窗，無法顯示進度或詢問，使用者也可能正在登出，因此先下載完，這裡只做安裝。
- 設定 `single_instance` 時，`on_exit` 期間再次啟動的程式會等這份結束，最多約 3 秒。名稱在重新開啟之前就會放開。
- 在 AppImage 裡會重新開啟 AppImage 檔案本身。

### 單一輸入入口

每種輸入只呼叫一個方法。Viewport 會先通知 App，再執行內建行為。

| 輸入 | 方法 | host 要做的事 |
| --- | --- | --- |
| 滑鼠、筆 | `dispatch_app_pointer` | Down 和 Up 之前先送 Move，視窗外放開也一樣。Click 由 Up 產生，不要自己送 |
| 滾輪 | `dispatch_app_wheel` | 送系統的原始距離，正值代表往右或往下捲。倍率與死區由 `set_wheel_config` 決定 |
| 按鍵 | `dispatch_app_key` | 判斷這個按鍵會打出什麼文字。複製、剪下、貼上和文字輸入由 Viewport 處理 |
| 輸入法 | `dispatch_app_ime_preedit`、`dispatch_app_ime_commit` | 沒有組字也可以送 commit，例如表情符號面板 |
| 觸控 | `dispatch_platform_contact` | 送出每一指 |
| 觸控板的縮放與旋轉 | `dispatch_app_gesture` | 送這次增加的比例或弧度，順時針為正，附上開始與結束 |
| 從其他 App 拖來的內容 | `dispatch_app_incoming_drag` | 進入與移動送 `Over`，離開送 `Leave`，放開送 `Drop`。整段拖曳沿用同一份 `DataTransfer`，用 `with_offer` 建立就能等到元件要讀時才讀，並用 `set_effect_allowed` 填入來源允許的作用。回傳值是放開後的作用，`None` 代表沒有元件接受，用它決定游標 |
| 平台接手的拖曳 | `dispatch_app_drag` | 經過自己的視窗時送 `Over` 與 `Leave`，放在上面送 `Drop`，最後一定送 `Ended`。要把拖曳還給視窗時改送 `Returned`，接著照常送滑鼠事件 |
| 啟動時的參數與檔案，或稍後交給程式的檔案 | `dispatch_app_launch` | 只送給一個視窗，並把它移到最前面 |
| 系統選單列的項目 | `dispatch_app_menu`、`dispatch_app_standard_item` | 只有自己顯示選單列的 host 需要，見[選單](#選單) |
| 使用者要關閉視窗 | `app_should_close` | 回傳 `true` 才關閉，之後呼叫 `app_on_shutdown`。結束整個程式時先問完所有視窗，任何一個拒絕就全部保留 |
| 尺寸、焦點與其他視窗事件 | `dispatch_app_event` | 尺寸、縮放、模式和焦點會先套用到 Viewport 再通知 App |

滑鼠移動只保留最新一筆，在下一幀開始或下一個其他事件之前送出。修飾鍵用 `set_modifiers` 更新，要在按鍵和滾輪之前。取得焦點時先送 `HostFocus(true)` 再送修飾鍵。

`App::on_ready` 在第一個事件或第一幀之前自動呼叫一次，所以 host 要先完成 `attach`。

## F10.5 依賴與回歸檢查

```sh
python3 scripts/check-platform-boundary.py
cargo check --locked --workspace --all-features --all-targets
cargo check --locked -p rfgui --target wasm32-unknown-unknown --lib
cargo check --locked -p examples --target wasm32-unknown-unknown --examples
cargo test --locked --workspace --lib --bins -- --test-threads=1
cargo test --locked -p rfgui-platform --features accessibility
```

## F10.6 平台驗收

使用與 Cargo.lock 同版的 wasm-bindgen CLI、支援 WebSocket 的 Node.js 及支援 WebGPU 的 Chrome。瀏覽器測試先驗證 F8／F9，再切到獨立測試頁。伺服器等待畫面出現載入狀態才回覆 PNG、SVG 及 HTTP 404，最後讀取畫面像素與錯誤文字，再模擬從其他頁面拖入文字與 HTML、從桌面拖入檔案、選檔與下載，確認內容讀得到，再檢查從按鈕複製、複製與貼上事件的各種格式、改標題、全螢幕，以及離開頁面時 Chrome 會先詢問。

```sh
cargo build --locked -p examples --target wasm32-unknown-unknown --example focus_navigation --example browser_assets
wasm-bindgen target/wasm32-unknown-unknown/debug/examples/focus_navigation.wasm --target web --out-dir target/browser-focus --out-name rfgui
wasm-bindgen target/wasm32-unknown-unknown/debug/examples/browser_assets.wasm --target web --out-dir target/browser-focus --out-name browser_assets
node scripts/test-browser-focus.mjs target/browser-focus --assets
bash scripts/test-browser-renderer-acceptance.sh
cargo test --locked -p examples --test render_scheduling_tests -- --ignored --test-threads=1
cargo test --locked -p rfgui --lib native_portable_renderer_acceptance -- --ignored --nocapture --test-threads=1
# Windows 或 Linux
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

`desktop-clipboard` 是 `rfgui-platform` 的選項，作用於 Windows、Linux 與 BSD。預設嘗試使用 arboard，初始化失敗或關閉選項時改用每個視窗獨立的記憶體剪貼簿。macOS 固定使用系統剪貼簿。`file-dialogs` 控制同樣這些系統的檔案對話框，見[檔案對話框](#檔案對話框)。

### 原生非同步資源

macOS 的 `waker` 設定重繪旗標並喚醒主執行緒的 run loop。以下適用於使用 winit 的系統。自訂 host 先建立 `EventLoop<()>`，再用 `WindowGroup::new(&event_loop, apps)` 建立視窗群組，最後以同一個事件迴圈執行 `run_app`。這樣建立的群組不處理 `on_launch` 與多開。建構時只建立一次 `EventLoopProxy`，每個視窗各持有一份副本。資源載入完成時，載入執行緒透過該視窗的 `waker` 設定重繪旗標並喚醒事件迴圈，由主執行緒呼叫 `Window::request_redraw`。使用 `run` 或 `run_windows` 時由 runner 自動處理。

### 輸入與生命週期

- [F13 鍵盤轉接](../../lib/rfgui-platform/src/winit_keyboard.rs)共用按鍵轉換與文字判斷，預設動作由 `dispatch_app_key` 執行。詳見[快捷鍵與作用域](../view/viewport/SHORTCUTS.md)。

- winit runner 在暫停時停止分派輸入、釋放按鍵與指標捕捉並呼叫 `Viewport::detach_surface()`。恢復時重新取得尺寸與縮放係數、呼叫 `attach` 並重畫。可透過 `has_surface()` 檢查建立結果。
- winit 與 Web runner 共用[觸控轉接](../../lib/rfgui-platform/src/winit_touch.rs)。每個接觸都送入所屬 Viewport。元件可用 `on_contact` 分別捕捉各指。既有指標事件與拖放仍由第一指驅動，其他手指不會遞補。詳見 [F12 輸入契約](../view/viewport/GESTURES.md)。
- F12 的 `on_gesture` 處理點按、長按、平移、縮放及旋轉，`on_pointer_cancel` 讓控制項結束未完成的按壓。觸控捲動、慣性和滾輪共用巢狀捲動規則。host 可透過 `GestureConfig` 關閉慣性及平滑滾輪。
- [滾輪轉接](../../lib/rfgui-platform/src/winit_wheel.rs)換成邏輯座標與修飾鍵後交給 `dispatch_app_wheel`，同一筆換算結果送至 App 及 Viewport。事件自帶位置，無需先移動游標。
- 元件接收原始指標 ID、類型、邏輯座標及 0 到 1 的壓力。既有 host 若窮舉 `PlatformPointerEventKind`，須新增 `Cancel` 分支。取消接觸不觸發放開、點擊或放置，保持鍵盤焦點與 IME 狀態。

### 重跑檢查

在安裝對應 Rust targets 與 iOS SDK 的開發機執行 [跨平台檢查](../../scripts/check-platform-targets.sh)。腳本檢查實際 Cargo 相依圖、交叉編譯及本機行為測試。

字型驗證分兩組。macOS 上的精簡版單元測試由 [測試 host](../view/font_system/test_fonts.rs) 明確載入 Helvetica 與 Hiragino Sans GB，沿用既有字形位置與中文輸入法換行基準。[獨立整合測試](../../tests/bundled_font.rs) 只註冊專案內的 Noto Sans，驗證未啟用系統字型時，找不到指定字型仍可排出有寬高的拉丁文字。產品若需繁體中文，須另提供含中文字形的字型。

```sh
bash scripts/check-platform-targets.sh
cargo check --locked -p examples --no-default-features --bin 00_hello_world --target aarch64-unknown-linux-gnu
```

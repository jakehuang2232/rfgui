# F11 虛擬化佈局

## F11.1 量測方式

以固定尺寸的垂直清單比較首幀、捲動、直接跳頁和縮減資料。測試透過正式的 `App::build`、RSX reconciliation、NodeArena 與佈局流程執行。在無 GPU 的測試中，`renderer-test-support` 會讓測試明確執行一次佈局。另以原生 GPU 離屏畫面驗證捲動位置與實際像素。

[整合測試](../../tests/virtual_list.rs) 使用寬 160、高 100、列高 20 的邏輯像素，每列包含一個容器和一個葉節點。對照組使用相同的建立函式和容器，將預載列數設為全部資料，確保只改變建立的列數。下表為首次載入的觀測值。

| 資料筆數 | 每側額外列數 | 呼叫列建立函式 | 存活節點 | measure | place |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 100 | 全部 | 100 | 202 | 202 | 202 |
| 1,000 | 全部 | 1,000 | 2,002 | 2,002 | 2,002 |
| 100 | 2 | 7 | 16 | 16 | 16 |
| 10,000 | 2 | 7 | 16 | 16 | 16 |
| 100,000 | 2 | 7 | 16 | 16 | 16 |

十萬筆清單跳到捲動位置 1,000,003 時，視窗上下各有一個部分可見列。實際建立索引 49,998 至 50,007，存活節點共 22 個。連續 50 次跳到整列起點，每次建立 9 列、存活節點 20 個。這些數值描述此測試樹的工作量，實際每列的節點數與建立成本取決於呼叫端。未量測整個應用程式記憶體或實機幀率。

## F11.2 固定列高 VirtualList

[範例](../../../../examples/examples/virtual_list.rs) 在原生和 Web runner 共用同一個清單，以索引即時產生十萬筆資料的標籤。

```rust
use rfgui::{ui::{rsx, RsxNode}, view::Text};
use rfgui_components::{VirtualList, VirtualRowBuilder};
use std::rc::Rc;

fn records() -> RsxNode {
    let row: VirtualRowBuilder = Rc::new(|index| {
        rsx! { <Text>{format!("Record {}", index + 1)}</Text> }
    });
    rsx! {
        <VirtualList item_count={100_000} row_height={40.}
            height={520.} overscan={2} render_row={row}/>
    }
}
```

- `height` 和 `row_height` 使用邏輯像素。視窗高度須為有限非負數，列高須為有限正數。自訂列內容應符合固定列高。父容器尺寸改變時，呼叫端應更新 `height`。
- `render_row` 接收從零開始的索引。可擷取共享資料來源，避免每次建立清單都複製所有資料。每列有獨立的元件作用域，可在列內使用 hook。
- `overscan` 預設每側 2 列。每次建立的列數上限為可見高度除以列高向上取整，再加 1 及兩側的額外列數，並以總筆數為限。高度或筆數為零時不建立任何列。
- 捲動容器內有一個代表完整高度的內容節點。每個已掛載的列以內容座標定位，捲動位移由既有捲動容器統一套用。不可在列位置再減一次位移。
- `VerticalScrollWindow` 記錄目前已掛載內容能完整覆蓋的捲動位置範圍。範圍內移動直接重用已掛載列。超出時更新所屬 Viewport 的綁定。若動畫取樣時本幀已完成元件建立，先限制畫面和命中測試在現有範圍，下一次提交接上新列。滾輪、拖曳、程式定位共用相同的捲動流程。
- 列預設使用索引作為 key，會插入或排序的資料請傳入下方的 `row_key`。語意樹目前只包含已掛載的列。

### 驗收結果

- 增量提交及完整重建都通過首段、中段、尾端及返回頂端的捲動位置與指標命中檢查。另驗證拖曳捲軸時的雙視窗隔離、捲動折返、零預載、清單清空與重新增長。
- Apple M5 Metal 離屏測試在 160 × 100、DPR 1 的畫面檢查交錯紅藍列。直接跳頁後比對每列內部與邊緣像素，滾輪動畫則逐行檢查取樣畫面沒有空白，最後確認停在 333 像素。
- 原生示範在 macOS 編譯，Windows、iOS、WASM 和精簡版 ARM64／x86_64 Linux 通過範例交叉編譯檢查。Android ARM64 通過範例與函式庫的編譯檢查。未部署手機或嵌入式實機，Android 整合仍須由宿主透過 `run_android` 提供 Activity。

## F11.3 動態列高 DynamicVirtualList

`DynamicVirtualList` 讓排版引擎在可用寬度下量測每列。桌面範例加上 `--dynamic` 可觀察十萬筆單行與多行文字，Web 範例預設使用動態列高。

```rust
use rfgui::{ui::{rsx, RsxNode}, view::Text};
use rfgui_components::{DynamicVirtualList, VirtualRowBuilder, VirtualRowKey};
use std::rc::Rc;

fn messages(data: Rc<[(u64, String)]>, revision: u64) -> RsxNode {
    let count = data.len();
    let records = data.clone();
    let key: VirtualRowKey = Rc::new(move |i| records[i].0);
    let row: VirtualRowBuilder = Rc::new(move |i| {
        rsx! { <Text>{data[i].1.clone()}</Text> }
    });
    rsx! {
        <DynamicVirtualList item_count={count} estimated_row_height={32.}
            height={520.} row_key={key} revision={revision} render_row={row}/>
    }
}
```

- `estimated_row_height` 須為至少 1 的有限值，單位為邏輯像素。每列最小高度為 1。未量測的列沿用估值，因此捲軸長度和跳頁位置可能隨量測調整。
- 每個清單實例以稀疏的 Fenwick tree 記錄實測與估值的差額。更新、查詢累積高度及由位置反查索引皆為 O(log N)。掛載節點只涵蓋目前區間，快取會隨量測範圍成長，最壞為 O(N)。
- 可用寬度、資料筆數、估值或 `revision` 改變時重建高度快取。高度依索引記錄，若調整順序或修改未掛載內容，呼叫端應更新 `revision`。這不會重設仍掛載且 key 相同的列狀態。
- 可見區上方的列增高時，維持最上方可見列的索引與列內位移。原先已捲到底部時，量測尾端列會維持底部對齊。略過列的高度計入子列的排版位置，讓繪製與指標命中共用同一套座標。
- 若初次估值偏大，已掛載列可能暫時填不滿畫面。清單會用該區實測平均列高估算缺少的列數，在後續提交補齊。高度差異很大時可能需要多次更新。

[動態列高測試](../../tests/virtual_list/dynamic.rs) 檢查換行、快取失效、頭尾邊界及命中位置。Metal 離屏測試在索引 50 的上方增加 37 像素後，確認同一列仍從畫面上緣裁去 7 像素，並檢查跳到索引 50,000 後的像素。

## F11.4 資料識別與狀態隔離

固定和動態清單都接受 `row_key`，回傳清單內唯一且穩定的 `u64` 資料識別碼。執行時只檢查已掛載列的重複值，避免走訪所有資料。沒有提供時以索引為識別碼，適用於順序固定的資料。

[識別與隔離測試](../../tests/virtual_list/identity.rs) 驗證插入和重排後，仍掛載的同一筆資料保留節點、hook 狀態與焦點。刪除或捲出掛載範圍會卸載該列並使舊綁定失效。重新掛載時建立新狀態，需跨卸載保存的值請放在資料模型。不同 Viewport 即使用相同 key 也各自管理列狀態。

## F11.5 鍵盤、焦點與無障礙

兩種清單都以容器接收 Tab 焦點。上下鍵逐列移動，Home 和 End 到達頭尾。Page Up 和 Page Down 以可視高度除以固定列高或預估列高，取整數且至少一列。組字、帶修飾鍵的操作與子控制項的按鍵交由原本的輸入路徑處理。

- 容器記住目前索引。導覽時先建立含目標列的區間，再依實際排版高度將它捲入可見範圍。高於可視範圍的列對齊頂端。
- 捲輪可將目前列捲出掛載範圍。此時焦點保留在容器，語意樹移除失效的 `active_descendant`。鍵盤導覽可重新掛載目標。指標與視窗重新啟用保持當前捲動位置，仍掛載的作用列繼續出現在語意樹中。容器導覽位置按索引記錄，列內的元件狀態依 `row_key` 管理。
- 只有已掛載的列有語意節點。每列提供從 1 起算的位置與完整筆數。Web 轉成 `aria-posinset`、`aria-setsize` 和 `aria-level`。AccessKit 將總數放在容器上，位置和層級轉為從 0 起算。詳見[語意樹契約](../../../../src/view/viewport/SEMANTICS.md)。

## F11.6 TreeView 與 Select

- TreeView 傳入 `virtual_height={280.}` 即可建立固定視窗高度的捲動區，省略時保留內容自動撐高與原有焦點導覽。虛擬模式會走訪已展開的資料建立導覽索引，僅對掛載列建立節點、事件和拖曳所需的祖先路徑。上下鍵、Home 和 End 跳過停用項目，左右鍵展開、收合或進入子節點、回到父節點。Enter 或空白鍵選取並切換分支。
- Select 共用資料來源，只為掛載區間建立選項。選單最多占視窗高度的一半，選項以 18 邏輯像素為最小列高。當所有選項的最小總高度超過 336 邏輯像素時，選單另以 336 為高度上限。焦點留在觸發器，開啟時顯示目前選取值，鍵盤預覽不修改值。按 Enter 或點擊選項才提交。
- 這兩個元件仍接受 `Vec`。TreeView 的展開索引和 Select 的選取值搜尋仍與資料量有關。需要即時按索引產生資料時可直接使用 VirtualList 或 DynamicVirtualList。
- [整合測試](../../tests/virtual_list/navigation.rs) 覆蓋十萬筆清單與選單、一萬個頂層樹節點，包含遠距跳轉、指標命中、停用項目、選取、展開、收合與重新聚焦。

既有的 [Metal 控制項測試](../../tests/retained_controls.rs) 另驗證選單的實際像素。按 End 後再按上鍵，前一個選項若已在可視區內，只有反白位置應改變。選單依最小列高預留足夠的項目，避免二次補列使捲動位置跳動。

## F11.7 效能與跨平台驗收

[Release 測試](../../tests/virtual_list/performance.rs) 使用十萬筆資料，列高依序為 56、40、32、32，內容包含背景和單行或雙行文字。測試在同一個 360 × 480、DPR 1 的 Viewport 執行 210 幀，先連續捲動，再跳到尾端並返回頂端。每幀檢查提交完成、遺漏繪製數和 x = 300 處每行的透明度。

計時從捲動請求開始，包含 RSX 建立、排版、繪製、提交及等待 GPU 完成。讀回像素與斷言排除在計時外。每輪單獨啟動程序，分開列出第一幀及排除前 10 幀後的 200 筆樣本。這些數值只代表離屏流程，未計入系統視窗呈現或輸入延遲。

### 2026-12-17 macOS Apple M5 Metal

| 輪次 | 首幀 ms | p50 ms | p95 ms | p99 ms | 暖機後最慢 ms | 峰值 RSS MiB | 程序峰值 footprint MiB |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 23.215 | 1.137 | 1.332 | 1.407 | 1.448 | 50.66 | 226.75 |
| 2 | 19.221 | 1.120 | 1.204 | 1.237 | 1.245 | 50.94 | 227.16 |
| 3 | 19.378 | 1.112 | 1.204 | 1.251 | 1.384 | 50.92 | 227.44 |

- 每輪涵蓋捲動位置 0 至 3,999,520，最多 52 個存活節點。三輪共 630 幀，逐行取樣均通過。執行圖使用的持久紋理單幀峰值為 10,368,000 bytes（9.89 MiB），最大目標高度為 7,200 像素。
- 記憶體取自 macOS `/usr/bin/time -l`，涵蓋測試程序、繪圖資源與像素讀回。RSS、程序 footprint 和單幀紋理是不同量測範圍，不可相加。測試採按需產生的資料，不包含應用程式預先載入十萬筆資料的成本。
- 上表是其他編譯完成後的三次獨立程序。每次測量均在建立裝置及註冊字型之後開始，未清除系統快取。較早的探索測試曾出現 204.684 ms 首幀，尚未定位原因。表內的首幀時間不代表首次安裝執行的上限。
- 工作區函式庫與執行檔共通過 1,815 項，忽略 109 項。虛擬清單的 20 項一般測試在預設及停用預設功能下都通過，另執行 2 項 Metal 像素測試及上列效能測試。既有控制項 3 項與增量排版像素回歸 1 項皆通過。
- 已完成 macOS 本機測試及 Windows、iOS、Android ARM64、WASM、ARM64 與 x86_64 Linux 交叉編譯檢查。其他平台的實機觸控、讀屏及幀時間仍待驗收。

## 重跑

```sh
cargo run --locked -p examples --example virtual_list
cargo run --locked -p examples --example virtual_list -- --dynamic
cargo test --locked -p rfgui --lib scroll_window
cargo test --locked -p rfgui-components --lib --test virtual_list -- --nocapture --test-threads=1
cargo test --locked -p examples --lib --features accessibility
cargo test --locked -p rfgui-components --test retained_controls -- --ignored --test-threads=1
cargo test --locked -p rfgui --features renderer-test-support --test layout_assignment_regression -- --ignored --test-threads=1
cargo test --locked --release -p rfgui-components --test virtual_list -- --ignored --nocapture --test-threads=1
```

跨平台檢查需要安裝對應的 Rust targets。Linux 範例關閉預設的桌面功能以涵蓋精簡系統。

```sh
cargo check --locked --workspace --all-targets --all-features
cargo check --locked -p examples --example virtual_list --target wasm32-unknown-unknown --target aarch64-apple-ios --target x86_64-pc-windows-msvc
cargo check --locked -p examples --no-default-features --example virtual_list --target aarch64-unknown-linux-gnu --target x86_64-unknown-linux-gnu
cargo check --locked -p examples --example virtual_list --target aarch64-linux-android
```

若要量測單次程序記憶體，先以 `cargo test --locked --release -p rfgui-components --test virtual_list --no-run` 取得執行檔路徑，再於 macOS 執行下列命令。

```sh
/usr/bin/time -l "$TEST_BINARY" --ignored --exact performance::mixed_rows_long_scroll --nocapture --test-threads=1
```

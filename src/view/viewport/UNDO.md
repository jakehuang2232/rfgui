# 復原與重做

`UndoManager` 保存做過的修改，每一步是一或多個 `UndoCommand`。指令知道怎麼復原和重做，引擎只管順序、按鍵和清理。找節點的紀錄與執行在 [viewport/undo.rs](undo.rs)。

同一份紀錄有兩個型別，能力不同：

| | [`UndoManager`](../../ui/undo.rs) | [`UndoHistory`](../../ui/undo/history.rs) |
|---|---|---|
| 給誰 | 元件和 App | 引擎，不公開 |
| 能做什麼 | 登記、要求復原或重做、查詢、清空 | 執行、記下節點、合併步驟、清掉已移除節點的指令 |
| 怎麼取得 | `use_context::<UndoManager>()` | 沿事件路徑往外找 |

`<UndoManager>` 標籤把前者放進 `Provider`，後者放進 `Scope`。只寫 `<Provider::<UndoManager>>` 時引擎找不到，按鍵不會生效。

## App 的用法

```rust
let undo = use_undo_manager();
rsx! {
    <UndoManager manager={undo.clone()}>
        <Canvas/>
    </UndoManager>
}

// 先改資料，再登記。登記不會執行指令。
undo.push(MoveItem { from, to });
undo.register("Move item", move || put(from), move || put(to));
```

- `<UndoManager>` 只標示範圍，不產生節點。沒有給 `manager` 時，標籤自己建立一個並保留到卸載。範圍內的元件用 `use_context::<UndoManager>()` 取得，事件處理函式用 render 時取得的那一個。
- App 若自己持有，在建立時呼叫一次 `UndoManager::new()`。`with_limit(n)` 可改步數上限，預設 100。
- 同一個事件裡登記的指令是一步。事件以外每個指令各自一步，要合成一步時包進 `batch_state_updates`。
- `undo()` 和 `redo()` 等事件結束後才執行，和 `NodeRef` 的操作相同。
- `node_ref.undo()` 和 `node_ref.redo()` 等同焦點在該節點時按下按鍵：用外面最近的 manager，沒有時只復原該節點自己的修改。
- 復原或重做期間，對同一個 manager 的登記會被忽略，因此在 `on_change` 裡登記不會重複。
- 在 render 裡讀 `can_undo()`、`can_redo()`、`undo_name()`、`redo_name()`，值改變時該元件會重新 render。值沒變就不會，連續登記不會每次都 render。

範例在 01_window 的 [Undo & Redo 頁](../../../examples/bin/01_window/pages/undo/mod.rs)。

## 自訂元件的用法

修改自己之後、通知變更之前，立刻登記：

```rust
control.push_undo(self_key, Edit { range, removed, inserted });
```

指令交給最近的 manager。外面沒有時，該節點有自己的一個。指令執行時以 `cx.with_element::<T, _>(…)` 取得元件。

| 回傳 | 意思 |
|---|---|
| `Done` | 完成 |
| `Blocked` | 現在不能執行，例如唯讀。整步保留，已復原的部分會還原 |
| `Stale` | 要改的東西已經不在。丟掉這個指令和同一節點的其他指令 |

`can_merge` 與 `merge` 讓連續的修改合成一步。一步有多個指令時，全部都同意才合併。剛復原或重做過就不合併。

## TextArea

使用者的每次編輯都會登記，外面有沒有 `<UndoManager>` 都可以復原。所有編輯都經過 [text_area/undo.rs](../base_component/text_area/undo.rs) 的 `replace_chars`，新增編輯方式時也要走這裡，事件最後呼叫 `finish_edit`。

- 連續打字、連續往前刪、連續往後刪各自合成一步。停頓超過一秒、移動游標、換行、貼上、剪下、取代選取範圍後都另起一步。
- 組字中的文字不登記，確認後才登記。組字期間不能復原該欄位。
- 復原與重做會還原游標和選取範圍，並把焦點移到該欄位。
- `TextChangeEvent::cause` 分辨編輯、復原、重做。
- 唯讀或停用的欄位回傳 `Blocked`，步驟保留。
- App 從外部改寫內容不登記，也不清紀錄。復原前會先讀 `binding` 的最新值，所以 App 的指令剛還原的文字不必等下一幀。之後若原位置的文字已經不同，或結果不符合 `max_length`、`multiline`，就丟掉該欄位的步驟。

## 按鍵

預設來自 Platform 的 [`DefaultShortcut`](SHORTCUTS.md)：Mac 鍵盤是 Cmd+Z、Cmd+Shift+Z，其他是 Ctrl+Z、Ctrl+Shift+Z、Ctrl+Y。每個 viewport 可以各自設定，範圍內所有的 manager 和沒有 manager 的節點都照這份設定：

```rust
// App::on_ready
ctx.viewport.set_undo_keys(UndoKeys {
    undo: vec![Shortcut::primary(Key::KeyU).repeatable()],
    redo: vec![Shortcut::primary(Key::KeyU).with_shift().repeatable()],
});
```

清單留空就關掉該按鍵。沒有 `repeatable()` 的按鍵，長按只執行一次，預設的按鍵會連續執行。

從鍵盤目標往外找，快捷鍵和 manager 誰近誰先，同一個元素上 `shortcuts` 優先。manager 沒有步驟時，按鍵留給更外層的[快捷鍵](SHORTCUTS.md)。

沒有焦點時從最外層元素開始找。整個 App 共用一份紀錄時，把標籤包在最外層；分區各自復原時，那一區要能取得焦點。`UndoKeys` 的字母鍵以鍵盤配置產生的字母判斷，只知道實體鍵時才看位置。

## 節點移除

指令只記節點的世代編號，移除節點時不碰紀錄。該次更新結束後掃一次，成本只和步數有關。最外層元素數量改變會整棵重建，節點換新，元件自己登記的步驟也會消失。需要跨重建的 App 要用自己的指令改資料。

## Provider 與 Scope

| | [`Provider<T>`](../../ui/provider.rs) | [`Scope<T>`](../../ui/scope.rs) |
|---|---|---|
| 給誰 | 元件 | 引擎和自訂元件 |
| 怎麼讀 | `use_context::<T>()` | `ViewportControl::scope::<T>(node)` |
| 值留在哪 | 只在 render 期間 | 裡面最外層的元素上 |

兩者都不產生節點，也互相看不到對方的值。引擎不認得放進去的型別。新功能若兩邊需要不同的能力，就像 `UndoManager` 一樣用兩個型別，在自己的元件裡回傳 `provide_context_node(給元件的, scope_node(給引擎的, children))`。

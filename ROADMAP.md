# Roadmap

What is left before RFGUI can be called stable, and what comes after. What already works is listed in the [README](README.md#whats-included), and what each release changed in [`changelogs/`](changelogs/).

There are no dates here. Sections are in the order they matter for using RFGUI in a real app, and items move or disappear as we learn more.

## 1. Something you can depend on

RFGUI has to be usable from crates.io alone, without a checkout of this repository.

- [ ] Publish `rfgui-platform` and `rfgui-components`. Today an app that wants a window has to depend on them by path or git.
- [ ] Give apps from crates.io the same text segmentation as this repository. It replaces `icu_segmenter` with `rfgui-segmenter` through `[patch.crates-io]`, which does not reach the apps that depend on RFGUI.
- [ ] Run the tests, and a build of a small app that only uses the packaged crates, on every push. The workflows only deploy the showcase and run the GPU suite by hand.
- [ ] State the minimum supported Rust version, and add keywords and categories to the packages.

## 2. The same on every desktop

macOS is where RFGUI is developed and used. The Windows and Linux hosts compile, but have not been tried on a real machine.

- [ ] Go through windows, input methods, the clipboard, drag and drop, menus and file dialogs on Windows, and on Linux under both X11 and Wayland.
- [ ] Check moving windows between screens with different scales.
- [ ] Try the accessibility adapters with the screen readers of each system.

## 3. Getting an app to its users

RFGUI will not have a packaging tool of its own. Existing ones, such as `cargo-packager`, make app bundles and installers out of a finished build. What is missing is on our side:

- [x] Let an app say which folder its images and SVGs are in, because an installed app does not start in its own folder.
- [x] Let an app install an update after its windows have saved and closed, and start again.
- [ ] Package the showcase, which then reads its images from that folder, and open the result the way a user would: `.app` and `.dmg` on macOS, an installer on Windows, `.deb` and AppImage on Linux.
- [ ] Sign it for release. On macOS that is a Developer ID signature with the hardened runtime, and notarization by Apple. On Windows it is a signature with a timestamp on the app and on its installer.
- [ ] Update an installed app with an existing updater on each system. RFGUI will not have one of its own either.
- [ ] Write a guide on icons, file types, the console window on Windows, the desktop file on Linux, updates, and signing on a developer's machine and in CI. Certificates and keys belong to whoever ships the app, and never into a repository.

## 4. A settled API

Breaking changes are still welcome during the alpha. Before a first beta:

- [ ] Decide which parts of the renderer are public. Modules such as `frame_graph`, `render_pass`, `node_arena` and `fiber_work` can all be reached from outside today.
- [ ] Make it possible to add a style property or a window command without breaking apps that match on all of them or write out every field.
- [ ] Remove properties that do nothing, or make them work. `margin` is parsed, but no layout reads it.
- [ ] Translate the reference documents that are only in Traditional Chinese: focus, shortcuts, gestures, accessibility, undo, platform, virtualized lists, state and memoization.

## 5. Text

- [x] Italic, underline, strikethrough, letter spacing and ellipsis, through `font_variant`.
- [ ] Select and copy text in `Text`. For now that takes a read-only `TextArea`.
- [ ] Bold for fonts that have no bold face, as italic already has.
- [ ] Put the ellipsis at the left end of right-to-left lines.
- [ ] More editing in `TextArea`: triple-click to select a paragraph, Page Up and Page Down, and deleting to the start of the line.

## 6. Components

What common apps would otherwise have to build themselves:

- [x] A single-line text field with a label, a hint and an error
- [x] Radio buttons
- [x] Tabs
- [x] A dialog
- [x] A progress bar and a spinner
- [x] A table with columns that can be sorted and resized
- [x] A theme that follows the light or dark setting of the system

## 7. Hot reload while developing

Saving a file should bring the change into the running window, with its state, scroll positions and focus kept. There is a design, and a trial on macOS without a window kept the state of a component across a new build. The engine stays loaded as one shared library, and each build of the app is loaded next to the one before.

- [ ] Try it with real windows: how long `01_window` takes from saving to the new frame, and what is left behind after many reloads. Find out whether Windows and Linux can do the same.
- [ ] Watch the sources, build and load the new version with nothing to install besides Cargo. A failed build leaves the window as it is. A changed type definition or `Cargo.toml` starts the app again, since old values cannot be read with a new layout.
- [ ] Release what a reload replaces: callbacks, timers, the cleanup of a changed `use_mount`, and elements with code of the app. Threads, files and GPU textures must not add up.
- [ ] Reset only the component whose hooks changed, and show build errors in the window.
- [ ] Load images and SVGs again when their files change.

This is for development only, and a release build has none of it. Browsers cannot load code this way, so web builds keep reloading the page.

## Later

- An editor component for code. It will be separate from `TextArea`, which stays a field for prose.
- Hosts for iOS and Android. The core and the components already compile for both.
- Tray icons, notifications and global shortcuts in `rfgui-platform`.
- Plugins that extend the renderer or add components. There is only a design so far.

## Not planned

- **A second renderer.** What the raster cache cannot keep is drawn again by the same renderer.
- **Styles written as strings.** Lengths, colors and all other values stay typed.
- **`use_effect`.** Side effects belong in event handlers. Hooks keep values or tell what the engine knows.

## When an item is done

- The showcase or an example shows it.
- Tests cover what could break without anyone noticing.
- The changelog of the release names it, along with what it breaks.

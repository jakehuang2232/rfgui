# Third-party notices

The code of `rfgui-components` is under the [MIT license](LICENSE). The package also contains:

## Material Symbols Outlined

Copyright 2026 Google LLC. All Rights Reserved.

Licensed under the [Apache License, Version 2.0](assets/LICENSE-MaterialSymbols.txt). It comes from <https://github.com/google/material-design-icons>.

- `assets/MaterialSymbolsOutlined.ttf`, version 2.929
- `assets/MaterialSymbolsOutlined.codepoints`

**Changes:** both files are as Google publishes them. `build.rs` makes a separate font out of each symbol, with a family and PostScript name of its own, and an app contains the ones whose icons it uses.

An app that shows these icons distributes parts of the font. Include the copyright line and the license text above with it, for example on a page that lists the licenses.

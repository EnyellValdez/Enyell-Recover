# Example plugins

A plugin is a JSON file that describes file signatures. It contains data only: it cannot run code, read files or use the network. The engine validates every manifest before loading it and rejects anything outside the limits below.

To install one, copy the `.json` file to `%LOCALAPPDATA%\EnyellRecover\plugins` (the desktop app's Plugins page has a button that opens that folder), or pass a folder to the CLI with `carve --plugins <dir>`.

| Field | Meaning |
|---|---|
| `format` | Always `enyell-recover-plugin/1` |
| `id` | Lowercase letters, digits, `-` or `_`; must not clash with a built-in or another plugin |
| `signatures[].headers` | Up to 8 byte patterns (4–64 bytes each, offset ≤ 4096) that must all match |
| `signatures[].length` | How the file size is found: `fixed`, `field` (size stored in the header) or `footer` (end marker) |
| `min_size` / `max_size` | Bounds for a match; `max_size` ≤ 4 GiB |

Limits: manifest ≤ 256 KiB, ≤ 32 signatures per plugin, ≤ 64 plugins. A header match whose length cannot be read never produces a result, so a plugin cannot flood a scan with guesses.

`web-fonts.json` recognises WOFF and WOFF2 fonts, whose headers store the total file size at offset 8.

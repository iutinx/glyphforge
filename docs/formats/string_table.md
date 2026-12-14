# Localization string table format (`*.strings.ron`)

Versioned RON asset loaded by `gf_ui::StringTableLoader` (`docs/architecture.md` §10.8).

## Schema (v1)

```ron
(
    version: 1,
    entries: {
        "menu.attack": "Attack",
        "menu.item": "Item",
        "menu.defend": "Defend",
    },
)
```

- `version`: `u32` (`1`).
- `entries`: `BTreeMap<String, String>` mapping `Text::Key(...)` identifiers to UTF-8 strings. Missing keys fall back softly to the key string itself.

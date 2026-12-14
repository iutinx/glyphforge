# Prompt table format (`*.prompts.ron`)

Versioned RON asset loaded by `gf_input::PromptTableLoader` (`docs/architecture.md` §10.5).

## Schema (v1)

```ron
(
    version: 1,
    keyboard_mouse: {
        "ui.confirm": "[Enter]",
        "ui.cancel": "[Esc]",
        "ui.up": "[Up]",
        "ui.down": "[Down]",
    },
    gamepad: {
        "ui.confirm": "(A)",
        "ui.cancel": "(B)",
        "ui.up": "(D-Up)",
        "ui.down": "(D-Down)",
    },
)
```

- `version`: `u32` (`1`).
- `keyboard_mouse`: `BTreeMap<String, String>` mapping action names to keyboard/mouse prompt glyphs.
- `gamepad`: `BTreeMap<String, String>` mapping action names to controller prompt glyphs.

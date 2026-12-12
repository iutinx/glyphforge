# Architecture decision records

An ADR is required for anything that changes a decision in architecture.md
section 2, the layer table in section 4.3, or the crate boundaries. One file
per decision: `NNNN-short-title.md`.

## Index

| ADR | Title | Status |
|-----|-------|--------|
| [0001](0001-toolchain-and-edition.md) | Toolchain pin and Rust edition | Accepted |
| [0002](0002-reserved-crate-layers.md) | Layer assignment for reserved crates | Accepted |
| [0003](0003-fonts-and-bitmap-atlas.md) | The fonts, and the bitmap atlas | Accepted |

## Template

```markdown
# ADR NNNN: <title>
- Status: Proposed | Accepted | Superseded by ADR XXXX
- Date: YYYY-MM-DD
## Context
What problem, what constraints, what options were considered.
## Decision
What we chose, precisely.
## Consequences
Positive, negative, follow-up work, what to revisit and when.
```

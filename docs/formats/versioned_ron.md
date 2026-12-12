# Versioned data files

Every data file of the engine is RON, and every data file carries its
version (docs/architecture.md 11.3). This page is the convention; the
format of each kind of file has its own page beside this one.

## The rules

1. **The file starts with `version: N`.** The version is read before
   anything else, so that a file of a version the engine does not know is
   refused rather than half-read.
2. **A version is bumped when the shape of the file changes**, and the
   change comes with a migration: a function from the old file to the new
   one.
3. **The migration chain runs from the version of the file up to the
   version the engine knows.** The chain is a list of steps, one for each
   version, and each step is a pure function: it reads a file of one
   version and gives a file of the next.
4. **A field the engine does not know is a warning in a development build
   and an error in the continuous integration.** The fields of a format are
   those of a default value of the type, so the check follows the type and
   not a list beside it.
5. **The file is UTF-8, with LF line endings, and the name of a file is
   lower case with underscores** (CLAUDE.md).

## An example

The atlas file of the baked fonts (`gf_cellgrid::atlas::AtlasFile`) is
version 1:

```ron
(
    version: 1,
    cell_px: (6, 12),
    weight: "regular",
    atlas: (cell_px: (6, 12), size_px: (180, 672), glyph_count: 421, cols: 30),
    table: (entries: {'a': (index: 40, cells: 1)}, fallback: Some('?')),
    image: "atlas_regular.png",
    descriptors: "desc_regular.bin",
    fallback_glyphs: 3,
)
```

The loader of the atlas reads it with `gf_assets::read_versioned`, and the
migration chain of the atlas is empty while it is at version 1: the first
change of the shape of the file is the one that adds a step.

## Writing a migration

A step of the chain is a function from the bytes of a file to the bytes of
the next version. It reads the old shape and writes the new one:

```rust
/// The step from the first version of the file to the second.
const STEP: Migration = Migration {
    from: 1,
    migrate: |bytes| {
        let old: OldFile = ron::de::from_bytes(bytes).map_err(/* ... */)?;
        let new = NewFile {
            version: 2,
            // the field that changed
            name: old.label,
        };
        Ok(ron::to_string(&new).map(String::into_bytes).map_err(/* ... */)?)
    },
};
```

The step is a pure function, so it is tested with a sample file of the
version it reads. The samples live in `tests/data/` of the crate that owns
the format, one file per version, and a test holds each of them to the step
that reads it.

## Format pages

- [Glyph set files (`*.glyphset.ron`)](glyph_set.md)
- [Glyph material files (`*.glyphmat.ron`)](glyph_material.md)

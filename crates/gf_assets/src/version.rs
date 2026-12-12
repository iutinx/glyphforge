//! Files that carry their version, and the chain that migrates them.
//!
//! Every data file starts with `version: N` (docs/architecture.md 11.3).
//! The reader takes the version first, runs the migration chain from that
//! version up to the one the engine understands, and only then reads the
//! data. A file of a version the engine knows nothing about is refused, and
//! not guessed at.
//!
//! The migrations are pure functions, so each of them is a function of its
//! own that a test can hold to a sample file of the version it reads.

use std::path::Path;

use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::AssetError;

/// A file format that carries its version.
pub trait Versioned: DeserializeOwned {
    /// The version of the format the engine understands.
    const VERSION: u32;
}

/// One step of a migration chain: a file of an old version becomes a file
/// of the next version.
#[derive(Clone, Copy)]
pub struct Migration {
    /// The version the step reads.
    pub from: u32,
    /// Reads the file of that version and gives the file of the next one.
    pub migrate: fn(&[u8]) -> Result<Vec<u8>, AssetError>,
}

/// The version of a file, and nothing else.
///
/// The other fields of the file are of no interest here, and a file of a
/// version the engine does not know is refused before its data is read.
#[derive(Deserialize)]
struct VersionHeader {
    /// The version of the format.
    version: u32,
}

/// Reads a file whose format carries its version.
///
/// The version is read first, the migration chain runs from that version up
/// to the one the engine understands, and the file is read into the type of
/// the current version.
///
/// A field the engine does not know is a warning, unless `strict` is set,
/// which is what the continuous integration does (docs/architecture.md
/// 11.3).
///
/// # Errors
///
/// Returns an error when the file is not what it should be, when its
/// version is newer than the one the engine knows, when the migration
/// chain has no step for its version, or when it has fields the engine
/// does not know and `strict` is set.
pub fn read_versioned<T: Versioned + Default + Serialize>(
    bytes: &[u8],
    path: &Path,
    migrations: &[Migration],
    strict: bool,
    required: &[&str],
) -> Result<T, AssetError> {
    let header: VersionHeader = ron::de::from_bytes(bytes).map_err(|error| AssetError::Parse {
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;

    if header.version > T::VERSION {
        return Err(AssetError::Version {
            path: path.to_path_buf(),
            found: header.version,
            known: T::VERSION,
        });
    }

    let mut version = header.version;
    let mut data = bytes.to_vec();
    while version < T::VERSION {
        let Some(step) = migrations.iter().find(|step| step.from == version) else {
            return Err(AssetError::Version {
                path: path.to_path_buf(),
                found: version,
                known: T::VERSION,
            });
        };
        data = (step.migrate)(&data)?;
        version += 1;
    }

    // The file is read as a value first, so that the fields the engine
    // does not know can be found among the keys of the file. The data
    // itself is read from the bytes afterwards, and not from the value:
    // a bare identifier of an enum does not survive the value, because
    // a `Button` becomes a unit in it, and the variant of it is lost.
    let value: ron::Value = ron::de::from_bytes(&data).map_err(|error| AssetError::Parse {
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;
    let names = field_names(&value);
    let missing: Vec<&str> = required
        .iter()
        .copied()
        .filter(|field| !names.iter().any(|name| name == field))
        .collect();
    if !missing.is_empty() {
        // The file is not of this kind, and the loader that is trying it
        // should say so rather than complain about its fields.
        return Err(AssetError::Parse {
            path: path.to_path_buf(),
            message: format!("the file is not of this kind: no {}", missing.join(", ")),
        });
    }

    let known = field_names(&schema::<T>(path)?);
    let unknown: Vec<String> = names
        .into_iter()
        .filter(|name| !known.contains(name))
        .collect();

    if !unknown.is_empty() {
        let fields = unknown.join(", ");
        if strict {
            return Err(AssetError::UnknownFields {
                path: path.to_path_buf(),
                fields,
            });
        }
        tracing::warn!(
            path = %path.display(),
            %fields,
            "the file has fields the engine does not know"
        );
    }

    ron::de::from_bytes(&data).map_err(|error| AssetError::Parse {
        path: path.to_path_buf(),
        message: error.to_string(),
    })
}

/// The fields of a format: those of a default value of it.
fn schema<T: Default + Serialize>(path: &Path) -> Result<ron::Value, AssetError> {
    let text = ron::to_string(&T::default()).map_err(|error| AssetError::Parse {
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;
    ron::de::from_str(&text).map_err(|error| AssetError::Parse {
        path: path.to_path_buf(),
        message: error.to_string(),
    })
}

/// The names of the fields of a value, when it is a map.
fn field_names(value: &ron::Value) -> Vec<String> {
    let ron::Value::Map(map) = value else {
        return Vec::new();
    };
    map.keys()
        .filter_map(|key| match key {
            ron::Value::String(name) => Some(name.clone()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use serde::Serialize;

    /// A format of two versions.
    #[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
    struct Thing {
        version: u32,
        /// The name of the thing.
        name: String,
    }

    impl Versioned for Thing {
        const VERSION: u32 = 2;
    }

    /// The shape of the first version: the name was called `label`.
    #[derive(Deserialize, Serialize)]
    struct ThingV1 {
        version: u32,
        /// The name of the thing, under the old name.
        label: String,
    }

    /// The step from the first version to the second.
    const STEP: Migration = Migration {
        from: 1,
        migrate: |bytes| {
            let old: ThingV1 = ron::de::from_bytes(bytes).map_err(|error| AssetError::Parse {
                path: PathBuf::from("thing.ron"),
                message: error.to_string(),
            })?;
            let new = Thing {
                version: 2,
                name: old.label,
            };
            ron::to_string(&new)
                .map(String::into_bytes)
                .map_err(|error| AssetError::Parse {
                    path: PathBuf::from("thing.ron"),
                    message: error.to_string(),
                })
        },
    };

    #[test]
    fn a_file_of_the_current_version_is_read() {
        let text = r#"(version: 2, name: "thing")"#;
        let thing: Thing = read_versioned(
            text.as_bytes(),
            Path::new("thing.ron"),
            &[STEP],
            false,
            &["name"],
        )
        .expect("the file is read");
        assert_eq!(thing.name, "thing");
    }

    #[test]
    fn a_file_of_an_old_version_is_migrated() {
        let text = r#"(version: 1, label: "thing")"#;
        let thing: Thing = read_versioned(
            text.as_bytes(),
            Path::new("thing.ron"),
            &[STEP],
            false,
            &["name"],
        )
        .expect("the file is migrated");
        assert_eq!(thing.name, "thing");
        assert_eq!(thing.version, 2);
    }

    #[test]
    fn a_file_of_a_newer_version_is_refused() {
        let text = r#"(version: 3, name: "thing")"#;
        let error = read_versioned::<Thing>(
            text.as_bytes(),
            Path::new("thing.ron"),
            &[STEP],
            false,
            &["name"],
        )
        .expect_err("the version is too new");
        assert!(matches!(error, AssetError::Version { found: 3, .. }));
    }

    #[test]
    fn a_file_without_a_step_in_the_chain_is_refused() {
        let text = r#"(version: 1, label: "thing")"#;
        let error = read_versioned::<Thing>(
            text.as_bytes(),
            Path::new("thing.ron"),
            &[],
            false,
            &["name"],
        )
        .expect_err("there is no step");
        assert!(matches!(error, AssetError::Version { found: 1, .. }));
    }

    #[test]
    fn a_field_the_engine_does_not_know_is_a_warning() {
        let text = r#"(version: 2, name: "thing", colour: "red")"#;
        let thing: Thing = read_versioned(
            text.as_bytes(),
            Path::new("thing.ron"),
            &[STEP],
            false,
            &["name"],
        )
        .expect("the file is read");
        assert_eq!(thing.name, "thing");
    }

    #[test]
    fn a_field_the_engine_does_not_know_is_an_error_when_it_is_strict() {
        let text = r#"(version: 2, name: "thing", colour: "red")"#;
        let error = read_versioned::<Thing>(
            text.as_bytes(),
            Path::new("thing.ron"),
            &[STEP],
            true,
            &["name"],
        )
        .expect_err("the field is unknown");
        assert!(matches!(error, AssetError::UnknownFields { .. }));
        assert!(error.to_string().contains("colour"));
    }

    #[test]
    fn a_file_that_is_not_a_file_at_all_is_an_error() {
        let error = read_versioned::<Thing>(
            b"not ron at all",
            Path::new("thing.ron"),
            &[STEP],
            false,
            &["name"],
        )
        .expect_err("the file is broken");
        assert!(matches!(error, AssetError::Parse { .. }));
    }

    /// A format whose field is an enum with a variant of no fields.
    ///
    /// A bare identifier of an enum does not survive the value the file
    /// is checked against: this format is the test that the data is
    /// read from the bytes, where it does survive.
    #[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
    struct Turned {
        version: u32,
        /// Which way the thing is turned.
        way: Way,
    }

    /// Which way a thing is turned.
    #[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
    enum Way {
        /// The usual way.
        #[default]
        Left,
        /// The other way.
        Right,
    }

    impl Versioned for Turned {
        const VERSION: u32 = 1;
    }

    #[test]
    fn a_variant_of_an_enum_survives_the_reading() {
        let text = "(version: 1, way: Right)";
        let turned: Turned = read_versioned(
            text.as_bytes(),
            Path::new("turned.ron"),
            &[],
            false,
            &["way"],
        )
        .expect("the file is read");
        assert_eq!(turned.way, Way::Right);
    }
}

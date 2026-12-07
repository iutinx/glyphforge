//! The pipeline cache.
//!
//! Pipelines are expensive to build, so they are kept and reused
//! (docs/architecture.md 8.9). The cache is keyed by a **slot** — the place
//! a pipeline is used, such as "world composite" — and remembers the hash of
//! the inputs it was built from.
//!
//! That split is what makes the cache safe to use with changing shaders: a
//! changed shader means changed inputs, so the pipeline is rebuilt. If the
//! rebuild fails, the **previous pipeline stays in use** and the failure is
//! reported, exactly as the architecture asks for. A failure that happened
//! once with the same inputs is not retried, so a broken shader cannot make
//! the renderer rebuild it every frame.

use std::collections::BTreeMap;
use std::collections::btree_map;
use std::fmt;

/// The hash of everything that affects a pipeline.
///
/// Two sets of inputs with the same hash must produce the same pipeline, so
/// everything that changes the result has to be in here: the shader source,
/// the formats, the layouts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inputs(u64);

impl Inputs {
    /// The inputs of nothing at all.
    #[must_use]
    pub const fn empty() -> Self {
        Self(0)
    }

    /// Adds bytes to the inputs.
    #[must_use]
    pub fn with_bytes(mut self, bytes: &[u8]) -> Self {
        // FNV-1a: small, fast, and good enough to tell two shader sources
        // apart. It is not a cryptographic hash and does not need to be.
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self
    }

    /// Adds a number to the inputs.
    #[must_use]
    pub fn with_u32(self, value: u32) -> Self {
        self.with_bytes(&value.to_le_bytes())
    }
}

/// A pipeline that could not be built.
#[derive(Clone, Debug)]
pub struct BuildFailure<'a, V> {
    /// What went wrong.
    pub error: String,
    /// The pipeline that stays in use, when there is one.
    ///
    /// A pipeline that worked before is better than no pipeline at all: the
    /// architecture asks for the previous working pipeline to stay active.
    pub previous: Option<&'a V>,
}

impl<V> fmt::Display for BuildFailure<'_, V> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.error)?;
        if self.previous.is_some() {
            write!(formatter, " (the previous pipeline stays in use)")?;
        }
        Ok(())
    }
}

/// The pipelines the engine has built.
#[derive(Clone, Debug)]
pub struct PipelineCache<K, V> {
    entries: BTreeMap<K, Entry<V>>,
}

/// What the cache knows about one slot.
#[derive(Clone, Debug)]
struct Entry<V> {
    /// The inputs the pipeline was built from.
    inputs: Inputs,
    /// The inputs that failed to build, and why.
    failed: Option<(Inputs, String)>,
    /// The pipeline itself.
    value: V,
}

impl<K, V> Default for PipelineCache<K, V> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }
}

impl<K: Ord + Clone, V> PipelineCache<K, V> {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The pipeline for a slot, built when the inputs have changed.
    ///
    /// The pipeline is built only when the inputs differ from the ones the
    /// pipeline in the cache was built from. When the build fails, the
    /// failure is reported together with the pipeline that stays in use, if
    /// there is one.
    ///
    /// # Errors
    ///
    /// Returns the failure when the pipeline could not be built. The
    /// failure carries the previous pipeline, when the slot already had
    /// one.
    pub fn get_or_build<E: fmt::Display>(
        &mut self,
        key: K,
        inputs: Inputs,
        build: impl FnOnce() -> Result<V, E>,
    ) -> Result<&V, BuildFailure<'_, V>> {
        // What the cache knows about this slot. The borrow of the entry ends
        // here, so that the entry can be changed below.
        enum State {
            /// The pipeline is up to date.
            UpToDate,
            /// These inputs are known to be bad.
            Failed(String),
            /// The pipeline has to be built.
            Unknown,
        }

        let state = match self.entries.get(&key) {
            Some(entry) if entry.inputs == inputs => State::UpToDate,
            Some(entry) => match &entry.failed {
                Some((failed, error)) if *failed == inputs => State::Failed(error.clone()),
                _ => State::Unknown,
            },
            None => State::Unknown,
        };

        match state {
            State::UpToDate => {
                return Ok(&self.entries[&key].value);
            }
            State::Failed(error) => {
                let previous = &self.entries[&key].value;
                return Err(BuildFailure {
                    error,
                    previous: Some(previous),
                });
            }
            State::Unknown => {}
        }

        match build() {
            Ok(value) => {
                let entry = Entry {
                    inputs,
                    failed: None,
                    value,
                };
                match self.entries.entry(key) {
                    btree_map::Entry::Occupied(mut occupied) => {
                        *occupied.get_mut() = entry;
                        Ok(&occupied.into_mut().value)
                    }
                    btree_map::Entry::Vacant(vacant) => Ok(&vacant.insert(entry).value),
                }
            }
            Err(error) => {
                let error = error.to_string();
                tracing::warn!(%error, "the pipeline could not be built");
                match self.entries.get_mut(&key) {
                    Some(entry) => {
                        entry.failed = Some((inputs, error.clone()));
                        Err(BuildFailure {
                            error,
                            previous: Some(&entry.value),
                        })
                    }
                    None => Err(BuildFailure {
                        error,
                        previous: None,
                    }),
                }
            }
        }
    }

    /// The pipeline in a slot, if there is one.
    #[must_use]
    pub fn get(&self, key: &K) -> Option<&V> {
        self.entries.get(key).map(|entry| &entry.value)
    }

    /// How many pipelines are cached.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the cache is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pipeline that is just a number, so the tests need no GPU.
    type Cache = PipelineCache<&'static str, u32>;

    #[test]
    fn a_pipeline_is_built_once() {
        let mut cache = Cache::new();
        let mut builds = 0;

        for _ in 0..3 {
            let pipeline = cache
                .get_or_build("world", Inputs::empty(), || {
                    builds += 1;
                    Ok::<u32, &str>(7)
                })
                .expect("the pipeline builds");
            assert_eq!(*pipeline, 7);
        }

        assert_eq!(builds, 1, "the pipeline is only built once");
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn changed_inputs_build_a_new_pipeline() {
        let mut cache = Cache::new();
        let mut builds = 0;

        cache
            .get_or_build("world", Inputs::empty().with_u32(1), || {
                builds += 1;
                Ok::<u32, &str>(1)
            })
            .expect("the pipeline builds");
        let pipeline = cache
            .get_or_build("world", Inputs::empty().with_u32(2), || {
                builds += 1;
                Ok::<u32, &str>(2)
            })
            .expect("the pipeline builds");

        assert_eq!(*pipeline, 2);
        assert_eq!(builds, 2);
    }

    #[test]
    fn a_failed_build_keeps_the_previous_pipeline() {
        let mut cache = Cache::new();
        cache
            .get_or_build("world", Inputs::empty().with_u32(1), || Ok::<u32, &str>(1))
            .expect("the pipeline builds");

        let failure = cache
            .get_or_build("world", Inputs::empty().with_u32(2), || {
                Err::<u32, &str>("broken")
            })
            .expect_err("the build fails");

        assert_eq!(failure.error, "broken");
        assert_eq!(failure.previous, Some(&1), "the old pipeline is kept");
        assert!(
            failure
                .to_string()
                .contains("previous pipeline stays in use")
        );
        assert_eq!(cache.get(&"world"), Some(&1));
    }

    #[test]
    fn a_known_bad_input_is_not_retried() {
        let mut cache = Cache::new();
        cache
            .get_or_build("world", Inputs::empty().with_u32(1), || Ok::<u32, &str>(1))
            .expect("the pipeline builds");

        let mut builds = 0;
        for _ in 0..3 {
            let failure = cache
                .get_or_build("world", Inputs::empty().with_u32(2), || {
                    builds += 1;
                    Err("broken")
                })
                .expect_err("the build fails");
            assert_eq!(failure.previous, Some(&1));
        }

        assert_eq!(builds, 1, "the bad inputs are only built once");
    }

    #[test]
    fn a_first_failure_has_nothing_to_fall_back_on() {
        let mut cache = Cache::new();
        let failure = cache
            .get_or_build("world", Inputs::empty(), || Err::<u32, &str>("broken"))
            .expect_err("the build fails");
        assert!(failure.previous.is_none());
        assert!(cache.is_empty());
    }

    #[test]
    fn different_slots_are_different_pipelines() {
        let mut cache = Cache::new();
        cache
            .get_or_build("world", Inputs::empty(), || Ok::<u32, &str>(1))
            .expect("builds");
        cache
            .get_or_build("ui", Inputs::empty(), || Ok::<u32, &str>(2))
            .expect("builds");
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get(&"world"), Some(&1));
        assert_eq!(cache.get(&"ui"), Some(&2));
    }

    #[test]
    fn the_inputs_hash_sees_the_bytes() {
        assert_ne!(
            Inputs::empty().with_bytes(b"one"),
            Inputs::empty().with_bytes(b"two")
        );
        assert_eq!(
            Inputs::empty().with_bytes(b"one"),
            Inputs::empty().with_bytes(b"one")
        );
        assert_ne!(Inputs::empty().with_u32(1), Inputs::empty().with_u32(2));
    }
}

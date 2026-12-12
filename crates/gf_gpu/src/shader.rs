//! Shaders: their validation, and the library that keeps the last working
//! version of each one.
//!
//! A shader is validated before the GPU ever sees it, so a mistake in the
//! source is a message with a file and a line rather than a wrong picture or
//! a broken frame (docs/architecture.md 8.9).
//!
//! The validation is `naga`'s own: the same validator the GPU library uses
//! internally, with the same capabilities, so the two never disagree about
//! what a shader may contain. The module that comes out is handed to the GPU
//! as Naga IR, which is what the `naga-ir` feature of the GPU library is
//! for.
//!
//! The library keeps the **last working** version of a shader: a shader that
//! stops validating is reported, and the one that worked before stays in
//! place. A broken shader must never take the renderer down.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use naga::valid::{ValidationFlags, Validator};

/// What the device can do, as far as shader validation is concerned.
#[derive(Clone, Copy, Debug)]
pub struct ShaderCaps {
    features: wgpu::Features,
    downlevel: wgpu::DownlevelFlags,
}

impl Default for ShaderCaps {
    fn default() -> Self {
        Self {
            features: wgpu::Features::empty(),
            downlevel: wgpu::DownlevelFlags::empty(),
        }
    }
}

impl ShaderCaps {
    /// The capabilities of a device.
    ///
    /// The features are the device's own, not the adapter's: the device is
    /// what the shader will run on.
    #[must_use]
    pub const fn new(features: wgpu::Features, downlevel: wgpu::DownlevelFlags) -> Self {
        Self {
            features,
            downlevel,
        }
    }

    /// The validator these capabilities describe.
    fn validator(&self) -> Validator {
        // The same mapping the GPU library uses, so that a shader this
        // accepts is a shader the device accepts.
        let capabilities =
            wgpu_naga_bridge::features_to_naga_capabilities(self.features, self.downlevel);
        Validator::new(ValidationFlags::all(), capabilities)
    }
}

/// A shader that passed validation.
#[derive(Clone, Debug)]
pub struct ValidatedShader {
    name: String,
    module: naga::Module,
}

impl ValidatedShader {
    /// The name the shader was loaded under.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The validated module.
    #[must_use]
    pub const fn module(&self) -> &naga::Module {
        &self.module
    }

    /// The shader as the GPU library wants it.
    ///
    /// The module is cloned because the GPU library takes it by value.
    #[must_use]
    pub fn source(&self) -> wgpu::ShaderSource<'static> {
        wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(self.module.clone()))
    }
}

/// A shader that did not validate.
#[derive(Clone, Debug)]
pub struct ShaderError {
    name: String,
    location: Option<naga::SourceLocation>,
    message: String,
}

impl ShaderError {
    /// The name of the shader that failed.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Where the problem is, when the shader knows.
    #[must_use]
    pub const fn location(&self) -> Option<naga::SourceLocation> {
        self.location
    }

    /// The message, with the offending source quoted.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ShaderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "shader `{}`", self.name)?;
        if let Some(location) = self.location {
            write!(
                formatter,
                " at line {}, column {}",
                location.line_number, location.line_position
            )?;
        }
        write!(formatter, ": {}", self.message)
    }
}

impl std::error::Error for ShaderError {}

/// Expands `#include "path"` directives recursively with cycle detection
/// (docs/architecture.md 8.9).
///
/// # Errors
///
/// Returns [`ShaderError`] when an included file cannot be resolved or when an
/// include cycle is detected.
pub fn preprocess_includes<F>(name: &str, source: &str, resolver: &F) -> Result<String, ShaderError>
where
    F: Fn(&str) -> Option<String> + ?Sized,
{
    let mut stack = vec![name.to_owned()];
    preprocess_recursive(name, source, resolver, &mut stack)
}

fn preprocess_recursive<F>(
    name: &str,
    source: &str,
    resolver: &F,
    stack: &mut Vec<String>,
) -> Result<String, ShaderError>
where
    F: Fn(&str) -> Option<String> + ?Sized,
{
    let mut out = String::with_capacity(source.len());
    for (idx, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("#include") {
            let rest = rest.trim();
            if let Some(path) = rest.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                if stack.iter().any(|p| p == path) {
                    return Err(ShaderError {
                        name: name.to_owned(),
                        location: None,
                        message: format!(
                            "include cycle at line {}: `{path}` already included",
                            idx + 1
                        ),
                    });
                }
                let included = resolver(path).ok_or_else(|| ShaderError {
                    name: name.to_owned(),
                    location: None,
                    message: format!("missing include at line {}: `{path}`", idx + 1),
                })?;
                stack.push(path.to_owned());
                let expanded = preprocess_recursive(path, &included, resolver, stack)?;
                stack.pop();
                out.push_str("// begin include: ");
                out.push_str(path);
                out.push('\n');
                out.push_str(&expanded);
                if !expanded.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("// end include: ");
                out.push_str(path);
                out.push('\n');
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    Ok(out)
}

/// Validates a WGSL source.
///
/// # Errors
///
/// Returns an error when the source does not parse or does not validate. The
/// error says where the problem is.
pub fn validate(
    name: &str,
    source: &str,
    caps: ShaderCaps,
) -> Result<ValidatedShader, ShaderError> {
    let module = naga::front::wgsl::parse_str(source).map_err(|error| ShaderError {
        name: name.to_string(),
        location: error.location(source),
        message: error.emit_to_string(source),
    })?;

    let mut validator = caps.validator();
    validator.validate(&module).map_err(|error| ShaderError {
        name: name.to_string(),
        location: error.location(source),
        message: error.emit_to_string(source),
    })?;

    Ok(ValidatedShader {
        name: name.to_string(),
        module,
    })
}

/// The shaders the engine has loaded.
///
/// The shaders are held by name, and the last working version of each one
/// is kept: a shader that stops validating is reported and the version that
/// worked before stays in place.
#[derive(Clone, Debug, Default)]
pub struct ShaderLibrary {
    shaders: BTreeMap<String, Arc<ValidatedShader>>,
}

impl ShaderLibrary {
    /// An empty library.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a shader, or replaces the one under that name.
    ///
    /// # Errors
    ///
    /// Returns an error when the source does not validate. The shader that
    /// was there before stays in place.
    pub fn update(
        &mut self,
        name: &str,
        source: &str,
        caps: ShaderCaps,
    ) -> Result<(), ShaderError> {
        let shader = validate(name, source, caps)?;
        self.shaders.insert(name.to_string(), Arc::new(shader));
        Ok(())
    }

    /// Expands `#include "path"` directives via `resolver`, validates, and
    /// stores the shader under `name` (keeping the previous working version on
    /// failure).
    ///
    /// # Errors
    ///
    /// Returns an error if an include is missing/cyclic or if validation fails.
    pub fn update_with_includes<F>(
        &mut self,
        name: &str,
        source: &str,
        caps: ShaderCaps,
        resolver: &F,
    ) -> Result<(), ShaderError>
    where
        F: Fn(&str) -> Option<String> + ?Sized,
    {
        let expanded = preprocess_includes(name, source, resolver)?;
        self.update(name, &expanded, caps)
    }

    /// The shader under that name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Arc<ValidatedShader>> {
        self.shaders.get(name)
    }

    /// How many shaders are loaded.
    #[must_use]
    pub fn len(&self) -> usize {
        self.shaders.len()
    }

    /// Whether there are no shaders at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shaders.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Capabilities of a device that can do everything, so that the tests
    /// are about the shader and not about the hardware.
    fn caps() -> ShaderCaps {
        ShaderCaps::new(wgpu::Features::all(), wgpu::DownlevelFlags::all())
    }

    const GOOD: &str = r"
        @vertex
        fn vs_main() -> @builtin(position) vec4<f32> {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }

        @fragment
        fn fs_main() -> @location(0) vec4<f32> {
            return vec4<f32>(1.0, 0.0, 0.0, 1.0);
        }
    ";

    #[test]
    fn a_good_shader_validates() {
        let shader = validate("good", GOOD, caps()).expect("the shader is valid");
        assert_eq!(shader.name(), "good");
        assert_eq!(shader.module().entry_points.len(), 2);
    }

    #[test]
    fn a_broken_shader_says_where_it_is_broken() {
        let broken = "@vertex\nfn vs_main() -> @builtin(position) vec4<f32> {\n    return vec4<f32>(0.0, 0.0\n}\n";
        let error = validate("broken", broken, caps()).expect_err("the shader is broken");
        assert_eq!(error.name(), "broken");
        let location = error.location().expect("the place is known");
        assert!(
            location.line_number >= 3,
            "the error points at the broken line, got line {}",
            location.line_number
        );
        assert!(
            error.to_string().contains("line"),
            "the message names the line: {error}"
        );
    }

    #[test]
    fn a_type_error_is_a_validation_error() {
        // Parses, but does not type check: the fragment returns a vector
        // where a scalar is expected.
        let broken = r"
            @fragment
            fn fs_main() -> @location(0) vec4<f32> {
                return 1.0;
            }
        ";
        let error = validate("typed", broken, caps()).expect_err("the shader is invalid");
        assert!(error.message().contains("vec4<f32>"), "{}", error.message());
    }

    #[test]
    fn a_broken_shader_leaves_the_working_one_in_place() {
        let mut library = ShaderLibrary::new();
        library
            .update("world", GOOD, caps())
            .expect("the shader is valid");
        let before = Arc::clone(library.get("world").expect("the shader is there"));

        let error = library
            .update("world", "not wgsl at all", caps())
            .expect_err("the shader is broken");
        assert_eq!(error.name(), "world");

        let after = library.get("world").expect("the shader is still there");
        assert!(
            std::sync::Arc::ptr_eq(&before, after),
            "the working shader is kept"
        );
        assert_eq!(library.len(), 1);
    }

    #[test]
    fn the_library_reports_what_it_holds() {
        let mut library = ShaderLibrary::new();
        assert!(library.is_empty());
        library.update("a", GOOD, caps()).expect("valid");
        library.update("b", GOOD, caps()).expect("valid");
        assert_eq!(library.len(), 2);
        assert!(library.get("a").is_some());
        assert!(library.get("missing").is_none());
    }

    #[test]
    fn includes_expand_recursively_and_validate() {
        let mut library = ShaderLibrary::new();
        let main = r#"
#include "vertex.wgsl"
#include "fragment.wgsl"
"#;
        let resolver = |path: &str| -> Option<String> {
            match path {
                "vertex.wgsl" => Some(
                    "@vertex\nfn vs_main() -> @builtin(position) vec4<f32> { return vec4<f32>(0.0, 0.0, 0.0, 1.0); }\n"
                        .to_owned(),
                ),
                "fragment.wgsl" => Some("#include \"color.wgsl\"\n@fragment\nfn fs_main() -> @location(0) vec4<f32> { return base_color(); }\n".to_owned()),
                "color.wgsl" => Some("fn base_color() -> vec4<f32> { return vec4<f32>(1.0, 0.0, 0.0, 1.0); }\n".to_owned()),
                _ => None,
            }
        };
        library
            .update_with_includes("main", main, caps(), &resolver)
            .expect("included shader validates");
        assert!(library.get("main").is_some());
    }

    #[test]
    fn missing_include_reports_error() {
        let resolver = |_: &str| -> Option<String> { None };
        let err = preprocess_includes("main", "#include \"nope.wgsl\"\n", &resolver)
            .expect_err("missing include must fail");
        assert!(err.message().contains("nope.wgsl"));
    }

    #[test]
    fn include_cycle_reports_error() {
        let resolver = |path: &str| -> Option<String> {
            match path {
                "a.wgsl" => Some("#include \"b.wgsl\"\n".to_owned()),
                "b.wgsl" => Some("#include \"a.wgsl\"\n".to_owned()),
                _ => None,
            }
        };
        let err = preprocess_includes("main", "#include \"a.wgsl\"\n", &resolver)
            .expect_err("cycle must fail");
        assert!(err.message().contains("cycle"));
    }
}

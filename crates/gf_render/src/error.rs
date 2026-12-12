//! What went wrong in the renderer.

/// What went wrong in the renderer.
///
/// The renderer fails soft wherever it can: a shader that does not
/// validate is reported and the shader that worked before stays in
/// place, and a character that no font has is drawn with the fallback
/// glyph (docs/architecture.md 8.9).
#[derive(Clone, Debug, thiserror::Error)]
pub enum RenderError {
    /// A shader did not validate.
    #[error("the shader `{name}` does not validate: {message}")]
    Shader {
        /// The name of the shader.
        name: String,
        /// What the validator said.
        message: String,
    },
    /// A shader is not loaded.
    #[error("the shader `{name}` is not loaded")]
    MissingShader {
        /// The name of the shader.
        name: String,
    },
    /// A pipeline could not be built.
    #[error("the pipeline could not be built: {message}")]
    Pipeline {
        /// What went wrong.
        message: String,
    },
    /// The atlas and the layer do not agree.
    #[error("{message}")]
    Atlas {
        /// What is wrong.
        message: String,
    },
}

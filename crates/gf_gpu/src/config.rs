//! GPU configuration.

use wgpu::{Backends, Features, Limits, PowerPreference};

/// Which backend to prefer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GpuBackend {
    /// Let the platform decide.
    #[default]
    Auto,
    /// Metal, the native macOS backend.
    Metal,
    /// DX12, the native Windows backend.
    Dx12,
    /// Vulkan.
    Vulkan,
}

impl GpuBackend {
    /// The backends to enable for this preference.
    #[must_use]
    pub fn backends(self) -> Backends {
        match self {
            Self::Auto => platform_backends(),
            Self::Metal => Backends::METAL,
            Self::Dx12 => Backends::DX12,
            Self::Vulkan => Backends::VULKAN,
        }
    }

    /// Parses a backend name, case-insensitively.
    ///
    /// # Errors
    ///
    /// Returns `None` for an unknown name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "metal" => Some(Self::Metal),
            "dx12" => Some(Self::Dx12),
            "vulkan" => Some(Self::Vulkan),
            _ => None,
        }
    }
}

/// The backends this platform prefers.
fn platform_backends() -> Backends {
    if cfg!(target_os = "macos") {
        Backends::METAL
    } else if cfg!(target_os = "windows") {
        Backends::DX12 | Backends::VULKAN
    } else {
        Backends::VULKAN
    }
}

/// How the GPU context is created.
#[derive(Clone, Debug)]
pub struct GpuConfig {
    /// Preferred backend.
    pub backend: GpuBackend,
    /// Preferred power profile.
    pub power_preference: PowerPreference,
    /// Substring an adapter name must contain to be chosen.
    ///
    /// The adapter name is logged at startup, so this is how a specific
    /// adapter is picked on a machine with several.
    pub adapter_filter: Option<String>,
    /// Features the device must support.
    pub required_features: Features,
    /// Limits the device must support.
    pub required_limits: Limits,
    /// Whether to turn on validation and debug output.
    ///
    /// Validation is what turns a shader bug into an error message instead of
    /// a wrong picture, so it is on in development builds.
    pub debug: bool,
}

impl Default for GpuConfig {
    fn default() -> Self {
        Self {
            backend: GpuBackend::Auto,
            power_preference: PowerPreference::default(),
            adapter_filter: None,
            required_features: Features::empty(),
            required_limits: Limits::default(),
            debug: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backends_are_parsed_case_insensitively() {
        assert_eq!(GpuBackend::parse("METAL"), Some(GpuBackend::Metal));
        assert_eq!(GpuBackend::parse("dx12"), Some(GpuBackend::Dx12));
        assert_eq!(GpuBackend::parse("opengl"), None);
    }

    #[test]
    fn the_platform_prefers_its_native_backend() {
        let backends = platform_backends();
        if cfg!(target_os = "macos") {
            assert!(backends.contains(Backends::METAL));
        } else if cfg!(target_os = "windows") {
            assert!(backends.contains(Backends::DX12));
        } else {
            assert!(backends.contains(Backends::VULKAN));
        }
    }

    #[test]
    fn a_named_backend_enables_only_itself() {
        assert_eq!(GpuBackend::Vulkan.backends(), Backends::VULKAN);
        assert_eq!(GpuBackend::Metal.backends(), Backends::METAL);
    }
}

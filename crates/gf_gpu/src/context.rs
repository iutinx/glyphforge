//! The GPU context: instance, adapter, device and queue.
//!
//! No surface is needed to create a context, so the same code serves the
//! windowed game and the headless tests that render offscreen
//! (docs/architecture.md 8.11).

use wgpu::{Adapter, AdapterInfo, Device, DeviceDescriptor, Instance, InstanceDescriptor, Queue};

use crate::config::GpuConfig;
use crate::error::{GpuError, Result};

/// The GPU context.
///
/// Holds the instance, the chosen adapter, the device and the queue. The
/// device is the only thing that may be used from another thread, and it is
/// still not thread safe: the engine renders on one thread (architecture.md
/// 5.4).
pub struct GpuContext {
    instance: Instance,
    adapter: Adapter,
    device: Device,
    queue: Queue,
    info: AdapterInfo,
    /// What the adapter can do, below the level of features.
    downlevel: wgpu::DownlevelFlags,
}

impl GpuContext {
    /// Creates a context.
    ///
    /// The adapter is chosen by the configured preferences, and its name,
    /// backend, driver and limits are logged: that line is the first thing
    /// anyone needs when a driver behaves oddly (architecture.md 8.9).
    ///
    /// # Errors
    ///
    /// Returns an error when no adapter matches, or when the device cannot
    /// be created.
    pub fn new(config: &GpuConfig) -> Result<Self> {
        let instance = Instance::new(InstanceDescriptor {
            backends: config.backend.backends(),
            flags: if config.debug {
                wgpu::InstanceFlags::VALIDATION | wgpu::InstanceFlags::DEBUG
            } else {
                wgpu::InstanceFlags::empty()
            },
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options: wgpu::BackendOptions::default(),
            display: None,
        });

        let adapter = match &config.adapter_filter {
            Some(filter) => {
                let wanted = filter.to_ascii_lowercase();
                let adapters =
                    pollster::block_on(instance.enumerate_adapters(config.backend.backends()));
                adapters
                    .into_iter()
                    .find(|adapter| {
                        adapter
                            .get_info()
                            .name
                            .to_ascii_lowercase()
                            .contains(&wanted)
                    })
                    .ok_or(GpuError::NoMatchingAdapter)?
            }
            None => pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: config.power_preference,
                force_fallback_adapter: false,
                compatible_surface: None,
                apply_limit_buckets: false,
            }))?,
        };

        let info = adapter.get_info();
        tracing::info!(
            name = %info.name,
            backend = ?info.backend,
            driver = %info.driver,
            vendor = %info.vendor,
            device = %info.device,
            "adapter selected"
        );

        let downlevel = adapter.get_downlevel_capabilities().flags;

        // Timestamp queries are asked for when the adapter has them, and
        // not otherwise: the frame profiler falls back to the CPU clock
        // where they are missing (docs/architecture.md 8.9).
        let mut required_features = config.required_features;
        if adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            required_features |= wgpu::Features::TIMESTAMP_QUERY;
        } else {
            tracing::info!("the adapter has no timestamp queries");
        }

        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            label: Some("glyphforge device"),
            required_features,
            required_limits: config.required_limits.clone(),
            ..Default::default()
        }))?;

        tracing::info!(
            max_texture_dimension_2d = device.limits().max_texture_dimension_2d,
            max_buffer_size = device.limits().max_buffer_size,
            "device limits"
        );

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            info,
            downlevel,
        })
    }

    /// The instance, for creating surfaces.
    #[must_use]
    pub const fn instance(&self) -> &Instance {
        &self.instance
    }

    /// The adapter.
    #[must_use]
    pub const fn adapter(&self) -> &Adapter {
        &self.adapter
    }

    /// The device.
    #[must_use]
    pub const fn device(&self) -> &Device {
        &self.device
    }

    /// The queue.
    #[must_use]
    pub const fn queue(&self) -> &Queue {
        &self.queue
    }

    /// What was chosen.
    #[must_use]
    pub const fn info(&self) -> &AdapterInfo {
        &self.info
    }

    /// Whether the device supports a feature.
    #[must_use]
    pub fn supports(&self, feature: wgpu::Features) -> bool {
        self.device.features().contains(feature)
    }

    /// The features the device has.
    #[must_use]
    pub fn features(&self) -> wgpu::Features {
        self.device.features()
    }

    /// What the adapter can do, below the level of features.
    ///
    /// Shader validation needs this: what a shader may contain depends on
    /// more than the feature flags.
    #[must_use]
    pub const fn downlevel_flags(&self) -> wgpu::DownlevelFlags {
        self.downlevel
    }

    /// The capabilities of this device, for shader validation.
    #[must_use]
    pub fn shader_caps(&self) -> crate::shader::ShaderCaps {
        crate::shader::ShaderCaps::new(self.device.features(), self.downlevel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A context is created without a surface, so the same path serves the
    /// windowed game and headless runs.
    ///
    /// Machines without any GPU are common in CI, so a missing adapter is not
    /// a failure here; anything else is.
    #[test]
    fn a_context_can_be_created_without_a_surface() {
        let config = GpuConfig::default();
        match GpuContext::new(&config) {
            Ok(context) => {
                // The device must be usable straight away: submit an empty
                // command buffer, which is the cheapest end-to-end check
                // that the device and queue work.
                let encoder =
                    context
                        .device()
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("smoke test"),
                        });
                let commands = encoder.finish();
                context.queue().submit([commands]);
                tracing::info!(adapter = %context.info().name, "headless context ready");
            }
            Err(GpuError::RequestAdapter(_)) => {
                tracing::warn!("no adapter available on this machine; skipping");
            }
            Err(error) => panic!("could not create a GPU context: {error}"),
        }
    }
}

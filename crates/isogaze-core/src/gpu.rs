#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuInfo {
    pub name: String,
    pub unified_memory: bool,
    pub recommended_max_working_set: u64,
    pub current_allocated: u64,
}

#[cfg(target_os = "macos")]
mod imp {
    use super::GpuInfo;
    use objc2::{rc::Retained, runtime::ProtocolObject};
    use objc2_metal::{MTLBuffer, MTLCreateSystemDefaultDevice, MTLDevice, MTLResourceOptions};

    fn device() -> Option<Retained<ProtocolObject<dyn MTLDevice>>> {
        MTLCreateSystemDefaultDevice()
    }

    pub fn gpu_info() -> Option<GpuInfo> {
        let device = device()?;
        Some(GpuInfo {
            name: device.name().to_string(),
            unified_memory: device.hasUnifiedMemory(),
            recommended_max_working_set: device.recommendedMaxWorkingSetSize(),
            current_allocated: device.currentAllocatedSize() as u64,
        })
    }

    pub struct DeviceTile {
        buffer: Retained<ProtocolObject<dyn MTLBuffer>>,
        len: usize,
    }

    impl DeviceTile {
        pub fn new(values: usize) -> Option<Self> {
            let bytes = values.checked_mul(8)?;
            let buffer = device()?
                .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)?;
            Some(Self {
                buffer,
                len: values,
            })
        }

        pub fn as_mut_slice(&mut self) -> &mut [f64] {
            unsafe {
                std::slice::from_raw_parts_mut(
                    self.buffer.contents().as_ptr().cast::<f64>(),
                    self.len,
                )
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::GpuInfo;

    pub fn gpu_info() -> Option<GpuInfo> {
        None
    }

    pub struct DeviceTile;

    impl DeviceTile {
        pub fn new(_values: usize) -> Option<Self> {
            None
        }

        pub fn as_mut_slice(&mut self) -> &mut [f64] {
            &mut []
        }
    }
}

pub use imp::DeviceTile;

pub fn gpu_info() -> Option<GpuInfo> {
    imp::gpu_info()
}

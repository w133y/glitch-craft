//! Реалізація `gc_algos::Accel` на GPU.
use crate::Gpu;
use std::sync::Arc;

pub struct GpuAccel {
    pub gpu: Arc<Gpu>,
}

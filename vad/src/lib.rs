//! Silero VAD (16 kHz) on bunsen and burn-flex, without `std`.
//!
//! The model is bunsen's own source, included by path (`build.rs` finds it): bunsen's `kits`
//! feature turns on `std`, but the model itself needs none. Its weights stay in static memory (flash).
#![no_std]

#[macro_use]
extern crate alloc;

// What the included source names through `crate::`.
use bunsen::{blocks, burner, errors};
#[cfg(debug_assertions)]
use bunsen::contracts;

// `mod silero_blocks`: the blocks' source in the bunsen cargo resolved, found by `build.rs`.
include!(concat!(env!("OUT_DIR"), "/silero_blocks.rs"));

/// The module path the included source expects.
mod kits {
    pub mod speech {
        pub mod vad {
            pub mod silero_vad {
                pub(crate) use crate::silero_blocks as blocks;
                pub use crate::silero_blocks::*;
            }
        }
    }
}

use burn::{
    module::{Module, Param},
    tensor::{AllocationProperty, Bytes, DType, Device, Tensor, TensorData},
};
use bunsen::{blocks::maps::MapStep1d, burner::module::ModuleInit};
use kits::speech::vad::silero_vad::{
    SileroVad, SileroVadContext, SileroVadContextConfig, SileroVadSignalConfig,
};

/// Samples in one chunk: 32 ms at 16 kHz.
pub const CHUNK: usize = 512;

#[repr(C, align(16))]
struct Aligned<T: ?Sized>(T);

static WEIGHTS: &Aligned<[u8]> =
    &Aligned(*include_bytes!(concat!(env!("OUT_DIR"), "/weights.bin")));

include!(concat!(env!("OUT_DIR"), "/ranges.rs"));

/// The `index`th weight, read in place.
fn weight<const D: usize>(index: usize, shape: [usize; D], device: &Device) -> Param<Tensor<D>> {
    let (start, end) = RANGES[index];
    let bytes = Bytes::from_shared(
        bytes::Bytes::from_static(&WEIGHTS.0[start..end]),
        AllocationProperty::Other,
    );
    let data = TensorData::from_bytes(bytes, shape, DType::F32);
    Param::from_tensor(Tensor::from_data(data, device)).set_require_grad(false)
}

/// One audio stream through the model.
pub struct Vad {
    model: SileroVad,
    context: Option<SileroVadContext>,
    device: Device,
}

impl Default for Vad {
    fn default() -> Self {
        Self::new()
    }
}

impl Vad {
    /// Builds the model over its weights and opens a stream.
    ///
    /// Register the tensor allocator (`burn_flex::set_allocator`) first.
    ///
    /// # Panics
    ///
    /// When an allocator runs out of memory.
    #[must_use]
    pub fn new() -> Self {
        let device = Device::flex();
        let mut model = SileroVadSignalConfig::standard_16khz().init(&device);
        model.stft.weight = weight(0, [258, 1, 256], &device);
        let shapes = [[128, 129, 3], [64, 128, 3], [64, 64, 3], [128, 64, 3]];
        for (i, (step, shape)) in model.encoder.steps.iter_mut().zip(shapes).enumerate() {
            let MapStep1d::Conv(block) = step;
            block.conv.weight = weight(1 + 2 * i, shape, &device);
            block.conv.bias = Some(weight(2 + 2 * i, [shape[0]], &device));
        }
        model.lstm.features.weight = weight(9, [128, 512], &device);
        model.lstm.features.bias = Some(weight(10, [512], &device));
        model.lstm.hidden.weight = weight(11, [128, 512], &device);
        model.lstm.hidden.bias = Some(weight(12, [512], &device));
        model.decoder.weight = weight(13, [1, 128, 1], &device);
        model.decoder.bias = Some(weight(14, [1], &device));
        let model = model.no_grad();
        let context = SileroVadContextConfig::new(16000).init(&model, &device);
        Self {
            model,
            context: Some(context),
            device,
        }
    }

    /// The probability that `chunk` holds speech.
    ///
    /// # Panics
    ///
    /// When an allocator runs out of memory.
    pub fn push(&mut self, chunk: &[f32; CHUNK]) -> f32 {
        let input = Tensor::<1>::from_floats(chunk.as_slice(), &self.device).unsqueeze::<2>();
        let context = self.context.take().expect("the last push completed");
        let (probability, context) = self.model.context_forward(input, context);
        self.context = Some(context);
        probability.into_scalar::<f32>()
    }
}

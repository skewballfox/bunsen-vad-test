//! Silero VAD on a Cortex-M7, over a clip in flash. Reports over RTT.
//!
//! No `std` and no system heap. Weights are read in place from flash; tensors live in a static
//! arena, with microgemm's scratch, and burn's metadata in another.
#![no_std]
#![no_main]

use core::{mem::MaybeUninit, panic::PanicInfo};

use burn_flex::FromGlobalAlloc;
use cortex_m::peripheral::{DWT, Peripherals};
use embedded_alloc::LlffHeap as Heap;
use rtt_target::{rprintln, rtt_init_print};
use vad::{CHUNK, Vad};

/// Measured on the host: a 24.4 KB peak, 10 KB of it microgemm's scratch.
const TENSORS_SIZE: usize = 40 * 1024;
/// Measured on the host: 18 KB of metadata.
const HEAP_SIZE: usize = 32 * 1024;

static mut TENSORS_MEM: [MaybeUninit<u8>; TENSORS_SIZE] = [MaybeUninit::uninit(); TENSORS_SIZE];
static mut HEAP_MEM: [MaybeUninit<u8>; HEAP_SIZE] = [MaybeUninit::uninit(); HEAP_SIZE];

#[global_allocator]
static HEAP: Heap = Heap::empty();
static TENSORS: FromGlobalAlloc<Heap> = FromGlobalAlloc(Heap::empty());

static CLIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/clip.raw"));

#[cortex_m_rt::entry]
fn main() -> ! {
    rtt_init_print!();
    // SAFETY: run once, before any allocation; the two regions are used for nothing else.
    unsafe {
        HEAP.init(&raw mut HEAP_MEM as usize, HEAP_SIZE);
        TENSORS.0.init(&raw mut TENSORS_MEM as usize, TENSORS_SIZE);
    }
    burn_flex::set_allocator(&TENSORS);

    let mut core = Peripherals::take().expect("taken once");
    core.SCB.enable_icache();
    core.SCB.enable_dcache(&mut core.CPUID);
    core.DCB.enable_trace();
    DWT::unlock();
    core.DWT.enable_cycle_counter();

    let mut vad = Vad::new();
    rprintln!(
        "ready: heap {} B, tensors {} B",
        HEAP.used(),
        TENSORS.0.used()
    );

    let mut chunk = [0.0; CHUNK];
    for (i, raw) in CLIP.as_chunks::<{ 2 * CHUNK }>().0.iter().enumerate() {
        for (sample, bytes) in chunk.iter_mut().zip(raw.as_chunks::<2>().0) {
            *sample = f32::from(i16::from_le_bytes(*bytes)) / 32768.0;
        }
        let start = DWT::cycle_count();
        let probability = vad.push(&chunk);
        let cycles = DWT::cycle_count().wrapping_sub(start);
        rprintln!("{} {} ({} cycles)", i, probability, cycles);
    }
    rprintln!(
        "done: heap {} B, tensors {} B",
        HEAP.used(),
        TENSORS.0.used()
    );
    loop {
        cortex_m::asm::wfi();
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    rprintln!("{}", info);
    loop {
        cortex_m::asm::bkpt();
    }
}

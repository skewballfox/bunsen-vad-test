//! Silero VAD on live audio from the CCA02M2's mic M1, shared by `mic-vad` and `mic-record`
//! (`#[path]`-included, once per binary: it defines the allocator, handlers and panic handler).
//!
//! DFSDM1 filter 0 raises an interrupt per 16 kHz sample, and the handler puts it in a ring
//! buffer. The main loop runs the model on the newest 512 samples whenever it is free.
//!
//! Not real time: at the reset clock (64 MHz) a chunk takes about 24 M cycles, so 371 ms of work
//! per 32 ms of audio. The samples in between are dropped, and each report says how many. Silero
//! carries state from chunk to chunk, so the gaps make its output rougher than on continuous audio,
//! but speech against silence should still show plainly.
//!
//! Samples are rounded to 16 bits before the model, as the stored clip in `main.rs` is, so that a
//! recording (`record`) holds exactly the model's input: each chunk goes out over RTT as a `rec`
//! line, `rec <chunk> <probability> <512 little-endian i16, hex>`, for `mic_compare.py`.

use core::{
    mem::MaybeUninit,
    panic::PanicInfo,
    sync::atomic::{AtomicI32, AtomicU32, AtomicUsize, Ordering},
};

use burn_flex::FromGlobalAlloc;
use cortex_m::peripheral::{DWT, NVIC, Peripherals};
use embedded_alloc::LlffHeap as Heap;
use rtt_target::{ChannelMode::BlockIfFull, rprintln, rtt_init_print};
use stm32h7::stm32h753::Interrupt;
use vad::{CHUNK, Vad};

use crate::dfsdm;

/// As in `main.rs`.
const TENSORS_SIZE: usize = 40 * 1024;
const HEAP_SIZE: usize = 32 * 1024;

static mut TENSORS_MEM: [MaybeUninit<u8>; TENSORS_SIZE] = [MaybeUninit::uninit(); TENSORS_SIZE];
static mut HEAP_MEM: [MaybeUninit<u8>; HEAP_SIZE] = [MaybeUninit::uninit(); HEAP_SIZE];

#[global_allocator]
static HEAP: Heap = Heap::empty();
static TENSORS: FromGlobalAlloc<Heap> = FromGlobalAlloc(Heap::empty());

/// 64 ms of audio: two chunks. A power of two, so indexes can wrap with the counter.
/// Kept small: everything shares the 128 KB DTCM with the stack.
const RING_LEN: usize = 1024;
static RING: [AtomicI32; RING_LEN] = [const { AtomicI32::new(0) }; RING_LEN];
/// Samples written since start; wraps.
static WRITTEN: AtomicUsize = AtomicUsize::new(0);
static OVERRUNS: AtomicU32 = AtomicU32::new(0);

/// The mic needs about 10 ms of clock to wake up; skip the first 100 ms.
const SETTLE: usize = 1600;

/// RTT buffer. Blocks rather than drops when full, so a recording is never missing a chunk; the
/// host has to be reading (probe-rs run is).
const RTT_SIZE: usize = 8 * 1024;

/// Every interrupt lands here: without the register crate's `rt` feature, cortex-m-rt points
/// all of them at `DefaultHandler`.
#[cortex_m_rt::exception]
unsafe fn DefaultHandler(irqn: i16) {
    if irqn != Interrupt::DFSDM1_FLT0 as i16 {
        panic!("unexpected interrupt {}", irqn);
    }
    let p = dfsdm::poll(dfsdm::MIC);
    if p.overrun {
        OVERRUNS.fetch_add(1, Ordering::Relaxed);
    }
    if let Some(sample) = p.sample {
        let n = WRITTEN.load(Ordering::Relaxed);
        RING[n % RING_LEN].store(sample, Ordering::Relaxed);
        WRITTEN.store(n.wrapping_add(1), Ordering::Release);
    }
}

/// One-pole high-pass filter at about 13 Hz: removes the mic's DC offset.
struct DcBlocker {
    x1: f32,
    y1: f32,
}

impl DcBlocker {
    fn run(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + 0.995 * self.y1;
        (self.x1, self.y1) = (x, y);
        y
    }
}

/// Full scale to 16 bits, truncating toward zero, saturating.
fn to_i16(x: f32) -> i16 {
    (x * 32768.0) as i16
}

/// `samples` as little-endian hex, 4 digits each.
fn hex<'a>(samples: &[i16; CHUNK], out: &'a mut [u8; 4 * CHUNK]) -> &'a str {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    for (s, digits) in samples.iter().zip(out.as_chunks_mut::<4>().0) {
        let [lo, hi] = s.to_le_bytes();
        *digits = [
            DIGITS[usize::from(lo >> 4)],
            DIGITS[usize::from(lo & 15)],
            DIGITS[usize::from(hi >> 4)],
            DIGITS[usize::from(hi & 15)],
        ];
    }
    core::str::from_utf8(out).expect("hex digits are ASCII")
}

pub fn run(record: bool) -> ! {
    rtt_init_print!(BlockIfFull, RTT_SIZE);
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
        "mic-{}: {} Hz from M1, model ready (heap {} B, tensors {} B)",
        if record { "record" } else { "vad" },
        dfsdm::SAMPLE_RATE,
        HEAP.used(),
        TENSORS.0.used()
    );

    dfsdm::setup(false, true);
    // SAFETY: the handler only touches the ring buffer's atomics and filter 0's registers.
    unsafe { NVIC::unmask(Interrupt::DFSDM1_FLT0) };
    while WRITTEN.load(Ordering::Acquire) < SETTLE {}
    rprintln!("chunk  probability          | level (ppm rms) | samples dropped | cycles");

    let mut dc = DcBlocker { x1: 0.0, y1: 0.0 };
    let mut quantized = [0i16; CHUNK];
    let mut chunk = [0.0f32; CHUNK];
    let mut text = [0u8; 4 * CHUNK];
    let mut last = WRITTEN.load(Ordering::Acquire);
    for i in 0u32.. {
        while WRITTEN.load(Ordering::Acquire).wrapping_sub(last) < CHUNK {
            cortex_m::asm::wfi();
        }
        let end = WRITTEN.load(Ordering::Acquire);
        let dropped = end.wrapping_sub(last) - CHUNK;
        last = end;

        let mut sum_sq = 0.0f32;
        for (k, (q, sample)) in quantized.iter_mut().zip(&mut chunk).enumerate() {
            let n = end.wrapping_sub(CHUNK).wrapping_add(k);
            let raw = RING[n % RING_LEN].load(Ordering::Relaxed);
            *q = to_i16(dc.run(raw as f32 / dfsdm::FULL_SCALE as f32));
            *sample = f32::from(*q) / 32768.0;
            sum_sq += *sample * *sample;
        }
        // Mean square in ppm² of full scale, then an integer square root.
        let rms_ppm = ((sum_sq / CHUNK as f32) * 1e12) as u64;

        let start = DWT::cycle_count();
        let probability = vad.push(&chunk);
        let cycles = DWT::cycle_count().wrapping_sub(start);

        const BAR: &str = "####################";
        let bar = &BAR[..(probability * 20.0 + 0.5) as usize];
        rprintln!(
            "{:>5}  {:.3} {:<20} | {:>15} | {:>15} | {} (overruns {})",
            i,
            probability,
            bar,
            rms_ppm.isqrt(),
            dropped,
            cycles,
            OVERRUNS.load(Ordering::Relaxed),
        );
        if record {
            // `{}` on an f32 prints the shortest text that reads back to the same value.
            rprintln!("rec {} {} {}", i, probability, hex(&quantized, &mut text));
        }
    }
    unreachable!()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    rprintln!("{}", info);
    loop {
        cortex_m::asm::bkpt();
    }
}

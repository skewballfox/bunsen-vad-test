//! Runs the firmware's model on the host over the test recording, and reports how much of each
//! allocator it used, to size the firmware's two regions. Prints one probability per line to the
//! path given as the first argument. A second argument names another 16 kHz, 16-bit mono WAV
//! (with a 44-byte header) to run instead, such as one `mic_compare.py` rebuilds from the board.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    env,
    fmt::Write as _,
    fs,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

use burn_flex::FromGlobalAlloc;
use vad::{CHUNK, Vad};

struct Counting {
    live: AtomicUsize,
    peak: AtomicUsize,
    largest: AtomicUsize,
    calls: AtomicUsize,
    /// Live allocations over 8 KB, which the firmware's one large slot must not overlap.
    large: AtomicUsize,
    large_peak: AtomicUsize,
}

impl Counting {
    const fn new() -> Self {
        Self {
            live: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            largest: AtomicUsize::new(0),
            calls: AtomicUsize::new(0),
            large: AtomicUsize::new(0),
            large_peak: AtomicUsize::new(0),
        }
    }
    fn reset(&self) {
        self.peak.store(self.live.load(Relaxed), Relaxed);
        self.largest.store(0, Relaxed);
        self.calls.store(0, Relaxed);
        self.large_peak.store(self.large.load(Relaxed), Relaxed);
    }
    fn report(&self, what: &str, base: usize, chunks: usize) {
        println!(
            "{what}: live {} B, peak {} B, largest {} B, {} calls/chunk, over 8 KB at once: {} (held before: {})",
            self.live.load(Relaxed).saturating_sub(base),
            self.peak.load(Relaxed).saturating_sub(base),
            self.largest.load(Relaxed),
            self.calls.load(Relaxed) / chunks,
            self.large_peak.load(Relaxed),
            self.large.load(Relaxed),
        );
    }
}

// SAFETY: forwards to `System`.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = self.live.fetch_add(layout.size(), Relaxed) + layout.size();
        self.peak.fetch_max(live, Relaxed);
        self.largest.fetch_max(layout.size(), Relaxed);
        self.calls.fetch_add(1, Relaxed);
        if layout.size() > 8 * 1024 {
            let large = self.large.fetch_add(1, Relaxed) + 1;
            self.large_peak.fetch_max(large, Relaxed);
        }
        // SAFETY: as the caller's.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        self.live.fetch_sub(layout.size(), Relaxed);
        if layout.size() > 8 * 1024 {
            self.large.fetch_sub(1, Relaxed);
        }
        // SAFETY: as the caller's.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static META: Counting = Counting::new();
static TENSORS: FromGlobalAlloc<Counting> = FromGlobalAlloc(Counting::new());

fn main() {
    burn_flex::set_allocator(&TENSORS);
    let wav_path = env::args().nth(2).unwrap_or_else(|| "assets/silero_vad_test.wav".into());
    let wav = fs::read(&wav_path).expect("run from the workspace root, or give a readable WAV");
    let base = META.live.load(Relaxed);
    META.reset();
    let mut vad = Vad::new();
    META.report("metadata, init", base, 1);
    TENSORS.0.report("tensors,  init", 0, 1);

    META.reset();
    TENSORS.0.reset();
    let (mut chunks, mut out) = (0, String::with_capacity(1 << 20));
    let base = base + out.capacity();
    let samples: Vec<f32> = wav[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|s| f32::from(i16::from_le_bytes(*s)) / 32768.0)
        .collect();
    let base = base + samples.capacity() * 4;
    META.reset();
    for chunk in samples.as_chunks::<CHUNK>().0 {
        writeln!(out, "{}", vad.push(chunk)).expect("a String takes any text");
        chunks += 1;
    }
    META.report("metadata, run ", base, chunks);
    TENSORS.0.report("tensors,  run ", 0, chunks);
    if let Some(path) = env::args().nth(1) {
        fs::write(path, out).expect("the output path is writable");
    }
}

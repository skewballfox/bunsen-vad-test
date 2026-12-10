//! Mic bring-up: clock the CCA02M2's PDM mic from DFSDM1 and print its sound level over RTT.
//!
//! Reads the data pin on both clock edges (see `dfsdm.rs`): `rise` is M1's data, `fall` is the
//! line holding M1's last bit after it lets go, so the two look alike with one mic.
#![no_std]
#![no_main]

#[path = "../dfsdm.rs"]
mod dfsdm;

use core::panic::PanicInfo;

use rtt_target::{rprintln, rtt_init_print};

/// 4000 samples at 16 kHz: a report every 250 ms.
const WINDOW: i64 = 4000;
/// The mic needs about 10 ms of clock to wake up; skip the first 100 ms.
const SETTLE: u32 = 1600;

/// Mean, RMS around the mean, and peak, for one edge's window.
#[derive(Default)]
struct Stats {
    n: i64,
    sum: i64,
    sum_sq: i64,
    min: i32,
    max: i32,
    overruns: u32,
}

impl Stats {
    fn push(&mut self, x: i32) {
        if self.n == 0 {
            (self.min, self.max) = (x, x);
        }
        self.n += 1;
        self.sum += i64::from(x);
        self.sum_sq += i64::from(x) * i64::from(x);
        self.min = self.min.min(x);
        self.max = self.max.max(x);
    }

    /// Takes filter `x`'s next sample, if one is ready.
    fn poll(&mut self, x: usize) -> bool {
        let p = dfsdm::poll(x);
        self.overruns += u32::from(p.overrun);
        p.sample.map(|s| self.push(s)).is_some()
    }

    /// RMS as parts per million of full scale.
    fn rms_ppm(&self) -> u64 {
        let n = self.n.max(1);
        let mean = self.sum / n;
        let var = (self.sum_sq / n - mean * mean).max(0) as u64;
        var.isqrt() * 1_000_000 / dfsdm::FULL_SCALE as u64
    }

    fn p2p_ppm(&self) -> i64 {
        i64::from(self.max - self.min) * 1_000_000 / i64::from(dfsdm::FULL_SCALE)
    }

    /// The level as a bar on a log scale: 3 dB per `#`, starting near -90 dBFS.
    fn bar(&self) -> &'static str {
        const BAR: &str = "##############################";
        let mut ppm = self.rms_ppm();
        // Each halving is about 6 dB, so two `#`.
        let mut steps = 0;
        while ppm > 32 && steps < 15 {
            ppm /= 2;
            steps += 1;
        }
        &BAR[..2 * steps]
    }
}

#[cortex_m_rt::entry]
fn main() -> ! {
    rtt_init_print!();
    rprintln!(
        "mic-test: {} MHz clock on PE9, data on PE7, {} Hz out",
        64 / dfsdm::CLOCK_DIV,
        dfsdm::SAMPLE_RATE
    );
    dfsdm::setup(true, false);

    let mut settle = [0u32; 2];
    while settle[0] < SETTLE || settle[1] < SETTLE {
        for x in 0..2 {
            if dfsdm::poll(x).sample.is_some() {
                settle[x] += 1;
            }
        }
    }
    rprintln!("rms and peak-to-peak are in ppm of full scale; the bar is 3 dB per #");

    loop {
        let mut edges = [Stats::default(), Stats::default()];
        while edges[0].n < WINDOW || edges[1].n < WINDOW {
            for x in 0..2 {
                if edges[x].n < WINDOW {
                    edges[x].poll(x);
                }
            }
        }
        let [rise, fall] = &edges;
        rprintln!(
            "rise rms {:>6} p2p {:>7} {:<30} | fall rms {:>6} p2p {:>7} {:<30} ovr {}/{}",
            rise.rms_ppm(),
            rise.p2p_ppm(),
            rise.bar(),
            fall.rms_ppm(),
            fall.p2p_ppm(),
            fall.bar(),
            rise.overruns,
            fall.overruns,
        );
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    rprintln!("{}", info);
    loop {
        cortex_m::asm::bkpt();
    }
}

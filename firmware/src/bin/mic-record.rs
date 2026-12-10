//! Silero VAD on live audio from mic M1, recording each chunk the model sees over RTT
//! for `mic_compare.py`. See `mic_vad.rs`.
#![no_std]
#![no_main]

#[path = "../dfsdm.rs"]
mod dfsdm;
#[path = "../mic_vad.rs"]
mod mic_vad;

#[cortex_m_rt::entry]
fn main() -> ! {
    mic_vad::run(true)
}

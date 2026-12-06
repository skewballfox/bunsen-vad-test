//! Puts `memory.x` on the linker path, and cuts the audio clip the firmware embeds.
use std::{env, fs, path::PathBuf};

/// 2 s of 16 kHz, 16-bit mono.
const CLIP: usize = 2 * 16000 * 2;

fn main() {
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::copy(dir.join("memory.x"), out.join("memory.x")).unwrap();
    println!("cargo:rustc-link-search={}", out.display());
    let wav = fs::read(dir.join("../assets/silero_vad_test.wav")).unwrap();
    fs::write(out.join("clip.raw"), &wav[44..44 + CLIP]).unwrap();
    println!("cargo:rerun-if-changed=memory.x");
    println!("cargo:rerun-if-changed=../assets/silero_vad_test.wav");
}

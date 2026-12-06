//! Turns upstream's safetensors into one flat little-endian f32 blob, in the order `lib.rs` reads it.
//!
//! The two LSTM matrices are transposed here (`PyTorch` `[out, in]` to burn `[in, out]`), so that
//! the firmware can use every weight straight from flash.
//!
//! Also finds bunsen's source, wherever cargo resolved it (a git checkout or a path), for the
//! model `lib.rs` includes.
use std::{env, fmt::Write as _, fs, path::PathBuf, process::Command};

const ORDER: [&str; 15] = [
    "stft_conv.weight",
    "conv1.weight",
    "conv1.bias",
    "conv2.weight",
    "conv2.bias",
    "conv3.weight",
    "conv3.bias",
    "conv4.weight",
    "conv4.bias",
    "lstm_cell.weight_ih",
    "lstm_cell.bias_ih",
    "lstm_cell.weight_hh",
    "lstm_cell.bias_hh",
    "final_conv.weight",
    "final_conv.bias",
];

/// `n` with underscores between its thousands, as clippy wants it in source.
fn grouped(n: usize) -> String {
    if n < 1000 {
        n.to_string()
    } else {
        format!("{}_{:03}", grouped(n / 1000), n % 1000)
    }
}

/// The directory of the `bunsen` package this workspace resolved, from `cargo metadata`.
fn bunsen_dir(manifest_dir: &str) -> PathBuf {
    let cargo = env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let output = Command::new(cargo)
        .current_dir(manifest_dir)
        .args(["metadata", "--format-version", "1", "--offline"])
        .output()
        .expect("run cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let manifest = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "bunsen")
        .expect("bunsen among the packages")["manifest_path"]
        .as_str()
        .unwrap();
    PathBuf::from(manifest).parent().unwrap().to_path_buf()
}

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rerun-if-changed=../Cargo.toml");
    println!("cargo:rerun-if-changed=../Cargo.lock");
    let silero = bunsen_dir(&manifest_dir).join("src/kits/speech/vad/silero_vad/blocks/mod.rs");
    assert!(silero.is_file(), "no Silero blocks at {}", silero.display());
    println!("cargo:rerun-if-changed={}", silero.display());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(
        out.join("silero_blocks.rs"),
        format!(
            "#[path = {:?}]\n#[allow(dead_code, unused_imports)]\nmod silero_blocks;\n",
            silero.display().to_string()
        ),
    )
    .unwrap();

    let path = PathBuf::from(&manifest_dir)
        .join("../assets/silero_vad_16k.safetensors");
    println!("cargo:rerun-if-changed={}", path.display());
    let file = fs::read(&path).unwrap();
    let header_len = usize::try_from(u64::from_le_bytes(file[..8].try_into().unwrap())).unwrap();
    let header: serde_json::Value = serde_json::from_slice(&file[8..8 + header_len]).unwrap();
    let data = &file[8 + header_len..];

    let mut blob = Vec::new();
    let mut ranges = String::from("const RANGES: [(usize, usize); 15] = [\n");
    for name in ORDER {
        let entry = &header[name];
        assert_eq!(entry["dtype"], "F32", "{name}");
        let at = |i: usize| usize::try_from(entry["data_offsets"][i].as_u64().unwrap()).unwrap();
        let raw = &data[at(0)..at(1)];
        let start = blob.len();
        if name.starts_with("lstm_cell.weight") {
            let dim = |i: usize| usize::try_from(entry["shape"][i].as_u64().unwrap()).unwrap();
            let (rows, cols) = (dim(0), dim(1));
            for col in 0..cols {
                for row in 0..rows {
                    let i = 4 * (row * cols + col);
                    blob.extend_from_slice(&raw[i..i + 4]);
                }
            }
        } else {
            blob.extend_from_slice(raw);
        }
        writeln!(
            ranges,
            "    ({}, {}), // {name}",
            grouped(start),
            grouped(blob.len())
        )
        .unwrap();
    }
    ranges.push_str("];\n");

    fs::write(out.join("weights.bin"), blob).unwrap();
    fs::write(out.join("ranges.rs"), ranges).unwrap();
}

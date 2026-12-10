"""Independent numpy Silero VAD (16 kHz), from upstream's state dict: checks the host run.

uv run --with numpy --with safetensors python reference.py <probabilities file from `host`> [wav]

The WAV defaults to the test recording; `mic_compare.py` passes one rebuilt from the board.
"""
import sys
import wave
from pathlib import Path

import numpy as np
from safetensors.numpy import load_file

here = Path(__file__).parent
w = load_file(here / "assets" / "silero_vad_16k.safetensors")
with wave.open(sys.argv[2] if len(sys.argv) > 2 else str(here / "assets" / "silero_vad_test.wav")) as f:
    audio = np.frombuffer(f.readframes(f.getnframes()), "<i2").astype(np.float32) / 32768


def conv(x, weight, bias, stride, pad):
    x = np.pad(x, ((0, 0), (pad, pad)))
    k = weight.shape[2]
    windows = np.lib.stride_tricks.sliding_window_view(x, k, axis=1)[:, ::stride]
    out = np.einsum("oik,itk->ot", weight, windows)
    return out if bias is None else out + bias[:, None]


def sig(x):
    return 1 / (1 + np.exp(-x))


h = c = np.zeros(128, np.float32)
tail = np.zeros(64, np.float32)
probs = []
for i in range(len(audio) // 512):
    chunk = audio[i * 512 : (i + 1) * 512]
    x = np.concatenate([tail, chunk])
    tail = x[-64:]
    x = np.pad(x, (0, 64), mode="reflect")[None]
    s = conv(x, w["stft_conv.weight"], None, 128, 0)
    x = np.sqrt(s[:129] ** 2 + s[129:] ** 2)
    for n, stride in ((1, 1), (2, 2), (3, 2), (4, 1)):
        x = np.maximum(conv(x, w[f"conv{n}.weight"], w[f"conv{n}.bias"], stride, 1), 0)
    g = w["lstm_cell.weight_ih"] @ x[:, 0] + w["lstm_cell.bias_ih"]
    g = g + w["lstm_cell.weight_hh"] @ h + w["lstm_cell.bias_hh"]
    i_, f_, g_, o_ = np.split(g, 4)
    c = sig(f_) * c + sig(i_) * np.tanh(g_)
    h = sig(o_) * np.tanh(c)
    probs.append(float(sig(w["final_conv.weight"][0, :, 0] @ np.maximum(h, 0) + w["final_conv.bias"][0])))
ours = np.loadtxt(sys.argv[1])
print(len(ours), len(probs), "max abs diff", np.abs(ours - np.array(probs)).max())

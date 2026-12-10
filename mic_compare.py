"""Checks the board's VAD on live mic audio against the host build and the numpy reference.

    cargo mic-record > rec.log        # talk, stay quiet, talk; Ctrl+C after a minute or so
    python3 mic_compare.py rec.log

Reads the `rec` lines `mic-record` prints (`rec <chunk> <probability> <512 i16, hex>`), and
rebuilds the exact samples the board's model saw, chunk after chunk. The board drops the audio
between chunks, so the WAV is not continuous sound, but it is the same input in the same order,
and Silero's state carries over the same way. Then it runs `host` and `reference.py` on that WAV
and compares the three sets of probabilities. Outputs go in a directory beside the log.
"""
import re
import subprocess
import sys
import wave
from pathlib import Path

here = Path(__file__).parent
log = Path(sys.argv[1])
out = log.with_suffix("")
out = out.parent / (out.name + "-compare")
out.mkdir(exist_ok=True)

# probe-rs prefixes each line with a timestamp; the hex is 512 samples, 4 digits each.
line = re.compile(r"\brec (\d+) (\S+) ([0-9a-f]{2048})\s*$")
board, pcm, expected = [], bytearray(), 0
ansi = re.compile(r"\x1b\[[0-9;]*m")
for text in log.read_text(errors="replace").splitlines():
    m = line.search(ansi.sub("", text))
    if not m:
        continue
    chunk = int(m[1])
    if chunk != expected:
        sys.exit(f"chunk {expected} is missing (found {chunk}): the recording has a gap")
    expected += 1
    board.append(float(m[2]))
    pcm += bytes.fromhex(m[3])
if not board:
    sys.exit(f"no `rec` lines in {log}: was it recorded with `cargo mic-record`?")

wav = out / "board-input.wav"
with wave.open(str(wav), "wb") as f:
    f.setnchannels(1)
    f.setsampwidth(2)
    f.setframerate(16000)
    f.writeframes(bytes(pcm))
(out / "board.txt").write_text("".join(f"{p}\n" for p in board))
print(f"{len(board)} chunks, {len(board) * 512 / 16000:.1f} s of model input -> {wav}")

host_txt = out / "host.txt"
subprocess.run(
    ["cargo", "run", "-q", "--release", "-p", "host", "--", host_txt, wav],
    cwd=here, check=True, stdout=subprocess.DEVNULL,
)
host = [float(x) for x in host_txt.read_text().split()]
if len(host) != len(board):
    sys.exit(f"host gave {len(host)} probabilities for {len(board)} chunks")

diffs = [abs(a - b) for a, b in zip(board, host)]
worst = max(range(len(diffs)), key=diffs.__getitem__)
print(f"board vs host:      max abs diff {diffs[worst]:.3g} (chunk {worst})")
speech = sum(p > 0.5 for p in board)
print(f"board says speech (> 0.5) in {speech} of {len(board)} chunks; max {max(board):.3f}")

print("host vs reference: ", end="", flush=True)
subprocess.run(
    ["uv", "run", "-q", "--with", "numpy", "--with", "safetensors",
     "python", "reference.py", host_txt, wav],
    cwd=here, check=True,
)

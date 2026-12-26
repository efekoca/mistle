"""hear.py devices | speaker <seconds> <wav> | microphone <seconds> <wav>: records what the speaker plays, or holds the microphone open."""
import sys, time, wave
import numpy as np
np.fromstring = lambda b, dtype=float, **k: np.frombuffer(b, dtype=dtype).copy()
import soundcard as sc
if sys.argv[1] == "devices":
    print("  speakers", sc.all_speakers(), "default", sc.default_speaker()); print("  microphones", sc.all_microphones(), "default", sc.default_microphone()); sys.exit()
seconds, path = float(sys.argv[2]), sys.argv[3]; loop = sys.argv[1] == "speaker"
mic = sc.get_microphone(id=str(sc.default_speaker().id), include_loopback=True) if loop else sc.default_microphone()
rate, parts = 48000, []
with mic.recorder(samplerate=rate, blocksize=4800) as r:
    print("  recording", mic, flush=True); end = time.time() + seconds
    while time.time() < end: parts.append(r.record(numframes=4800))
data = np.concatenate(parts); mono = data.mean(axis=1) if data.ndim > 1 else data
with wave.open(path, "wb") as w: w.setnchannels(1); w.setsampwidth(2); w.setframerate(rate); w.writeframes((np.clip(mono, -1, 1) * 32767).astype("<i2").tobytes())
if loop:
    step = rate // 10; db = [10 * np.log10(max(1e-12, float(np.mean(mono[i:i + step] ** 2)))) for i in range(0, len(mono) - step + 1, step)]; start = None; any_sound = False
    for i, v in enumerate(db + [-120]):
        if v > -70 and start is None: start = i
        elif v <= -70 and start is not None: print(f"  heard from {start / 10:.1f} to {i / 10:.1f} s, loudest {max(db[start:i]):.1f} dB"); start, any_sound = None, True
    if not any_sound: print("  silence throughout")

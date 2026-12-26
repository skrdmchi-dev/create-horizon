"""Tells what a recording of the game holds: how loud it is over time, and its strongest tone.

    python scripts/listen.py take.wav ...
"""
import math, struct, sys


def read(path):
    data = open(path, "rb").read()
    at, form, body = 12, None, b""
    while at + 8 <= len(data):
        name, size = data[at:at + 4], struct.unpack_from("<I", data, at + 4)[0]
        if name == b"fmt ":
            form = struct.unpack_from("<HHI", data, at + 8)
        if name == b"data":
            body = data[at + 8:at + 8 + size]
        at += 8 + size + size % 2
    channels, rate = form[1], form[2]
    values = struct.unpack(f"<{len(body) // 4}f", body[:len(body) // 4 * 4])
    return [sum(values[i:i + channels]) / channels for i in range(0, len(values) - channels + 1, channels)], rate


def power(part, rate, tone):
    """Goertzel, with a Hann window."""
    c, a, b, n = 2 * math.cos(2 * math.pi * tone / rate), 0.0, 0.0, len(part)
    for i, v in enumerate(part):
        a, b = v * (0.5 - 0.5 * math.cos(2 * math.pi * i / n)) + c * a - b, a
    return a * a + b * b - c * a * b


def strongest(part, rate, low=80.0, high=3000.0):
    step = 6
    part, rate = [sum(part[i:i + step]) / step for i in range(0, len(part) - step, step)], rate / step
    part = part[:int(rate * 0.4)]
    width = rate / len(part)
    best = max((low + i * width for i in range(int((high - low) / width))), key=lambda f: power(part, rate, f))
    for _ in range(6):
        width /= 2
        best = max((best - width, best, best + width), key=lambda f: power(part, rate, f))
    return best


for path in sys.argv[1:]:
    sound, rate = read(path)
    tenth = rate // 10
    loud = [math.sqrt(sum(v * v for v in sound[i:i + tenth]) / tenth) for i in range(0, len(sound) - tenth, tenth)]
    print(f"{path}: {len(sound) / rate:.1f} s, loudest {max(loud, default=0):.4f}, peak {max(map(abs, sound), default=0):.3f}")
    print("  each 0.1 s, in thousandths:", " ".join(str(round(v * 1000)) for v in loud))
    heard = [i for i, v in enumerate(loud) if v > max(loud) * 0.3]
    if max(loud, default=0) > 1e-4:
        middle = (heard[0] + 10) * tenth
        print(f"  strongest tone {strongest(sound[middle:middle + rate // 2], rate):.1f} Hz")

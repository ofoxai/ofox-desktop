"""Generate the exact same three small, unbranded inputs for each renderer."""

import os
import subprocess
import wave
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

from signals import CLIP, FPS, H, RATE, W


def font(key, size):
    default = "Didot.ttc" if key == "SERIF" else "Songti.ttc"
    path = os.getenv(key, str(Path("/System/Library/Fonts/Supplemental") / default))
    return ImageFont.truetype(path, size)


def artwork(folder):
    logo = Image.new("RGBA", (168, 48))
    draw = ImageDraw.Draw(logo)
    for dy in (-5, 5):
        draw.ellipse((0, 9 + dy, 30, 39 + dy), outline="white", width=2)
    draw.text((44, 22), "O N D E", font=font("SERIF", 26), fill="white", anchor="lm")
    logo.save(folder / "logo.png")
    for i, line in enumerate(("柑 橘   ·   初 见 晨 光", "鸢 尾   ·   轻 触 肌 肤", "雪 松   ·   悠 然 余 韵")):
        caption = Image.new("RGBA", (400, 66))
        draw = ImageDraw.Draw(caption)
        draw.rounded_rectangle((42, 7, 358, 59), radius=7, fill=(0, 0, 0, 140))
        draw.text((200, 34), line, font=font("HAN", 28), fill="white", anchor="mm")
        caption.save(folder / f"line{i}.png")


def shot(output, index):
    """A studio turntable with a cylindrical fluted bottle and moving key light."""
    y, x = np.mgrid[:H, :W].astype(np.float32)
    tone = np.array([(31, 87, 107), (111, 46, 77), (36, 90, 68)][index], np.float32)
    gold = np.array([235, 173, 94], np.float32)
    cmd = ["ffmpeg", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24",
           "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-", "-an", "-pix_fmt", "yuv420p",
           "-c:v", "libx264", "-crf", "13", "-g", str(FPS), str(output)]
    with subprocess.Popen(cmd, stdin=subprocess.PIPE) as encoder:
        for frame in range(CLIP):
            t = frame / CLIP
            size = [1 + .10 * t, 1.6, 1.12 - .12 * t][index]
            cx = [510 - 30 * t, 400 + 165 * t, 480][index]
            u = (x - cx) / size
            v = (y - (275 if index == 1 else 230)) / size
            halo = np.exp(-((x - 345 - 240 * t)**2 + (y - 180)**2) / 66000)
            rim = np.exp(-((np.hypot(x - cx, y - 230) - 210 * size) / 1.5)**2)
            scene = 6 + tone * (.22 + 1.45 * halo[:, :, None])
            scene += gold * (.53 * rim[:, :, None])
            floor = y >= 382
            scene[floor] *= .64
            scene[floor] += 12 * np.exp(-(y[floor, None] - 382) / 18)
            shadow = np.exp(-((x - cx)**2 / 16000 + (y - 390)**2 / 360))
            scene *= 1 - .78 * shadow[:, :, None]
            # Only the projected bottle participates in the lighting calculation.
            region = (abs(u) < 98) & (abs(v) < 158)
            a, b = u[region], v[region]
            radius = np.where(b < -85, np.where(b < -104, 41., 29.), 95.)
            radius -= np.minimum(17, np.maximum(0, -64 - b)) * (b >= -85)
            radius -= np.maximum(0, b - 136) * .7
            angle = np.arcsin(np.clip(a / radius, -1, 1))
            phase = angle + .32 * (t - .5)
            cap = b < -85
            label = (abs(b - 22) < 49) & (abs(phase) < .71)
            pattern = np.where(cap, 104, 38)
            grooves = np.sin(phase * pattern) * (~label)
            normal = angle + grooves * .15
            light = (.28 + .4 * np.cos(normal - .1)
                     + 1.55 * np.exp(-((normal - .62 + .43 * t) / .13)**2)
                     + .85 * np.exp(-((normal + 1.14) / .18)**2))
            light *= .82 + .18 * np.cos(b / 32)
            edge = (abs(b - 22) >= 46) & label
            seal = (abs(np.hypot(phase * 95, b - 16) - 17) < 1.5)
            seal |= (abs(np.hypot(phase * 95, b - 28) - 17) < 1.5)
            metal = cap | edge | seal | (abs(b - 141) < 3) | (abs(b + 82) < 2)
            color = np.where(metal[:, None], gold, np.where(label[:, None], tone * .42, tone))
            material = light[:, None] * color + 32 * (light[:, None]**3)
            visible = (abs(a) < radius) & (abs(b) < 150)
            scene[region] = np.where(visible[:, None], material, scene[region])
            encoder.stdin.write(np.clip(scene, 0, 255).astype("uint8").tobytes())
        encoder.stdin.close()
        if encoder.wait():
            raise RuntimeError(f"Cannot generate {output.name}")


def audio(path):
    # A short upward sweep is the attack of each chord, including both cuts.
    t = np.arange(2 * RATE) / RATE
    transient = .23 * np.sin(2 * np.pi * (940 * t + 14500 * t**2)) * np.exp(-95 * t)
    track = []
    for chord in [(220, 330, 440), (196, 294, 392), (164.81, 247, 329.62)]:
        pad = sum(np.sin(2 * np.pi * freq * t) for freq in chord) * .115
        track.append(pad * np.sin(np.pi * t / 2)**2 + transient)
    with wave.open(str(path), "wb") as out:
        out.setparams((1, 2, RATE, 0, "NONE", ""))
        out.writeframes((np.concatenate(track) * 32767).astype("<i2").tobytes())


def build(folder):
    folder.mkdir()
    artwork(folder)
    audio(folder / "mix.wav")
    for i in range(3):
        shot(folder / f"shot{i}.mp4", i)

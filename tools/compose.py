#!/usr/bin/env python3
"""Compositor del OST/SFX de UNO en estilo Game Boy.

Escribe MIDI (multipista, voces idiomáticas de GB) y lo renderiza con fluidsynth
usando gbfont.sf2. Todo comparte tonalidad (Do mayor / La menor) para que la
música y los efectos sean coherentes y no choquen al sonar a la vez.

Uso:  python3 tools/compose.py
Salida: assets/audio/*.wav
"""

import os
import re
import subprocess
import sys

import mido
from mido import Message, MidiFile, MidiTrack, MetaMessage

TPB = 480  # ticks por negra
SF2 = os.path.expanduser("~/eva-intro/gbfont.sf2")
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "assets", "audio")
TMP = os.path.join(ROOT, "assets", "_mid")

# --- Programas GM disponibles en gbfont.sf2 ---
SQUARE = 80      # lead de pulso
SAW = 81         # contracanto/pad
SUBBASS = 33     # bajo redondo
SYNBASS = 38     # bajo sintético "synny"
BWAH = 37        # bajo "bwah" (cómico)
DIST = 29        # guitarra distorsionada (zumbidos)
GBRASS = 62

STEP = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11}


def midi(tok):
    """'C5' -> 72, 'r' -> None (silencio). C4 = 60."""
    if tok == "r":
        return None
    m = re.match(r"^([A-G])([#b]?)(-?\d)$", tok)
    if not m:
        raise ValueError(f"nota inválida: {tok}")
    letter, acc, octv = m.groups()
    v = STEP[letter] + (1 if acc == "#" else -1 if acc == "b" else 0)
    return v + (int(octv) + 1) * 12


# Acordes: raíz + intervalos.
CH = {
    "C":  ("C", [0, 4, 7]),
    "Am": ("A", [0, 3, 7]),
    "F":  ("F", [0, 4, 7]),
    "G":  ("G", [0, 4, 7]),
    "Dm": ("D", [0, 3, 7]),
    "Em": ("E", [0, 3, 7]),
}


def chord_tones(name, octave):
    root, ints = CH[name]
    base = midi(f"{root}{octave}")
    return [base + i for i in ints]


def chord_root(name, octave):
    root, _ = CH[name]
    return midi(f"{root}{octave}")


class Part:
    """Acumula eventos absolutos en ticks para una pista/canal."""

    def __init__(self, channel, program=None):
        self.channel = channel
        self.program = program
        self.ev = []  # (tick, is_on, pitch, vel)

    def n(self, pitch, beat, length, vel=90):
        if pitch is None:
            return
        t = int(round(beat * TPB))
        d = int(round(length * TPB))
        # pequeño "release" para que las notas seguidas respiren (gate ~92%)
        gate = max(d - max(6, int(d * 0.06)), int(d * 0.4))
        self.ev.append((t, True, pitch, vel))
        self.ev.append((t + gate, False, pitch, 0))

    def chord(self, pitches, beat, length, vel=80):
        for p in pitches:
            self.n(p, beat, length, vel)

    def phrase(self, text, start_beat, vel=90):
        """Mini-lenguaje: 'E5:1 G5:.5 r:.5 C6:1' (nota:duración_en_negras)."""
        b = start_beat
        for tok in text.split():
            name, _, ln = tok.partition(":")
            length = float(ln)
            self.n(midi(name), b, length, vel)
            b += length
        return b


def build_track(part):
    tr = MidiTrack()
    if part.program is not None and part.channel != 9:
        tr.append(Message("program_change", channel=part.channel, program=part.program, time=0))
    # offs antes que ons en el mismo tick (evita cortar retriggers)
    ev = sorted(part.ev, key=lambda e: (e[0], 0 if not e[1] else 1))
    last = 0
    for tick, is_on, pitch, vel in ev:
        dt = tick - last
        last = tick
        msg = "note_on" if is_on else "note_off"
        tr.append(Message(msg, channel=part.channel, note=pitch, velocity=vel, time=dt))
    return tr


def write_midi(path, bpm, parts):
    mf = MidiFile(type=1, ticks_per_beat=TPB)
    meta = MidiTrack()
    meta.append(MetaMessage("set_tempo", tempo=mido.bpm2tempo(bpm), time=0))
    mf.tracks.append(meta)
    for p in parts:
        mf.tracks.append(build_track(p))
    mf.save(path)


# ---------------- Patrones de acompañamiento ----------------

def bass_bar(part, name, bar, oct_=2, vel=96):
    """Bajo saltarín de GB: raíz/octava con quinta, en corcheas."""
    r = chord_root(name, oct_)
    fifth = r + 7
    patt = [r, r + 12, fifth, r + 12, r, r + 12, fifth, r + 12]
    for i, p in enumerate(patt):
        part.n(p, bar * 4 + i * 0.5, 0.5, vel - (8 if i % 2 else 0))


def counter_bar(part, name, bar, oct_=4, vel=50):
    """Contracanto: arpegio del acorde en corcheas, suave."""
    tones = chord_tones(name, oct_)
    order = [0, 1, 2, 1, 0, 1, 2, 1]
    for i, idx in enumerate(order):
        part.n(tones[idx % len(tones)], bar * 4 + i * 0.5, 0.5, vel)


def drums_bar(part, bar, fill=False, crash=False):
    K, S, HH, OH, CR = 36, 38, 42, 46, 49
    base = bar * 4
    if crash:
        part.n(CR, base + 0, 1, 100)
    part.n(K, base + 0, 0.5, 105)
    part.n(K, base + 2, 0.5, 100)
    part.n(S, base + 1, 0.5, 92)
    if not fill:
        part.n(S, base + 3, 0.5, 92)
    for i in range(8):
        # hi-hat en corcheas; abre el charles en el "y" del 4
        note = OH if (i == 7) else HH
        part.n(note, base + i * 0.5, 0.5, 42 if note == HH else 50)
    if fill:
        # redoble de caja en semicorcheas en el último tiempo
        for j, t in enumerate([3, 3.25, 3.5, 3.75]):
            part.n(S, base + t, 0.25, 70 + j * 12)


# ======================= TEMAS =======================

def theme_game():
    bpm = 132
    bars = 16
    chords = ["C", "Am", "F", "G", "C", "Am", "Dm", "G",
              "F", "G", "Em", "Am", "F", "G", "C", "G"]

    lead = Part(0, SQUARE)
    # Sección A — melodía cantábile con motivo y respiraciones
    lead.phrase("r:.5 E5:.5 G5:.5 C6:.5 B5:.5 G5:.5 E5:1", 0, 104)
    lead.phrase("A5:1 E5:.5 A5:.5 C6:1 A5:1", 4, 104)
    lead.phrase("r:.5 F5:.5 A5:.5 C6:.5 D6:1 C6:1", 8, 104)
    lead.phrase("B5:1 D6:1 G5:.5 B5:.5 D6:1", 12, 104)
    lead.phrase("E5:.5 G5:.5 C6:.5 E6:.5 D6:1 C6:1", 16, 108)
    lead.phrase("C6:1 A5:1 E5:.5 G5:.5 A5:1", 20, 108)
    lead.phrase("D5:.5 F5:.5 A5:.5 D6:.5 C6:1 A5:1", 24, 108)
    lead.phrase("D6:1 B5:1 G5:.5 A5:.5 B5:1", 28, 108)
    # Sección B — más alta y con empuje
    lead.phrase("A5:.5 C6:.5 F6:1 C6:.5 A5:.5 C6:1", 32, 110)
    lead.phrase("B5:.5 D6:.5 G6:1 D6:.5 B5:.5 D6:1", 36, 110)
    lead.phrase("E6:1 B5:.5 G5:.5 B5:1 E6:1", 40, 110)
    lead.phrase("C6:.5 A5:.5 E6:1 C6:.5 A5:.5 E5:1", 44, 110)
    lead.phrase("F6:1 E6:.5 D6:.5 C6:1 A5:1", 48, 110)
    lead.phrase("D6:1 G6:1 D6:.5 B5:.5 G5:1", 52, 110)
    lead.phrase("E6:.5 D6:.5 C6:.5 G5:.5 E5:1 C5:1", 56, 108)
    lead.phrase("D5:.5 E5:.5 F5:.5 G5:.5 B5:1 D6:1", 60, 108)  # turnaround → loop

    counter = Part(1, SAW)
    bass = Part(2, SYNBASS)
    drums = Part(9)
    for b in range(bars):
        counter_bar(counter, chords[b], b)
        bass_bar(bass, chords[b], b)
        drums_bar(drums, b, fill=(b in (7, 15)), crash=(b in (0, 8)))

    return bpm, bars * 4, [lead, counter, bass, drums]


def theme_lobby():
    bpm = 108
    bars = 8
    chords = ["C", "G", "Am", "Em", "F", "C", "Dm", "G"]
    # Línea de bajo descendente (C-B-A-G-F-E-D-G), sello relajado.
    bass_notes = ["C3", "B2", "A2", "G2", "F2", "E2", "D2", "G2"]

    lead = Part(0, SQUARE)
    lead.phrase("E5:2 G5:1 E5:1", 0, 76)
    lead.phrase("D5:2 G5:2", 4, 74)
    lead.phrase("C6:2 A5:1 E5:1", 8, 78)
    lead.phrase("G5:2 B5:2", 12, 74)
    lead.phrase("A5:2 C6:1 A5:1", 16, 78)
    lead.phrase("G5:2 E5:2", 20, 74)
    lead.phrase("F5:2 A5:1 D6:1", 24, 78)
    lead.phrase("D6:2 B5:1 G5:1", 28, 76)

    pad = Part(1, SAW)
    bass = Part(2, SUBBASS)
    drums = Part(9)
    for b in range(bars):
        pad.chord(chord_tones(chords[b], 4), b * 4, 4, vel=34)  # acorde sostenido suave
        bass.n(midi(bass_notes[b]), b * 4, 3.8, vel=70)
        # pulso muy suave: charles en negras + rim en el 3
        for i in range(4):
            drums.n(42, b * 4 + i, 1, 26)
        drums.n(37, b * 4 + 2, 1, 38)
    return bpm, bars * 4, [lead, pad, bass, drums]


def theme_win():
    bpm = 140
    lead = Part(0, SQUARE)
    harm = Part(1, SAW)
    bass = Part(2, SYNBASS)
    drums = Part(9)
    # Carrera ascendente que cita el arranque del tema y resuelve en acorde grande.
    lead.phrase("C5:.5 E5:.5 G5:.5 C6:.5 E6:.5 G6:.5", 0, 112)
    lead.chord([midi("C6"), midi("E6"), midi("G6")], 3, 3, vel=115)  # acorde final
    harm.chord([midi("C5"), midi("E5"), midi("G5")], 3, 3, vel=80)
    bass.n(midi("C3"), 0, 0.5, 100)
    bass.n(midi("G2"), 1, 0.5, 95)
    bass.n(midi("C3"), 2, 0.5, 100)
    bass.n(midi("C2"), 3, 3, 105)
    # redoble de caja crescendo + platillo en el golpe
    for j, t in enumerate([0, 0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 2.25, 2.5, 2.75]):
        drums.n(38, t, 0.25, 45 + j * 5)
    drums.n(36, 3, 1, 110)
    drums.n(49, 3, 2, 110)
    return bpm, 6, [lead, harm, bass, drums], 4.2  # render hasta ~4.2 s y fundir


# ======================= SFX =======================
# (nombre, programa, [(nota, inicio_beats, dur_beats, vel)], bpm, trailing_trim)
SFX = {
    "sfx_play":   (SQUARE, [("G5", 0, .25, 110), ("C6", .25, .4, 115)], 200),
    "sfx_draw":   (SQUARE, [("E5", 0, .3, 78)], 200),
    "sfx_action": (SQUARE, [("C6", 0, .18, 115), ("G5", .18, .18, 110), ("E5", .36, .3, 105)], 200),
    "sfx_wild":   (SQUARE, [("C5", 0, .16, 100), ("E5", .16, .16, 104),
                            ("G5", .32, .16, 108), ("C6", .48, .5, 115)], 240),
    "sfx_uno":    (SQUARE, [("G5", 0, .28, 115), ("C6", .28, .28, 118), ("E6", .56, .7, 120)], 220),
    "sfx_catch":  (BWAH,   [("C5", 0, .28, 100), ("B4", .28, .28, 96),
                            ("A4", .56, .28, 92), ("Ab4", .84, .55, 90)], 200),
    "sfx_select": (SQUARE, [("C6", 0, .09, 60)], 320),
    "sfx_error":  (DIST,   [("C3", 0, .4, 90), ("F#3", 0, .4, 90)], 200),
}


# ======================= RENDER =======================

def run(cmd):
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode != 0:
        sys.stderr.write(" ".join(cmd) + "\n" + r.stderr + "\n")
        raise SystemExit(f"fallo: {cmd[0]}")
    return r


def render(mid, wav, gain=0.7):
    run(["fluidsynth", "-ni", "-g", str(gain), "-R", "0", "-C", "0",
         "-r", "44100", "-F", wav, SF2, mid])


def main():
    os.makedirs(OUT, exist_ok=True)
    os.makedirs(TMP, exist_ok=True)

    # --- BGM con loop exacto ---
    for name, (bpm, total_beats, parts) in {
        "bgm_game": theme_game(),
        "bgm_lobby": theme_lobby(),
    }.items():
        mid = os.path.join(TMP, name + ".mid")
        raw = os.path.join(TMP, name + "_raw.wav")
        write_midi(mid, bpm, parts)
        render(mid, raw, gain=0.6)
        dur = total_beats * 60.0 / bpm
        # recorta exactamente a la longitud del loop y normaliza
        run(["sox", raw, os.path.join(OUT, name + ".wav"),
             "trim", "0", f"{dur:.5f}", "norm", "-4.5"])

    # --- Fanfarria de victoria (no loopea): fundido de salida ---
    bpm, total_beats, parts, length = theme_win()
    mid = os.path.join(TMP, "bgm_win.mid")
    raw = os.path.join(TMP, "bgm_win_raw.wav")
    write_midi(mid, bpm, parts)
    render(mid, raw, gain=0.7)
    run(["sox", raw, os.path.join(OUT, "bgm_win.wav"),
         "trim", "0", f"{length:.3f}", "norm", "-3", "fade", "t", "0.01", f"{length:.3f}", "0.5"])

    # --- SFX: cortos, recortados y un pelín más calientes ---
    SFX_BPM = 120
    for name, (prog, notes, _trim_ms) in SFX.items():
        part = Part(0, prog)
        for pitch, b, ln, vel in notes:
            part.n(midi(pitch), b, ln, vel)
        mid = os.path.join(TMP, name + ".mid")
        raw = os.path.join(TMP, name + "_raw.wav")
        write_midi(mid, SFX_BPM, [part])
        render(mid, raw, gain=0.8)
        trimmed = os.path.join(TMP, name + "_t.wav")
        # normaliza y recorta el silencio final
        run(["sox", raw, trimmed, "norm", "-2",
             "reverse", "silence", "1", "0.01", "0.3%", "reverse"])
        # micro-fades anti-clic en ambos extremos (longitud ya conocida)
        dur = float(subprocess.run(["soxi", "-D", trimmed], capture_output=True, text=True).stdout.strip())
        out = os.path.join(OUT, name + ".wav")
        # sin fundido de entrada (preserva el ataque); solo micro-fade de salida
        run(["sox", trimmed, out, "fade", "t", "0", f"{dur:.4f}", "0.012"])

    print("OK -> assets/audio/")


if __name__ == "__main__":
    main()

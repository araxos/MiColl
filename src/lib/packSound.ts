import { audio } from "@/lib/coinSound";
import { queuePrefsSync } from "@/lib/prefs";

/**
 * The sounds of opening a pack, all made with Web Audio (no sound files): silk and small
 * chimes that climb with the cut, a breath and glitter when it's open, a flick for every
 * card, voices for a rare foil and a whole choir for gold.
 */

/** Settings > Sound (on by default). */
const SOUND_KEY = "micoll.packSound";

export function packSoundOn(): boolean {
  try {
    return localStorage.getItem(SOUND_KEY) !== "false";
  } catch {
    return true;
  }
}
export function setPackSoundOn(on: boolean): void {
  try {
    localStorage.setItem(SOUND_KEY, on ? "true" : "false");
  } catch {
    /* ignore */
  }
  queuePrefsSync();
}

/** Everything the sounds share: the way out (never too loud), a room, and noise. */
interface Rig {
  ac: AudioContext;
  out: AudioNode;
  room: AudioNode;
  /** Air. */
  air: AudioBuffer;
  /** Foil: lots of tiny soft cracks. */
  foil: AudioBuffer;
}
let made: Rig | null = null;

function rig(): Rig | null {
  const ac = audio();
  if (!ac || made?.ac === ac) return ac && made;
  const rate = ac.sampleRate;
  const out = ac.createGain();
  out.gain.value = 0.55;
  const limit = ac.createDynamicsCompressor();
  limit.threshold.value = -9;
  limit.ratio.value = 12;
  limit.attack.value = 0.002;
  limit.release.value = 0.15;
  out.connect(limit).connect(ac.destination);

  // the room: noise that dies away and gets duller
  const tail = ac.createBuffer(2, Math.floor(rate * 2.2), rate);
  for (let c = 0; c < 2; c++) {
    const d = tail.getChannelData(c);
    let v = 0;
    for (let i = 0; i < d.length; i++) {
      const t = i / rate;
      v += (0.55 * Math.exp(-t * 1.6) + 0.06) * (Math.random() * 2 - 1 - v);
      d[i] = v * Math.exp(-t * 3.1) * Math.min(1, t / 0.012);
    }
  }
  const room = ac.createConvolver();
  room.buffer = tail;
  const wet = ac.createGain();
  wet.gain.value = 0.9;
  room.connect(wet).connect(out);

  const air = ac.createBuffer(1, rate * 2, rate);
  const a = air.getChannelData(0);
  for (let i = 0; i < a.length; i++) a[i] = Math.random() * 2 - 1;
  const foil = ac.createBuffer(1, rate * 2, rate);
  const f = foil.getChannelData(0);
  for (let k = 0; k < 2600; k++) {
    const len = 120 + Math.floor(Math.random() * 700);
    const at = Math.floor(Math.random() * (f.length - len));
    const loud = Math.random() ** 3 * 0.6;
    const dull = 0.12 + Math.random() * 0.4;
    let v = 0;
    // (each one swells instead of clicking)
    for (let i = 0; i < len; i++) {
      v += dull * (Math.random() * 2 - 1 - v);
      f[at + i] += v * loud * Math.sin((Math.PI * i) / len) ** 2;
    }
  }
  made = { ac, out, room, air, foil };
  return made;
}

/** Make the noise and the room ahead of time, so the first cut doesn't stutter. */
export function warmPackSound(): void {
  if (packSoundOn()) rig();
}

const hz = (note: number) => 440 * 2 ** ((note - 69) / 12);
const MAJOR = [0, 2, 4, 7, 9, 12, 14, 16];

/** A gain that swells and fades, part of it into the room. */
function voice(r: Rig, at: number, level: number, attack: number, ring: number, room: number, side = 0): GainNode {
  const g = r.ac.createGain();
  g.gain.setValueAtTime(0, at);
  g.gain.linearRampToValueAtTime(level, at + attack);
  g.gain.setTargetAtTime(0, at + attack, ring / 5);
  const pan = r.ac.createStereoPanner();
  pan.pan.value = side;
  const send = r.ac.createGain();
  send.gain.value = room;
  g.connect(pan).connect(r.out);
  pan.connect(send).connect(r.room);
  return g;
}
function tone(r: Rig, type: OscillatorType, freq: number, at: number, end: number, to: AudioNode, detune = 0): OscillatorNode {
  const o = r.ac.createOscillator();
  o.type = type;
  o.frequency.setValueAtTime(freq, at);
  o.detune.value = detune;
  o.connect(to);
  o.start(at);
  o.stop(end);
  return o;
}

interface Puff {
  of?: "air" | "foil";
  type?: BiquadFilterType;
  from: number;
  to: number;
  q?: number;
  level: number;
  attack: number;
  ring: number;
  room?: number;
}
/** Noise that slides from one pitch to another. */
function puff(r: Rig, at: number, { of = "air", type = "bandpass", from, to, q = 0.8, level, attack, ring, room = 0.12 }: Puff) {
  const src = r.ac.createBufferSource();
  src.buffer = r[of];
  src.loop = true;
  const f = r.ac.createBiquadFilter();
  f.type = type;
  f.Q.value = q;
  f.frequency.setValueAtTime(from, at);
  f.frequency.exponentialRampToValueAtTime(to, at + attack + ring * 0.7);
  src.connect(f).connect(voice(r, at, level, attack, ring, room));
  src.start(at, Math.random() * 1.5);
  src.stop(at + attack + ring * 1.6);
}

function glass(r: Rig, at: number, note: number, level: number, side = 0) {
  for (const [k, loud, ring] of [[1, 1, 1.7], [2.002, 0.34, 1.1], [3.01, 0.16, 0.6]])
    tone(r, "sine", hz(note) * k, at, at + ring * 1.6, voice(r, at, level * loud, 0.006, ring, 0.5, side));
}
/** Glitter: small high tones, scattered. */
function glitter(r: Rig, at: number, n: number, span: number, level: number, low: number) {
  for (let i = 0; i < n; i++) {
    const t = at + (span * i) / n + Math.random() * 0.05;
    const loud = level * (0.5 + Math.random() * 0.5) * (1 - (0.6 * i) / n);
    const note = low + MAJOR[Math.floor(Math.random() * MAJOR.length)];
    tone(r, "sine", hz(note), t, t + 0.6, voice(r, t, loud, 0.004, 0.32, 0.7, Math.random() * 1.4 - 0.7));
  }
}
/** Voices singing "ah": a rich tone through what the mouth does to it. */
function choir(r: Rig, at: number, notes: number[], level: number, attack: number, ring: number) {
  const out = voice(r, at, level, attack, ring, 0.9);
  const end = at + attack + ring * 1.6;
  const mouth = r.ac.createGain();
  for (const [freq, q, loud] of [[700, 5, 1], [1150, 7, 0.6], [2700, 9, 0.22]]) {
    const f = r.ac.createBiquadFilter();
    f.type = "bandpass";
    f.frequency.value = freq;
    f.Q.value = q;
    const g = r.ac.createGain();
    g.gain.value = loud;
    mouth.connect(f).connect(g).connect(out);
  }
  notes.forEach((note, i) => {
    const sway = r.ac.createGain();
    sway.gain.value = 7;
    tone(r, "sine", 4.6 + i * 0.3, at, end, sway);
    for (const d of [-11, 3, 10]) sway.connect(tone(r, "sawtooth", hz(note), at, end, mouth, d).detune);
  });
}

/** A card: air under it, then it lies down. */
function flick(r: Rig, at: number) {
  const v = 0.92 + Math.random() * 0.16;
  puff(r, at, { from: 700 * v, to: 2600 * v, level: 0.136, attack: 0.07, ring: 0.07 });
  puff(r, at + 0.12, { type: "highpass", from: 2300 * v, to: 1500, level: 0.2, attack: 0.002, ring: 0.035, room: 0.2 });
  const body = tone(r, "sine", 300 * v, at + 0.12, at + 0.24, voice(r, at + 0.12, 0.2, 0.004, 0.07, 0.05));
  body.frequency.exponentialRampToValueAtTime(150, at + 0.162);
}
function plain(r: Rig, at: number, nth: number) {
  flick(r, at);
  puff(r, at + 0.1, { from: 1800, to: 5200, q: 2, level: 0.05, attack: 0.08, ring: 0.35, room: 0.9 });
  glitter(r, at + 0.13, 4, 0.18, 0.05, 81 + MAJOR[nth % 5]);
}
function rare(r: Rig, at: number) {
  flick(r, at);
  choir(r, at + 0.12, [64, 69], 0.13, 0.08, 0.7);
  glitter(r, at + 0.13, 14, 0.6, 0.045, 86);
}
function gold(r: Rig, at: number) {
  const low = tone(r, "sine", 80, at, at + 0.96, voice(r, at, 0.45, 0.008, 0.6, 0.05));
  low.frequency.exponentialRampToValueAtTime(36, at + 0.36);
  choir(r, at, [52, 59, 64, 68, 71], 0.2, 0.12, 2);
  [76, 80, 83, 88].forEach((n, i) => glass(r, at + 0.08 + i * 0.09, n, 0.07, (i - 1.5) * 0.4));
  glitter(r, at + 0.18, 24, 1.8, 0.035, 88);
}
function goldCard(r: Rig, at: number) {
  puff(r, at, { from: 300, to: 4800, q: 1.2, level: 0.1, attack: 0.32, ring: 0.15, room: 0.9 });
  flick(r, at + 0.2);
  gold(r, at + 0.32);
}
/** The pack gives way: no snap, a breath that opens up. */
function opened(r: Rig, at: number) {
  puff(r, at, { of: "foil", type: "lowpass", from: 3400, to: 900, q: 0.3, level: 0.5, attack: 0.03, ring: 0.32, room: 0.35 });
  puff(r, at, { from: 500, to: 3000, q: 0.9, level: 0.08, attack: 0.28, ring: 0.55, room: 0.9 });
  const low = tone(r, "sine", 120, at, at + 0.7, voice(r, at, 0.16, 0.03, 0.4, 0.2));
  low.frequency.exponentialRampToValueAtTime(65, at + 0.35);
  choir(r, at + 0.02, [57, 64, 69], 0.09, 0.22, 1.1);
  [81, 85, 88, 93].forEach((n, i) => glass(r, at + 0.04 + i * 0.075, n, 0.035, (i - 1.5) * 0.35));
  glitter(r, at + 0.25, 12, 0.8, 0.025, 88);
}

/** The foil parting under the blade. */
export interface TearSound {
  /** How fast it's cut right now (packs per second) and how far it is (0 to 1), called every frame. */
  at: (speed: number, cut: number) => void;
  stop: () => void;
}
/** So many chimes hang along the cut. */
const CHIMES = 16;
const chimeNote = (i: number) => 69 + 12 * Math.floor(i / 5) + MAJOR[i % 5];

function tearing(r: Rig): TearSound {
  const { ac } = r;
  // silk: soft foil and a little air, dull when slow, brighter when fast
  const silk = ac.createGain();
  silk.gain.value = 0;
  const soft = ac.createBiquadFilter();
  soft.type = "lowpass";
  soft.frequency.value = 1200;
  soft.Q.value = 0.2;
  const room = ac.createGain();
  room.gain.value = 0.3;
  soft.connect(silk).connect(r.out);
  silk.connect(room).connect(r.room);
  const from = (buffer: AudioBuffer, level: number) => {
    const src = ac.createBufferSource();
    src.buffer = buffer;
    src.loop = true;
    const g = ac.createGain();
    g.gain.value = level;
    src.connect(g).connect(soft);
    src.start(0, Math.random());
    return src;
  };
  const noise = [from(r.foil, 0.75), from(r.air, 0.07)];
  let rung = 0;
  return {
    at: (speed, cut) => {
      const now = ac.currentTime;
      const v = Math.min(1, Math.max(0, speed) / 2);
      silk.gain.setTargetAtTime(v < 0.02 ? 0 : 0.1 + 0.24 * Math.sqrt(v), now, 0.06);
      soft.frequency.setTargetAtTime(1200 + 2400 * v, now, 0.08);
      // the blade runs along a row of small chimes (never more than a few in one frame)
      const upTo = Math.min(CHIMES, Math.floor(cut * CHIMES));
      for (let i = Math.max(rung, upTo - 3), k = 0; i < upTo; i++, k++) {
        const t = now + 0.005 + k * 0.022;
        const side = (i / CHIMES) * 1.2 - 0.6;
        tone(r, "sine", hz(chimeNote(i)), t, t + 1.3, voice(r, t, 0.034, 0.006, 0.8, 0.8, side));
        tone(r, "sine", hz(chimeNote(i)) * 2.76, t, t + 0.4, voice(r, t, 0.006, 0.004, 0.2, 0.8, side));
      }
      rung = Math.max(rung, upTo);
    },
    stop: () => {
      silk.gain.setTargetAtTime(0, ac.currentTime, 0.06);
      noise.forEach((n) => n.stop(ac.currentTime + 0.5));
    },
  };
}
export function tearSound(): TearSound | null {
  const r = packSoundOn() ? rig() : null;
  return r && tearing(r);
}

function play(make: (r: Rig, at: number) => void): void {
  const r = packSoundOn() ? rig() : null;
  if (r) make(r, r.ac.currentTime + 0.01);
}

/** The pack is cut through. */
export const playPackOpen = () => play(opened);
/** A card is turned over, the `nth` of the pack. */
export function playCardTurn(foil: string, nth: number): void {
  play((r, at) => (foil === "gold" ? goldCard(r, at) : foil === "prism" ? plain(r, at, nth) : rare(r, at)));
}
/** A card became gold. */
export const playGold = () => play(gold);

/** All of them one after the other, also when they're off (the test button). */
export function playPackSample(): void {
  const r = rig();
  if (!r) return;
  // a cut like a hand makes it
  const tear = tearing(r);
  const start = performance.now();
  const cut = window.setInterval(() => {
    const t = Math.min(1, (performance.now() - start) / 900);
    tear.at(t < 1 ? 1.2 : 0, t);
    if (t < 1) return;
    window.clearInterval(cut);
    tear.stop();
    const at = r.ac.currentTime + 0.01;
    opened(r, at);
    plain(r, at + 1.1, 0);
    rare(r, at + 1.7);
    goldCard(r, at + 2.5);
  }, 16);
}

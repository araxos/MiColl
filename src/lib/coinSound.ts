import { queuePrefsSync } from "@/lib/prefs";

/**
 * The soft "clink" when a coin is reached: made with Web Audio, no sound file. Two small
 * metallic strikes, the second a bit higher, so it sounds like a reward. Quiet: it
 * plays next to whatever else is running. The MiCollector gets a third strike.
 */

let ctx: AudioContext | null = null;

/** Settings › Sound: the clink on or off (on by default). */
const SOUND_KEY = "micoll.coinSound";

export function coinSoundOn(): boolean {
  try {
    return localStorage.getItem(SOUND_KEY) !== "false";
  } catch {
    return true;
  }
}

export function setCoinSoundOn(on: boolean): void {
  try {
    localStorage.setItem(SOUND_KEY, on ? "true" : "false");
  } catch {
    /* ignore */
  }
  queuePrefsSync();
}

/** The app's one audio output, null when there is none. */
export function audio(): AudioContext | null {
  try {
    ctx ??= new AudioContext();
    if (ctx.state === "suspended") void ctx.resume();
    return ctx;
  } catch {
    return null;
  }
}

// a small coin rings with these partials (relative pitch, loudness, how long they ring)
const PARTIALS: [number, number, number][] = [
  [1, 1, 0.9],
  [2.76, 0.42, 0.38],
  [5.4, 0.2, 0.18],
  [8.93, 0.07, 0.09],
];

function strike(ac: AudioContext, out: AudioNode, at: number, freq: number, level: number) {
  for (const [ratio, amp, ring] of PARTIALS) {
    const osc = ac.createOscillator();
    osc.type = "sine";
    osc.frequency.value = freq * ratio;
    const g = ac.createGain();
    g.gain.setValueAtTime(0.0001, at);
    // a soft attack (no click), then it rings out
    g.gain.exponentialRampToValueAtTime(level * amp, at + 0.004);
    g.gain.exponentialRampToValueAtTime(0.0001, at + ring);
    osc.connect(g).connect(out);
    osc.start(at);
    osc.stop(at + ring + 0.05);
  }
}

/** Play the clink (unless it's off in Settings). big: the MiCollector (three strikes),
 * force: play it anyway (the test button). */
export function playCoinClink(big = false, force = false): void {
  if (!force && !coinSoundOn()) return;
  const ac = audio();
  if (!ac) return;
  const now = ac.currentTime + 0.02;
  // the high partials rounded off, so it stays gentle
  const soft = ac.createBiquadFilter();
  soft.type = "lowpass";
  soft.frequency.value = 5200;
  const master = ac.createGain();
  master.gain.value = 0.09;
  soft.connect(master).connect(ac.destination);
  strike(ac, soft, now, 1568, 0.55); // G6
  strike(ac, soft, now + 0.11, 2093, 0.45); // C7, a little higher and softer
  if (big) strike(ac, soft, now + 0.24, 2637, 0.4); // E7
}

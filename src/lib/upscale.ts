/** Event to open the bulk upscaler (UpscaleHost, mounted once per window). */
export const UPSCALE_EVENT = "micoll:upscale";

export interface UpscaleTarget {
  rewardId: number;
  /** Its name for the header. */
  label: string;
}

/** Open the bulk upscaler for a reward (Tools ▸ Upscale all pictures). */
export function openUpscale(target: UpscaleTarget) {
  window.dispatchEvent(new CustomEvent(UPSCALE_EVENT, { detail: target }));
}

/** The factors to pick from. */
export const UPSCALE_FACTORS = [2, 3, 4] as const;

const FACTOR_KEY = "micoll.upscaleFactor";

export function savedUpscaleFactor(): number {
  try {
    const n = Number(localStorage.getItem(FACTOR_KEY));
    return (UPSCALE_FACTORS as readonly number[]).includes(n) ? n : 2;
  } catch {
    return 2;
  }
}

export function saveUpscaleFactor(n: number) {
  try {
    localStorage.setItem(FACTOR_KEY, String(n));
  } catch {
    /* only not remembered */
  }
}

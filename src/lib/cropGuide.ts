import { useState } from "react";
import { queuePrefsSync } from "@/lib/prefs";

/**
 * The lines in the crop box of a cover (CoverCropModal): where they stand, as parts of the
 * box. The three figures say where the head ends and how far down the body goes.
 */
export const CROP_GUIDES = [
  { id: "thirds", label: "Thirds", v: [1 / 3, 2 / 3], h: [1 / 3, 2 / 3] },
  { id: "face", label: "Close-up", v: [0.22, 0.78], h: [0.12, 0.7] },
  { id: "bust", label: "Upper body", v: [1 / 3, 2 / 3], h: [0.46, 0.9] },
  { id: "body", label: "Full body", v: [1 / 3, 2 / 3], h: [0.22, 0.94] },
  { id: "center", label: "Center lines", v: [0.5], h: [0.5] },
  { id: "none", label: "No lines", v: [], h: [] },
] as const;

export type CropGuide = (typeof CROP_GUIDES)[number];

const KEY = "micoll.cropGuide";

function saved(): CropGuide {
  let id: string | null = null;
  try {
    id = localStorage.getItem(KEY);
  } catch {
    /* ignore */
  }
  return CROP_GUIDES.find((g) => g.id === id) ?? CROP_GUIDES[0];
}

/** The picked lines, kept for the next cover. */
export function useCropGuide(): [CropGuide, (g: CropGuide) => void] {
  const [guide, setGuide] = useState(saved);
  const pick = (g: CropGuide) => {
    setGuide(g);
    try {
      localStorage.setItem(KEY, g.id);
    } catch {
      /* ignore */
    }
    queuePrefsSync();
  };
  return [guide, pick];
}

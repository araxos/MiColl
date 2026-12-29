/**
 * Where the Holo cards were left through "Go to folder": the page, its scroll and the packs
 * that lay open. The side panel's Holo cards button goes back there. Gone with a restart.
 */
import type { HoloPack } from "@/api/library";
import { startPageAt } from "@/lib/pageScroll";

/** Packs being opened, with the cards that lay open. */
export interface KeptOpening {
  packs: HoloPack[];
  count: number;
  open: string[];
}
interface Spot {
  path: string;
  scroll: number;
  sfw: boolean;
  opening?: KeptOpening;
}
let spot: Spot | null = null;

export const keepCardsSpot = (s: Spot) => {
  spot = s;
};
export const forgetCardsSpot = () => {
  spot = null;
};
/** The packs that lay open there (not after SFW was switched: they may not be on show). */
export const keptOpening = (sfw: boolean): KeptOpening | undefined =>
  spot && spot.path === "/cards" && spot.sfw === sfw ? spot.opening : undefined;

/** The page to go to, it starts at its old scroll. */
export function cardsSpotPath(): string {
  if (!spot) return "/cards";
  startPageAt(spot.path, spot.scroll);
  const { path } = spot;
  // the packs are taken by the page itself
  if (!spot.opening) spot = null;
  return path;
}

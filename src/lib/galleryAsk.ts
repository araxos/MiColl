/** A reward's gallery that should open at one file once its month is there (RewardGrid). */
export interface GalleryAsk {
  month: string;
  reward: string;
  path: string;
}
let ask: (GalleryAsk & { until: number }) | null = null;

export function askGallery(a: GalleryAsk): void {
  ask = { ...a, until: performance.now() + 20_000 };
}
export function galleryAsk(): GalleryAsk | null {
  if (ask && performance.now() > ask.until) ask = null;
  return ask;
}
export function galleryAskDone(): void {
  ask = null;
}

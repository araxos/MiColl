import type { CSSProperties } from "react";
import { BrandMark } from "@/components/BrandMark";

const MAGENTA = "#ff2bd6";
const CYAN = "#00e5ff";
const BLACK = "#07080c";

/**
 * Cyberpunk's logo as a yellow card or pack has it: printed in three inks that slip out of
 * register (cards.css). `delay` = where in the glitch it starts, `flip` = the colours swap sides.
 */
export function InkMark({ live, delay, flip }: { live: boolean; delay: string; flip?: boolean }) {
  return (
    <div data-live={live ? "" : undefined} className="ink-mark" style={{ "--delay": delay } as CSSProperties}>
      <BrandMark solid={flip ? CYAN : MAGENTA} />
      <BrandMark solid={flip ? MAGENTA : CYAN} />
      <BrandMark solid={BLACK} />
      <BrandMark solid={BLACK} />
    </div>
  );
}

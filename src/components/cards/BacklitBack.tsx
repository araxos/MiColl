import { useState } from "react";
import markUrl from "@/assets/cards/back-std-mark.webp";

/**
 * The back of a casual card: the logo in black, light in the theme's two colours behind it.
 * The light goes slowly round the logo (cards.css).
 */
export function BacklitBack({ live }: { live: boolean }) {
  // cards next to each other are not lit from the same side
  const [delay] = useState(() => `${(-Math.random() * 16).toFixed(2)}s`);
  return (
    <div data-skin="std" data-live={live ? "" : undefined} className="hcard-back">
      <div className="hcard-backlight">
        <i style={{ animationDelay: delay }} />
      </div>
      <div className="hcard-backlight hcard-backlight--edge">
        <i style={{ animationDelay: delay }} />
      </div>
      <img src={markUrl} alt="" draggable={false} />
    </div>
  );
}

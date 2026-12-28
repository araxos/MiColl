import { useEffect, useRef, useState } from "react";
import auroraUrl from "@/assets/cards/pack-aurora.webp";
import auroraMarkUrl from "@/assets/cards/pack-aurora-mark.webp";
import silkUrl from "@/assets/cards/pack-silk.webp";
import silkMarkUrl from "@/assets/cards/pack-silk-mark.webp";
import smokeUrl from "@/assets/cards/pack-smoke.webp";
import smokeMarkUrl from "@/assets/cards/pack-smoke-mark.webp";
import stdMarkUrl from "@/assets/cards/pack-std-mark.webp";
import { InkMark } from "@/components/cards/InkMark";
import { addAurora } from "@/lib/aurora";
import type { CardPicture } from "@/lib/cardPaint";
import { addEmberSmoke } from "@/lib/emberSmoke";
import { useCardFx } from "@/lib/fx";
import { markPhase } from "@/lib/markClock";
import { addRoseSilk } from "@/lib/roseSilk";

type Add = typeof addAurora;

/** The prints by theme: what moves, a still picture of it, and the logo on top. */
const PRINTS: Record<string, { add: Add; still: string; mark: string }> = {
  // the logo between northern lights and still water
  iridescent: { add: addAurora, still: auroraUrl, mark: auroraMarkUrl },
  // the logo in black glass, in ruby smoke
  corruptruby: { add: addEmberSmoke, still: smokeUrl, mark: smokeMarkUrl },
  // the logo in dark glass on rose silk
  sakura: { add: addRoseSilk, still: silkUrl, mark: silkMarkUrl },
};

/** The theme has a pack of its own. (the casual ones share one, in their colours) */
export const hasOwnPack = (skin: string) => skin === "cyberpunk" || skin in PRINTS;

function Moving({ add, live }: { add: Add; live: boolean }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const picture = useRef<CardPicture>(null);
  const [drawn, setDrawn] = useState(false);
  useEffect(() => {
    if (!ref.current) return;
    picture.current = add(ref.current, 0);
    setDrawn(!!picture.current);
    return () => {
      picture.current?.stop();
      picture.current = null;
    };
  }, [add]);
  useEffect(() => picture.current?.run(live), [add, live]);
  return <canvas ref={ref} data-drawn={drawn ? "" : undefined} />;
}

function MovingPrint({ skin, live }: { skin: string; live: boolean }) {
  const fx = useCardFx();
  const [calm] = useState(() => window.matchMedia("(prefers-reduced-motion: reduce)").matches);
  const { add, still, mark } = PRINTS[skin];
  return (
    <div className="pack-print">
      <img src={still} alt="" draggable={false} />
      {fx && !calm && <Moving key={skin} add={add} live={live} />}
      <img src={mark} alt="" draggable={false} />
    </div>
  );
}

function InkPrint({ live }: { live: boolean }) {
  // (a pack being cut is two pictures, they have to glitch at the same moment)
  const [delay] = useState(() => markPhase(7000));
  return (
    <div className="pack-print">
      <InkMark live={live} delay={delay} flip />
    </div>
  );
}

/** Casual: black foil, only the logo has the theme's two colours. It glows a little. */
function ColorPrint({ live }: { live: boolean }) {
  const [delay] = useState(() => markPhase(6000));
  return (
    <div className="pack-print">
      <i className="pack-glow" data-live={live ? "" : undefined} style={{ animationDelay: delay }} />
      <i className="pack-mark" />
      <img src={stdMarkUrl} alt="" draggable={false} />
    </div>
  );
}

/** What's printed on the pack. The still picture does where nothing moves. */
export function PackPrint({ skin, live }: { skin: string; live: boolean }) {
  if (skin === "cyberpunk") return <InkPrint live={live} />;
  if (skin === "std") return <ColorPrint live={live} />;
  return <MovingPrint skin={skin} live={live} />;
}

import { useEffect, useRef, useState } from "react";
import windUrl from "@/assets/cards/back-sakura-wind.webp";
import { useCardFx } from "@/lib/fx";
import { addPetalWind } from "@/lib/petalWind";

/** The flying petals. They stay where they are once the card doesn't face the user any more. */
function Wind({ live }: { live: boolean }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const wind = useRef<ReturnType<typeof addPetalWind>>(null);
  useEffect(() => {
    if (!ref.current) return;
    wind.current = addPetalWind(ref.current);
    return () => {
      wind.current?.stop();
      wind.current = null;
    };
  }, []);
  useEffect(() => wind.current?.run(live), [live]);
  return <canvas ref={ref} />;
}

/**
 * The back of a sakura card: the logo made of petals, which the wind carries off on one side
 * (lib/petalWind.ts). Where nothing moves, a picture of the flying ones lies there.
 */
export function PetalBack({ live }: { live: boolean }) {
  const fx = useCardFx();
  const [calm] = useState(() => window.matchMedia("(prefers-reduced-motion: reduce)").matches);
  const moves = live && fx && !calm;
  const [moved, setMoved] = useState(false);
  if (moves && !moved) setMoved(true);
  if (moved && !fx) setMoved(false);
  return (
    <div data-skin="sakura" className="hcard-back">
      {moved ? <Wind live={moves} /> : <img src={windUrl} alt="" draggable={false} />}
    </div>
  );
}

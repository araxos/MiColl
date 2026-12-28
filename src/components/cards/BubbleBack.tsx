import { useEffect, useRef, useState, type CSSProperties } from "react";
import stillUrl from "@/assets/cards/back-bubble.webp";
import { addBubble } from "@/lib/bubble";
import { useCardFx } from "@/lib/fx";

/** The turning film. Only there once the card has faced the user, after that it holds still. */
function Film({ live, seed }: { live: boolean; seed: number }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const bubble = useRef<ReturnType<typeof addBubble>>(null);
  const [drawn, setDrawn] = useState(false);
  useEffect(() => {
    if (!ref.current) return;
    bubble.current = addBubble(ref.current, seed);
    setDrawn(!!bubble.current);
    return () => {
      bubble.current?.stop();
      bubble.current = null;
    };
  }, [seed]);
  useEffect(() => bubble.current?.run(live), [live]);
  return <canvas ref={ref} data-drawn={drawn ? "" : undefined} />;
}

/**
 * The back of an iridescent card: a soap bubble with the logo in it. It floats to and fro
 * and turns (lib/bubble.ts). A picture of it does where nothing moves.
 */
export function BubbleBack({ live }: { live: boolean }) {
  const fx = useCardFx();
  const [calm] = useState(() => window.matchMedia("(prefers-reduced-motion: reduce)").matches);
  const moves = live && fx && !calm;
  const [moved, setMoved] = useState(false);
  if (moves && !moved) setMoved(true);
  if (moved && !fx) setMoved(false);
  // every bubble at its own pace; they all start in the middle
  const [own] = useState(() => {
    const r = () => Math.random();
    return { seed: r() * 40, x: 4.6 + r() * 1.6, y: 3.4 + r() * 1.2, way: r() < 0.5 ? -1 : 1 };
  });
  return (
    <div
      data-skin="iridescent"
      data-float={moved ? (moves ? "on" : "held") : undefined}
      className="hcard-back"
      style={{ "--x": `${own.x.toFixed(2)}s`, "--y": `${own.y.toFixed(2)}s`, "--way": own.way } as CSSProperties}
    >
      <i className="hcard-back-line" />
      <div className="hcard-bubble">
        <div>
          <i className="hcard-bubble-glow" />
          <img src={stillUrl} alt="" draggable={false} />
          {moved && <Film live={moves} seed={own.seed} />}
          <div className="hcard-bubble-mark">
            <i />
          </div>
        </div>
      </div>
    </div>
  );
}

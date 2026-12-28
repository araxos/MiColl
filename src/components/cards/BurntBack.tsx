import { useEffect, useRef, useState, type CSSProperties } from "react";
import fireUrl from "@/assets/cards/back-burnt-fire.webp";
import paperUrl from "@/assets/cards/back-burnt.webp";
import { addBurn } from "@/lib/burn";
import { useCardFx } from "@/lib/fx";

/** The moving fire. Only there once the card has faced the user, after that it holds still. */
function Fire({ live, seed }: { live: boolean; seed: number }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const fire = useRef<ReturnType<typeof addBurn>>(null);
  const [drawn, setDrawn] = useState(false);
  useEffect(() => {
    if (!ref.current) return;
    fire.current = addBurn(ref.current, seed);
    setDrawn(!!fire.current);
    return () => {
      fire.current?.stop();
      fire.current = null;
    };
  }, [seed]);
  useEffect(() => fire.current?.run(live), [live]);
  return <canvas ref={ref} data-drawn={drawn ? "" : undefined} />;
}

/**
 * The back of a Pyre card: the logo burnt through black paper, with the fire behind it
 * (lib/burn.ts), a rim that glows here and there, and sparks. Pictures do where nothing moves.
 */
export function BurntBack({ live }: { live: boolean }) {
  const fx = useCardFx();
  const [calm] = useState(() => window.matchMedia("(prefers-reduced-motion: reduce)").matches);
  const moves = live && fx && !calm;
  const [moved, setMoved] = useState(false);
  if (moves && !moved) setMoved(true);
  if (moved && !fx) setMoved(false);
  // cards next to each other don't burn alike
  const [own] = useState(() => ({ seed: Math.random() * 40, delay: `${(-Math.random() * 20).toFixed(2)}s` }));
  return (
    <div
      data-skin="corruptruby"
      data-burn={moved ? (moves ? "on" : "held") : undefined}
      className="hcard-back"
      style={{ "--delay": own.delay } as CSSProperties}
    >
      <div className="hcard-burn">
        <img src={fireUrl} alt="" draggable={false} />
        {moved && <Fire live={moves} seed={own.seed} />}
      </div>
      <img className="hcard-burn-paper" src={paperUrl} alt="" draggable={false} />
      <div className="hcard-burn">
        <i />
        <i />
      </div>
      <div className="hcard-burn-sparks">
        <i />
      </div>
    </div>
  );
}

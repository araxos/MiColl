import { useEffect, useRef, useState } from "react";
import { addFlare, drawFlares, type FlareKind } from "@/lib/cardFlare";

/**
 * Lights up its parent's place as long as it's there (cardFlare.ts); a FlareLayer has to be
 * mounted to see it.
 */
export function CardFlare({ kind, delay = 0, className = "absolute inset-0" }: { kind: FlareKind; delay?: number; className?: string }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => (ref.current ? addFlare(ref.current, kind, delay) : undefined), [kind, delay]);
  return <div ref={ref} aria-hidden className={`pointer-events-none ${className}`} />;
}

/**
 * Where the light is drawn: behind the cards (first in their stage), or `over` a window
 * they're in, so its edge doesn't cut the light. Not mounted without animations.
 */
export function FlareLayer({ over = false }: { over?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  const [none, setNone] = useState(false);
  useEffect(() => {
    if (!ref.current) return;
    const stop = drawFlares(ref.current, over);
    if (!stop) setNone(true);
    return stop ?? undefined;
  }, [over]);
  // (no WebGL: the cards keep their plain glow)
  return none ? null : <div ref={ref} aria-hidden className="pointer-events-none absolute inset-0" />;
}

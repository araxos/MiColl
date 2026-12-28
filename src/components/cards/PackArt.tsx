import { useState } from "react";
import { BacklitBack } from "@/components/cards/BacklitBack";
import { BubbleBack } from "@/components/cards/BubbleBack";
import { BurntBack } from "@/components/cards/BurntBack";
import { InkMark } from "@/components/cards/InkMark";
import { hasOwnPack, PackPrint } from "@/components/cards/PackPrint";
import { PetalBack } from "@/components/cards/PetalBack";
import { useTf } from "@/lib/i18n";
import { useAccent } from "@/lib/theme";
import { cn } from "@/lib/utils";
import "./cards.css";

/** Which pack and back a theme has. */
export function useCardSkin(): string {
  const accent = useAccent();
  return hasOwnPack(accent) ? accent : "std";
}

/**
 * The pack, in the look of the theme (cards.css). `part` = only the strip that is torn off
 * or what's left of it; "body" and "piece" are cut where --pack-clip says (PackCut.tsx).
 * `live` = its print may move.
 */
export function PackArt({
  part,
  live = false,
  className,
}: {
  part?: "strip" | "rest" | "body" | "piece";
  live?: boolean;
  className?: string;
}) {
  const tf = useTf();
  const skin = useCardSkin();
  return (
    <div data-skin={skin} data-part={part} className={cn("pack", className)}>
      <div className="pack-foil">
        <PackPrint skin={skin} live={live} />
        <div className="pack-title">
          <b>Holo</b>
          <span>{tf("{n} cards", { n: 5 })}</span>
        </div>
        {/* the bag: its shadows, and its light from ahead, from the left and from the right */}
        <i className="pack-shade" />
        <i className="pack-light" />
        <i className="pack-light" />
        <i className="pack-light" />
      </div>
    </div>
  );
}

/** The back of every card. `live` = it faces the user, so it may move. */
export function CardBack({ live = false }: { live?: boolean }) {
  const skin = useCardSkin();
  // cards next to each other don't glitch at the same moment
  const [delay] = useState(() => `${(-Math.random() * 7).toFixed(2)}s`);
  if (skin === "iridescent") return <BubbleBack live={live} />;
  if (skin === "sakura") return <PetalBack live={live} />;
  if (skin === "corruptruby") return <BurntBack live={live} />;
  // cyberpunk: the yellow print, its logo in three inks that slip out of register
  if (skin === "cyberpunk")
    return (
      <div data-skin={skin} className="hcard-back">
        <InkMark live={live} delay={delay} />
      </div>
    );
  return <BacklitBack live={live} />;
}

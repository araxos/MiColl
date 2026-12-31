import { useState, type CSSProperties, type MouseEvent } from "react";
import { motion, useMotionValue } from "framer-motion";
import { Heart, Star } from "lucide-react";
import type { HoloCard as CardData } from "@/api/library";
import { CardFlare } from "@/components/cards/CardFlare";
import { CardBack } from "@/components/cards/PackArt";
import { Cover } from "@/components/Cover";
import { HoloCover } from "@/components/HoloCover";
import { useHideNames } from "@/lib/hideNames";
import { useFavCard } from "@/lib/holoCards";
import { foilSwatch } from "@/lib/holoLook";
import type { HoloFoil } from "@/lib/holoPicture";
import { useT } from "@/lib/i18n";
import { cn } from "@/lib/utils";

/** The colour a rare foil glows in where nothing moves. */
const GLOW: Partial<Record<HoloFoil, string>> = {
  pearl: "rgba(214,190,255,.55)",
  neon: "rgba(0,229,255,.5)",
  blossoms: "rgba(255,140,190,.55)",
  embers: "rgba(255,30,100,.55)",
  gold: "rgba(255,196,70,.75)",
};

/** The foils with a drawn edge, and those with something moving in it (cards.css). */
const EDGED: HoloFoil[] = ["prism", "pearl", "neon", "blossoms", "embers", "gold"];
const FLOWING: HoloFoil[] = ["pearl", "neon", "blossoms", "embers", "gold"];

/**
 * A card: its back until it's turned over, then the picture in its foil. The holo follows
 * the mouse and the card tilts with it.
 */
export function HoloCard({
  card,
  open,
  still = false,
  quiet = false,
  noHeart = false,
  onTurn,
  onOpen,
  onContextMenu,
}: {
  card: CardData;
  open: boolean;
  /** No movement (animations are off). */
  still?: boolean;
  /** In the album: no light around it. */
  quiet?: boolean;
  /** Among the favourite cards: they don't say it on each one. */
  noHeart?: boolean;
  onTurn?: () => void;
  /** A click on the open card. */
  onOpen?: () => void;
  onContextMenu?: (e: MouseEvent) => void;
}) {
  const t = useT();
  const hideNames = useHideNames();
  const [over, setOver] = useState(false);
  const tilt = { rotateX: useMotionValue(0), rotateY: useMotionValue(0), transformPerspective: useMotionValue(0) };
  const fav = useFavCard(card.id) && open && !noHeart;
  const glow = GLOW[card.foil];
  return (
    <div className="relative">
      {open && !quiet && glow && (still ? (
        <div aria-hidden className="hcard-glow" style={{ "--glow": glow } as CSSProperties} />
      ) : (
        card.foil !== "prism" && <CardFlare kind={card.foil} delay={0.28} />
      ))}
      <button
        type="button"
        data-holo-tile=""
        aria-label={open ? card.title ?? undefined : t("Turn the card over")}
        onClick={open ? onOpen : onTurn}
        onContextMenu={onContextMenu}
        onMouseEnter={() => setOver(true)}
        onMouseLeave={() => setOver(false)}
        className={cn(
          "hcard relative block w-full outline-none [perspective:900px] focus-visible:ring-2 focus-visible:ring-white/60",
          open && !onOpen && "cursor-default",
        )}
      >
        <motion.div style={tilt} className="h-full w-full">
          <motion.div
            initial={false}
            animate={{ rotateY: open ? 180 : 0, y: !open && over && !still ? -8 : 0 }}
            transition={still ? { duration: 0 } : { rotateY: { duration: 0.55, ease: [0.3, 0.1, 0.2, 1] }, y: { duration: 0.2 } }}
            className="relative h-full w-full [transform-style:preserve-3d]"
          >
            <div className="absolute inset-0 [backface-visibility:hidden]">
              <CardBack live={!open} />
            </div>
            <div className="absolute inset-0 [backface-visibility:hidden] [transform:rotateY(180deg)]">
              <div
                data-foil={card.foil}
                data-names={hideNames ? "hover" : undefined}
                data-flow={open && (over || !onOpen) ? "" : undefined}
                className="hcard-front"
                style={{ "--foil": foilSwatch(card.foil) } as CSSProperties}
              >
                {/* the Rainbow card has a glass edge: its own picture goes on under it */}
                {card.foil === "prism" && (
                  <div aria-hidden className="hcard-under">
                    <Cover path={card.path} seed={card.title ?? card.id} rounded="rounded-none" />
                    <HoloCover path={card.path} foil={card.foil} on={false} />
                  </div>
                )}
                <div className="hcard-pic">
                  <Cover path={card.path} seed={card.title ?? card.id} rounded="rounded-none" />
                  {/* its still is made while it lies face down */}
                  <HoloCover path={card.path} foil={card.foil} on={open && over} tilt={tilt} />
                  {(card.creator || card.title) && (
                    <div className="hcard-plate text-left">
                      <span className="block truncate">{card.creator}</span>
                      <span className="block truncate text-[.8em] font-normal opacity-80">{card.title}</span>
                    </div>
                  )}
                </div>
                {/* the liquid, the light, the petals or the rays in the edge. In the album it only moves under the mouse */}
                {FLOWING.includes(card.foil) && (
                  <div aria-hidden className="hcard-flow">
                    <i />
                    <i />
                  </div>
                )}
                {EDGED.includes(card.foil) && <div aria-hidden className="hcard-edge" />}
                {/* Ruby fire burns: the white-hot line on top of the glow, and sparks */}
                {card.foil === "embers" && (
                  <>
                    <div aria-hidden className="hcard-flow hcard-core">
                      <i />
                      <i />
                    </div>
                    <div aria-hidden className="hcard-sparks">
                      <i />
                      <i />
                    </div>
                  </>
                )}
              </div>
            </div>
          </motion.div>
        </motion.div>
        {fav && (
          <span
            title={t("Favourite card")}
            className="absolute -left-1.5 -top-1.5 grid h-6 w-6 place-items-center rounded-full bg-[#ffe1e8] text-[#c2184f] shadow-lg"
          >
            <Heart className="h-3.5 w-3.5 fill-current" />
          </span>
        )}
        {open && card.wish && !quiet && (
          <span
            title={t("A wish came true")}
            className="absolute -right-2 -top-2 grid h-8 w-8 place-items-center rounded-full bg-[#fff3c4] text-[#a15f00] shadow-lg"
          >
            <Star className="h-4 w-4 fill-current" />
          </span>
        )}
      </button>
    </div>
  );
}

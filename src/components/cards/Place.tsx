import { useMemo, useState, type MouseEvent } from "react";
import { Star } from "lucide-react";
import type { AlbumPlace } from "@/api/library";
import { HoloCard } from "@/components/cards/HoloCard";
import { Cover } from "@/components/Cover";
import { useT } from "@/lib/i18n";
import { useOnScreen } from "@/lib/onScreen";

/** A place in the album: the card, or an empty sleeve that shows its picture under the mouse. */
export function Place({
  place,
  named,
  onOpen,
  onWish,
  onMenu,
}: {
  place: AlbumPlace;
  /** Say which reward it is. */
  named: boolean;
  onOpen: () => void;
  onWish: () => void;
  onMenu: (e: MouseEvent) => void;
}) {
  const t = useT();
  const [over, setOver] = useState(false);
  const { ref, onScreen } = useOnScreen<HTMLDivElement>();
  // (the page is one creator's, its name would be on every card)
  const card = useMemo(
    () => place.card && { ...place.card, creator: named ? place.card.title : null, title: null },
    [place, named],
  );
  const wished = place.wish != null;
  const peek = onScreen && (over || wished);
  return (
    <div ref={ref} className="aspect-[5/7]">
      {card ? (
        // the cards far away aren't there at all
        onScreen && (
          <div className="relative">
            <HoloCard card={card} open quiet onOpen={onOpen} onContextMenu={onMenu} />
            {wished && (
              <span
                title={t("Wish card")}
                className="absolute -right-1.5 -top-1.5 grid h-6 w-6 place-items-center rounded-full bg-[#fff3c4] text-[#a15f00] shadow-lg"
              >
                <Star className="h-3.5 w-3.5 fill-current" />
              </span>
            )}
          </div>
        )
      ) : (
        <button
          type="button"
          data-full={wished ? "" : undefined}
          aria-pressed={wished}
          title={wished ? t("Remove wish card") : t("As wish card")}
          onClick={onWish}
          onContextMenu={onMenu}
          onMouseEnter={() => setOver(true)}
          onMouseLeave={() => setOver(false)}
          onFocus={() => setOver(true)}
          onBlur={() => setOver(false)}
          className="album-slot album-slot--pick block w-full outline-none"
        >
          <div className="album-slot-in">
            {peek && (
              <div className="album-slot-peek">
                <Cover path={place.path} seed={place.path} size={256} rounded="rounded-none" />
              </div>
            )}
            <Star className={wished ? "album-slot-star fill-current" : "album-slot-star"} />
            {named && <span className="album-slot-name">{place.title}</span>}
          </div>
        </button>
      )}
    </div>
  );
}

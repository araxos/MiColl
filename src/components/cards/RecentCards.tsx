import { useLayoutEffect, useRef, useState } from "react";
import { Heart } from "lucide-react";
import { useNavigate } from "react-router-dom";
import type { HoloCard as CardData } from "@/api/library";
import { HoloCard } from "@/components/cards/HoloCard";
import { Button } from "@/components/ui/Button";
import { useCardMenu, useGoToFolder } from "@/lib/cardMenu";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useFavCards, usePulls } from "@/lib/holoCards";
import { useT } from "@/lib/i18n";
import { useOnScreen } from "@/lib/onScreen";
import { cn } from "@/lib/utils";
import { openCardWindow } from "@/lib/wishes";

/** A pulled card: a click shows its foils, a right-click leads to its folder. */
export function PulledCard({ card, noHeart }: { card: CardData; noHeart?: boolean }) {
  const { ref, onScreen } = useOnScreen<HTMLDivElement>();
  const menu = useCardMenu();
  const goToFolder = useGoToFolder();
  return (
    <div ref={ref} className="aspect-[5/7]">
      {onScreen && (
        <HoloCard
          card={card}
          open
          quiet
          noHeart={noHeart}
          onOpen={() => openCardWindow(card.id, () => void goToFolder(card.path))}
          onContextMenu={(e) => menu(e, card)}
        />
      )}
    </div>
  );
}

const GAP = 16;
const CARD = 112;
const MOST = 10;

/** The last pulled cards in one row, as many as fit. Not there before the first one. */
export function RecentCards({ className }: { className?: string }) {
  const t = useT();
  const navigate = useNavigate();
  const dlg = useDialogTheme();
  const pulls = usePulls(MOST);
  const favs = useFavCards();
  const row = useRef<HTMLDivElement>(null);
  const [fit, setFit] = useState(0);
  const some = !!pulls?.length;
  useLayoutEffect(() => {
    const el = row.current;
    if (!el) return;
    const count = () => setFit(Math.min(MOST, Math.max(1, Math.floor((el.clientWidth + GAP) / (CARD + GAP)))));
    count();
    const ro = new ResizeObserver(count);
    ro.observe(el);
    return () => ro.disconnect();
  }, [some]);
  if (!some) return null;
  return (
    <section className={className}>
      <div className="mb-4 flex items-center gap-2">
        <h2 className="ach-heading mr-auto text-lg font-semibold leading-tight">{t("Recently pulled")}</h2>
        <Button size="sm" variant="outline" className="whitespace-nowrap" onClick={() => navigate("/cards/favorites")}>
          <Heart className={cn("h-3.5 w-3.5", dlg.accentText)} />
          {t("Favourite cards")}
          {!!favs?.length && <span className="tabular-nums opacity-75">{favs.length}</span>}
        </Button>
        <Button size="sm" variant="outline" className="whitespace-nowrap" onClick={() => navigate("/cards/recent")}>
          {t("Show all")}
        </Button>
      </div>
      <div ref={row} className="grid" style={{ gap: GAP, gridTemplateColumns: `repeat(${Math.max(fit, 1)}, minmax(0, 1fr))` }}>
        {pulls!.slice(0, fit).map((p) => (
          <PulledCard key={p.pull} card={p} />
        ))}
      </div>
    </section>
  );
}

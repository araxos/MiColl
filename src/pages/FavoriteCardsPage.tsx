import { Heart } from "lucide-react";
import { useNavigate } from "react-router-dom";
import { PulledCard } from "@/components/cards/RecentCards";
import { HoloIcon } from "@/components/HoloPicture";
import { Layout } from "@/components/Layout";
import { Button } from "@/components/ui/Button";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useFavCards } from "@/lib/holoCards";
import { useT } from "@/lib/i18n";
import { isPremium, useAccent } from "@/lib/theme";
import { useCardSize } from "@/lib/useCardSize";
import { cn } from "@/lib/utils";

/** The favourite cards (right-click on a pulled card), the last added one first. */
export function FavoriteCardsPage({ onLock }: { onLock?: () => void }) {
  const t = useT();
  const navigate = useNavigate();
  const dlg = useDialogTheme();
  const plate = isPremium(useAccent()) ? dlg.panel : "notes-cas-plate";
  const cards = useFavCards();
  const tiles = useCardSize("micoll.favCardSize", 180, 120, 360);

  return (
    <Layout onLock={onLock}>
      <div ref={tiles.ref} className="mx-auto min-h-full max-w-6xl space-y-6 px-6 py-5 2xl:px-10">
        <section className={cn("flex items-center gap-5 px-8 py-5", plate)}>
          <Button variant="outline" onClick={() => navigate("/cards")}>
            <HoloIcon className="h-4 w-4" />
            {t("Holo cards")}
          </Button>
          <h1 className="ach-heading truncate text-xl font-semibold">{t("Favourite cards")}</h1>
          {!!cards?.length && <span className="ach-sub text-sm font-medium tabular-nums">{cards.length}</span>}
        </section>
        {cards?.length === 0 && (
          <section className={cn("flex flex-col items-center gap-3 px-8 py-14 text-center", plate)}>
            <Heart className={cn("h-8 w-8", dlg.accentText)} />
            <p className="ach-sub max-w-md text-sm">
              {t("No favourite cards yet. Right-click a card you pulled to add it.")}
            </p>
          </section>
        )}
        {!!cards?.length && (
          // (Ctrl+wheel resizes them)
          <div className="grid gap-5" style={{ gridTemplateColumns: `repeat(auto-fill, minmax(${tiles.size}px, 1fr))` }}>
            {cards.map((c) => (
              <PulledCard key={c.id} card={c} noHeart />
            ))}
          </div>
        )}
      </div>
    </Layout>
  );
}

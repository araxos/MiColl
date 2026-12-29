import { useLayoutEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import type { HoloPull } from "@/api/library";
import { HoloCard } from "@/components/cards/HoloCard";
import { Button } from "@/components/ui/Button";
import { useCardMenu, useGoToFolder } from "@/lib/cardMenu";
import { usePulls } from "@/lib/holoCards";
import { useT } from "@/lib/i18n";
import { useOnScreen } from "@/lib/onScreen";
import { openCardWindow } from "@/lib/wishes";

/** A pulled card: a click shows its foils, a right-click leads to its folder. */
export function PulledCard({ pull }: { pull: HoloPull }) {
  const { ref, onScreen } = useOnScreen<HTMLDivElement>();
  const menu = useCardMenu();
  const goToFolder = useGoToFolder();
  return (
    <div ref={ref} className="aspect-[5/7]">
      {onScreen && (
        <HoloCard
          card={pull}
          open
          quiet
          onOpen={() => openCardWindow(pull.id, () => void goToFolder(pull.path))}
          onContextMenu={(e) => menu(e, pull.path)}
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
  const pulls = usePulls(MOST);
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
      <div className="mb-4 flex items-center justify-between gap-4">
        <h2 className="ach-heading text-lg font-semibold leading-tight">{t("Recently pulled")}</h2>
        <Button size="sm" variant="outline" onClick={() => navigate("/cards/recent")}>
          {t("Show all")}
        </Button>
      </div>
      <div ref={row} className="grid" style={{ gap: GAP, gridTemplateColumns: `repeat(${Math.max(fit, 1)}, minmax(0, 1fr))` }}>
        {pulls!.slice(0, fit).map((p) => (
          <PulledCard key={p.pull} pull={p} />
        ))}
      </div>
    </section>
  );
}

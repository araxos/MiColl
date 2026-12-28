import { useEffect, useRef, useState } from "react";
import { Pause, Star } from "lucide-react";
import type { CardsStatus } from "@/api/library";
import { useDialogTheme } from "@/lib/dialogTheme";
import { cardsStandStill, wishesCount } from "@/lib/holoCards";
import { useT, useTp } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import "./wishMeter.css";

/** A wish came: so long the bar stays empty before it goes on with the cards after it. */
const HIT_MS = 1500;

/**
 * How many cards it is since the last wish card, and when the next one is due at the
 * latest. The backend counts a pack only once it's turned over (cards.rs), so the bar
 * never tells what's in it.
 */
export function WishMeter({
  status,
  small,
  mute,
  wait = 0,
}: {
  status: CardsStatus;
  small?: boolean;
  /** Only the bar; its words fade in once this goes. */
  mute?: boolean;
  /** So long it takes until a new count shows (ms). */
  wait?: number;
}) {
  const t = useT();
  const tp = useTp();
  const dlg = useDialogTheme();
  const { misses, wishAt: at, wishRises, wishHot, wishesNeeded: need } = status;
  const counts = wishesCount(status);
  const [shown, setShown] = useState(misses);
  const [hit, setHit] = useState(false);
  const before = useRef(misses);
  useEffect(() => {
    const came = misses < before.current;
    before.current = misses;
    if (cardsStandStill()) return setShown(misses);
    const ids = [
      window.setTimeout(() => {
        setHit(came);
        setShown(came ? 0 : misses);
      }, wait),
    ];
    if (came)
      ids.push(
        window.setTimeout(() => {
          setHit(false);
          setShown(misses);
        }, wait + HIT_MS),
      );
    return () => ids.forEach((id) => window.clearTimeout(id));
    // (only a new count starts it)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [misses]);

  if (need === 0) return null;
  const left = Math.max(1, at - shown);
  // it glows once the chance goes up (with the count shown, so not before the cards are turned over)
  const glow = !counts || shown < wishRises ? undefined : shown < wishHot ? "soft" : "hot";
  return (
    <div className={cn("wish-meter w-full", !counts && "wish-meter--off")} data-hit={hit ? "" : undefined} data-glow={glow}>
      <div
        className={cn(
          "wish-meter-words flex flex-wrap items-baseline justify-between gap-x-4",
          small ? "mb-1.5 text-xs" : "mb-2 text-sm",
          mute && "wish-meter-words--mute",
        )}
      >
        <span className="flex items-center gap-2">
          <Star className={cn("self-center", small ? "h-3.5 w-3.5" : "h-4 w-4", dlg.accentText)} />
          <span className={cn("ach-heading font-semibold tabular-nums", small ? "text-sm" : "text-lg leading-none")}>
            {`${shown} / ${at}`}
          </span>
          {small && <span className="ach-sub">{t("Wish cards")}</span>}
          {!counts && (
            <span className="wish-meter-off flex items-center gap-1 px-2 py-0.5 text-[11px] font-semibold">
              <Pause className="h-3 w-3" />
              {t("Paused")}
            </span>
          )}
        </span>
        <span className="ach-sub tabular-nums">
          {hit
            ? t("A wish card came!")
            : !counts
              ? tp("{n} wishes are missing", Math.max(1, need - status.wishes.length))
              : left === 1
                ? t("The next card is a wish card for sure")
                : tp("In {n} cards at the latest", left)}
        </span>
      </div>
      <div
        role="progressbar"
        aria-label={t("Wish cards")}
        aria-valuemin={0}
        aria-valuemax={at}
        aria-valuenow={shown}
        className={cn("wish-bar", small ? "h-2" : "h-3")}
      >
        <div className="wish-bar-fill" data-empty={shown === 0 ? "" : undefined} style={{ width: `${Math.min(100, (shown / at) * 100)}%` }} />
      </div>
    </div>
  );
}

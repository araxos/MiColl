import { Heart, Moon, Sparkles, Star, X } from "lucide-react";
import type { CardsStatus, WishCard } from "@/api/library";
import { Cover } from "@/components/Cover";
import { WishMeter } from "@/components/cards/WishMeter";
import { HelpRow, HelpTip } from "@/components/ui/HelpTip";
import { useHideNames } from "@/lib/hideNames";
import { wishesCount } from "@/lib/holoCards";
import { HOLO_FOILS } from "@/lib/holoPicture";
import { useT, useTf } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { openWishPick, useWishes } from "@/lib/wishes";
import "./cards.css";

export const WISH_PLACES = [0, 1, 2, 3, 4];

/** What is on a wish place: its picture, a wish that rests, or nothing. */
export function WishFace({ wish, resting }: { wish?: WishCard; resting: boolean }) {
  return wish ? (
    <Cover path={wish.path} seed={wish.path} size={256} rounded="rounded-none" />
  ) : resting ? (
    <Moon className="h-5 w-5" />
  ) : (
    <Star className="h-5 w-5" />
  );
}

/** The five wish cards, and how far it is to the next one. */
export function WishBar({ status, className }: { status: CardsStatus | null; className?: string }) {
  const t = useT();
  const tf = useTf();
  const hideNames = useHideNames();
  const { unwish } = useWishes();
  const need = status?.wishesNeeded ?? 5;
  const counts = !!status && wishesCount(status);

  return (
    <section className={cn("flex flex-wrap items-center gap-x-10 gap-y-5", className)}>
      <div className="flex gap-3">
        {WISH_PLACES.map((slot) => {
          const wish = status?.wishes.find((w) => w.slot === slot);
          const resting = !!status?.restingSlots.includes(slot);
          const name = hideNames ? undefined : [wish?.creator, wish?.title].filter(Boolean).join(" · ");
          return (
            <div
              key={slot}
              data-full={wish ? "" : undefined}
              title={
                wish
                  ? name || undefined
                  : resting
                    ? t("This wish rests: its picture is hidden, landscape, of a creator type that isn’t drawn or can’t be reached right now")
                    : t("Free place: click it for the creators’ covers. For any other picture: right-click it")
              }
              className="album-slot album-slot--pick group relative w-20"
            >
              <button
                type="button"
                aria-label={wish || resting ? t("Pick another wish card") : t("Pick a wish card")}
                onClick={() => openWishPick(slot)}
                className="album-slot-in outline-none"
              >
                <WishFace wish={wish} resting={resting} />
              </button>
              {!!wish?.foils && (
                <span className="pointer-events-none absolute inset-x-0 bottom-1.5 mx-auto w-fit rounded-full bg-black/75 px-1.5 text-[11px] font-medium leading-[18px] tabular-nums text-white">
                  {`${wish.foils} / ${HOLO_FOILS.length}`}
                </span>
              )}
              {(wish || resting) && (
                <button
                  type="button"
                  aria-label={t("Remove wish card")}
                  title={t("Remove wish card")}
                  onClick={() => void unwish(slot)}
                  className="absolute right-1 top-1 grid h-5 w-5 place-items-center rounded-full bg-black/75 text-white opacity-0 transition-opacity focus-visible:opacity-100 group-hover:opacity-100"
                >
                  <X className="h-3 w-3" />
                </button>
              )}
            </div>
          );
        })}
      </div>
      <div className="min-w-[15rem] flex-1">
        <p className="ach-heading mb-4 pr-8 text-lg font-semibold leading-tight">
          {t("Wish cards")}
          {need > 0 && (
            <HelpTip label={t("Wish cards")}>
              <HelpRow icon={Sparkles}>
                {counts
                  ? tf("Every card has a 0.3 % chance to be one of them. From card {n} on it goes up.", { n: status.wishRises })
                  : tf("Choose {n} and one of them can be in every pack. Until then the counter rests.", { n: need })}
              </HelpRow>
              <HelpRow icon={Heart}>{t("A wish stays until you have the card in every foil.")}</HelpRow>
            </HelpTip>
          )}
        </p>
        {need === 0 && (
          <p className="ach-sub text-sm">
            {status?.onlyTypes.length
              ? t("You have every card of these creator types in every foil.")
              : t("You have every card in every foil.")}
          </p>
        )}
        {status && <WishMeter status={status} />}
      </div>
    </section>
  );
}

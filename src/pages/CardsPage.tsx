import { useEffect, useRef, useState } from "react";
import { AnimatePresence } from "framer-motion";
import { CalendarDays, FolderInput, Stamp, Trophy } from "lucide-react";
import { Layout } from "@/components/Layout";
import { AlbumShelf } from "@/components/cards/AlbumShelf";
import { PackPress } from "@/components/cards/PackPress";
import { TypePick } from "@/components/cards/TypePick";
import { WishBar } from "@/components/cards/WishBar";
import { PackArt } from "@/components/cards/PackArt";
import { followPointer, letPointerGo, PackOpening } from "@/components/cards/PackOpening";
import { Button } from "@/components/ui/Button";
import { HelpRow, HelpTip } from "@/components/ui/HelpTip";
import type { HoloPack } from "@/api/library";
import { useSfwMode } from "@/lib/contentMode";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useCardsStatus } from "@/lib/holoCards";
import { resolveLanguage, useT, useTf, useTp } from "@/lib/i18n";
import { isPremium, useAccent } from "@/lib/theme";
import { useHoloModels } from "@/lib/useHoloModels";
import { cn } from "@/lib/utils";

/** Holo cards: the packs to open, the wishes and the album. */
export function CardsPage({ onLock, locked }: { onLock?: () => void; locked: boolean }) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const num = (n: number) => n.toLocaleString(resolveLanguage());
  const dlg = useDialogTheme();
  const plate = isPremium(useAccent()) ? dlg.panel : "notes-cas-plate";
  const sfw = useSfwMode();
  const status = useCardsStatus();
  const models = useHoloModels();
  // the packs that lay unfinished when the opening started, else how many are opened at once
  const [opening, setOpening] = useState<{ pending: HoloPack[]; count: number } | null>(null);
  // what lies there may not be on show anymore
  useEffect(() => setOpening(null), [sfw, locked]);
  const albumRef = useRef<HTMLDivElement>(null);

  const ready = !!status && (status.packs > 0 || status.pending.length > 0);
  const start = async (count = 1) => {
    if (!status || !ready || models.loading != null) return;
    // without the models the cards stay flat, but they can be pulled
    try {
      if (await models.ensure()) await models.offerDepth();
    } catch {
      /* no answer: they stay flat for now */
    }
    setOpening({ pending: status.pending, count });
  };

  return (
    <Layout onLock={onLock}>
      <div className="mx-auto max-w-6xl space-y-5 px-6 py-5 2xl:px-10">
        {/* the packs and the press that makes more of them, built alike */}
        <section className={cn("grid grid-cols-[1.2fr_1fr] items-center py-7", plate)}>
          <div className="flex min-w-0 items-center gap-8 px-8 max-[1010px]:gap-5 max-[1010px]:px-6">
            <button
              type="button"
              aria-label={t("Open the pack")}
              onClick={() => void start()}
              onPointerMove={followPointer}
              onPointerLeave={letPointerGo}
              disabled={!ready}
              className={cn(
                "w-40 shrink-0 outline-none transition-transform duration-300 focus-visible:scale-[1.03] max-[1010px]:w-32",
                ready ? "hover:-translate-y-1 hover:scale-[1.03]" : "opacity-45 grayscale",
              )}
            >
              <div className="pack-tilt">
                <PackArt live={ready && !opening} />
              </div>
            </button>
            <div className="min-w-0">
              <p className="ach-heading pr-8 text-2xl font-semibold leading-tight tabular-nums max-[1010px]:text-xl">
                {status ? tp("{n} packs to open", status.packs) : " "}
                <HelpTip label={t("Where packs come from")}>
                  <p className="font-semibold">{t("Where packs come from")}</p>
                  <HelpRow
                    icon={CalendarDays}
                    sub={
                      status &&
                      (status.nextBonus
                        ? tf("From {p} pictures on it’s {n} a day, you have {k}", {
                            p: num(status.nextBonus),
                            n: status.dailyBonus + 1,
                            k: num(status.pictures),
                          })
                        : tf("With {k} pictures you get the most there is", { k: num(status.pictures) }))
                    }
                  >
                    {tp("{n} new packs every day, up to {m} wait for you ({k} now)", status?.dailyBonus ?? 1, {
                      m: status?.dailyMax ?? 5,
                      k: status?.daily ?? 0,
                    })}
                  </HelpRow>
                  <HelpRow icon={Stamp}>{t("One more pack every 6 hours")}</HelpRow>
                  <HelpRow icon={Trophy}>{t("Coins bring packs too, 1 to 5 for every tier")}</HelpRow>
                  <HelpRow icon={FolderInput}>
                    {t("With some luck a reward you import holds one, the more new pictures the likelier")}
                  </HelpRow>
                </HelpTip>
              </p>
              <div className="mt-4 flex flex-wrap items-center gap-2.5">
                <Button
                  variant="primary"
                  onClick={() => void start()}
                  disabled={!ready || models.loading != null}
                >
                  {models.loading != null
                    ? tf("Downloading… {pct}%", { pct: models.loading })
                    : status?.pending.length
                      ? t("Turn the rest over")
                      : t("Open a pack")}
                </Button>
                {status && status.packs > 1 && !status.pending.length && (
                  <Button
                    variant="outline"
                    className="px-3 tabular-nums"
                    title={t("Open 2 packs at once")}
                    aria-label={t("Open 2 packs at once")}
                    onClick={() => void start(2)}
                    disabled={models.loading != null}
                  >
                    ×2
                  </Button>
                )}
                {status && <TypePick status={status} />}
              </div>
            </div>
          </div>
          <PackPress
            status={status}
            className={cn("min-w-0 self-stretch border-l px-8 max-[1010px]:px-6", dlg.divider)}
          />
        </section>

        <WishBar status={status} className={cn("px-8 py-6 max-[1010px]:px-6", plate)} />

        <div ref={albumRef} className="scroll-mt-4">
          <AlbumShelf status={status} />
        </div>
      </div>

      {models.dialog}
      <AnimatePresence>
        {opening && status && (
          <PackOpening
            pending={opening.pending}
            count={opening.count}
            packs={status.packs}
            sfw={sfw}
            status={status}
            onWish={() => {
              setOpening(null);
              albumRef.current?.scrollIntoView({ behavior: "smooth", block: "start" });
            }}
            onClose={() => setOpening(null)}
          />
        )}
      </AnimatePresence>
    </Layout>
  );
}

import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { motion } from "framer-motion";
import { Gem, Heart, Lock, Search } from "lucide-react";
import { useActions } from "@/actions";
import { cardsPolish, cardsShowFoil, type HoloCard as CardData } from "@/api/library";
import { FlareLayer } from "@/components/cards/CardFlare";
import { HoloCard } from "@/components/cards/HoloCard";
import { Button } from "@/components/ui/Button";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useSetFavCard } from "@/lib/cardMenu";
import { cardsNow, cardsStandStill, useFavCard, useMyCards } from "@/lib/holoCards";
import { FOIL_NAMES, foilSwatch } from "@/lib/holoLook";
import { HOLO_FOILS, type HoloFoil } from "@/lib/holoPicture";
import { useHideNames } from "@/lib/hideNames";
import { useT, useTf, useTp } from "@/lib/i18n";
import { useOnScreen } from "@/lib/onScreen";
import { playGold } from "@/lib/packSound";
import { cn } from "@/lib/utils";
import { CARD_WINDOW_EVENT, type CardWindowAsk } from "@/lib/wishes";
import "./cards.css";

const sleep = (ms: number) => new Promise((r) => window.setTimeout(r, ms));

/** A card with its foils and the polish, or all cards to pick one. Mounted once. */
export function CardWindow() {
  const [ask, setAsk] = useState<CardWindowAsk | null>(null);
  useEffect(() => {
    const onAsk = (e: Event) => setAsk((e as CustomEvent<CardWindowAsk>).detail);
    window.addEventListener(CARD_WINDOW_EVENT, onAsk);
    return () => window.removeEventListener(CARD_WINDOW_EVENT, onAsk);
  }, []);
  return ask && <Window ask={ask} onCard={(card) => setAsk({ card })} onClose={() => setAsk(null)} />;
}

function Window({
  ask,
  onCard,
  onClose,
}: {
  ask: CardWindowAsk;
  onCard: (id?: string) => void;
  onClose: () => void;
}) {
  const dlg = useDialogTheme();
  const cards = useMyCards();
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // (nothing for the viewer below)
      e.stopImmediatePropagation();
      if (e.key !== "Escape") return;
      e.preventDefault();
      close.current();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);
  const card = ask.card ? cards?.find((c) => c.id === ask.card) : undefined;
  // hidden meanwhile
  const gone = !!ask.card && !!cards && !card;
  useEffect(() => {
    if (gone) close.current();
  }, [gone]);
  if (!cards || gone) return null;
  return createPortal(
    <div
      className="fixed inset-0 z-[120] flex items-center justify-center bg-black/60 p-4 backdrop-blur-sm"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div data-tauri-drag-region className="absolute inset-x-0 top-0 h-14" />
      <motion.div
        role="dialog"
        aria-modal
        initial={{ opacity: 0, y: 12, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        className={cn("relative max-h-full", card ? "w-[46rem]" : "w-[52rem]", dlg.panel)}
      >
        {card ? (
          <Detail key={card.id} card={card} onPicture={ask.onPicture} onOther={() => onCard()} onClose={onClose} />
        ) : (
          <Picker cards={cards} onPick={onCard} onClose={onClose} />
        )}
      </motion.div>
      {card && !cardsStandStill() && <FlareLayer over />}
    </div>,
    document.body,
  );
}

function Detail({
  card: now,
  onPicture,
  onOther,
  onClose,
}: {
  card: CardData;
  onPicture?: () => void;
  onOther: () => void;
  onClose: () => void;
}) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const dlg = useDialogTheme();
  const hideNames = useHideNames();
  const { showToast } = useActions();
  const fav = useFavCard(now.id);
  const setFav = useSetFavCard();
  const favLabel = fav ? t("Remove from favourite cards") : t("Add to favourite cards");
  const still = cardsStandStill();
  // while it's polished it shows what the animation is at, not what is stored already
  const [held, setHeld] = useState<CardData | null>(null);
  const [open, setOpen] = useState(true);
  const [fresh, setFresh] = useState<HoloFoil | null>(null);
  const card = held ?? now;
  // the list tells the new foil when the card lies open again
  const before = useRef(now);
  const own = open ? card : before.current;
  const left = cardsNow()?.polish ?? 0;
  const full = own.foils.length >= HOLO_FOILS.length;

  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const polish = async () => {
    if (held) return;
    before.current = now;
    setHeld(now);
    setFresh(null);
    setOpen(false);
    try {
      const [foil] = await Promise.all([cardsPolish(now.id), sleep(still ? 0 : 1100)]);
      if (!alive.current) return;
      setHeld({ ...now, foil, foils: [...now.foils, foil] });
      await sleep(still ? 0 : 250);
      setOpen(true);
      setFresh(foil);
      if (foil === "gold") playGold();
      await sleep(still ? 0 : 800);
    } catch (e) {
      setOpen(true);
      showToast({ tone: "error", title: t("The card couldn’t be polished"), problem: `${e}` });
    }
    setHeld(null);
  };
  const show = (foil: HoloFoil) => {
    setFresh(null);
    void cardsShowFoil(now.id, foil).catch((e) =>
      showToast({ tone: "error", title: t("The foil couldn’t be changed"), problem: `${e}` }),
    );
  };

  return (
    <div className="flex gap-8 p-7">
      <div className="relative w-60 shrink-0 self-start">
        <HoloCard card={{ ...card, creator: null, title: null, wish: false }} open={open} still={still} quiet={!fresh} />
        {!open && !still && (
          <div aria-hidden className="hcard-sweep">
            <i />
          </div>
        )}
      </div>
      <div className="flex min-w-0 flex-1 flex-col">
        <div className="flex items-start gap-3">
          <div className="min-w-0 flex-1">
            <h2 className={cn("truncate text-lg font-semibold text-zinc-100", hideNames && "opacity-0 transition-opacity hover:opacity-100")}>
              {card.creator ?? t("Holo card")}
            </h2>
            <p className="truncate text-sm text-zinc-400">{hideNames ? " " : card.title}</p>
          </div>
          <button
            type="button"
            aria-pressed={fav}
            aria-label={favLabel}
            title={favLabel}
            onClick={() => setFav(now.id, !fav)}
            className={cn("grid h-9 w-9 shrink-0 place-items-center", fav ? dlg.controlOn : dlg.control)}
          >
            <Heart className={cn("h-4 w-4", fav && "fill-current")} />
          </button>
        </div>

        <p className="mt-5 text-sm font-semibold text-zinc-100">
          {t("Foils")}
          <span className="ml-2 font-medium tabular-nums text-zinc-400">{`${own.foils.length} / ${HOLO_FOILS.length}`}</span>
        </p>
        <div role="radiogroup" aria-label={t("Foils")} className="mt-2 grid grid-cols-2 gap-2">
          {HOLO_FOILS.map((f) => {
            const has = own.foils.includes(f);
            return (
              <button
                key={f}
                type="button"
                role="radio"
                aria-checked={own.foil === f}
                disabled={!has || !!held}
                title={has ? undefined : t("Not on this card yet")}
                onClick={() => show(f)}
                className={cn(
                  "flex h-9 min-w-0 items-center gap-2 px-2.5 text-left text-[13px]",
                  has && own.foil === f ? dlg.controlOn : dlg.control,
                  !has && "opacity-40",
                )}
              >
                {has ? (
                  <span className="h-4 w-4 shrink-0 rounded-full ring-1 ring-white/30" style={{ background: foilSwatch(f) }} />
                ) : (
                  <Lock className="h-4 w-4 shrink-0" />
                )}
                <span className="truncate">{t(FOIL_NAMES[f])}</span>
              </button>
            );
          })}
        </div>

        <div className={cn("mt-5 p-4", dlg.box)}>
          <div className="flex items-center gap-3">
            <Gem className={cn("h-5 w-5 shrink-0", dlg.accentText)} />
            <p className="min-w-0 flex-1 text-sm font-semibold text-zinc-100">{tp("{n} polishes", left)}</p>
            <Button variant="primary" className={dlg.primary} disabled={full || !left || !!held} onClick={() => void polish()}>
              {t("Polish the card")}
            </Button>
          </div>
          <p aria-live="polite" className="mt-2.5 min-h-10 text-sm text-zinc-300">
            {fresh
              ? `${tf("New: {foil}. The card shows it now.", { foil: t(FOIL_NAMES[fresh]) })}${
                  fresh === "gold" ? ` ${tf("Gold brings another pack (+{n})", { n: 1 })}` : ""
                }`
              : full
                ? t("This card has every foil.")
                : left
                  ? t("Gives the card a random foil it doesn’t have yet, gold with a 1 % chance. The old ones stay.")
                  : t("One is in every 50th pack, and sometimes in others too.")}
          </p>
        </div>

        <div className="mt-auto flex flex-wrap justify-end gap-2 pt-5">
          {left > 0 && (
            <Button variant="ghost" onClick={onOther} disabled={!!held}>
              {t("Another card")}
            </Button>
          )}
          {onPicture && (
            <Button
              variant="outline"
              onClick={() => {
                onClose();
                onPicture();
              }}
            >
              {t("Open picture")}
            </Button>
          )}
          <Button variant="outline" onClick={onClose}>
            {t("Done")}
          </Button>
        </div>
      </div>
    </div>
  );
}

function Picker({ cards, onPick, onClose }: { cards: CardData[]; onPick: (id: string) => void; onClose: () => void }) {
  const t = useT();
  const tp = useTp();
  const dlg = useDialogTheme();
  const [filter, setFilter] = useState("");
  const f = filter.trim().toLowerCase();
  const shown = cards.filter((c) => !f || `${c.creator ?? ""} ${c.title ?? ""}`.toLowerCase().includes(f));
  return (
    <div className="flex max-h-[min(44rem,calc(100vh-2rem))] flex-col p-6">
      <div className="flex flex-wrap items-center gap-4">
        <div className="mr-auto">
          <h2 className="text-base font-semibold text-zinc-100">{t("Which card do you want to polish?")}</h2>
          <p className="mt-0.5 text-sm text-zinc-400">{tp("{n} polishes", cardsNow()?.polish ?? 0)}</p>
        </div>
        <div className={cn("flex h-8 w-52 items-center gap-2 px-2.5", dlg.field)}>
          <Search className="h-3.5 w-3.5 shrink-0 text-zinc-500" />
          <input
            autoFocus
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder={t("Creator or reward…")}
            className="h-full w-full bg-transparent text-sm text-zinc-100 outline-none placeholder:text-zinc-500"
          />
        </div>
      </div>
      <div className="mt-5 min-h-0 flex-1 overflow-y-auto">
        <div className="grid grid-cols-[repeat(auto-fill,minmax(7.5rem,1fr))] gap-4 p-1.5">
          {shown.map((c) => (
            <Mine key={c.id} card={c} onPick={onPick} />
          ))}
        </div>
        {shown.length === 0 && <p className="py-10 text-center text-sm text-zinc-400">{t("No card matches.")}</p>}
      </div>
      <div className="mt-4 flex justify-end">
        <Button variant="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      </div>
    </div>
  );
}

/** A card to pick; one with every foil can't be polished anymore. */
function Mine({ card, onPick }: { card: CardData; onPick: (id: string) => void }) {
  const t = useT();
  const { ref, onScreen } = useOnScreen<HTMLDivElement>();
  const full = card.foils.length >= HOLO_FOILS.length;
  return (
    <div ref={ref} title={full ? t("This card has every foil.") : undefined} className={cn("aspect-[5/7]", full && "opacity-40")}>
      {onScreen && <HoloCard card={card} open quiet onOpen={full ? undefined : () => onPick(card.id)} />}
    </div>
  );
}

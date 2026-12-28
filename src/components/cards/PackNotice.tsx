import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import { useNavigate } from "react-router-dom";
import { achievementsQuiet, cardsGift, CARDS_FOUND_EVENT } from "@/api/library";
import { PackArt } from "@/components/cards/PackArt";
import { useDialogTheme } from "@/lib/dialogTheme";
import { holoCardsOn, useHoloCards } from "@/lib/holoCards";
import { useT, useTp } from "@/lib/i18n";
import { isSafeMode, useSafeMode } from "@/lib/safeMode";
import { isTauri } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useData } from "@/store";

/** Finds close together become one message. */
const GATHER_MS = 600;
/** While the viewer or the screen saver is on, look again this often. */
const WAIT_MS = 3000;
const SHOW_MS = 9000;
const SHOW_GIFT_MS = 20000;
/** The gift comes this long after the start, not in the middle of it. */
const GIFT_AFTER_MS = 2500;

/** Where it sits: over the coins' message and the others in that corner. */
function freeBottom(): number {
  let bottom = 16;
  for (const sel of ["[data-toaster]", ".coin-notice"]) {
    const h = document.querySelector<HTMLElement>(sel)?.offsetHeight ?? 0;
    if (h > 0) bottom += h + 8;
  }
  return bottom;
}

/**
 * The message in the bottom right when an import held booster packs (luck.rs). Like the
 * coins' one it waits while the viewer, the screen saver or the lock screen is up; it
 * doesn't come with the holo cards off or in safe mode (the packs are there anyway).
 * It also tells about the packs given with the release, once.
 */
export function PackNotice({ active }: { active: boolean }) {
  const t = useT();
  const tp = useTp();
  const navigate = useNavigate();
  const { toast: surface, accentText } = useDialogTheme();
  const on = useHoloCards();
  const safe = useSafeMode();
  // (an empty library has nothing to pull yet, the gift is told once it has)
  const filled = useData().artists.length > 0;
  const filledRef = useRef(filled);
  filledRef.current = filled;
  const [packs, setPacks] = useState(0);
  const [gift, setGift] = useState(false);
  const [bottom, setBottom] = useState(16);
  const pending = useRef(0);
  const giftAsked = useRef(false);
  const timer = useRef<number | undefined>(undefined);
  const activeRef = useRef(active);
  activeRef.current = active;
  const giftShown = useRef(false);
  giftShown.current = gift;

  const flush = useCallback(async () => {
    timer.current = undefined;
    const busy =
      !activeRef.current ||
      document.querySelector(".micoll-viewer") !== null ||
      (await achievementsQuiet().catch(() => false));
    if (busy) {
      timer.current = window.setTimeout(() => void flush(), WAIT_MS);
      return;
    }
    const may = holoCardsOn() && !isSafeMode();
    if (may && filledRef.current && !giftAsked.current) {
      giftAsked.current = true;
      const given = await cardsGift().catch(() => 0);
      if (given > 0) {
        setGift(true);
        setPacks(given);
        // (a find waits until this one was read)
        if (pending.current > 0) timer.current = window.setTimeout(() => void flush(), SHOW_GIFT_MS);
        return;
      }
    }
    const found = pending.current;
    pending.current = 0;
    if (found > 0 && may) {
      setGift(false);
      setPacks((n) => (giftShown.current ? found : n + found));
    }
  }, []);

  // the gift, as soon as it may be told
  useEffect(() => {
    if (!isTauri() || !on || safe || !active || !filled || giftAsked.current || timer.current !== undefined) return;
    timer.current = window.setTimeout(() => void flush(), GIFT_AFTER_MS);
  }, [on, safe, active, filled, flush]);

  useEffect(() => {
    if (!isTauri()) return;
    let off: (() => void) | undefined;
    let alive = true;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<number>(CARDS_FOUND_EVENT, (e) => {
          pending.current += e.payload || 0;
          if (timer.current === undefined) timer.current = window.setTimeout(() => void flush(), GATHER_MS);
        }),
      )
      .then((f) => (alive ? (off = f) : f()))
      .catch(() => {});
    return () => {
      alive = false;
      off?.();
      if (timer.current !== undefined) window.clearTimeout(timer.current);
      timer.current = undefined;
    };
  }, [flush]);

  // switched off, locked or in safe mode: gone at once
  useEffect(() => {
    if (!on || safe || !active) setPacks(0);
  }, [on, safe, active]);

  // hides by itself (not while the pointer is on it)
  const hover = useRef(false);
  useLayoutEffect(() => {
    if (packs > 0) setBottom(freeBottom());
  }, [packs]);
  useEffect(() => {
    if (!packs) return;
    let left = gift ? SHOW_GIFT_MS : SHOW_MS;
    let last = performance.now();
    const id = window.setInterval(() => {
      const now = performance.now();
      if (!hover.current) left -= now - last;
      last = now;
      setBottom(freeBottom());
      if (left <= 0) setPacks(0);
    }, 200);
    return () => window.clearInterval(id);
  }, [packs, gift]);

  if (!packs) return null;
  const open = () => {
    setPacks(0);
    navigate("/cards");
  };
  return (
    <div
      className="ach-notice pack-notice pointer-events-auto fixed right-4 z-[200] w-80 max-w-[calc(100vw-2rem)]"
      style={{ bottom }}
      onMouseEnter={() => (hover.current = true)}
      onMouseLeave={() => (hover.current = false)}
    >
      <div
        role="button"
        tabIndex={0}
        onClick={open}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            open();
          }
        }}
        className={cn("relative flex cursor-pointer select-none items-center gap-4 overflow-hidden border border-white/10 p-3", surface)}
      >
        <div className="pack-notice-art relative ml-1 w-12 shrink-0">
          {packs > 1 && (
            <div aria-hidden className="absolute inset-0 origin-bottom rotate-[9deg]">
              <PackArt />
            </div>
          )}
          <div className={cn("relative", packs > 1 && "origin-bottom -rotate-[5deg]")}>
            <PackArt />
          </div>
        </div>
        <div className="min-w-0 flex-1 pr-5">
          <div className="break-words text-sm font-semibold text-zinc-100">{gift ? tp("{n} booster packs for you!", packs) : tp("{n} booster packs found!", packs)}
          </div>
          <div className="mt-0.5 break-words text-xs text-zinc-400">{gift ? t("A gift to start your Holo cards") : t("A lucky find in your import")}
          </div>
          <div className={cn("mt-1 text-[11px] font-medium", accentText)}>{t("Open Holo cards")}</div>
        </div>
        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            setPacks(0);
          }}
          className="absolute right-1.5 top-1.5 rounded-md p-1 text-zinc-500 transition-colors hover:bg-white/10 hover:text-zinc-200"
          title={t("Dismiss")}
        >
          <X className="h-4 w-4" />
        </button>
      </div>
    </div>
  );
}

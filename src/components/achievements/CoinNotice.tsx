import { useCallback, useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import { useNavigate } from "react-router-dom";
import { Coin } from "@/components/achievements/Coin";
import {
  ACHIEVEMENTS_EVENT,
  achievementsQuiet,
  type CoinState,
  type EarnedCoin,
} from "@/api/library";
import { loadAchievements } from "@/lib/achievementsCache";
import { COIN_TEXT, METALS, NAME_IS_TITLE, achievementsOn, packsFor, useAchievementsOn } from "@/lib/achievements";
import { playCoinClink } from "@/lib/coinSound";
import { useDialogTheme } from "@/lib/dialogTheme";
import { holoCardsOn } from "@/lib/holoCards";
import { useT, useTf, useTp } from "@/lib/i18n";
import { isSafeMode } from "@/lib/safeMode";
import { isTauri } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/** Coins reached close together become one message. */
const GATHER_MS = 1200;
/** While the viewer or the screen saver is on, look again this often. */
const WAIT_MS = 3000;
const SHOW_MS = 7000;

interface Shown {
  /** the coins to draw, each at the tier it reached (the highest when it went up twice) */
  coins: CoinState[];
  earned: EarnedCoin[];
}

/**
 * The message in the bottom right when a coin is reached: the coin spins in, several at
 * once are one message ("3 new coins"). It waits while the viewer (pictures, videos,
 * the slideshow), the screen saver or the lock screen is up, and doesn't come at all
 * with the Dock switch off (counting goes on). A click opens the Achievements page.
 */
export function CoinNotice({ active }: { active: boolean }) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const navigate = useNavigate();
  const on = useAchievementsOn();
  const { toast: surface, accentText } = useDialogTheme();
  const [shown, setShown] = useState<Shown | null>(null);
  const [bottom, setBottom] = useState(16);
  const pending = useRef<EarnedCoin[]>([]);
  const timer = useRef<number | undefined>(undefined);
  const activeRef = useRef(active);
  activeRef.current = active;

  const flush = useCallback(async () => {
    timer.current = undefined;
    if (!pending.current.length) return;
    if (!achievementsOn()) {
      pending.current = [];
      return;
    }
    // not over the viewer, the screen saver or the lock screen: look again later
    const busy =
      !activeRef.current ||
      document.querySelector(".micoll-viewer") !== null ||
      (await achievementsQuiet().catch(() => false));
    if (busy) {
      timer.current = window.setTimeout(() => void flush(), WAIT_MS);
      return;
    }
    const earned = pending.current;
    pending.current = [];
    try {
      const all = (await loadAchievements()).coins;
      const top = new Map<string, number>();
      for (const e of earned) top.set(e.coin, Math.max(top.get(e.coin) ?? 0, e.tier));
      const coins = [...top].flatMap(([id, tier]) => {
        const c = all.find((x) => x.id === id);
        return c ? [{ ...c, tier }] : [];
      });
      setShown({ coins, earned });
      if (coins.length) playCoinClink(earned.some((e) => e.coin === "micollector"));
    } catch {
      /* the page shows them anyway */
    }
  }, []);

  useEffect(() => {
    if (!isTauri()) return;
    let off: (() => void) | undefined;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<EarnedCoin[]>(ACHIEVEMENTS_EVENT, (e) => {
          if (!e.payload?.length) return;
          pending.current.push(...e.payload);
          if (timer.current === undefined) timer.current = window.setTimeout(() => void flush(), GATHER_MS);
        }),
      )
      .then((f) => (off = f))
      .catch(() => {});
    return () => {
      off?.();
      if (timer.current !== undefined) window.clearTimeout(timer.current);
    };
  }, [flush]);

  // the Achievements page opens with its coins already there: count them once early
  useEffect(() => {
    if (!isTauri() || !on) return;
    const id = window.setTimeout(
      () =>
        void loadAchievements()
          .then((o) => {
            // counting the library can reach a coin: it gets its message like any other
            if (!o.earned.length) return;
            pending.current.push(...o.earned);
            if (timer.current === undefined) timer.current = window.setTimeout(() => void flush(), GATHER_MS);
          })
          .catch(() => {}),
      3000,
    );
    return () => window.clearTimeout(id);
  }, [on, flush]);

  // switched off in the Dock: gone at once
  useEffect(() => {
    if (!on) setShown(null);
  }, [on]);

  // hides by itself (not while the pointer is on it); sits above the other messages
  const hover = useRef(false);
  useEffect(() => {
    if (!shown) return;
    let left = SHOW_MS;
    let last = performance.now();
    const id = window.setInterval(() => {
      const now = performance.now();
      if (!hover.current) left -= now - last;
      last = now;
      const col = document.querySelector<HTMLElement>("[data-toaster]");
      const h = col?.getBoundingClientRect().height ?? 0;
      setBottom(16 + (h > 0 ? h + 8 : 0));
      if (left <= 0) setShown(null);
    }, 200);
    return () => window.clearInterval(id);
  }, [shown]);

  if (!shown || !on) return null;

  const { coins, earned } = shown;
  const one = earned.length === 1 ? earned[0] : null;
  const crown = earned.some((e) => e.coin === "micollector");
  const rowTitle = (id: string) => {
    const text = COIN_TEXT[id];
    if (!text) return id;
    return NAME_IS_TITLE.has(id) ? text.title : t(text.title);
  };
  let title: string;
  let detail: string;
  if (one && crown) {
    title = "MiCollector!";
    detail = t("All main rows on Holo");
  } else if (one) {
    const c = coins[0];
    const secret = c?.group === "secret";
    title = tf("New coin: {name}", { name: secret ? rowTitle(one.coin) : one.name });
    detail = secret
      ? t("Secret")
      : `${rowTitle(one.coin)} · ${c && c.tiers === 1 ? t("Holo") : t(METALS[Math.min(one.tier, 4) - 1])}`;
  } else {
    title = tf("{n} new coins", { n: earned.length });
    detail = coins.map((c) => (c.group === "secret" ? rowTitle(c.id) : (c.names[c.tier - 1] ?? rowTitle(c.id)))).join(", ");
  }

  const packs =
    holoCardsOn() && !isSafeMode()
      ? earned.reduce((n, e) => n + packsFor(e.tier, coins.find((c) => c.id === e.coin)?.tiers ?? 4), 0)
      : 0;

  const open = () => {
    setShown(null);
    navigate("/achievements");
  };

  return (
    <div
      className="ach-notice coin-notice pointer-events-auto fixed right-4 z-[201] w-80 max-w-[calc(100vw-2rem)]"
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
        title={t("Open Achievements")}
        className={cn("relative flex cursor-pointer select-none items-center gap-3 overflow-hidden border border-white/10 p-3", surface)}
      >
        <div className="flex shrink-0 items-center pl-1">
          {coins.slice(0, 3).map((c, i) => (
            <div
              key={c.id}
              className="ach-notice-coin"
              style={{ marginLeft: i ? "-1.3rem" : 0, animationDelay: `${i * 140}ms`, zIndex: 3 - i }}
            >
              <Coin coin={c} size="sm" bare />
            </div>
          ))}
        </div>
        <div className="min-w-0 flex-1 pr-5">
          <div className="break-words text-sm font-semibold text-zinc-100">{title}</div>
          <div className="mt-0.5 line-clamp-2 break-words text-xs text-zinc-400">{detail}</div>
          <div className={cn("mt-1 text-[11px] font-medium", accentText)}>{packs > 0 ? tp("+{n} booster packs", packs) : t("Open Achievements")}</div>
        </div>
        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            setShown(null);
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

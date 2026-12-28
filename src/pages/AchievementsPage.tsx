import { useCallback, useEffect, useRef, useState } from "react";
import { Trophy } from "lucide-react";
import { Navigate } from "react-router-dom";
import { Layout } from "@/components/Layout";
import { Coin } from "@/components/achievements/Coin";
import { Button } from "@/components/ui/Button";
import { useActions } from "@/actions";
import {
  ACHIEVEMENTS_EVENT,
  ACHIEVEMENTS_LOOKED,
  achievementsCoinSeen,
  achievementsSeen,
  type AchievementsOverview,
  type CoinState,
} from "@/api/library";
import { useSfwMode } from "@/lib/contentMode";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useHoloCards } from "@/lib/holoCards";
import { useT, useTf } from "@/lib/i18n";
import { useSafeMode } from "@/lib/safeMode";
import { isTauri } from "@/lib/tauri";
import { isPremium, useAccent } from "@/lib/theme";
import { cn } from "@/lib/utils";
import { useAchievementsOn } from "@/lib/achievements";
import { cachedAchievements, loadAchievements } from "@/lib/achievementsCache";

/**
 * Achievements: the coins, the MiCollector big on top, then the main rows (they make the
 * MiCollector), the bonus rows and the secret ones. Counting happens in achievements.rs;
 * this page only shows it, and loads again when a coin is reached.
 */
export function AchievementsPage({ onLock }: { onLock?: () => void }) {
  const t = useT();
  const tf = useTf();
  const dlg = useDialogTheme();
  const casual = !isPremium(useAccent());
  const plate = casual ? "notes-cas-plate" : dlg.panel;
  const sfw = useSfwMode();
  const safe = useSafeMode();
  const { showToast } = useActions();
  const on = useAchievementsOn();
  const holoCards = useHoloCards() && !safe;
  // the last overview at once (no empty page while the library is counted), fresh after
  const [data, setData] = useState<AchievementsOverview | null>(cachedAchievements);
  // the first visit shows what was already reached (once: it's marked seen at once)
  const [welcome, setWelcome] = useState(false);
  const toastRef = useRef(showToast);
  toastRef.current = showToast;
  const tRef = useRef(t);
  tRef.current = t;

  const load = useCallback(async () => {
    if (!isTauri()) return;
    try {
      const o = await loadAchievements();
      setData(o);
      // it may have reached coins on the way: the dot looks again
      window.dispatchEvent(new Event(ACHIEVEMENTS_LOOKED));
      if (o.firstVisit) {
        setWelcome(true);
        void achievementsSeen().catch(() => {});
      }
    } catch (e) {
      toastRef.current({ tone: "error", title: tRef.current("Couldn’t load the achievements"), detail: `${e}` });
    }
  }, []);
  useEffect(() => {
    void load();
  }, [load]);
  // a coin reached while the page is open
  useEffect(() => {
    let off: (() => void) | undefined;
    void import("@tauri-apps/api/event")
      .then(({ listen }) => listen(ACHIEVEMENTS_EVENT, () => void load()))
      .then((f) => (off = f))
      .catch(() => {});
    return () => off?.();
  }, [load]);

  // the mouse on a NEW coin: its badge goes (here at once, stored behind)
  const seen = useCallback((id: string) => {
    setData((d) => (d ? { ...d, coins: d.coins.map((c) => (c.id === id ? { ...c, fresh: false } : c)) } : d));
    void achievementsCoinSeen(id).catch(() => {});
  }, []);

  const coins = data?.coins ?? [];
  const of = (g: CoinState["group"]) => coins.filter((c) => c.group === g);
  const crown = of("crown")[0];
  const main = of("main");
  const holo = main.filter((c) => c.tier >= c.tiers).length;
  // every tier counts as a coin: the rows of four, the gold one, the secret ones and the crown
  const total = coins.reduce((n, c) => n + c.tiers, 0);
  const have = coins.reduce((n, c) => n + c.tier, 0);
  // Devotion's creator, not when it's nsfw in SFW or safe mode
  const creator = data?.bestCreator && !((sfw || safe) && data.bestCreatorNsfw) ? data.bestCreator : null;

  const section = (title: string, sub: string, list: CoinState[]) => (
    <section className={cn("ach-section p-5", plate)}>
      <div className="mb-5 flex items-baseline gap-3">
        <h2 className="ach-heading text-base font-semibold">{title}</h2>
        <span className="ach-sub text-xs">{sub}</span>
      </div>
      <div className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] justify-items-center gap-x-4 gap-y-7">
        {list.map((c) => (
          <Coin key={c.id} coin={c} creator={c.id === "devotion" ? creator : null} packs={holoCards} onSeen={() => seen(c.id)} />
        ))}
      </div>
    </section>
  );

  // switched off in the Dock: the page is gone (counting goes on)
  if (!on) return <Navigate to="/" replace />;

  return (
    <Layout onLock={onLock}>
      <div className="ach-page mx-auto max-w-6xl space-y-5 px-6 py-5 2xl:px-10">
        {crown && (
          <section className={cn("ach-section ach-crown flex flex-wrap items-center gap-8 p-6", plate)}>
            <Coin coin={crown} size="lg" bare onSeen={() => seen(crown.id)} />
            <div className="min-w-[14rem] flex-1 space-y-2">
              <p className="ach-heading text-lg font-semibold">MiCollector</p>
              <p className="ach-sub text-sm">{t("Bring all main rows to Holo.")}</p>
              <p className="ach-sub text-sm tabular-nums">
                {tf("{n} of {m} rows on Holo", { n: holo, m: main.length })}
              </p>
              {holoCards && <p className="ach-sub text-sm">{t("Every tier brings booster packs: Bronze 1, Silver 2, Gold 3 and the last one 5.")}</p>}
              {/* what the MiCollector does is still open: a placeholder until then */}
              {crown.tier > 0 && <p className={cn("text-sm font-medium", dlg.accentText)}>{t("Your reward is coming soon.")}</p>}
            </div>
            {/* how many coins there are (the title bar already says "Achievements") */}
            <div className="ml-auto flex flex-col items-end gap-1 pr-2 text-right">
              <Trophy className={cn("h-5 w-5", dlg.accentText)} />
              <p className="ach-heading text-3xl font-semibold tabular-nums leading-none">
                {have}
                <span className="ach-sub text-base font-medium"> / {total}</span>
              </p>
              <p className="ach-sub text-xs">{t("Coins")}</p>
            </div>
          </section>
        )}

        {main.length > 0 && section(t("Main rows"), t("They make the MiCollector"), main)}
        {of("bonus").length > 0 && section(t("Bonus"), t("Not needed for the MiCollector"), of("bonus"))}
        {of("secret").length > 0 && section(t("Secret"), t("Found by doing"), of("secret"))}
      </div>
      {welcome && data && (
        <Welcome coins={coins.filter((c) => c.tier > 0)} have={have} plate={plate} onClose={() => setWelcome(false)} />
      )}
    </Layout>
  );
}

/** The first visit: the coins already reached pop in one by one, the number counts up. */
function Welcome({
  coins,
  have,
  plate,
  onClose,
}: {
  coins: CoinState[];
  have: number;
  plate: string;
  onClose: () => void;
}) {
  const t = useT();
  const tf = useTf();
  const dlg = useDialogTheme();
  const [n, setN] = useState(0);
  const shown = coins.slice(0, 12);
  useEffect(() => {
    if (document.documentElement.dataset.animations === "off" || have === 0) {
      setN(have);
      return;
    }
    const start = performance.now();
    const ms = Math.min(1600, 300 + have * 60);
    let raf = 0;
    const step = (now: number) => {
      const p = Math.min(1, (now - start) / ms);
      setN(Math.round(have * (1 - (1 - p) ** 3)));
      if (p < 1) raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [have]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  return (
    <div className="ach-welcome fixed inset-0 z-40 flex items-center justify-center bg-black/55 p-6 backdrop-blur-sm" onClick={onClose}>
      <div
        role="dialog"
        aria-modal
        className={cn("ach-welcome-panel w-full max-w-xl space-y-5 p-7 text-center", plate)}
        onClick={(e) => e.stopPropagation()}
      >
        <p className="ach-heading text-2xl font-semibold tabular-nums">
          {have > 0 ? tf("You already have {n} coins", { n }) : t("Your first coins are waiting")}
        </p>
        {shown.length > 0 && (
          <div className="flex flex-wrap items-center justify-center gap-3">
            {shown.map((c, i) => (
              <div key={c.id} className="ach-welcome-coin" style={{ animationDelay: `${300 + i * 110}ms` }}>
                <Coin coin={c} size="sm" bare />
              </div>
            ))}
            {coins.length > shown.length && (
              <span className="ach-sub text-sm font-semibold">+{coins.length - shown.length}</span>
            )}
          </div>
        )}
        <p className="ach-sub text-sm">{t("Collect coins by using MiColl. Click a coin to turn it.")}</p>
        <Button variant="primary" onClick={onClose} className={dlg.primary}>
          {t("Let's go")}
        </Button>
      </div>
    </div>
  );
}

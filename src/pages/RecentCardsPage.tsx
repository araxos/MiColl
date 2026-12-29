import { useEffect, useMemo } from "react";
import { useNavigate } from "react-router-dom";
import type { HoloPull } from "@/api/library";
import { PulledCard } from "@/components/cards/RecentCards";
import { HoloIcon } from "@/components/HoloPicture";
import { Layout } from "@/components/Layout";
import { Button } from "@/components/ui/Button";
import { useDialogTheme } from "@/lib/dialogTheme";
import { usePulls } from "@/lib/holoCards";
import { resolveLanguage, useT } from "@/lib/i18n";
import { isPremium, useAccent } from "@/lib/theme";
import { cn } from "@/lib/utils";

const MOST = 500;

const dayOf = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();

/** The cards that were pulled last, day by day. */
export function RecentCardsPage({ onLock }: { onLock?: () => void }) {
  const t = useT();
  const navigate = useNavigate();
  const dlg = useDialogTheme();
  const plate = isPremium(useAccent()) ? dlg.panel : "notes-cas-plate";
  const pulls = usePulls(MOST);
  useEffect(() => {
    // (everything hidden meanwhile)
    if (pulls && !pulls.length) navigate("/cards", { replace: true });
  }, [pulls, navigate]);

  const days = useMemo(() => {
    const out: { day: number; pulls: HoloPull[] }[] = [];
    for (const p of pulls ?? []) {
      const day = dayOf(new Date(p.at * 1000));
      const last = out[out.length - 1];
      if (last?.day === day) last.pulls.push(p);
      else out.push({ day, pulls: [p] });
    }
    return out;
  }, [pulls]);
  const now = new Date();
  const name = (day: number) => {
    const d = new Date(day);
    if (day === dayOf(now)) return t("Today");
    if (day === new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1).getTime()) return t("Yesterday");
    return d.toLocaleDateString(resolveLanguage(), {
      day: "numeric",
      month: "long",
      year: d.getFullYear() === now.getFullYear() ? undefined : "numeric",
    });
  };

  return (
    <Layout onLock={onLock}>
      <div className="mx-auto max-w-6xl space-y-6 px-6 py-5 2xl:px-10">
        <section className={cn("flex items-center gap-5 px-8 py-5", plate)}>
          <Button variant="outline" onClick={() => navigate("/cards")}>
            <HoloIcon className="h-4 w-4" />
            {t("Holo cards")}
          </Button>
          <h1 className="ach-heading truncate text-xl font-semibold">{t("Recently pulled")}</h1>
        </section>
        {days.map((d) => (
          <section key={d.day} className="album-group">
            <h2 className="ach-heading album-head mb-3 flex items-baseline gap-3 text-sm font-semibold">
              {name(d.day)}
              <span className="ach-sub text-xs font-medium tabular-nums">{d.pulls.length}</span>
            </h2>
            <div className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-4">
              {d.pulls.map((p) => (
                <PulledCard key={p.pull} pull={p} />
              ))}
            </div>
          </section>
        ))}
      </div>
    </Layout>
  );
}

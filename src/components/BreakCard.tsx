import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { motion } from "framer-motion";
import { useParams } from "react-router-dom";
import { CalendarRange, Coffee, FolderOpen, Pencil, RotateCcw, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/Button";
import { BreakPickFields, breakPickBounds, monthIndex, type BreakPick } from "@/components/BreakPick";
import type { MenuItem } from "@/components/ContextMenu";
import { useActions } from "@/actions";
import { useLibraryActions } from "@/store";
import * as api from "@/api/library";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useAccent } from "@/lib/theme";
import { useMonthsShort, useT, useTf, useTp } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import type { Month } from "@/types";

/**
 * A break: one month, or several months in a row shown as one card ("Mar – Dec"). A break
 * over the turn of a year has a card in each year that says where it goes on. A click
 * opens its menu (a break has nothing to open): change it, unmark it, delete it.
 */
export function BreakCard({
  shown,
  run,
  calendar,
  platform,
  label,
  onRename,
}: {
  /** the months of this card (this year's part of the break), oldest first */
  shown: Month[];
  /** the whole break, also its months in other years, oldest first */
  run: Month[];
  /** real calendar months: the break can be changed to another month or a period */
  calendar: boolean;
  /** the platform to make new break months on (null = no platform) */
  platform: string | null;
  /** the card's name when it isn't a calendar month (custom style) */
  label?: string;
  /** custom style: the card has a name to change */
  onRename?: (month: Month) => void;
}) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const months = useMonthsShort();
  const { openMenu, requestDelete, backed } = useActions();
  const { refresh } = useLibraryActions();
  const accent = useAccent();
  const [editing, setEditing] = useState(false);
  // break cards are only on a creator page, so the route gives us the creator
  const { artistId } = useParams<{ artistId: string }>();
  const first = shown[0];
  const last = shown[shown.length - 1];
  const start = run[0];
  const end = run[run.length - 1];
  const name = (m: Month) => (m.month != null ? (months[m.month - 1] ?? String(m.month)) : m.label);
  const when = (m: Month) => `${name(m)} ${m.year}`;
  // the card's own months: "Mar – Dec" (one month: "Mar")
  const title = calendar ? (shown.length > 1 ? `${name(first)} – ${name(last)}` : name(first)) : (label ?? first.label);
  // where it goes on in another year
  const before = calendar && start.year !== first.year;
  const after = calendar && end.year !== last.year;
  const onward = before && after
    ? `${when(start)} – ${when(end)}`
    : after
      ? tf("until {when}", { when: when(end) })
      : before
        ? tf("since {when}", { when: when(start) })
        : null;
  // the whole break ("Mar 2021 – Feb 2022"), with its length on the tooltip
  const span = calendar ? (run.length > 1 ? `${when(start)} – ${when(end)}` : when(start)) : (label ?? first.label);
  const whole = calendar && run.length > 1 ? `${span} · ${tp("{n} months", run.length, { n: run.length })}` : span;

  const menuItems = (): MenuItem[] => {
    const items: MenuItem[] = [];
    if (calendar && artistId) {
      items.push({
        label: t("Change break"),
        icon: <CalendarRange className="h-4 w-4" />,
        onClick: () => setEditing(true),
      });
    }
    if (onRename && run.length === 1) {
      items.push({ label: t("Rename"), icon: <Pencil className="h-4 w-4" />, onClick: () => onRename(first) });
    }
    if (run.length === 1) {
      items.push({
        label: t("Show in Explorer"),
        icon: <FolderOpen className="h-4 w-4" />,
        onClick: () => void api.revealPeriod(first.id),
        copyPath: () => api.folderPathOf("period", first.id),
      });
    }
    items.push(
      {
        // the months stay, as empty months
        label: t("Unmark skipped (break)"),
        icon: <RotateCcw className="h-4 w-4" />,
        onClick: () =>
          void Promise.all(run.map((m) => api.setPeriodSkipped(m.id, false))).then(() => refresh()),
      },
      {
        label: t("Delete break"),
        icon: <Trash2 className="h-4 w-4" />,
        danger: true,
        onClick: () =>
          requestDelete(
            run.length > 1
              ? { title: span, periodIds: run.map((m) => m.id) }
              : { title: first.label, periodId: first.id },
          ),
      },
    );
    return items;
  };

  const showMenu = (e: React.MouseEvent<HTMLButtonElement>) => {
    if (!backed) return;
    // from the keyboard there's no mouse spot: the menu goes under the card
    if (e.detail === 0 && e.clientX === 0 && e.clientY === 0) {
      const r = e.currentTarget.getBoundingClientRect();
      const at = { clientX: r.left + 8, clientY: r.bottom - 8, shiftKey: false, preventDefault: () => {} };
      openMenu(at as unknown as React.MouseEvent, menuItems());
      return;
    }
    openMenu(e, menuItems());
  };

  // the card follows the theme: cup color and the dashed rim
  const cyber = accent === "cyberpunk";
  const sakura = accent === "sakura";
  const irid = accent === "iridescent";
  const ruby = accent === "corruptruby";
  const cupColor = cyber
    ? "text-[#fcee0a]"
    : sakura
      ? "text-pink-300"
      : irid
        ? "text-violet-200"
        : ruby
          ? "text-[#ff7aa8]"
          : "text-brand-300";
  const cupGlow = cyber
    ? "drop-shadow-[0_0_7px_rgba(252,238,10,0.8)]"
    : sakura
      ? "drop-shadow-[0_0_6px_rgba(244,114,182,0.55)]"
      : irid
        ? "drop-shadow-[0_0_7px_rgba(196,181,253,0.7)]"
        : ruby
          ? "drop-shadow-[0_0_6px_rgba(255,20,100,0.75)]"
          : "";
  // iridescent: slow hue shimmer on the cup
  const cupStyle = irid ? { animation: "micoll-iri-mark 6s ease-in-out infinite" } : undefined;
  const rim = cyber
    ? "rounded-none border-[#fcee0a]/35"
    : sakura
      ? "rounded-xl border-pink-300/30"
      : irid
        ? "rounded-xl border-white/20 backdrop-blur"
        : ruby
          ? "rounded-xl border-[#ff7aa8]/35"
          : "rounded-xl border-zinc-700";
  const onwardInk = cyber
    ? "text-[#8ff3ff]"
    : sakura
      ? "text-pink-200/80"
      : irid
        ? "text-violet-100/80"
        : ruby
          ? "text-[#ffd6e4]/80"
          : "text-brand-200/80";

  return (
    <>
      <motion.button
        whileHover={{ y: -3 }}
        whileTap={{ scale: 0.98 }}
        transition={{ type: "spring", stiffness: 400, damping: 28 }}
        onClick={showMenu}
        onContextMenu={showMenu}
        data-kbd-tile
        data-break-card
        data-drop-year={first.year ?? undefined}
        data-drop-month={first.month ?? undefined}
        title={tf("Break: {when}", { when: whole })}
        aria-haspopup="menu"
        className={cn(
          "group relative flex h-full flex-col overflow-hidden border border-dashed bg-zinc-900/60 text-left outline-none focus-visible:ring-2 focus-visible:ring-brand-500",
          rim,
        )}
      >
        {/* square like a month card's cover, so a row of breaks is as high as one of months */}
        <div className="relative flex aspect-square w-full grow items-center justify-center bg-[repeating-linear-gradient(135deg,theme(colors.zinc.800/.5)_0_10px,transparent_10px_20px)] px-2">
          <div className="flex flex-col items-center gap-1.5">
            <Coffee className={cn("h-8 w-8", cupColor, cupGlow)} style={cupStyle} />
            <span className="text-[11px] font-medium uppercase tracking-wide text-zinc-400">{t("Break")}</span>
          </div>
        </div>
        {/* one height for every break card, so the cup sits at the same spot with or
            without the "since …" line. Long words wrap */}
        {/* as high as a month card's footer (38-40 px), so the card has its size */}
        <div className="flex h-[38px] shrink-0 flex-col items-center justify-center overflow-hidden px-2 text-center">
          <div className="text-balance break-words text-sm font-semibold leading-tight text-zinc-300">{title}</div>
          {onward && (
            <div className={cn("mt-0.5 text-balance break-words text-[11px] font-medium leading-tight", onwardInk)}>
              {onward}
            </div>
          )}
        </div>
      </motion.button>
      {editing && artistId && (
        <BreakDialog run={run} platform={platform} artistId={artistId} onClose={() => setEditing(false)} />
      )}
    </>
  );
}

/** "Change break": another month, or a period. Months that leave the break are deleted. */
function BreakDialog({
  run,
  platform,
  artistId,
  onClose,
}: {
  run: Month[];
  platform: string | null;
  artistId: string;
  onClose: () => void;
}) {
  const t = useT();
  const tf = useTf();
  const dlg = useDialogTheme();
  const { showToast } = useActions();
  const { refresh } = useLibraryActions();
  const start = run[0];
  const end = run[run.length - 1];
  const [pick, setPick] = useState<BreakPick>({
    range: run.length > 1,
    fromYear: String(start.year ?? ""),
    fromMonth: String(start.month ?? 1),
    toYear: String(end.year ?? ""),
    toMonth: String(end.month ?? 1),
  });
  const [busy, setBusy] = useState(false);
  const bounds = breakPickBounds(pick);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [busy, onClose]);

  const save = async () => {
    if (!bounds) return;
    setBusy(true);
    try {
      // the new months first, so nothing is lost when that fails
      const res = await api.addBreakRange(artistId, platform, bounds.from, bounds.to);
      const lo = monthIndex(bounds.from.year, bounds.from.month);
      const hi = monthIndex(bounds.to.year, bounds.to.month);
      const gone = run.filter((m) => {
        const at = monthIndex(m.year ?? 0, m.month ?? 0);
        return at < lo || at > hi;
      });
      for (const m of gone) await api.deletePeriod(m.id, true);
      if (res.taken.length) {
        showToast({
          tone: "warn",
          title: t("Some months already have rewards"),
          detail: tf("They stay as they are: {months}", { months: res.taken.join(", ") }),
        });
      }
      onClose();
    } catch (e) {
      showToast({ tone: "error", title: t("Couldn’t change the break"), detail: `${e}` });
    } finally {
      setBusy(false);
      await refresh();
    }
  };

  return createPortal(
    <div
      className="fixed inset-0 z-[120] flex items-center justify-center bg-black/60 p-4 backdrop-blur-sm"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && !busy) onClose();
      }}
    >
      <motion.div
        initial={{ opacity: 0, y: 12, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        role="dialog"
        aria-label={t("Change break")}
        className={cn("w-[20rem] max-w-full p-5", dlg.panel)}
      >
        <div className="mb-4 flex items-start gap-3">
          <div className={cn("flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-white/5", dlg.accentText)}>
            <Coffee className="h-5 w-5" />
          </div>
          <div className="min-w-0">
            <h2 className="text-base font-semibold text-zinc-100">{t("Change break")}</h2>
            <p className="mt-1 text-xs text-zinc-400">{t("One month or a whole period. Months with rewards stay as they are.")}</p>
          </div>
        </div>
        <BreakPickFields value={pick} onChange={setPick} />
        <div className="mt-5 flex justify-end gap-2">
          <Button variant="ghost" size="sm" disabled={busy} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            variant="primary"
            size="sm"
            className={dlg.primary}
            disabled={busy || !bounds}
            onClick={() => void save()}
          >
            {t("Save")}
          </Button>
        </div>
      </motion.div>
    </div>,
    document.body,
  );
}

import { memo, useCallback, useMemo, useRef, useState } from "react";
import { useParams } from "react-router-dom";
import { motion } from "framer-motion";
import { Check, FolderOpen, Trash2, RotateCcw, Coffee, BadgeCheck, CopyCheck, RefreshCw, HardDrive, DatabaseBackup, Sparkle, CalendarRange, Pencil, Layers, Info, Share2 } from "lucide-react";
import { open as openFolderDialog } from "@tauri-apps/plugin-dialog";
import { MonthDetails } from "@/components/MonthDetails";
import { ShareSheet } from "@/components/ShareSheet";
import { SharePhoneModal } from "@/components/SharePhoneModal";
import { MegaUploadModal } from "@/components/MegaUploadModal";
import { AnimatePresence } from "framer-motion";
import { TierDialog } from "@/components/TierDialog";
import { creatorTiers, tierLabel } from "@/lib/tier";
import { ACCESS_KINDS, accessLabel, accessMenu, type Access } from "@/lib/access";
import { CircleDollarSign } from "lucide-react";
import { useData } from "@/store";
import { SakuraBlossomIcon } from "@/lib/classIcons";
import { openDuplicates } from "@/lib/duplicates";
import { RubyCheckMark, RubyEmbers } from "@/components/RubyCardFrame";
import { MonthMosaic } from "@/components/MonthMosaic";
import { Cover } from "@/components/Cover";
import { ProgressRing } from "@/components/ui/ProgressRing";
import { useActions } from "@/actions";
import { useAccent } from "@/lib/theme";
import { setVerifiedMark, useVerifiedMark } from "@/lib/verifiedMark";
import { useFx } from "@/lib/fx";
import type { MenuItem } from "@/components/ContextMenu";
import { useLibraryActions } from "@/store";
import {
  setPeriodPreview,
  setPeriodSkipped,
  setPeriodSpan,
  setPeriodTier,
  setPeriodAccess,
  revealPeriod,
  folderPathOf,
  sdMark,
  sdBackupDrop,
  exportFiles,
} from "@/api/library";
import { SdBadge, type SdState } from "@/components/SdBadge";
import { cn } from "@/lib/utils";
import { useT, useTf, useTp } from "@/lib/i18n";
import { type Month, monthCompleteness, monthOwnedCount, ownRewards } from "@/types";


/** The month tier dialog, with the creator's tiers on the month's platform. */
function MonthTierDialog({ month, artistId, onClose }: { month: Month; artistId?: string; onClose: () => void }) {
  const t = useT();
  const tf = useTf();
  const { artists } = useData();
  const { refresh } = useLibraryActions();
  const { showToast } = useActions();
  const [busy, setBusy] = useState(false);
  const artist = artists.find((a) => a.id === artistId);
  const save = async (tier: string | null) => {
    setBusy(true);
    try {
      await setPeriodTier(month.id, tier);
      showToast({
        tone: "success",
        title: tier ? tf("Month tier set: {tier}", { tier: tierLabel(tier, tf) }) : t("Month tier removed"),
        detail: tier ? t("Rewards with their own tier keep it.") : undefined,
      });
      onClose();
      await refresh();
    } catch (e) {
      showToast({ tone: "error", title: t("Couldn’t set the tier"), detail: `${e}` });
    } finally {
      setBusy(false);
    }
  };
  return (
    <TierDialog
      count={month.rewards.filter((r) => !r.collabFrom).length}
      current={month.tier ?? null}
      suggestions={creatorTiers(artist, month.platform)}
      busy={busy}
      onSave={(tier) => void save(tier)}
      onCancel={onClose}
    />
  );
}

function MonthCardBase({
  month,
  onOpen: onOpenMonth,
  hideYear = false,
  onRename,
  onDialog,
}: {
  month: Month;
  /** Called with the month id. One function for the whole grid so memo works. */
  onOpen: (monthId: string) => void;
  /** Remove the year from the label (the section heading already shows it). */
  hideYear?: boolean;
  /** Custom style: the card has a name to change. */
  onRename?: (month: Month) => void;
  /** Opens one of the card's dialogs (MonthCardWithDialogs holds them). */
  onDialog: (kind: MonthDialog) => void;
}) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const { openMenu, requestDelete, backed, rescanMonth, bringBackFromSd, showToast } =
    useActions();
  const { refresh } = useLibraryActions();
  const onOpen = () => onOpenMonth(month.id);
  // month cards are only on a creator page, so the route gives us the artist
  const { artistId } = useParams<{ artistId: string }>();

  // ── mouse holo (iridescent template cards) ──
  // the mouse sets CSS variables for a 3D tilt + glare (throttled with rAF).
  // Off with reduced motion.
  const sceneRef = useRef<HTMLButtonElement | null>(null);
  const rafRef = useRef<number | null>(null);
  const ptrRef = useRef({ x: 50, y: 50 });
  const reduceMotion =
    typeof window !== "undefined" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const onHoloMove = useCallback(
    (e: React.PointerEvent) => {
      if (reduceMotion) return;
      const el = sceneRef.current;
      if (!el) return;
      const r = el.getBoundingClientRect();
      ptrRef.current.x = Math.max(0, Math.min(100, ((e.clientX - r.left) / r.width) * 100));
      ptrRef.current.y = Math.max(0, Math.min(100, ((e.clientY - r.top) / r.height) * 100));
      if (rafRef.current == null) {
        rafRef.current = requestAnimationFrame(() => {
          rafRef.current = null;
          const node = sceneRef.current;
          if (!node) return;
          const { x, y } = ptrRef.current;
          const tilt = 9;
          node.style.setProperty("--px", `${x.toFixed(1)}%`);
          node.style.setProperty("--py", `${y.toFixed(1)}%`);
          node.style.setProperty("--rx", `${(((50 - y) / 50) * tilt).toFixed(2)}deg`);
          node.style.setProperty("--ry", `${(((x - 50) / 50) * tilt).toFixed(2)}deg`);
          node.style.setProperty("--active", "1");
        });
      }
    },
    [reduceMotion],
  );
  const onHoloLeave = useCallback(() => {
    const node = sceneRef.current;
    if (rafRef.current != null) {
      cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    }
    if (!node) return;
    node.style.setProperty("--active", "0");
    node.style.setProperty("--rx", "0deg");
    node.style.setProperty("--ry", "0deg");
    node.style.setProperty("--px", "50%");
    node.style.setProperty("--py", "50%");
  }, []);

  const owned = monthOwnedCount(month);
  const state = monthCompleteness(month);
  // under a "2026" heading: "2026-04" -> "04", multi-year spans keep the full label
  const label = (() => {
    if (!hideYear || month.year == null || month.yearName) return month.label;
    const stripped = month.label.replace(new RegExp(`^${month.year}[-\\s]?`), "");
    if (stripped === month.label) return month.label; // didn't start with this year
    const m = /^(\d{1,2})$/.exec(stripped);
    return m ? String(Number(m[1])).padStart(2, "0") : stripped;
  })();
  // released count / % only with a template
  const tracked = month.officialTotal != null;
  const pct = tracked && month.officialTotal! > 0 ? owned / month.officialTotal! : 0;
  const skipped = month.skipped;
  // a month with only borrowed collabs counts as empty for this creator
  const own = ownRewards(month);
  const empty = own.length === 0;
  // mosaic uses the creator's own covers (collab-only months use the borrowed ones).
  // Extras are left out, unless the month has nothing else.
  const pool = own.length > 0 ? own : month.rewards;
  const feature = pool.filter((r) => !r.isExtra);
  const mosaic = feature.length > 0 ? feature : pool;

  // MiSD state of the month's rewards (marker + menu), no borrowed collabs
  const sdOwned = own.filter((r) => r.status === "owned");
  const sdOn = sdOwned.filter((r) => r.sdVolume);
  const sdQueued = sdOwned.filter((r) => !r.sdVolume && r.sdMarked).length;
  const sdBackedUp = sdOwned.filter((r) => !r.sdVolume && r.sdBackup);
  const sdBackupQueued = sdOwned.filter((r) => !r.sdVolume && r.sdBackupMarked).length;
  // same order as a single tile (see rewardSdState)
  const n = (k: number) => tp("{n} rewards", k);
  const sdMarker: { state: SdState; title: string } | null =
    sdOn.length > 0
      ? {
          state: "onSd",
          title:
            sdOn.length === sdOwned.length
              ? tf("Stored only on your MiSD disk “{volume}” — connect it to open", {
                  volume: sdOn[0]?.sdVolume ?? "",
                })
              : tf("{n} of {total} stored only on your MiSD disk “{volume}”", {
                  n: sdOn.length,
                  total: n(sdOwned.length),
                  volume: sdOn[0]?.sdVolume ?? "",
                }),
        }
      : sdQueued > 0
        ? {
            state: "marked",
            title: tf(
              "{n} marked for the next MiSD transport — the files will move to the disk",
              { n: n(sdQueued) },
            ),
          }
        : sdBackupQueued > 0
          ? {
              state: "backupMarked",
              title: tf("{n} marked for the next MiSD backup — the files stay here", {
                n: n(sdBackupQueued),
              }),
            }
          : sdBackedUp.length > 0
            ? {
                state: "backedUp",
                title:
                  sdBackedUp.length === sdOwned.length
                    ? tf(
                        "Backed up on your MiSD disk “{volume}” — the files also stay here",
                        { volume: sdBackedUp[0]?.sdBackup ?? "" },
                      )
                    : tf("{n} of {total} backed up on your MiSD disk “{volume}”", {
                        n: sdBackedUp.length,
                        total: n(sdOwned.length),
                        volume: sdBackedUp[0]?.sdBackup ?? "",
                      }),
              }
            : null;
  const sdChip = sdMarker && (
    <SdBadge
      state={sdMarker.state}
      className="absolute bottom-2 left-2 z-10"
      title={sdMarker.title}
    />
  );

  // cyberpunk: template months are a glowing "data chip", the glow grows with completion
  const accent = useAccent();
  const cyber = accent === "cyberpunk";
  const irid = accent === "iridescent";
  const sakura = accent === "sakura";
  const ruby = accent === "corruptruby";
  // classic = blossom badge, minimal = the frame glows. Right-click the mark to switch.
  const markStyle = useVerifiedMark();
  const litEdge = sakura && month.verified && markStyle === "minimal";
  const markMenu = (e: React.MouseEvent) => {
    e.stopPropagation();
    openMenu(e, [
      markStyle === "classic"
        ? {
            label: t("Minimal mode"),
            icon: <Sparkle className="h-4 w-4" />,
            hint: t("all cards"),
            onClick: () => setVerifiedMark("minimal"),
          }
        : {
            label: t("Classic mode"),
            icon: <BadgeCheck className="h-4 w-4" />,
            hint: t("all cards"),
            onClick: () => setVerifiedMark("classic"),
          },
      {
        label:
          markStyle === "classic"
            ? t("Shows the template mark as a lit border instead of a badge.")
            : t("Puts the blossom badge back on the cover."),
        info: true,
      },
    ]);
  };
  // both looks of the verified mark, used by both sakura versions
  const sakVerifiedMark = sakura && month.verified && markStyle === "classic" && (
    <div
      className="absolute left-1 top-1 z-20 grid h-5 w-5 place-items-center"
      aria-label={t("Verified by a template")}
      title={t("Template-verified — right-click for the mark’s style")}
      onContextMenu={markMenu}
    >
      <SakuraBlossomIcon
        className="sak-bloom-badge absolute inset-0 h-5 w-5"
        fill="currentColor"
        stroke="none"
      />
      <span className="sak-bloom-core relative grid h-2.5 w-2.5 place-items-center rounded-full">
        <Check className="h-1.5 w-1.5 text-white" strokeWidth={4} />
      </span>
    </div>
  );
  // minimal mode: 4 thin strips on the edge to right-click (the rest still opens the month)
  const sakEdgeStrips = litEdge && (
    <div aria-hidden className="pointer-events-none absolute inset-0 z-20">
      {(
        [
          "inset-x-0 top-0 h-2",
          "inset-x-0 bottom-0 h-2",
          "inset-y-0 left-0 w-2",
          "inset-y-0 right-0 w-2",
        ] as const
      ).map((pos) => (
        <span
          key={pos}
          onContextMenu={markMenu}
          title={t("Template-verified — right-click for the mark’s style")}
          className={cn("pointer-events-auto absolute", pos)}
        />
      ))}
    </div>
  );
  const pctInt = Math.round(pct * 100);
  const cpTier: "none" | "low" | "mid" | "max" =
    pctInt >= 100 ? "max" : pctInt >= 51 ? "mid" : pctInt >= 1 ? "low" : "none";
  // glow color by level: 100% green, 51-99% yellow, 1-50% orange, 0% red.
  // more glitching when fuller. At 100% the glow is neon orange + a sweep.
  const CP = {
    none: { glow: "#ff2b4d", line: "rgba(255,43,77,.55)", pct: "#ff4d63", gdur: "6.5s", spin: "0s" },
    low: { glow: "#1e90ff", line: "rgba(56,160,255,.6)", pct: "#ff9d2e", gdur: "5s", spin: "7s" },
    mid: { glow: "#a855f7", line: "rgba(168,85,247,.65)", pct: "#fde047", gdur: "3.6s", spin: "4.5s" },
    max: { glow: "#ff7a18", line: "rgba(255,122,24,.7)", pct: "#4ade80", gdur: "2.4s", spin: "3s" },
  }[cpTier];
  // 3 progress pips (at least 1 once anything is owned)
  const cpFilled = cpTier === "none" ? 0 : Math.min(3, Math.max(1, Math.round(pct * 3)));
  // iridescent: glossy crystal card, the foil gets stronger with completion

  // foil level: 2 (strong + sparkle) at 100%, 1 at 50-99%, none below.
  // up here because the sparkles use a hook. Off when animations are off.
  const anim = useFx("holo");
  // foil level for a tracked month (iridescent and sakura each draw their own)
  const holoTier = tracked ? (pctInt >= 100 ? 2 : pctInt >= 50 ? 1 : 0) : 0;
  const iriHolo = anim && irid ? holoTier : 0;
  const sakHolo = anim && sakura ? holoTier : 0;
  const cpHolo = anim && cyber ? holoTier : 0;
  // cyberpunk sparks at 100%: square pixels that blink in the neon colours (stable per
  // month, long cycles like the iridescent ones)
  const cpSparks = useMemo(() => {
    if (cpHolo !== 2) return null;
    const rnd = (a: number, b: number) => a + Math.random() * (b - a);
    const hues = ["#fcee0a", "#00e5ff", "#ff2a6d", "#c026ff"];
    return Array.from({ length: 18 }, (_, i) => {
      const c = hues[Math.floor(Math.random() * hues.length)];
      const s = Math.round(rnd(2, 4));
      const dur = rnd(4, 9);
      return (
        <span
          key={`c${i}`}
          style={{
            position: "absolute",
            left: `${rnd(4, 96).toFixed(1)}%`,
            top: `${rnd(4, 96).toFixed(1)}%`,
            width: `${s}px`,
            height: `${s}px`,
            background: c,
            boxShadow: `0 0 6px 1px ${c}`,
            opacity: 0,
            animation: `cp-holo-blink ${dur.toFixed(2)}s steps(1, end) ${(-rnd(0, dur)).toFixed(2)}s infinite`,
          }}
        />
      );
    });
  }, [cpHolo, month.id]);
  // iridescent sparkles at stable random spots (per month). Long cycles so it only
  // glints now and then. The negative delay uses each speck's own duration.
  const iriSparkles = useMemo(() => {
    if (iriHolo !== 2) return null;
    const rnd = (a: number, b: number) => a + Math.random() * (b - a);
    const hues = ["#ffd0e6", "#cdeeff", "#e0d4ff", "#ffe2cc", "#d2f7ea"];
    const pick = () => hues[Math.floor(Math.random() * hues.length)];
    const dots = Array.from({ length: 22 }, (_, i) => {
      const c = pick();
      const s = rnd(2.6, 5);
      const dur = rnd(5, 11);
      return (
        <span
          key={`d${i}`}
          style={{
            position: "absolute",
            left: `${rnd(4, 96).toFixed(1)}%`,
            top: `${rnd(4, 96).toFixed(1)}%`,
            width: `${s.toFixed(1)}px`,
            height: `${s.toFixed(1)}px`,
            marginLeft: `${(-s / 2).toFixed(1)}px`,
            marginTop: `${(-s / 2).toFixed(1)}px`,
            borderRadius: "50%",
            background: `radial-gradient(circle, #fff 0%, ${c} 55%, transparent 100%)`,
            boxShadow: `0 0 6px 1px ${c}`,
            opacity: 0,
            animation: `micoll-holo-twinkle ${dur.toFixed(2)}s ease-in-out ${(-rnd(0, dur)).toFixed(2)}s infinite`,
          }}
        />
      );
    });
    const stars = Array.from({ length: 5 }, (_, i) => {
      const c = pick();
      const s = rnd(10, 16);
      const dur = rnd(7, 14);
      return (
        <span
          key={`s${i}`}
          style={{
            position: "absolute",
            left: `${rnd(8, 92).toFixed(1)}%`,
            top: `${rnd(8, 92).toFixed(1)}%`,
            width: `${s.toFixed(1)}px`,
            height: `${s.toFixed(1)}px`,
            marginLeft: `${(-s / 2).toFixed(1)}px`,
            marginTop: `${(-s / 2).toFixed(1)}px`,
            background: `radial-gradient(circle, #fff 0%, ${c} 48%, transparent 74%)`,
            clipPath: "polygon(50% 0,58% 42%,100% 50%,58% 58%,50% 100%,42% 58%,0 50%,42% 42%)",
            filter: `drop-shadow(0 0 4px ${c})`,
            opacity: 0,
            animation: `micoll-holo-star ${dur.toFixed(2)}s ease-in-out ${(-rnd(0, dur)).toFixed(2)}s infinite`,
          }}
        />
      );
    });
    return [...dots, ...stars];
  }, [iriHolo, month.id]);

  // ── sakura: cherry blossom foil (template months) ──
  // falling petals + sparkles at 100%. Random per month so positions stay stable.
  const sakPetals = useMemo(() => {
    if (sakHolo < 1) return null;
    const rnd = (a: number, b: number) => a + Math.random() * (b - a);
    const hues = ["255,180,224", "206,150,255", "255,150,200", "232,168,255", "255,196,224"];
    const pick = () => hues[Math.floor(Math.random() * hues.length)];
    const v2 = sakHolo === 2;
    // fewer petals at 100% (the sparkles show "complete")
    const count = v2 ? 6 : 9;
    return Array.from({ length: count }, (_, i) => {
      const hue = pick();
      const size = rnd(8, v2 ? 17 : 14);
      // x0.9 so the petals aren't the loudest thing
      const op = rnd(v2 ? 0.5 : 0.34, v2 ? 0.82 : 0.5) * 0.9;
      const dur = rnd(v2 ? 5 : 7, v2 ? 9 : 12);
      const delay = -rnd(0, dur);
      const sway = rnd(2.4, 4.6);
      const blur = rnd(0.3, v2 ? 0.9 : 1.3);
      const glow = rnd(4, v2 ? 11 : 7);
      return (
        <span
          key={`pt${i}`}
          style={{
            position: "absolute",
            left: `${rnd(-4, 98).toFixed(1)}%`,
            top: 0,
            animation: `micoll-sak-fall ${dur.toFixed(2)}s linear ${delay.toFixed(2)}s infinite`,
            willChange: "transform",
          }}
        >
          <span
            style={{
              display: "block",
              animation: `micoll-sak-sway ${sway.toFixed(2)}s ease-in-out ${delay.toFixed(2)}s infinite alternate`,
            }}
          >
            <span
              style={{
                display: "block",
                width: `${size.toFixed(1)}px`,
                height: `${(size * 1.3).toFixed(1)}px`,
                borderRadius: "100% 0 100% 0",
                background: `radial-gradient(125% 120% at 30% 22%, rgba(255,255,255,.92), rgba(${hue},${op.toFixed(2)}) 55%, rgba(${hue},0) 100%)`,
                mixBlendMode: "screen",
                filter: `blur(${blur.toFixed(2)}px) drop-shadow(0 0 ${glow.toFixed(1)}px rgba(${hue},.5))`,
                transform: "rotate(35deg)",
              }}
            />
          </span>
        </span>
      );
    });
  }, [sakHolo, month.id]);
  // sakura sparkles: white stars that twinkle, on top of the foil
  const sakSparkles = useMemo(() => {
    if (sakHolo !== 2) return null;
    const rnd = (a: number, b: number) => a + Math.random() * (b - a);
    return Array.from({ length: 24 }, (_, i) => {
      const size = rnd(5, 12);
      const dur = rnd(1.6, 3.2);
      const delay = -rnd(0, dur * 1.5);
      const glow = rnd(4, 9);
      return (
        <span
          key={`sk${i}`}
          style={{
            position: "absolute",
            left: `${rnd(4, 94).toFixed(1)}%`,
            top: `${rnd(4, 94).toFixed(1)}%`,
            width: `${size.toFixed(1)}px`,
            height: `${size.toFixed(1)}px`,
            marginLeft: `${(-size / 2).toFixed(1)}px`,
            marginTop: `${(-size / 2).toFixed(1)}px`,
            background: "radial-gradient(circle, #ffffff 0%, rgba(255,200,236,.92) 48%, rgba(255,160,220,0) 100%)",
            clipPath: "polygon(50% 0%,60% 40%,100% 50%,60% 60%,50% 100%,40% 60%,0% 50%,40% 40%)",
            filter: `drop-shadow(0 0 ${glow.toFixed(1)}px rgba(255,205,238,.95))`,
            opacity: 0,
            animation: `micoll-sak-twinkle ${dur.toFixed(2)}s ease-in-out ${delay.toFixed(2)}s infinite`,
            willChange: "transform,opacity",
          }}
        />
      );
    });
  }, [sakHolo, month.id]);

  // the month's free / paid / leaked mark
  const accessMark =
    month.access && ACCESS_KINDS.includes(month.access as Access) ? (month.access as Access) : null;
  // free / paid / leaked: a thin line along the card's bottom. Colors per theme:
  // .month-access in index.css
  const accessLine = accessMark ? (
    <span className="month-access" data-access={accessMark} title={accessLabel(accessMark, t)} />
  ) : null;
  const onContextMenu = (e: React.MouseEvent) => {
    // the month's own files (borrowed collabs are someone else's)
    const shareSrcs = own.flatMap((r) => r.images.map((im) => im.path)).filter((p): p is string => !!p);
    const items: MenuItem[] = [
      // Details / skipped / Reload in the icon row, like a reward's
      {
        label: t("Details"),
        icon: <Info className="h-4 w-4" />,
        quick: 0,
        onClick: () => onDialog("details"),
      },
      {
        label: t("Show in Explorer"),
        icon: <FolderOpen className="h-4 w-4" />,
        onClick: () => {
          if (backed) void revealPeriod(month.id);
        },
        copyPath: () => folderPathOf("period", month.id),
      },
      // reset cover only for a real month with a picked cover (else there's nothing to reset)
      ...(!skipped && month.coverImage
        ? [
            {
              label: t("Reset cover"),
              icon: <RotateCcw className="h-4 w-4" />,
              onClick: () => {
                if (backed) void setPeriodPreview(month.id, "").then(() => refresh());
              },
            },
          ]
        : []),
      // breaks only exist for months and custom cards, not for a custom year's own card
      ...(month.number == null && (!onRename || month.month != null)
        ? [
            {
              label: skipped ? t("Unmark skipped (break)") : t("Mark as skipped (break)"),
              icon: <Coffee className="h-4 w-4" />,
              quick: 1,
              onClick: () => {
                if (backed) void setPeriodSkipped(month.id, !skipped).then(() => refresh());
              },
            },
          ]
        : []),
    ];
    // the month's tier: every reward in it without its own tier gets it
    if (backed && !month.collabOnly && !skipped) {
      items.push({
        label: month.tier ? t("Change month tier") : t("Set month tier"),
        icon: <Layers className="h-4 w-4" />,
        hint: month.tier ? tierLabel(month.tier, tf) : undefined,
        onClick: () => onDialog("tier"),
      });
      // free / paid / leaked for the whole month (rewards with their own mark keep it)
      items.push({
        label: t("Free / paid / leaked"),
        icon: <CircleDollarSign className="h-4 w-4" />,
        hint: month.access ? accessLabel(month.access as Access, t) : undefined,
        children: accessMenu(month.access, t, (a) =>
          void setPeriodAccess(month.id, a)
            .then(() => refresh())
            .catch((e) => showToast({ tone: "error", title: t("Couldn’t change that"), detail: `${e}` })),
        ),
      });
    }
    if (onRename) {
      items.push({
        label: t("Rename"),
        icon: <Pencil className="h-4 w-4" />,
        onClick: () => onRename(month),
      });
    }
    // a reward folder for several months (no template needed): the card reads "03–05"
    if (!skipped && month.number == null && month.year != null && month.month != null) {
      const startYear = month.year;
      const startMonth = month.month;
      // a named card has no next month, it only counts them
      const named = startYear < 1000 || startMonth > 12;
      const pad = (n: number) => String(n).padStart(2, "0");
      const until = (n: number) => {
        const m = startMonth + n - 1;
        const y = startYear + Math.floor((m - 1) / 12);
        const mm = pad(((m - 1) % 12) + 1);
        return y === startYear ? `${pad(startMonth)}–${mm}` : `${pad(startMonth)} → ${y}-${mm}`;
      };
      items.push({
        label: t("Spans months"),
        icon: <CalendarRange className="h-4 w-4" />,
        hint: month.span > 1 ? (named ? `×${month.span}` : until(month.span)) : undefined,
        children: [1, 2, 3, 4, 6, 12].map((n) => ({
          label: n === 1 ? t("Only this month") : tp("{n} months", n, { n }),
          icon: month.span === n ? <Check className="h-4 w-4" /> : <span className="h-4 w-4" />,
          hint: n > 1 && !named ? until(n) : undefined,
          onClick: () => {
            if (backed && month.span !== n) void setPeriodSpan(month.id, n).then(() => refresh());
          },
        })),
      });
    }
    if (!empty) {
      items.push({
        label: t("Find duplicates"),
        icon: <CopyCheck className="h-4 w-4" />,
        onClick: () => openDuplicates({ label: month.label, periodId: Number(month.id) }),
      });
    }
    // Share before MiSD, MiSD second to last (like a reward's menu)
    if (shareSrcs.length) {
      items.push({
        label: t("Share"),
        icon: <Share2 className="h-4 w-4" />,
        onClick: () => onDialog("share"),
      });
    }
    // MiSD submenu: two separate queues + what's already on the disk
    const sdItems: MenuItem[] = [];
    if (backed && sdOwned.length > sdOn.length) {
      sdItems.push(
        sdQueued > 0
          ? {
              label: tf("Unmark move ({n})", { n: sdQueued }),
              icon: <HardDrive className="h-4 w-4" />,
              onClick: () =>
                void sdMark({ periodId: Number(month.id), marked: false }).then(() => refresh()),
            }
          : {
              label: t("Move to disk"),
              icon: <HardDrive className="h-4 w-4" />,
              onClick: () =>
                void sdMark({ periodId: Number(month.id), marked: true }).then(() => refresh()),
            },
        sdBackupQueued > 0
          ? {
              label: tf("Unmark backup ({n})", { n: sdBackupQueued }),
              icon: <DatabaseBackup className="h-4 w-4" />,
              onClick: () =>
                void sdMark({ periodId: Number(month.id), marked: false, mode: "backup" }).then(
                  () => refresh(),
                ),
            }
          : {
              label: t("Back up to disk"),
              icon: <DatabaseBackup className="h-4 w-4" />,
              onClick: () =>
                void sdMark({ periodId: Number(month.id), marked: true, mode: "backup" }).then(
                  () => refresh(),
                ),
            },
      );
    }
    if (backed && sdBackedUp.length) {
      sdItems.push({
        label: tf("Remove backup ({n})", { n: sdBackedUp.length }),
        icon: <DatabaseBackup className="h-4 w-4" />,
        danger: true,
        onClick: () =>
          void sdBackupDrop(sdBackedUp.map((r) => Number(r.id)))
            .then((s) => {
              showToast(
                s.failed
                  ? {
                      tone: "warn",
                      title: tf("MiSD: removed {moved} backups, {failed} failed", { moved: s.moved, failed: s.failed }),
                      detail: s.errors.slice(0, 3).join(" · "),
                    }
                  : {
                      tone: "success",
                      title: t("MiSD backups removed"),
                      detail: t("The local files were not touched."),
                    },
              );
              return refresh();
            })
            .catch((err) => showToast({ tone: "error", title: "MiSD", detail: `${err}` })),
      });
    }
    if (backed && sdOn.length) {
      sdItems.push({
        label: tf("Bring back ({n})", { n: sdOn.length }),
        icon: <HardDrive className="h-4 w-4" />,
        onClick: () => void bringBackFromSd(sdOn.map((r) => Number(r.id))),
      });
    }
    if (sdItems.length) {
      items.push({ label: "MiSD", icon: <HardDrive className="h-4 w-4" />, children: sdItems });
    }
    items.push({
      // only this month (see rescanMonth)
      label: t("Reload"),
      icon: <RefreshCw className="h-4 w-4" />,
      quick: 2,
      onClick: () => artistId && rescanMonth(artistId, month.id),
    });
    // collab-only months have nothing to delete, remove the link on the reward instead
    if (!month.collabOnly) {
      items.push({
        // a card with its own name isn't a month
        label: skipped ? t("Delete break") : (month.month ?? 0) > 12 ? t("Delete card") : t("Delete month"),
        icon: <Trash2 className="h-4 w-4" />,
        danger: true,
        // break/empty month -> delete the period, otherwise delete its rewards
        onClick: () =>
          requestDelete(
            skipped || empty
              ? { title: month.label, periodId: month.id }
              : { title: month.label, rewardIds: own.map((r) => r.id) },
          ),
      });
    }
    openMenu(e, items);
  };

  // sizing: the card fills its grid cell (h-full) and the cover takes the rest (grow),
  // so all cards in a row are the same size even with different footers

  // break: a slim grey "Break" card, half width (see ArtistPage), full row height.
  // The cup takes the theme color. No verified check.
  if (skipped) {
    const cupColor = cyber
      ? "text-[#fcee0a]"
      : sakura
        ? "text-pink-300"
        : irid
          ? "text-violet-200"
          : "text-brand-300";
    const cupGlow = cyber
      ? "drop-shadow-[0_0_7px_rgba(252,238,10,0.8)]"
      : sakura
        ? "drop-shadow-[0_0_6px_rgba(244,114,182,0.55)]"
        : irid
          ? "drop-shadow-[0_0_7px_rgba(196,181,253,0.7)]"
          : "";
    // iridescent: slow hue shimmer on the cup
    const cupStyle = irid ? { animation: "micoll-iri-mark 6s ease-in-out infinite" } : undefined;
    return (
      <motion.button
        whileHover={{ y: -3 }}
        whileTap={{ scale: 0.98 }}
        transition={{ type: "spring", stiffness: 400, damping: 28 }}
        onClick={onOpen}
        data-kbd-tile
        onContextMenu={onContextMenu}
        data-drop-year={month.year ?? undefined}
        data-drop-month={month.month ?? undefined}
        className="group relative flex h-full flex-col overflow-hidden rounded-xl border border-dashed border-zinc-700 bg-zinc-900/60 text-left outline-none focus-visible:ring-2 focus-visible:ring-brand-500"
      >
        <div className="relative flex min-h-[6rem] flex-1 items-center justify-center bg-[repeating-linear-gradient(135deg,theme(colors.zinc.800/.5)_0_10px,transparent_10px_20px)] px-2">
          <div className="flex flex-col items-center gap-1.5">
            <Coffee className={cn("h-8 w-8", cupColor, cupGlow)} style={cupStyle} />
            <span className="text-[11px] font-medium uppercase tracking-wide text-zinc-400">
              {t("Break")}
            </span>
          </div>
        </div>
        <div className="px-2 py-2 text-center">
          <div className="truncate text-sm font-semibold text-zinc-300">{label}</div>
        </div>
      </motion.button>
    );
  }

  // ── cyberpunk: glowing "data chip" for template months ──
  if (cyber && tracked) {
    return (
      <motion.div
        className={cn("cp-aura cyber-fx", cpTier !== "none" && `cp-${cpTier}`)}
        style={{ "--cp-glow": CP.glow, "--cp-spin": CP.spin } as React.CSSProperties}
      >
        {/* neon charge running around the chip + energy on the top edge */}
        {cpTier !== "none" && (
          <>
            <div className="cp-ring" aria-hidden />
            <div className="cp-flames" aria-hidden>
              <span />
              <span />
            </div>
          </>
        )}
        <motion.button
          ref={sceneRef}
          whileHover={{ y: -3 }}
          whileTap={{ scale: 0.98 }}
          transition={{ type: "spring", stiffness: 400, damping: 28 }}
          onClick={onOpen}
          data-kbd-tile
          onContextMenu={onContextMenu}
          onPointerMove={cpHolo ? onHoloMove : undefined}
          onPointerLeave={cpHolo ? onHoloLeave : undefined}
          data-drop-year={month.year ?? undefined}
          data-drop-month={month.month ?? undefined}
          style={{ "--cp-line": CP.line, "--cp-gdur": CP.gdur } as React.CSSProperties}
          className="cp-holo-scene group relative block h-full w-full text-left outline-none"
        >
          {/* the chip is inside the button: framer moves the button, the chip tilts */}
          <div className={cn("cp-chip cp-holo-card flex h-full w-full flex-col overflow-hidden", cpHolo && "cp-holo-tilt")}>
          <div className="relative aspect-square w-full grow overflow-hidden">
            <div className="h-full w-full transition-transform duration-500 group-hover:scale-105">
              {month.coverImage ? (
                <Cover path={month.coverImage} seed={month.label} rounded="rounded-none" />
              ) : (
                <MonthMosaic covers={mosaic.map((r) => r.cover)} seed={month.label} />
              )}
            </div>
            {/* scanlines + glitch slices, a sweep at 100% */}
            <div className="cp-scan" />
            <div className="cp-glitch" />
            {cpTier === "max" && <div className="micoll-holo absolute inset-0" />}
            {/* holo foil: neon bands + a grid and glare that follow the mouse. At 100% a
                second band the other way + blinking pixels */}
            {cpHolo >= 1 && (
              <div className={cn("cp-holo", cpHolo === 2 ? "cp-holo--v2" : "cp-holo--v1")} aria-hidden>
                <div className="cp-holo-bands" />
                {cpHolo === 2 && <div className="cp-holo-prism" />}
                <div className="cp-holo-grid" />
                <div className="cp-holo-glare" />
                {cpHolo === 2 && <div className="cp-holo-spark">{cpSparks}</div>}
              </div>
            )}
            {month.verified && (
              <div className="cp-check absolute left-2 top-2 h-5 w-5" aria-label={t("Verified by a template")}>
                <Check className="cp-check-base absolute inset-0 h-5 w-5" strokeWidth={3} />
                <Check className="cp-check-ghost absolute inset-0 h-5 w-5" strokeWidth={3} />
              </div>
            )}
            {sdChip}
          </div>

          {/* one line footer, the % shows on hover over the pips (more room for the cover) */}
          <div
            className="relative flex items-center justify-between gap-2 px-3 py-2.5"
            style={{ borderTop: `1px solid ${CP.line}` }}
          >
            {accessLine}
            {/* month number in the top left corner of the strip (square corners) */}
            <div
              className="-ml-3 -mt-2.5 grid h-7 min-w-[1.75rem] max-w-[5rem] place-items-center truncate rounded-none border border-l-0 border-t-0 px-2 font-mono text-xs font-bold"
              style={{ borderColor: CP.glow, color: CP.glow, boxShadow: `0 0 9px -2px ${CP.glow}` }}
            >
              {label}
            </div>
            {/* pips and % swap in a fixed size box so hover doesn't jump.
                group/pips is separate from the card group (cover zoom) */}
            <div className="group/pips relative flex h-4 shrink-0 items-center">
              {/* the 3 level bars (see .cp-pips in index.css) */}
              <div className="cp-pips flex items-center gap-1 transition-opacity duration-150 group-hover/pips:opacity-0">
                {[0, 1, 2].map((i) => (
                  <span
                    key={i}
                    className="h-3.5 w-1.5 -skew-x-12 rounded-[1px]"
                    style={
                      i < cpFilled
                        ? { background: CP.pct, boxShadow: `0 0 7px ${CP.pct}` }
                        : { border: `1px solid ${CP.pct}`, opacity: 0.3 }
                    }
                  />
                ))}
              </div>
              {/* % in the level color, right aligned, pointer-events-none so it doesn't
                  flicker */}
              <div
                className="cp-pct pointer-events-none absolute inset-y-0 right-0 flex items-center whitespace-nowrap font-mono text-sm font-extrabold tabular-nums tracking-wider opacity-0 transition-opacity duration-150 group-hover/pips:opacity-100"
                style={{ color: CP.pct, textShadow: `0 0 12px ${CP.pct}` }}
              >
                {pctInt}%
              </div>
            </div>
          </div>
          </div>
        </motion.button>
      </motion.div>
    );
  }

  // ── iridescent: crystal card for template months ──
  if (irid && tracked) {
    const iriTier = cpTier; // none | low | mid | max
    return (
      <motion.div
        className={cn("iri-aura", iriTier !== "none" && `iri-${iriTier}`)}
      >
        <motion.button
          ref={sceneRef}
          whileHover={{ y: -3 }}
          whileTap={{ scale: 0.98 }}
          transition={{ type: "spring", stiffness: 400, damping: 28 }}
          onClick={onOpen}
          data-kbd-tile
          onContextMenu={onContextMenu}
          onPointerMove={iriHolo ? onHoloMove : undefined}
          onPointerLeave={iriHolo ? onHoloLeave : undefined}
          data-drop-year={month.year ?? undefined}
          data-drop-month={month.month ?? undefined}
          className="iri-holo-scene group relative block h-full w-full text-left outline-none"
        >
          <div className={cn("iri-card iri-holo-card flex h-full w-full flex-col overflow-hidden", iriHolo && "iri-holo-tilt")}>
          <div className="relative aspect-square w-full grow overflow-hidden">
            <div className="h-full w-full transition-transform duration-500 group-hover:scale-105">
              {month.coverImage ? (
                <Cover path={month.coverImage} seed={month.label} rounded="rounded-none" />
              ) : (
                <MonthMosaic covers={mosaic.map((r) => r.cover)} seed={month.label} />
              )}
            </div>
            {/* holo foil: pastel bands + mouse grain & glare. At 100% a prism band +
                sparkles */}
            {iriHolo >= 1 && (
              <div
                className={cn("iri-holo", iriHolo === 2 ? "iri-holo--v2" : "iri-holo--v1")}
                aria-hidden
              >
                <div className="iri-holo-bands" />
                {iriHolo === 2 && <div className="iri-holo-prism" />}
                <div className="iri-holo-grain" />
                <div className="iri-holo-pearl" />
                <div className="iri-holo-glare" />
                <div className="iri-holo-gloss" />
                {/* sparkles last so they're on top */}
                {iriHolo === 2 && <div className="iri-holo-spark">{iriSparkles}</div>}
              </div>
            )}
            {month.verified && (
              <Check
                className="iri-check absolute left-2 top-2 h-5 w-5"
                strokeWidth={3}
                aria-label={t("Verified by a template")}
              />
            )}
            {sdChip}
          </div>

          {/* one line footer, % shows on hover over the crystals */}
          <div className="iri-foot relative flex items-center justify-between gap-2 border-t border-white/15 px-3 py-2.5">
            {accessLine}
            {/* month label in a box the strip's full height, closed by one line on its right */}
            <div className="iri-pill -my-2.5 -ml-3 flex min-w-0 items-center self-stretch rounded-none !border-y-0 !border-l-0 px-2.5 text-xs font-semibold">
              <span className="truncate">{label}</span>
            </div>
            {/* crystals and % swap in a fixed size box. h-4 keeps the strip height. */}
            <div className="group/pips relative flex h-4 shrink-0 items-center">
              <div className="flex items-center gap-1.5 transition-opacity duration-150 group-hover/pips:opacity-0">
                {[0, 1, 2].map((i) => (
                  <span
                    key={i}
                    className={cn(
                      "iri-kite h-3 w-3 rotate-45",
                      i < cpFilled ? "iri-kite--on" : "iri-kite--off",
                    )}
                  />
                ))}
              </div>
              {/* right aligned so "100%" isn't clipped, pointer-events-none */}
              <span className="iri-pct pointer-events-none absolute inset-y-0 right-0 flex items-center whitespace-nowrap text-sm font-extrabold tabular-nums tracking-wide opacity-0 transition-opacity duration-150 group-hover/pips:opacity-100">
                {pctInt}%
              </span>
            </div>
          </div>
          </div>
        </motion.button>
      </motion.div>
    );
  }

  // ── corruptruby: neon card, three ruby gems instead of numbers ──
  // the rim glows stronger with completion, a finished month wears the sigil check and now
  // and then lets off embers. Months without a template keep the card, one empty gem
  // and their count.
  if (ruby) {
    const complete = tracked && pctInt >= 100;
    // the third gem is kept for a finished month
    const gems = complete ? 3 : Math.min(2, cpFilled);
    return (
      <motion.button
        ref={tracked ? sceneRef : undefined}
        layout
        whileHover={{ y: -3 }}
        whileTap={{ scale: 0.98 }}
        transition={{ type: "spring", stiffness: 400, damping: 28 }}
        onClick={onOpen}
        data-kbd-tile
        onContextMenu={onContextMenu}
        data-drop-year={month.year ?? undefined}
        data-drop-month={month.month ?? undefined}
        className="group relative block h-full w-full text-left outline-none focus-visible:ring-2 focus-visible:ring-brand-500"
      >
        <div
          className={cn(
            "ruby-month relative flex h-full w-full flex-col overflow-hidden rounded-xl",
            tracked && cpTier !== "none" && `ruby-month--${cpTier}`,
          )}
        >
          <div className="relative aspect-square w-full grow overflow-hidden">
            <div className="h-full w-full transition-transform duration-500 group-hover:scale-105">
              {month.coverImage ? (
                <Cover path={month.coverImage} seed={month.label} rounded="rounded-none" />
              ) : (
                <MonthMosaic covers={mosaic.map((r) => r.cover)} seed={month.label} />
              )}
            </div>
            {complete && anim && (
              <div aria-hidden className="pointer-events-none absolute inset-0 z-10 overflow-hidden [container-type:size]">
                <RubyEmbers count={6} />
              </div>
            )}
            {(complete || month.verified) && (
              <div
                className="absolute left-2 top-1.5 z-10 w-7"
                aria-label={month.verified ? t("Verified by a template") : undefined}
              >
                <RubyCheckMark className="block w-full" />
              </div>
            )}
            {sdChip}
          </div>

          <div className="ruby-month-foot relative flex items-center justify-between gap-2 px-3 py-2.5">
            {accessLine}
            <div className="ruby-month-label min-w-0 max-w-full truncate text-xs font-bold">{label}</div>
            {tracked ? (
              // gems and % swap in a fixed size box, h-4 keeps the footer height
              <div className="group/pips relative flex h-4 shrink-0 items-center">
                <div className="flex items-center gap-[7px] pr-0.5 transition-opacity duration-150 group-hover/pips:opacity-0">
                  {[0, 1, 2].map((i) => (
                    <span key={i} className={cn("ruby-gem", i < gems && "ruby-gem--on")} />
                  ))}
                </div>
                {/* right aligned so "100%" isn't clipped */}
                <span className="ruby-month-label pointer-events-none absolute inset-y-0 right-0 flex items-center whitespace-nowrap text-sm font-extrabold tabular-nums opacity-0 transition-opacity duration-150 group-hover/pips:opacity-100">
                  {pctInt}%
                </span>
              </div>
            ) : (
              <div className="flex shrink-0 items-center gap-2 text-[11px] font-medium text-[#ffd6e4]">
                <span className="ruby-gem" />
                {owned}
              </div>
            )}
          </div>
        </div>
      </motion.button>
    );
  }

  // ── sakura: cherry blossom foil for template months ──
  if (sakura && tracked) {
    const sakTier = cpTier; // none | low | mid | max
    return (
      // rose aura around the card, stronger with completion (index.css .sak-aura)
      <motion.div className={cn("sak-aura", sakTier !== "none" && `sak-${sakTier}`)}>
      <motion.button
        ref={sceneRef}
        whileHover={{ y: -3 }}
        whileTap={{ scale: 0.98 }}
        transition={{ type: "spring", stiffness: 400, damping: 28 }}
        onClick={onOpen}
        data-kbd-tile
        onContextMenu={onContextMenu}
        onPointerMove={sakHolo ? onHoloMove : undefined}
        onPointerLeave={sakHolo ? onHoloLeave : undefined}
        data-drop-year={month.year ?? undefined}
        data-drop-month={month.month ?? undefined}
        className="sak-holo-scene group relative block h-full w-full text-left outline-none focus-visible:ring-2 focus-visible:ring-brand-500"
      >
        <div
          className={cn(
            "sak-card sak-holo-card relative flex h-full w-full flex-col overflow-hidden rounded-xl",
            sakHolo && "sak-holo-tilt",
            litEdge && "sak-verified-edge",
          )}
        >
          {sakEdgeStrips}
          <div className="relative aspect-square w-full grow overflow-hidden">
            <div className="h-full w-full transition-transform duration-500 group-hover:scale-105">
              {month.coverImage ? (
                <Cover path={month.coverImage} seed={month.label} rounded="rounded-none" />
              ) : (
                <MonthMosaic covers={mosaic.map((r) => r.cover)} seed={month.label} />
              )}
            </div>
            {/* foil: pastel bands + falling petals. At 100% a prism band + sparkles */}
            {sakHolo >= 1 && (
              <div
                className={cn("sak-holo", sakHolo === 2 ? "sak-holo--v2" : "sak-holo--v1")}
                aria-hidden
              >
                <div className="sak-holo-bands" />
                {sakHolo === 2 && <div className="sak-holo-prism" />}
                <div className="sak-holo-pearl" />
                <div className="sak-holo-glare" />
                <div className="sak-holo-petals">{sakPetals}</div>
                <div className="sak-holo-gloss" />
                {/* sparkles last so they're on top */}
                {sakHolo === 2 && <div className="sak-holo-spark">{sakSparkles}</div>}
              </div>
            )}
            {/* no green "complete" disc, the foil already shows it */}
            {/* verified: pink blossom badge in the corner (20px). Right-click to switch
                style. */}
            {sakVerifiedMark}
            {sdChip}
          </div>

          {/* one line footer: month pill + 3 petal pips, % on hover */}
          <div className="sak-foot relative flex items-center justify-between gap-2 px-3 py-2.5">
            {accessLine}
            {/* in the top left corner (see the iridescent footer) */}
            <div className="sak-pill -ml-3 -mt-2.5 inline-block min-w-0 max-w-full truncate rounded-none rounded-br-lg !border-l-0 !border-t-0 px-2.5 py-1 text-xs font-semibold">
              {label}
            </div>
            {/* petals and % swap in a fixed size box */}
            {/* h-4 keeps the footer height */}
            <div className="group/pips relative flex h-4 shrink-0 items-center">
              {/* positions are in .sak-pip-cluster (index.css) */}
              <div className="sak-pip-cluster transition-opacity duration-150 group-hover/pips:opacity-0">
                {[0, 1, 2].map((i) => (
                  <span
                    key={i}
                    className={cn(
                      "sak-petal-pip",
                      i < cpFilled ? "sak-petal-pip--on" : "sak-petal-pip--off",
                    )}
                  />
                ))}
              </div>
              {/* right aligned so "100%" isn't clipped */}
              <span className="sak-pct pointer-events-none absolute inset-y-0 right-0 flex items-center whitespace-nowrap text-sm font-extrabold tabular-nums tracking-wide opacity-0 transition-opacity duration-150 group-hover/pips:opacity-100">
                {pctInt}%
              </span>
            </div>
          </div>
        </div>
      </motion.button>
      </motion.div>
    );
  }

  // ── cyberpunk without template: the data chip, quiet ──
  // same cut-corner chip and corner label as the template card, but no aura, flames,
  // glitch or %. Static scanlines only, so it's cheap.
  if (cyber) {
    return (
      <motion.button
        whileHover={{ y: -3 }}
        whileTap={{ scale: 0.98 }}
        transition={{ type: "spring", stiffness: 400, damping: 28 }}
        onClick={onOpen}
        data-kbd-tile
        onContextMenu={onContextMenu}
        data-drop-year={month.year ?? undefined}
        data-drop-month={month.month ?? undefined}
        className="cyber-fx group relative block h-full w-full text-left outline-none focus-visible:ring-2 focus-visible:ring-[#fcee0a]"
      >
        <div className="cp-chip cp-chip-quiet flex h-full w-full flex-col overflow-hidden">
          <div className="relative aspect-square w-full grow overflow-hidden">
            <div className="h-full w-full transition-transform duration-500 group-hover:scale-105">
              {month.coverImage ? (
                <Cover path={month.coverImage} seed={month.label} rounded="rounded-none" />
              ) : (
                <MonthMosaic covers={mosaic.map((r) => r.cover)} seed={month.label} />
              )}
            </div>
            <div className="cp-scan" />
            {/* only for a verified template without official count */}
            {month.verified && (
              <div className="cp-check absolute left-2 top-2 h-5 w-5" aria-label={t("Verified by a template")}>
                <Check className="cp-check-base absolute inset-0 h-5 w-5" strokeWidth={3} />
                <Check className="cp-check-ghost absolute inset-0 h-5 w-5" strokeWidth={3} />
              </div>
            )}
            {sdChip}
          </div>

          <div className="cp-foot-quiet relative flex items-center justify-between gap-2 px-3 py-2.5">
            {accessLine}
            {/* same corner label as the template card, in the theme's yellow */}
            <div className="cp-label-quiet -ml-3 -mt-2.5 grid h-7 min-w-[1.75rem] max-w-[5rem] place-items-center truncate rounded-none border border-l-0 border-t-0 px-2 font-mono text-xs font-bold">
              {label}
            </div>
            {/* one empty level bar next to the count */}
            <div className="flex shrink-0 items-center gap-1.5 font-mono text-[11px] font-medium text-[#8ff3ff]">
              <span className="h-3.5 w-1.5 -skew-x-12 rounded-[1px] border border-[#00e5ff]/60" />
              {owned}
            </div>
          </div>
        </div>
      </motion.button>
    );
  }

  // ── iridescent without template: same glass, no effects ──
  // the theme's look but no holo/tilt/%, the foil is for template months.
  // Nothing animates, so it's cheap.
  if (irid) {
    return (
      <motion.button
        whileHover={{ y: -3 }}
        whileTap={{ scale: 0.98 }}
        transition={{ type: "spring", stiffness: 400, damping: 28 }}
        onClick={onOpen}
        data-kbd-tile
        onContextMenu={onContextMenu}
        data-drop-year={month.year ?? undefined}
        data-drop-month={month.month ?? undefined}
        className="group relative block h-full w-full text-left outline-none focus-visible:ring-2 focus-visible:ring-brand-500"
      >
        <div className="iri-card-quiet flex h-full w-full flex-col overflow-hidden">
          <div className="relative aspect-square w-full grow overflow-hidden">
            <div className="h-full w-full transition-transform duration-500 group-hover:scale-105">
              {month.coverImage ? (
                <Cover path={month.coverImage} seed={month.label} rounded="rounded-none" />
              ) : (
                <MonthMosaic covers={mosaic.map((r) => r.cover)} seed={month.label} />
              )}
            </div>
            {/* only for a verified template without official count */}
            {month.verified && (
              <Check
                className="iri-check absolute left-2 top-2 h-5 w-5"
                strokeWidth={3}
                aria-label={t("Verified by a template")}
              />
            )}
            {sdChip}
          </div>

          <div className="iri-foot-quiet relative flex items-center justify-between gap-2 border-t border-white/12 px-3 py-2.5">
            {accessLine}
            {/* same label box as the template card */}
            <div className="iri-pill -my-2.5 -ml-3 flex min-w-0 items-center self-stretch rounded-none !border-y-0 !border-l-0 px-2.5 text-xs font-semibold">
              <span className="truncate">{label}</span>
            </div>
            {/* one outline crystal next to the count */}
            <div className="flex shrink-0 items-center gap-1.5 text-[11px] font-medium text-[#dbe7ff]">
              <span className="iri-kite iri-kite--off h-3 w-3 rotate-45" />
              {owned}
            </div>
          </div>
        </div>
      </motion.button>
    );
  }

  // ── sakura without template: same frame, no foil ──
  // rose glass + month pill, but no holo/petals/tilt/%.
  if (sakura) {
    return (
      <motion.button
        whileHover={{ y: -3 }}
        whileTap={{ scale: 0.98 }}
        transition={{ type: "spring", stiffness: 400, damping: 28 }}
        onClick={onOpen}
        data-kbd-tile
        onContextMenu={onContextMenu}
        data-drop-year={month.year ?? undefined}
        data-drop-month={month.month ?? undefined}
        className="group relative block h-full w-full text-left outline-none focus-visible:ring-2 focus-visible:ring-brand-500"
      >
        <div
          className={cn(
            "sak-card relative flex h-full w-full flex-col overflow-hidden rounded-xl",
            litEdge && "sak-verified-edge",
          )}
        >
          {sakEdgeStrips}
          <div className="relative aspect-square w-full grow overflow-hidden">
            <div className="h-full w-full transition-transform duration-500 group-hover:scale-105">
              {month.coverImage ? (
                <Cover path={month.coverImage} seed={month.label} rounded="rounded-none" />
              ) : (
                <MonthMosaic covers={mosaic.map((r) => r.cover)} seed={month.label} />
              )}
            </div>
            {/* only for a verified template without official count */}
            {sakVerifiedMark}
            {sdChip}
          </div>

          <div className="sak-foot relative flex items-center justify-between gap-2 px-3 py-2.5">
            {accessLine}
            <div className="sak-pill -ml-3 -mt-2.5 inline-block min-w-0 max-w-full truncate rounded-none rounded-br-lg !border-l-0 !border-t-0 px-2.5 py-1 text-xs font-semibold">
              {label}
            </div>
            {/* one outline petal next to the count */}
            <div className="flex shrink-0 items-center gap-1.5 text-[11px] font-medium text-[#f0c8dc]">
              <span className="sak-petal-pip sak-petal-pip--off h-3.5 w-2.5" />
              {owned}
            </div>
          </div>
        </div>
      </motion.button>
    );
  }

  return (
    <motion.button
      whileHover={{ y: -3 }}
      whileTap={{ scale: 0.98 }}
      transition={{ type: "spring", stiffness: 400, damping: 28 }}
      onClick={onOpen}
      data-kbd-tile
      onContextMenu={onContextMenu}
      data-drop-year={month.year ?? undefined}
      data-drop-month={month.month ?? undefined}
      // standard accents: a bit of the accent color in the card and border
      className="classic-month group relative flex h-full flex-col overflow-hidden rounded-xl border border-brand-500/25 bg-[color-mix(in_srgb,var(--color-brand-500)_7%,#18181b)] text-left outline-none focus-visible:ring-2 focus-visible:ring-brand-500"
    >
      <div className="relative aspect-square w-full grow overflow-hidden">
        <div className="h-full w-full transition-transform duration-500 group-hover:scale-105">
          {month.coverImage ? (
            <Cover path={month.coverImage} seed={month.label} rounded="rounded-none" />
          ) : (
            <MonthMosaic covers={mosaic.map((r) => r.cover)} seed={month.label} />
          )}
        </div>
        {state === "complete" && (
          <div className="absolute right-2 top-2 flex h-6 w-6 items-center justify-center rounded-full bg-emerald-500 shadow-lg">
            <Check className="h-4 w-4 text-white" strokeWidth={3} />
          </div>
        )}
        {month.verified && (
          <BadgeCheck
            className="absolute left-2 top-2 h-5 w-5 text-brand-300 drop-shadow-[0_1px_2px_rgba(0,0,0,0.9)]"
            aria-label={t("Verified by a template")}
          />
        )}
        {sdChip}
      </div>

      {/* classic-month-foot: hook for the classic "Premium look" (index.css) */}
      {/* one compact line like the premium themes: month left, right the ring (template,
          it already says how many) or the count. h-10 so all cards in a row match. */}
      <div className="classic-month-foot flex h-10 items-center justify-between gap-2 px-3">
        <div className="min-w-0 truncate text-sm font-semibold text-zinc-100">{label}</div>
        {tracked ? (
          <span title={tf("{owned}/{total} owned", { owned, total: month.officialTotal ?? 0 })} className="shrink-0">
            <ProgressRing value={pct} size={32} stroke={3} glow>
              <span className="text-[9px] font-bold tabular-nums">{Math.round(pct * 100)}%</span>
            </ProgressRing>
          </span>
        ) : (
          <span className="shrink-0 rounded-md border border-brand-500/25 bg-brand-500/10 px-1.5 py-0.5 text-[11px] font-semibold tabular-nums text-brand-200">
            {owned}
          </span>
        )}
      </div>
      {/* free / paid / leaked: a thin line along the bottom */}
      {accessLine}
    </motion.button>
  );
}

// memo: only the changed month re-renders (the store keeps the others the same object)
type MonthDialog = "tier" | "details" | "share";

/** Share a month: all its own files, like a reward's Share (phone, MEGA, a copy…). */
function MonthShare({ month, artistId, onClose }: { month: Month; artistId?: string; onClose: () => void }) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const { artists } = useData();
  const { showToast } = useActions();
  const [phone, setPhone] = useState(false);
  const [mega, setMega] = useState(false);
  const srcs = ownRewards(month)
    .flatMap((r) => r.images.map((im) => im.path))
    .filter((p): p is string => !!p);
  const creator = artists.find((a) => a.id === artistId)?.name;
  const name = creator ? `${creator} ${month.label}` : month.label;
  const saveCopy = async () => {
    const dir = await openFolderDialog({ directory: true, multiple: false, title: tf("Save “{name}” to…", { name }) });
    if (typeof dir !== "string") return;
    try {
      const n = await exportFiles(srcs, dir, name);
      showToast({ tone: "success", title: tf("Saved {what}", { what: tp("{n} files", n) }), detail: `${dir}\\${name}` });
    } catch (e) {
      showToast({ tone: "error", title: t("Couldn’t save a copy"), detail: `${e}` });
    }
  };
  return (
    <>
      {!phone && !mega && (
        <ShareSheet
          req={{ srcs, name, creator, image: srcs.length === 1 ? srcs[0] : null }}
          onPhone={() => setPhone(true)}
          onMega={() => setMega(true)}
          onSaveCopy={() => void saveCopy()}
          onClose={onClose}
        />
      )}
      <AnimatePresence>
        {phone && <SharePhoneModal srcs={srcs} name={name} onClose={onClose} />}
      </AnimatePresence>
      <AnimatePresence>
        {mega && <MegaUploadModal srcs={srcs} name={month.label} creator={creator} onClose={onClose} />}
      </AnimatePresence>
    </>
  );
}

/** The card with its dialogs (tier, details, share). */
function MonthCardWithDialogs(props: Omit<Parameters<typeof MonthCardBase>[0], "onDialog">) {
  const [dialog, setDialog] = useState<MonthDialog | null>(null);
  const { artistId } = useParams<{ artistId: string }>();
  const open = useCallback((kind: MonthDialog) => setDialog(kind), []);
  const close = () => setDialog(null);
  return (
    <>
      <MonthCardBase {...props} onDialog={open} />
      {dialog === "tier" && <MonthTierDialog month={props.month} artistId={artistId} onClose={close} />}
      {dialog === "details" && <MonthDetails month={props.month} onClose={close} />}
      {dialog === "share" && <MonthShare month={props.month} artistId={artistId} onClose={close} />}
    </>
  );
}

export const MonthCard = memo(MonthCardWithDialogs);

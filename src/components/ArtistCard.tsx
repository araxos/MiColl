import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { motion, useMotionValue } from "framer-motion";
import { useNavigate } from "react-router-dom";
import {
  Images,
  FolderOpen,
  Trash2,
  Plus,
  BadgeCheck,
  ClipboardList,
  CopyCheck,
  RefreshCw,
  Info,
  Pin,
  PinOff,
  EyeOff,
  Eye,
  UserCog,
  Award,
  Ban,
  Pencil,
  HardDrive,
  DatabaseBackup,
} from "lucide-react";
import { cn, softScale } from "@/lib/utils";
import { useT, useTf } from "@/lib/i18n";
import { Cover } from "@/components/Cover";
import { HoloCover } from "@/components/HoloCover";
import { TagParticles } from "@/components/TagParticles";
import { IriHoloCard } from "@/components/IriHoloCard";
import { IriTemplateHolo } from "@/components/IriTemplateHolo";
import { CyberHoloCard } from "@/components/CyberHoloCard";
import { CyberCardFrame, CyberCardScreen, CARD_CLIP } from "@/components/CyberCardFrame";
import { SakuraCardFrame, SakuraCardScreen, SAKURA_CARD_CLIP } from "@/components/SakuraCardFrame";
import { IriCardFrame, IriCardScreen } from "@/components/IriCardFrame";
import { RubyCardFrame, RubyCardFx, RubyCardScreen, RUBY_CARD_CLIP, RUBY_NAME } from "@/components/RubyCardFrame";
import { BackupMark } from "@/components/BackupMark";
import { CreatorDetails } from "@/components/CreatorDetails";
import { PlatformCheck } from "@/components/ThemeCheck";
import { useFx, useFxLive } from "@/lib/fx";
import { useWishItem } from "@/lib/wishes";
import { useCyberFrame } from "@/lib/cyberFrame";
import { useSakuraFrame } from "@/lib/sakuraFrame";
import { useIriFrame } from "@/lib/iriFrame";
import { useRubyFrame } from "@/lib/rubyFrame";
import { useTemplateFont } from "@/lib/templateFont";
import { useHideNames } from "@/lib/hideNames";
import { cardNameScale, useCardNameSize } from "@/lib/cardNameSize";
import { useCardMeta } from "@/lib/cardMeta";
import { useShowHidden } from "@/lib/showHidden";
import { GraveyardIcon } from "@/lib/graveyardIcon";
import { useCardPlus } from "@/lib/cardPlus";
import { useBackupMode } from "@/lib/backupMode";
import { useAccent, isPremium } from "@/lib/theme";
import { useActions } from "@/actions";
import { useLibraryActions } from "@/store";
import {
  revealArtist,
  folderPathOf,
  setArtistKind,
  sdMark,
  sdBackupDrop,
} from "@/api/library";
import type { MenuItem } from "@/components/ContextMenu";
import { tagDef, artistTags } from "@/lib/artistTags";
import { useClassIconOpacity } from "@/lib/classIconOpacity";
import { CREATOR_TYPES, creatorTypeDefs } from "@/lib/creatorTypes";
import { openDuplicates } from "@/lib/duplicates";
import { usePins, togglePin } from "@/lib/pins";
import { type Artist, ownRewards, platformStats } from "@/types";
import { PLATFORM_ICONS, normalizePlatform } from "@/lib/platformIcons";

/** Min font size for a card name (below that it's not readable). */
const NAME_MIN_PX = 9.5;
/** How much the letter spacing may shrink (fraction of the font size). */
const NAME_MIN_TRACK = -0.06;
/**
 * Name and "?" grow and shrink with the card, softer than the card (softScale).
 * The base sizes were made for the default 180px card, its caption row is ~152px.
 */
const CARD_REF_PX = 180;
const NAME_ROW_REF_PX = 152;

/** How long to hover a shortened name before the tooltip shows (long on purpose). */
const NAME_TIP_DELAY_MS = 3000;
/** Shorter delay when only the first word is shown. */
const NAME_TIP_SHORT_MS = 500;

/**
 * Card name on ONE line.
 * Too long: first drop later words ("Nora Vale Art" -> "Nora"), then shrink the font,
 * then tighten the spacing, truncate as last resort. Never two lines.
 * The width comes from the caption row minus the badges (measuring the heading
 * itself would feed back into the font size).
 * If the name isn't shown fully, hovering it shows the full name.
 */
function FitName({ name, base, className }: { name: string; base: number; className: string }) {
  const ref = useRef<HTMLHeadingElement>(null);
  const tipRef = useRef<HTMLDivElement>(null);
  const [cut, setCut] = useState(false);
  /** True if only the first word is shown. */
  const [short, setShort] = useState(false);
  const first = name.trim().split(/\s+/)[0] ?? name;
  const canShorten = first.length > 0 && first !== name.trim();
  /** Name position on screen and where the bubble ended up. */
  const [tip, setTip] = useState<{
    left: number;
    top: number;
    bottom: number;
    below: boolean;
  } | null>(null);
  const timer = useRef<number | undefined>(undefined);

  useLayoutEffect(() => {
    const el = ref.current;
    const row = el?.parentElement;
    if (!el || !row) return;

    // written straight to the node (a React round trip would flash the reset).
    // only "was it squeezed" goes to state, because it decides the tooltip.
    const measure = () => {
      // the base size follows the card size (softly), then the fitting below
      const start = base * softScale(row.clientWidth, NAME_ROW_REF_PX);
      el.style.fontSize = `${start}px`;
      el.style.letterSpacing = "normal";
      el.textContent = name;
      const full = el.scrollWidth;

      const gap = parseFloat(getComputedStyle(row).columnGap) || 0;
      let avail = row.clientWidth;
      for (const sib of row.children) {
        if (sib !== el) avail -= sib.getBoundingClientRect().width + gap;
      }
      if (avail <= 0 || full <= 0) return; // not laid out yet — no verdict to give

      // drop later words first, mirrored into state below
      const only = canShorten && full > avail;
      if (only) el.textContent = first;
      const text = only ? first : name;
      const natural = only ? el.scrollWidth : full;

      let size = start;
      let track = 0;
      if (natural > avail) {
        size = Math.max(NAME_MIN_PX, (start * avail) / natural);
        // text width scales with the font size
        const over = (natural * size) / start - avail;
        if (over > 0) {
          track = Math.max(-over / Math.max(1, text.length - 1), NAME_MIN_TRACK * size);
        }
      }

      el.style.fontSize = `${size}px`;
      el.style.letterSpacing = track ? `${track}px` : "normal";
      setShort(only);
      setCut(only || natural > avail);
    };

    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(row);
    // wait for the display font before measuring
    void document.fonts?.ready.then(measure).catch(() => {});
    return () => ro.disconnect();
  }, [name, base]);

  const hide = () => {
    window.clearTimeout(timer.current);
    setTip(null);
  };
  useEffect(() => hide, []);

  // hide the tooltip on scroll (it's fixed to the viewport)
  useEffect(() => {
    if (!tip) return;
    window.addEventListener("scroll", hide, true);
    return () => window.removeEventListener("scroll", hide, true);
  }, [tip]);

  // push the bubble back inside the window if needed
  useLayoutEffect(() => {
    const el = tipRef.current;
    if (!tip || !el) return;
    const r = el.getBoundingClientRect();
    const pad = 8;
    const half = r.width / 2;
    const lo = pad + half;
    const hi = window.innerWidth - pad - half;
    const left = hi >= lo ? Math.min(Math.max(tip.left, lo), hi) : window.innerWidth / 2;
    const below = tip.top - pad - r.height < pad; // no room above ⇒ hang it underneath
    if (Math.abs(left - tip.left) > 0.5 || below !== tip.below) setTip({ ...tip, left, below });
  }, [tip]);

  return (
    <>
      <h3
        // re-enable pointer events here, no stopPropagation so the card still opens
        className={cn(className, cut && "pointer-events-auto")}
        ref={ref}
        onMouseEnter={() => {
          if (!cut) return;
          timer.current = window.setTimeout(() => {
            const r = ref.current?.getBoundingClientRect();
            if (r) setTip({ left: r.left + r.width / 2, top: r.top, bottom: r.bottom, below: false });
          }, short ? NAME_TIP_SHORT_MS : NAME_TIP_DELAY_MS);
        }}
        onMouseLeave={hide}
      >
        {short ? first : name}
      </h3>
      {tip &&
        createPortal(
          <div
            ref={tipRef}
            style={{ left: tip.left, top: tip.below ? tip.bottom + 8 : tip.top - 8 }}
            className={cn(
              "pointer-events-none fixed z-[120] max-w-[18rem] -translate-x-1/2 rounded-md bg-black/90 px-2 py-1 text-[11px] font-medium text-white shadow-lg ring-1 ring-white/15",
              !tip.below && "-translate-y-full",
            )}
          >
            {name}
          </div>,
          document.body,
        )}
    </>
  );
}

/** Small "verified" check on a platform badge corner, in the theme's style. */
/** FNV-1a string hash -> stable seed for the per-artist holo. */
function hashStr(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

/**
 * Small seeded random generator (mulberry32) so each artist's holo is random but stable.
 */
function rng(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * Random holo settings per artist (hue, angle, scanlines, timing).
 * premium = stronger for template artists, soft = pastel pearl (iridescent).
 */
function holoVars(seed: string, premium: boolean, soft: boolean): React.CSSProperties {
  const r = rng(hashStr(seed));
  const rand = (min: number, max: number) => min + r() * (max - min);
  const baseAlpha = soft ? (premium ? 0.28 : 0.2) : premium ? 0.22 : 0.15;
  const sat = soft ? 85 : 100;
  const light = soft ? 82 : 62;
  const h1 = Math.floor(rand(0, 360));
  const h2 = Math.floor(h1 + rand(40, 120)) % 360;
  const h3 = Math.floor(h1 + rand(150, 260)) % 360;
  return {
    "--holo-angle": `${Math.floor(rand(96, 140))}deg`,
    "--holo-c1": `hsla(${h1}, ${sat}%, ${light}%, ${baseAlpha.toFixed(2)})`,
    "--holo-c2": `hsla(${h2}, ${sat}%, ${light - 2}%, ${(baseAlpha - 0.04).toFixed(2)})`,
    "--holo-c3": `hsla(${h3}, ${sat}%, ${light}%, ${(baseAlpha - 0.02).toFixed(2)})`,
    "--holo-scan": `hsla(${h1}, ${soft ? 70 : 90}%, ${soft ? 88 : 72}%, ${premium ? "0.06" : "0.05"})`,
    "--holo-scan-gap": `${Math.floor(rand(4, 7))}px`,
    // iridescent comes in bursts (5s shower + 15-30s pause), delay desyncs the cards
    "--holo-dur": soft
      ? `${rand(20, 35).toFixed(2)}s`
      : `${rand(premium ? 4.5 : 5.5, premium ? 7.5 : 9).toFixed(2)}s`,
    "--holo-delay": soft
      ? `${(-rand(0, 35)).toFixed(2)}s`
      : `${(-rand(0, 7)).toFixed(2)}s`,
    "--holo-prism": `${rand(6, 11).toFixed(2)}s`,
  } as React.CSSProperties;
}

/** Simple pushpin, colored with Tailwind fill-* classes. glow = neon halo (cyberpunk). */
function Pushpin({
  head,
  skirt,
  glow,
}: {
  head: string;
  skirt: string;
  glow?: string;
}) {
  return (
    <svg
      viewBox="0 0 24 34"
      className={`h-9 w-9 rotate-[24deg] ${glow ?? "drop-shadow-[0_2px_3px_rgba(0,0,0,0.4)]"}`}
    >
      {/* needle */}
      <path d="M11.3 17.5 L12 32 L12.7 17.5 Z" className="fill-zinc-400" />
      {/* where the needle leaves the head */}
      <ellipse cx="12" cy="17.5" rx="5" ry="2" className={skirt} />
      {/* round head */}
      <circle cx="12" cy="10" r="8" className={head} />
      {/* shine */}
      <ellipse
        cx="8.6"
        cy="7"
        rx="2.6"
        ry="1.5"
        className="fill-white/45"
        transform="rotate(-32 8.6 7)"
      />
    </svg>
  );
}

/**
 * Cyberpunk pin: octagon head + sharp needle, no curves.
 * fill colors it all (for the ghosts), faceted adds seams + circuit lines.
 */
function CyberPin({ fill, faceted, glow }: { fill: string; faceted?: boolean; glow?: string }) {
  return (
    <svg viewBox="0 0 24 34" className={`h-9 w-9 rotate-[24deg] ${glow ?? ""}`}>
      {/* needle + octagon head */}
      <path d="M10 17 L12 32 L14 17 Z" className={fill} />
      <path d="M7 2 L17 2 L20 5 L20 14 L17 17 L7 17 L4 14 L4 5 Z" className={fill} />
      {faceted && (
        <>
          {/* bevel facets */}
          <path d="M7 2 L4 5 L4 14 L7 17 Z" className="fill-black/30" />
          <path d="M17 2 L20 5 L20 14 L17 17 Z" className="fill-white/20" />
          {/* circuit lines */}
          <path
            d="M9 6 L15 6 M8 10 L16 10 M12 17 L12 31"
            stroke="#0b0b0b"
            strokeWidth="0.9"
            strokeOpacity="0.55"
          />
        </>
      )}
    </svg>
  );
}

/** How long one glitch of the cyberpunk pin lasts, and the quiet time between two. */
const PIN_BURST_MS = 1200;
const pinWait = () => 25_000 + Math.random() * 50_000;

/**
 * The cyberpunk pin: the yellow pin stands still, and now and then (every 25-75 s, at
 * random, each card on its own clock) it glitches for a moment: RGB split ghosts, a jitter,
 * slivers. No timer while the app idles or the card effects are off.
 */
function CyberCardPin() {
  const live = useFxLive("cards");
  const [burst, setBurst] = useState(false);
  useEffect(() => {
    if (!live) return;
    const t = window.setTimeout(() => setBurst((b) => !b), burst ? PIN_BURST_MS : pinWait());
    return () => window.clearTimeout(t);
  }, [live, burst]);
  const on = burst && live;
  return (
    <div className="relative h-9 w-9">
      {on && (
        <>
          {/* magenta - bottom left */}
          <div
            className="absolute inset-0 mix-blend-screen"
            style={{ transform: "translate(-2px,2px)", ...flicker("micoll-flicker 0.45s steps(2) infinite", 0.75) }}
          >
            <CyberPin fill="fill-[#ff2bd6]" />
          </div>
          {/* cyan - top right */}
          <div
            className="absolute inset-0 mix-blend-screen"
            style={{ transform: "translate(2px,-2px)", ...flicker("micoll-flicker 0.35s steps(2) 0.1s infinite", 0.75) }}
          >
            <CyberPin fill="fill-[#00e5ff]" />
          </div>
        </>
      )}
      {/* yellow pin, jitters only during a glitch */}
      <div className="absolute inset-0" style={on ? { animation: "micoll-icon-glitch 0.6s infinite" } : undefined}>
        <CyberPin fill="fill-[#fcee0a]" faceted glow="drop-shadow-[0_0_5px_rgba(252,238,10,0.85)]" />
      </div>
      {on && (
        <>
          {/* glitch slivers top right and bottom left */}
          <span
            className="absolute right-0 top-1 h-[2px] w-3.5 bg-[#00e5ff]"
            style={flicker("micoll-flicker 0.3s steps(2) infinite", 0.9)}
          />
          <span
            className="absolute right-1 top-2 h-[2px] w-2 bg-[#fcee0a]"
            style={flicker("micoll-flicker 0.4s steps(2) 0.1s infinite", 0.7)}
          />
          <span
            className="absolute bottom-2 left-0 h-[2px] w-3.5 bg-[#ff2bd6]"
            style={flicker("micoll-flicker 0.35s steps(2) 0.15s infinite", 0.9)}
          />
          <span
            className="absolute bottom-3 left-1 h-[2px] w-2 bg-[#00e5ff]"
            style={flicker("micoll-flicker 0.5s steps(2) 0.05s infinite", 0.7)}
          />
        </>
      )}
    </div>
  );
}

/** A flicker animation + opacity for an inline style. */
const flicker = (anim: string, o: number): React.CSSProperties =>
  ({ animation: anim, "--fx-o": o }) as React.CSSProperties;

/**
 * Pinned marker in the casual (non-premium) themes: a pin outline in the theme gradient,
 * standing on the middle of the card's top edge (the card gets a glowing rim, see
 * .card-pin-rim / .card-pin-halo). The classic pushpin (CardPin's last branch) is no
 * longer shown in these themes, kept for going back.
 */
function CasualPin() {
  return (
    <svg viewBox="0 0 24 24" className="card-pin-casual">
      <defs>
        {/* user space: the needle is a straight line, a bounding-box gradient can't paint it */}
        <linearGradient id="micoll-pin-casual" gradientUnits="userSpaceOnUse" x1="2" y1="2" x2="22" y2="22">
          <stop offset="0" style={{ stopColor: "var(--color-brand-300)" }} />
          <stop offset="0.5" style={{ stopColor: "var(--color-brand-500)" }} />
          <stop offset="1" style={{ stopColor: "var(--color-accent2-600)" }} />
        </linearGradient>
      </defs>
      <path d="M12 17v5" />
      <path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z" />
    </svg>
  );
}

/** One cherry blossom (5 notched petals), centred on x/y, size in px. */
function KanzashiBlossom({ x, y, size, turn }: { x: number; y: number; size: number; turn: number }) {
  return (
    <g transform={`translate(${x - size / 2} ${y - size / 2}) scale(${size / 100}) rotate(${turn} 50 50)`}>
      {[0, 72, 144, 216, 288].map((r) => (
        <path
          key={r}
          d="M50 57 C 38 50, 33 31, 39 12 L 50 21 L 61 12 C 67 31, 62 50, 50 57 Z"
          transform={`rotate(${r} 50 50)`}
          fill="url(#micoll-kz-petal)"
          stroke="#ec6aa8"
          strokeWidth={2.6}
          strokeLinejoin="round"
        />
      ))}
      <circle cx={50} cy={50} r={8} fill="#d6418f" />
      <circle cx={50} cy={50} r={3.5} fill="#fbbf24" />
    </g>
  );
}

/**
 * Sakura pin: a lacquered kanzashi hairpin stuck through the card corner, a cluster of
 * blossoms on its head and two gold dangles (bira) swaying off the side.
 * Drawn around the card corner (0/0 in the viewBox) at 40px (0.625 px per unit); the
 * negative margins move that point from the wrapper's offset (-right-2 -top-3) onto the
 * corner itself.
 */
function KanzashiPin() {
  return (
    <svg
      viewBox="-38 -30 64 64"
      className="-mr-[8px] -mt-[7px] block h-10 w-10 drop-shadow-[0_1px_2px_rgba(0,0,0,0.45)]"
    >
      <defs>
        <linearGradient id="micoll-kz-petal" x1="0" y1="1" x2="0" y2="0">
          <stop offset="0" stopColor="#fff3f8" />
          <stop offset="0.55" stopColor="#ffc8e1" />
          <stop offset="1" stopColor="#f58cbe" />
        </linearGradient>
        <linearGradient id="micoll-kz-gold" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#fff1c1" />
          <stop offset="0.5" stopColor="#e8b04a" />
          <stop offset="1" stopColor="#a8701c" />
        </linearGradient>
        <linearGradient id="micoll-kz-lac" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#b8336f" />
          <stop offset="1" stopColor="#5c1233" />
        </linearGradient>
      </defs>
      {/* the stick, going into the card, with a gold tip */}
      <path d="M8 -12 L-34 30" stroke="url(#micoll-kz-lac)" strokeWidth={3.4} strokeLinecap="round" />
      <path d="M6 -11 L-32 27" stroke="#ffd0e3" strokeOpacity={0.45} strokeWidth={0.8} strokeLinecap="round" />
      <circle cx={-34} cy={30} r={1.8} fill="url(#micoll-kz-gold)" />
      {/* gold collar under the head */}
      <path d="M1 -6 L5 -10" stroke="url(#micoll-kz-gold)" strokeWidth={5} />
      {/* the dangles, swaying from where they hang */}
      <g className="sak-kz-bira">
        <path d="M12 -4 V16 M16 -6 V10" stroke="url(#micoll-kz-gold)" strokeWidth={0.8} />
        <KanzashiBlossom x={12} y={19} size={7} turn={10} />
        <KanzashiBlossom x={16} y={12} size={6} turn={-15} />
      </g>
      {/* the blossom head */}
      <KanzashiBlossom x={10} y={-14} size={22} turn={12} />
      <KanzashiBlossom x={-1} y={-19} size={11} turn={-20} />
      <KanzashiBlossom x={19} y={-22} size={9} turn={30} />
    </svg>
  );
}

/** Outline of the Pyre tiara (a crescent with the logo's star in it) and its ruby, 100 units wide. */
const TIARA_BODY =
  "M50.0 30.3L49.7 36.7L48.9 41.3L47.8 45.2L46.2 48.4L44.2 50.9L41.9 52.7L40.3 53.4L39.1 53.7L36.7 54.0L38.5 54.1L40.3 54.6L41.9 55.3L43.8 56.6L45.4 58.5L46.9 60.8L48.0 63.5L48.9 66.5L50.0 64.8L51.1 66.5L52.0 63.5L53.1 60.8L54.6 58.5L55.8 57.1L57.6 55.6L59.2 54.8L61.5 54.1L63.3 54.0L60.9 53.7L59.7 53.4L58.1 52.7L55.8 50.9L53.8 48.4L52.8 46.6L52.0 44.5L50.9 40.4L50.2 35.7ZM4.4 46.8L6.9 53.4L8.6 56.4L10.3 58.3L13.3 59.7L14.1 63.6L15.2 67.0L16.7 70.2L17.6 71.7L19.5 74.2L19.5 74.5L19.3 74.7L18.9 74.7L15.5 73.4L13.6 72.5L10.2 70.4L8.7 69.2L11.6 71.7L16.5 75.3L20.1 77.5L24.1 79.5L28.4 81.0L33.0 82.2L40.2 83.5L45.0 84.0L50.0 84.2L55.0 84.0L59.8 83.5L67.0 82.2L71.6 81.0L75.9 79.5L79.9 77.5L83.5 75.3L88.4 71.7L91.3 69.2L89.8 70.4L86.4 72.5L84.5 73.4L81.1 74.7L80.8 74.7L80.5 74.5L80.5 74.2L82.4 71.7L83.3 70.2L84.8 67.0L85.9 63.6L86.7 59.7L89.7 58.3L90.6 57.4L91.6 56.1L93.1 53.4L95.6 46.8L94.4 48.7L92.6 50.7L88.0 54.7L87.4 54.6L87.3 54.4L87.0 51.4L86.6 49.5L85.5 45.9L82.8 40.5L77.5 31.4L78.4 33.3L79.7 37.2L80.3 41.0L80.4 44.7L80.1 49.9L79.2 57.6L78.3 60.3L77.0 62.9L75.4 65.2L72.7 68.2L61.5 77.4L58.7 79.2L51.3 79.3L50.0 82.0L48.7 79.3L41.3 79.2L38.5 77.4L27.3 68.2L24.6 65.2L23.0 62.9L21.7 60.3L20.8 57.6L19.9 49.9L19.6 44.7L19.7 41.0L20.3 37.2L21.6 33.3L22.5 31.4L17.2 40.5L14.5 45.9L13.4 49.5L13.0 51.4L12.7 54.6L12.4 54.7L12.0 54.7L8.1 51.4L6.0 49.1Z";
const TIARA_RUBY = "M50.0 66.4L53.9 72.3L50.0 80.0L46.1 72.3Z";

/**
 * Pyre pin: a chrome crescent tiara holding the logo's star, worn upright in the middle of the top
 * edge. The wrapper in ArtistCard centres it and lets the band sit on the edge.
 */
function RubyCrownPin() {
  return (
    <svg
      viewBox="-2 -8 104 98"
      className="block h-[34px] w-[36px] overflow-visible [filter:drop-shadow(0_0_3px_#ff1464)_drop-shadow(0_0_7px_rgba(255,20,100,0.75))]"
    >
      <defs>
        <linearGradient id="micoll-crown-chrome" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#ffffff" />
          <stop offset="0.3" stopColor="#c9c3d1" />
          <stop offset="0.5" stopColor="#ffe6f0" />
          <stop offset="0.68" stopColor="#7e7688" />
          <stop offset="1" stopColor="#f4f0f6" />
        </linearGradient>
        <linearGradient id="micoll-crown-ruby" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#ff5c93" />
          <stop offset="0.4" stopColor="#e0115f" />
          <stop offset="0.75" stopColor="#9e0636" />
          <stop offset="1" stopColor="#4a0219" />
        </linearGradient>
      </defs>
      <g>
        <path
          d={TIARA_BODY}
          fill="url(#micoll-crown-chrome)"
          fillRule="evenodd"
          stroke="#4a0c22"
          strokeWidth={1.4}
          paintOrder="stroke"
        />
        <path d={TIARA_RUBY} fill="url(#micoll-crown-ruby)" stroke="#ffd6e4" strokeWidth={0.5} />
      </g>
    </svg>
  );
}

/**
 * The "pinned" marker on the card corner. Pushpin for basic accents, kanzashi hairpin
 * for sakura, glitching neon pin for cyberpunk, sparkle trio for iridescent, tiara for
 * corruptruby.
 */
function CardPin({ accent }: { accent: string }) {
  if (accent === "sakura") return <KanzashiPin />;
  if (accent === "corruptruby") return <RubyCrownPin />;
  if (accent === "iridescent") {
    // three sparkles in a little cluster, the big one with a pastel glow. Goes with the
    // lit top edge on the card (.iri-pin-edge / .iri-pin-veil)
    const spark = (x: number, y: number, r: number) =>
      `M${x} ${y - r} L${x + r * 0.12} ${y - r * 0.12} L${x + r} ${y} L${x + r * 0.12} ${y + r * 0.12} ` +
      `L${x} ${y + r} L${x - r * 0.12} ${y + r * 0.12} L${x - r} ${y} L${x - r * 0.12} ${y - r * 0.12}Z`;
    return (
      <svg
        viewBox="0 0 44 44"
        overflow="visible"
        className="h-11 w-11"
        style={{ animation: "micoll-iri-mark 6s ease-in-out infinite" }}
      >
        <defs>
          <linearGradient id="micoll-pin-trio" x1="0" y1="1" x2="1" y2="0">
            <stop offset="0" stopColor="#bae6fd" />
            <stop offset="0.35" stopColor="#a7f3d0" />
            <stop offset="0.7" stopColor="#f5c2ff" />
            <stop offset="1" stopColor="#c4b5fd" />
          </linearGradient>
          <filter id="micoll-pin-trio-soft" x="-80%" y="-80%" width="260%" height="260%">
            <feGaussianBlur stdDeviation="2.2" />
          </filter>
        </defs>
        <circle cx="24" cy="18" r="9" fill="url(#micoll-pin-trio)" opacity="0.35" filter="url(#micoll-pin-trio-soft)" />
        <circle cx="24" cy="18" r="5" fill="white" opacity="0.65" filter="url(#micoll-pin-trio-soft)" />
        <path d={spark(24, 18, 11)} fill="white" />
        <circle cx="10" cy="30" r="2.5" fill="white" opacity="0.65" filter="url(#micoll-pin-trio-soft)" />
        <path d={spark(10, 30, 5.5)} fill="white" />
        <path d={spark(35, 33, 3.6)} fill="white" />
      </svg>
    );
  }
  if (accent === "cyberpunk") return <CyberCardPin />;
  // basic accents: pushpin in the brand color
  return <Pushpin head="fill-brand-500" skirt="fill-brand-700" />;
}

/**
 * Folded corner "set type" ribbon on cards without a creator type.
 * Click opens the type picker. Styled per theme, shows a "?".
 * Gone once a type is set.
 */
function TypeCorner({
  accent,
  onOpen,
}: {
  accent: string;
  onOpen: (e: React.MouseEvent) => void;
}) {
  const t = useT();
  const cyber = accent === "cyberpunk";
  const irid = accent === "iridescent";
  const sakura = accent === "sakura";
  const ruby = accent === "corruptruby";
  // top right corner fold
  const tri = "polygon(100% 0, 0 0, 100% 100%)";
  // "?" is black on cyberpunk yellow, white elsewhere
  const qClass = cyber ? "text-zinc-950" : "text-white";

  // follows the card size softly (zoom scales the hit area too, not just the look)
  const ref = useRef<HTMLDivElement>(null);
  const [scale, setScale] = useState(1);
  useLayoutEffect(() => {
    const card = ref.current?.parentElement;
    if (!card) return;
    const place = () => setScale(softScale(card.clientWidth, CARD_REF_PX));
    place();
    const ro = new ResizeObserver(place);
    ro.observe(card);
    return () => ro.disconnect();
  }, [irid]);

  // mouse: open at the cursor, keyboard: under the corner
  const open = (e: React.MouseEvent | React.KeyboardEvent) => {
    e.stopPropagation();
    const me = e as React.MouseEvent;
    if (typeof me.clientX === "number" && (me.clientX || me.clientY)) {
      onOpen(me);
      return;
    }
    const r = e.currentTarget.getBoundingClientRect();
    onOpen({
      preventDefault() {},
      stopPropagation() {},
      clientX: r.left + r.width / 2,
      clientY: r.bottom,
    } as React.MouseEvent);
  };

  const buttonProps = {
    ref,
    style: { zoom: scale },
    role: "button",
    tabIndex: 0,
    "aria-label": t("Set creator type"),
    title: t("Set creator type — model, artist, cosplayer…"),
    onClick: open,
    onKeyDown: (e: React.KeyboardEvent) => {
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        open(e);
      }
    },
  } as const;

  // iridescent: no fold, a small glass disc with a turning pearl ring (.iri-type-dot)
  if (irid) {
    return (
      <div
        {...buttonProps}
        className="iri-type-dot fx-corner absolute right-3 top-3 z-20 flex h-7 w-7 cursor-pointer items-center justify-center rounded-full outline-none"
      >
        <span className="iri-type-dot-q pointer-events-none text-[13px] font-bold leading-none">
          ?
        </span>
      </div>
    );
  }

  return (
    <div
      {...buttonProps}
      className={cn(
        "fx-corner absolute right-0 top-0 z-20 h-12 w-12 cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-white/70",
        // classic accents: hooks for the "Premium look" (index.css), inert without it
        !cyber && !sakura && !ruby && "classic-corner-wrap",
      )}
    >
      {cyber ? (
        <>
          {/* magenta/cyan ghosts + yellow base */}
          <div
            className="absolute inset-0 mix-blend-screen"
            style={{
              clipPath: tri,
              background: "#ff2bd6",
              transform: "translate(-1.5px,1.5px)",
              ...flicker("micoll-flicker 2.3s steps(2) .3s infinite", 0.7),
            }}
          />
          <div
            className="absolute inset-0 mix-blend-screen"
            style={{
              clipPath: tri,
              background: "#00e5ff",
              transform: "translate(1.5px,-1.5px)",
              ...flicker("micoll-flicker 1.7s steps(2) infinite", 0.7),
            }}
          />
          <div
            className="absolute inset-0 shadow-[0_0_8px_rgba(252,238,10,0.6)]"
            style={{ clipPath: tri, background: "#fcee0a", animation: "micoll-icon-glitch 3.4s infinite" }}
          />
        </>
      ) : ruby ? (
        // the corner cut away to black, only the cut glows (index.css .ruby-cut-line)
        <svg viewBox="-48 0 48 48" className="absolute inset-0 h-full w-full overflow-visible">
          <polygon points="0,0 -46,0 0,46" fill="#080206" />
          <path className="ruby-cut-line" d="M-46,0 L0,46" fill="none" />
          <text
            x={-13}
            y={18}
            textAnchor="middle"
            fontFamily="var(--ruby-display)"
            fontWeight={700}
            fontSize={14}
            fill="#ffd6e4"
          >
            ?
          </text>
        </svg>
      ) : sakura ? (
        // an omikuji (paper fortune slip) hanging from the top edge on a red thread,
        // its "?" in ink. Sways a little (index.css .sak-omikuji).
        <svg
          viewBox="-48 0 48 48"
          className="absolute inset-0 h-full w-full overflow-visible drop-shadow-[0_2px_3px_rgba(0,0,0,0.45)]"
        >
          <defs>
            <linearGradient id="micoll-omikuji" x1="0" y1="0" x2="1" y2="1">
              <stop offset="0" stopColor="#fff8fb" />
              <stop offset="1" stopColor="#f6d7e5" />
            </linearGradient>
          </defs>
          <g className="sak-omikuji">
            <path d="M-26 -2 V6" stroke="#c81e5b" strokeWidth={1.6} />
            <g transform="rotate(-8 -26 26)">
              <rect x={-34} y={6} width={16} height={34} rx={1.5} fill="url(#micoll-omikuji)" stroke="#f9a8d4" strokeWidth={0.7} />
              <rect x={-34} y={12} width={16} height={5} fill="#c81e5b" />
              <text
                x={-26}
                y={33}
                textAnchor="middle"
                fontFamily="'Kaisei Decol', serif"
                fontWeight={700}
                fontSize={13}
                fill="#6e2048"
              >
                ?
              </text>
            </g>
          </g>
        </svg>
      ) : (
        <div
          className="classic-corner absolute inset-0 bg-gradient-to-bl from-brand-400 to-brand-600"
          style={{ clipPath: tri }}
        />
      )}
      {/* sakura writes its "?" on the slip, corruptruby into the cut */}
      {!sakura && !ruby && (
        <span
          className={cn(
            "pointer-events-none absolute right-3 top-2 text-[13px] font-extrabold leading-none drop-shadow-[0_1px_2px_rgba(0,0,0,0.45)]",
            qClass,
            !cyber && "classic-corner-q",
          )}
        >
          ?
        </span>
      )}
    </div>
  );
}

function ArtistCardBase({
  artist,
  holoTier = 0,
  aspect = "aspect-[4/5]",
  wave = 0,
}: {
  artist: Artist;
  holoTier?: number;
  /**
   * Card shape from the dashboard (the virtual grid needs the same value for row height).
   */
  aspect?: string;
  /**
   * Diagonal distance from the top left (row + column). Used as delay for the cyberpunk
   * glitch wave.
   */
  wave?: number;
}) {
  const t = useT();
  const tf = useTf();
  const navigate = useNavigate();
  const { openMenu, requestDelete, addRewards, rescanArtist, bringBackFromSd, showToast } =
    useActions();
  const showHidden = useShowHidden();
  const [detailsOpen, setDetailsOpen] = useState(false);
  // only the stable store part, otherwise every card re-renders on every change
  const { backed, refresh, setArtistClass, setArtistHidden, setArtistGraveyard } =
    useLibraryActions();

  const pStats = artist.platforms.map(platformStats);
  const owned = pStats.reduce((s, x) => s + x.ownedRewards, 0);
  const total = pStats.reduce((s, x) => s + x.totalRewards, 0);
  // only show owned/total when a template tracks at least one period
  const tracked = pStats.some((x) => x.tracked);

  // one icon per platform this artist has rewards in
  const ownedPlatforms = new Set(
    artist.platforms
      .filter((p) => p.months.some((m) => ownRewards(m).length > 0))
      .map((p) => normalizePlatform(p.name)),
  );
  // MiSD state of this creator's rewards (only for the menu), no borrowed collabs
  const allOwned = artist.platforms
    .flatMap((p) => p.months.flatMap((m) => ownRewards(m)))
    .filter((r) => r.status === "owned");
  const sdOn = allOwned.filter((r) => r.sdVolume);
  const sdQueued = allOwned.filter((r) => !r.sdVolume && r.sdMarked).length;
  const sdBackedUp = allOwned.filter((r) => !r.sdVolume && r.sdBackup);
  const sdBackupQueued = allOwned.filter((r) => !r.sdVolume && r.sdBackupMarked).length;

  const pins = usePins();
  const pinned = pins.has(artist.id);
  const badges = PLATFORM_ICONS.filter((p) => ownedPlatforms.has(p.key));
  // platforms with verified periods get a check on the badge
  const verifiedPlatforms = new Set(
    artist.platforms.filter((p) => p.verified).map((p) => normalizePlatform(p.name)),
  );
  const tag = tagDef(artist.tag);
  const classIconOpacity = useClassIconOpacity();
  // no creator type -> show the "set type" fold
  const noType = creatorTypeDefs(artist.kind).length === 0;
  const showTypeCorner = backed && noType;
  const openTypeMenu = (e: React.MouseEvent) =>
    openMenu(
      e,
      CREATOR_TYPES.map((ct) => ({
        label: t(ct.label),
        icon: <ct.Icon className={`h-4 w-4 ${ct.color}`} />,
        onClick: () => void setArtistKind(artist.id, ct.key).then(() => refresh()),
      })),
    );

  // premium hover: tag icons floating along the edges (falling on sakura)
  // holo/frame effects and the class icons on hover each have their own switch
  const holoFx = useFx("holo");
  // the VHS screen of the cyberpunk frame (scanlines, shine, tape tears) has its own
  const vhsFx = useFx("vhs");
  const tagsFx = useFx("tags");
  // a pulled cover is a holo that moves under the mouse, the card tilts with it
  const tilt = {
    rotateX: useMotionValue(0),
    rotateY: useMotionValue(0),
    transformPerspective: useMotionValue(0),
  };
  const hideNames = useHideNames();
  const wishItem = useWishItem();
  const nameSize = useCardNameSize();
  // platform logos + reward count under the name
  const cardMeta = useCardMeta();
  // the hover "+" button
  const showPlus = useCardPlus();
  const backupMode = useBackupMode();
  const accent = useAccent();
  const [hovered, setHovered] = useState(false);

  // holo per artist (cyberpunk). Template artists get the stronger one.
  const irid = accent === "iridescent";
  const cyber = accent === "cyberpunk";
  const sak = accent === "sakura";
  /** The three paid themes (they have their own hover effect). */
  const premium = irid || cyber || sak;
  const hasTemplate = !!artist.verified || !!artist.personalLog;
  // cyberpunk frame option: clips the card and replaces the holo/foil
  const frameSetting = useCyberFrame();
  const cyberFrame = cyber && frameSetting;
  // sakura frame option: petal shape instead of sak-edge + holo
  const sakFrameSetting = useSakuraFrame();
  const sakFrame = sak && sakFrameSetting;
  // iridescent frame option: drop outline instead of iri-edge + holo
  const iriFrameSetting = useIriFrame();
  const iriFrame = irid && iriFrameSetting;
  // corruptruby frame option: the neon/chrome frame instead of the running light
  const ruby = accent === "corruptruby";
  const rubyFrameSetting = useRubyFrame();
  const rubyFrame = ruby && rubyFrameSetting;
  // true if the name uses a display font (template font on AND the accent has one)
  const displayFace = useTemplateFont() && hasTemplate && (irid || cyber || sak || ruby);
  // any frame replaces the edge, so treat them as one flag where it doesn't matter
  const framed = cyberFrame || sakFrame || iriFrame || rubyFrame;
  // square corners on iridescent and on framed cards
  const cardRadius = irid || framed ? "rounded-none" : "rounded-2xl";
  // these holos tilt the card themselves
  const tiltsItself = holoFx && !framed && hasTemplate && premium;
  const holoStyle = holoVars(artist.id + artist.name, hasTemplate, irid);

  // MiSD submenu: move and backup are separate queues
  const sdChildren: MenuItem[] = !backed
    ? []
    : [
        ...(allOwned.length > sdOn.length
          ? [
              sdQueued > 0
                ? {
                    label: tf("Unmark move ({n})", { n: sdQueued }),
                    icon: <HardDrive className="h-4 w-4" />,
                    onClick: () =>
                      void sdMark({ artistId: Number(artist.id), marked: false }).then(() =>
                        refresh(),
                      ),
                  }
                : {
                    label: t("Move to disk"),
                    icon: <HardDrive className="h-4 w-4" />,
                    onClick: () =>
                      void sdMark({ artistId: Number(artist.id), marked: true }).then(() =>
                        refresh(),
                      ),
                  },
              sdBackupQueued > 0
                ? {
                    label: tf("Unmark backup ({n})", { n: sdBackupQueued }),
                    icon: <DatabaseBackup className="h-4 w-4" />,
                    onClick: () =>
                      void sdMark({
                        artistId: Number(artist.id),
                        marked: false,
                        mode: "backup",
                      }).then(() => refresh()),
                  }
                : {
                    label: t("Back up to disk"),
                    icon: <DatabaseBackup className="h-4 w-4" />,
                    onClick: () =>
                      void sdMark({
                        artistId: Number(artist.id),
                        marked: true,
                        mode: "backup",
                      }).then(() => refresh()),
                  },
            ]
          : []),
        ...(sdBackedUp.length
          ? [
              {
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
                              title: tf("MiSD: removed {moved} backups, {failed} failed", {
                                moved: s.moved,
                                failed: s.failed,
                              }),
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
              },
            ]
          : []),
        ...(sdOn.length
          ? [
              {
                label: tf("Bring back ({n})", { n: sdOn.length }),
                icon: <HardDrive className="h-4 w-4" />,
                onClick: () => void bringBackFromSd(sdOn.map((r) => Number(r.id))),
              },
            ]
          : []),
      ];

  const onContextMenu = (e: React.MouseEvent) =>
    openMenu(e, [
      // quick buttons at the top: Details, Rename, Reload
      {
        label: t("Details"),
        icon: <Info className="h-4 w-4" />,
        quick: 0,
        onClick: () => setDetailsOpen(true),
      },
      {
        label: t("Show in Explorer"),
        icon: <FolderOpen className="h-4 w-4" />,
        onClick: () => void revealArtist(artist.id),
        copyPath: () => folderPathOf("artist", artist.id),
      },
      ...wishItem(artist.previewPath),
      {
        label: pinned ? t("Unpin from top") : t("Pin to top"),
        icon: pinned ? <PinOff className="h-4 w-4" /> : <Pin className="h-4 w-4" />,
        onClick: () => togglePin(artist.id),
      },
      // hiding is saved in the library, "Show hidden creators" brings it back
      ...(backed
        ? [
            {
              label: artist.hidden ? t("Show on dashboard") : t("Hide creator"),
              icon: artist.hidden ? (
                <Eye className="h-4 w-4" />
              ) : (
                <EyeOff className="h-4 w-4" />
              ),
              onClick: () => {
                setArtistHidden(artist.id, !artist.hidden);
                if (!artist.hidden && !showHidden) {
                  showToast({
                    tone: "success",
                    title: tf("{name} hidden", { name: artist.name }),
                    detail: t("Right-click the settings gear to see hidden creators."),
                  });
                }
              },
            },
          ]
        : []),
      // pick the artist's class (click the active one or "Remove" to clear it)
      ...(backed
        ? [
            {
              label: t("Class"),
              icon: <Award className="h-4 w-4" />,
              children: [
                ...artistTags().map((tag) => ({
                  label: artist.tag === tag.key ? `${t(tag.label)} ✓` : t(tag.label),
                  icon: <tag.Icon className={`h-4 w-4 ${tag.color}`} fill="currentColor" />,
                  onClick: () =>
                    setArtistClass(artist.id, artist.tag === tag.key ? null : tag.key),
                })),
                ...(artist.tag
                  ? [
                      {
                        label: t("Remove class"),
                        icon: <Ban className="h-4 w-4" />,
                        danger: true,
                        onClick: () => setArtistClass(artist.id, null),
                      },
                    ]
                  : []),
              ],
            },
          ]
        : []),
      // set type, only when none is set yet (otherwise in the Details panel)
      ...(backed && creatorTypeDefs(artist.kind).length === 0
        ? [
            {
              label: t("Set type"),
              icon: <UserCog className="h-4 w-4" />,
              children: CREATOR_TYPES.map((ct) => ({
                label: t(ct.label),
                icon: <ct.Icon className={`h-4 w-4 ${ct.color}`} />,
                onClick: () => void setArtistKind(artist.id, ct.key).then(() => refresh()),
              })),
            },
          ]
        : []),
      {
        label: t("Rename"),
        icon: <Pencil className="h-4 w-4" />,
        quick: 1,
        // opens Details with the name selected (renaming also renames the folder)
        onClick: () => navigate(`/artist/${artist.id}?details=1&rename=1`),
      },
      {
        label: t("Find duplicates"),
        icon: <CopyCheck className="h-4 w-4" />,
        onClick: () => openDuplicates({ label: artist.name, artistId: Number(artist.id) }),
      },
      ...(sdChildren.length
        ? [{ label: "MiSD", icon: <HardDrive className="h-4 w-4" />, children: sdChildren }]
        : []),
      // right above Delete: the soft version, the creator and files stay
      ...(backed
        ? [
            {
              label: artist.graveyard ? t("Bring back from graveyard") : t("Move to graveyard"),
              icon: <GraveyardIcon className="h-4 w-4" />,
              onClick: () =>
                void setArtistGraveyard(artist.id, !artist.graveyard)
                  .then(() =>
                    showToast({
                      tone: "success",
                      title: artist.graveyard
                        ? tf("{name} is back on the dashboard", { name: artist.name })
                        : tf("{name} moved to the graveyard", { name: artist.name }),
                      detail: artist.graveyard
                        ? undefined
                        : t("The graveyard button in the top bar shows it again."),
                    }),
                  )
                  .catch((err) =>
                    showToast({
                      tone: "error",
                      title: t("Couldn’t move the creator’s folder"),
                      detail: `${err}`,
                    }),
                  ),
            },
          ]
        : []),
      {
        // only this creator (see rescanArtist in actions.tsx)
        label: t("Reload"),
        icon: <RefreshCw className="h-4 w-4" />,
        quick: 2,
        onClick: () => rescanArtist(artist.id),
      },
      {
        label: t("Delete creator…"),
        icon: <Trash2 className="h-4 w-4" />,
        danger: true,
        onClick: () => requestDelete({ title: artist.name, artistId: artist.id }),
      },
    ]);

  return (
    <motion.button
      style={tilt}
      whileHover={{ y: -4 }}
      whileTap={{ scale: 0.98 }}
      transition={{ type: "spring", stiffness: 400, damping: 28 }}
      onClick={() => navigate(`/artist/${artist.id}`)}
      onContextMenu={onContextMenu}
      // arrow keys move between the cards (GridKeys.tsx)
      data-kbd-tile
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      // drop target: files dropped here go to this artist
      data-drop-artist={artist.name}
      data-drop-nodate={artist.noDates ? "1" : "0"}
      // hidden creators (while shown) are a bit faded
      className={cn(
        "group relative text-left outline-none focus-visible:ring-2 focus-visible:ring-brand-500",
        cardRadius,
        artist.hidden && "opacity-55 saturate-50 transition hover:opacity-100 hover:saturate-100",
      )}
      title={artist.hidden ? `${artist.name} — hidden from the dashboard` : undefined}
    >
      {/* clipped card body. The pin is outside the clip so it can hang over the corner. */}
      <div
        className={`relative overflow-hidden shadow-lg shadow-black/20 ${cardRadius} ${
          cyberFrame
            ? "bg-[#0b0b12]"
            : sakFrame
              ? "bg-[#1b1016]"
              : rubyFrame
                ? "bg-[#14040a]"
              : iriFrame
                ? // No `iri-edge` here: that draws its own gradient border, and a
                  // border on a clipped body gets sliced by the drop outline. The
                  // rim over the top is the edge now.
                  "bg-[#0c0a14]"
                : irid
                  ? "iri-edge"
                  : sak
                    ? "sak-edge"
                    : cn(
                        "classic-card border border-zinc-800 bg-zinc-900",
                        ruby && hasTemplate && "ruby-card-silver",
                      )
        }`}
        // clip to the frame outline so the cover ends at the border.
        // Not on iridescent: its cut corners are filled by the frame, a clip would remove
        // them.
        style={
          cyberFrame
            ? { clipPath: CARD_CLIP }
            : sakFrame
              ? { clipPath: SAKURA_CARD_CLIP }
              : rubyFrame
                ? { clipPath: RUBY_CARD_CLIP }
                : undefined
        }
      >
      <div className={cn("w-full overflow-hidden", aspect)}>
        <div className="relative h-full w-full transition-transform duration-500 group-hover:scale-105">
          <Cover
            path={artist.previewPath}
            alts={artist.previewAlts}
            seed={artist.name}
            label={artist.name}
            rounded="rounded-none"
            keep
          />
          <HoloCover path={artist.previewPath} on={hovered} tilt={tiltsItself ? undefined : tilt} />
        </div>
      </div>

      {ruby && <div aria-hidden className="ruby-cover-vignette" />}

      {/* holo overlay. Iridescent: template cards get IriTemplateHolo, others IriHoloCard.
          Sakura: template cards get IriTemplateHolo in blossom colours, others a blossom
          sheen (.micoll-holo). Cyberpunk: template cards get CyberHoloCard, others the CSS
          sheen. Other accents: none. */}
      {/* framed cards have their own effects instead of the holo */}
      {cyberFrame && vhsFx && (
        <CyberCardScreen tone={hasTemplate ? "yellow" : "cyan"} wave={wave} />
      )}
      {/* every framed card, each one has its own timer (see SakuraCardScreen) */}
      {sakFrame && holoFx && <SakuraCardScreen tone={hasTemplate ? "bloom" : "petal"} />}
      {iriFrame && holoFx && <IriCardScreen tone={hasTemplate ? "prism" : "pearl"} />}
      {/* always there: the grain stays, embers only with the fx */}
      {rubyFrame && <RubyCardScreen tone={hasTemplate ? "neon" : "chrome"} />}
      {/* iridescent pinned: a soft veil of light from the lit top edge (index.css) */}
      {pinned && irid && (
        <span aria-hidden className={cn("iri-pin-veil", iriFrame && "iri-pin-veil--cut")} />
      )}

      {holoFx &&
        !framed &&
        (ruby ? (
          // the running light with its bursts of sparks
          <RubyCardFx template={hasTemplate} />
        ) : irid ? (
          hasTemplate ? (
            <IriTemplateHolo />
          ) : (
            <IriHoloCard hovered={hovered} tier={holoTier} />
          )
        ) : sak && hasTemplate ? (
          // sakura template cards: the template holo in blossom colours, with petals
          <IriTemplateHolo skin="sak" />
        ) : cyber && hasTemplate ? (
          <CyberHoloCard />
        ) : (
          <div
            aria-hidden
            style={holoStyle}
            className={`micoll-holo pointer-events-none absolute inset-0 z-10 rounded-2xl${
              hasTemplate ? " micoll-holo--premium" : ""
            }`}
          />
        ))}

      {/* the frame: yellow = template creator, cyan = the rest */}
      {cyberFrame && <CyberCardFrame tone={hasTemplate ? "yellow" : "cyan"} wave={wave} />}
      {/* sakura: deep rose = template, pale pink = the rest */}
      {sakFrame && <SakuraCardFrame tone={hasTemplate ? "bloom" : "petal"} />}
      {/* iridescent: full spectrum = template, paler = the rest */}
      {iriFrame && <IriCardFrame tone={hasTemplate ? "prism" : "pearl"} />}

      {tagsFx && tag && hovered && (
        <TagParticles
          Icon={tag.Icon}
          colorClass={tag.color}
          // the iridescent streak is only for the Star class
          direction={
            accent === "sakura"
              ? "fall"
              : accent === "cyberpunk"
                ? "glitch"
                : accent === "iridescent" && tag.key === "star"
                  ? "shoot"
                  : "rise"
          }
        />
      )}

      {/* class icon top left. Its visibility is a setting (0% = not rendered).
          On premium accents it fades out on hover (the hover effect replaces it). */}
      {tag && classIconOpacity > 0 && (
        // own layer as query container (container-type on the card root would break fixed
        // children)
        <div className="pointer-events-none absolute inset-0 z-10 [container-type:size]">
          <div
            className="absolute left-2 top-2 transition-opacity duration-200 ease-out"
            style={{ opacity: premium && tagsFx && hovered ? 0 : classIconOpacity / 100 }}
          >
            <tag.Icon
              aria-label={tag.label}
              className={`${tag.color} drop-shadow-[0_1px_3px_rgba(0,0,0,0.8)]`}
              fill="currentColor"
              // 24px on the default 180px card, scales with the card. 8px inset stays
              // fixed.
              style={{ width: "13.33cqw", height: "13.33cqw" }}
            />
          </div>
        </div>
      )}

      {/* "+" add rewards on hover (top right). Opens a folder picker, archives can be
          dropped.
          Can be turned off in Settings. */}
      {showPlus && (
      <span
        role="button"
        tabIndex={0}
        title={tf("Add a folder to {name} (drag a .zip/.rar/.7z onto the card for archives)", { name: artist.name })}
        onClick={(e) => {
          e.stopPropagation();
          void addRewards({ artist: artist.name, noDates: artist.noDates });
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            e.stopPropagation();
            void addRewards({ artist: artist.name, noDates: artist.noDates });
          }
        }}
        className={cn(
          "absolute top-2 z-10 flex h-8 w-8 items-center justify-center rounded-full bg-transparent text-white opacity-0 transition-all hover:bg-white/5 focus-visible:opacity-100 group-hover:opacity-100",
          // move left of the "set type" fold
          showTypeCorner ? "right-12" : "right-2",
        )}
      >
        <Plus className="h-5 w-5 drop-shadow-[0_1px_3px_rgba(0,0,0,0.9)]" />
      </span>
      )}

      {/* "set type" fold, only without a type */}
      {showTypeCorner && <TypeCorner accent={accent} onOpen={openTypeMenu} />}

      {/* corruptruby: the dark floor only comes up on hover, to keep the name readable */}
      {ruby && (
        <div
          aria-hidden
          className={cn(
            "pointer-events-none absolute inset-x-0 bottom-0 h-[46%] bg-gradient-to-t from-black/85 via-black/40 to-transparent opacity-0 transition-opacity duration-300 ease-out group-hover:opacity-100 group-focus-visible:opacity-100",
            rubyFrame && "z-[16]",
          )}
        />
      )}

      {/* caption: the name, on hover it moves up and the platforms + count appear */}
      <div
        className={cn(
          "pointer-events-none absolute inset-x-0 -bottom-0 bg-gradient-to-t to-transparent px-3.5",
          // one or two lines, a lighter shadow when the platform row is off
          cardMeta
            ? "from-black/85 via-black/40 pb-2 pt-7"
            : "from-black/65 via-black/25 pb-2.5 pt-5",
          // iridescent frame, single line: lift the name off the frame's bottom edge
          // (template creators only, the others keep it low)
          iriFrame && !cardMeta && hasTemplate && "pb-4",
          // corruptruby: no dark floor, the name carries its own tight shadow
          ruby &&
            "!from-transparent !via-transparent [text-shadow:0_1px_3px_rgba(0,0,0,0.95),0_0_10px_rgba(0,0,0,0.7)]",
          // corruptruby frame: clear of the mark on the bottom edge
          rubyFrame && "z-[16] !pb-[15%]",
          // cyberpunk frame: just above the frame's lower trace (y 457 of 480, bottom is a %
          // of the height like the frame), the dark floor goes on below it to the edge
          cyberFrame &&
            cn(
              "!bottom-[5.5%] !pb-1.5 after:absolute after:inset-x-0 after:top-full after:h-screen after:content-['']",
              cardMeta ? "after:bg-black/85" : "after:bg-black/65",
            ),
          // with hidden names fade the whole shadow with the text
          hideNames &&
            "opacity-0 transition-opacity duration-300 ease-out group-hover:opacity-100 group-focus-visible:opacity-100",
        )}
      >
        <div
          className={cn(
            "flex min-w-0 items-center gap-1.5",
            // framed cards center the name
            framed && "justify-center",
            hideNames &&
              "translate-y-1 opacity-0 transition-all duration-300 ease-out group-hover:translate-y-0 group-hover:opacity-100 group-focus-visible:translate-y-0 group-focus-visible:opacity-100",
          )}
        >
          <FitName
            name={artist.name}
            className={cn(
              "min-w-0 truncate font-semibold leading-tight text-white",
              // template cards use the display font on the name only
              hasTemplate && "cc-template-type",
              // sakura: every name in its title font (index.css)
              sak && "sak-name",
              // framed cards color the name like the border (yellow/cyan)
              cyberFrame &&
                (hasTemplate
                  ? "text-[#FCEE0A] [text-shadow:0_2px_12px_rgba(7,7,10,0.95)]"
                  : "text-[#00F0FF] [text-shadow:0_2px_12px_rgba(7,7,10,0.95)]"),
              // same on sakura
              sakFrame &&
                (hasTemplate
                  ? "text-[#ffd0e3] [text-shadow:0_2px_12px_rgba(24,10,18,0.95)]"
                  : "text-[#ffe6f2] [text-shadow:0_2px_12px_rgba(24,10,18,0.95)]"),
              // corruptruby: uppercase Italiana on a neon glow, like a stage sign
              rubyFrame && RUBY_NAME,
              // and on iridescent
              iriFrame &&
                (hasTemplate
                  ? "text-[#e6dcff] [text-shadow:0_2px_12px_rgba(10,10,20,0.95)]"
                  : "text-[#f2f0ff] [text-shadow:0_2px_12px_rgba(10,10,20,0.95)]"),
            )}
            // name size: smaller for KDA, bigger for the cyberpunk font, else 15px (keys
            // off displayFace)
            // times the size step from Settings (4 = these sizes)
            base={
              (displayFace && irid
                ? 10.5
                : displayFace && cyber
                  ? 13
                  : displayFace && (sak || ruby)
                    ? 16
                    : irid
                      ? 13
                      : 15) *
              cardNameScale(nameSize)
            }
          />
          {artist.verified ? (
            // hide the verified check when the display font already shows it's a template
            displayFace ? null : (
              <BadgeCheck
                aria-label={t("Verified template")}
                className="h-4 w-4 shrink-0 text-brand-300 drop-shadow-[0_1px_2px_rgba(0,0,0,0.9)]"
              />
            )
          ) : artist.personalLog ? (
            <ClipboardList
              aria-label={t("Personal collection log")}
              className="h-4 w-4 shrink-0 text-zinc-300 drop-shadow-[0_1px_2px_rgba(0,0,0,0.9)]"
            />
          ) : null}
          {/* no MiSD marker here, it's shown on month/reward cards (actions stay in the
              menu) */}
        </div>
        {cardMeta && (
        <div
          className={cn(
            "flex max-h-0 translate-y-2 items-center gap-2.5 overflow-hidden text-[9.5px] text-zinc-300 opacity-0 transition-all duration-300 ease-out group-hover:mt-1.5 group-hover:max-h-12 group-hover:translate-y-0 group-hover:opacity-100",
            // clear of the tribal strip on the sides of a Pyre template card
            rubyFrame && hasTemplate && "px-[14%]",
          )}
        >
          {badges.map((b) => (
            <span key={b.key} className="relative inline-flex">
              <img
                src={b.src}
                alt={b.label}
                title={
                  verifiedPlatforms.has(b.key)
                    ? tf("Verified {platform} rewards", { platform: b.label })
                    : tf("Contains {platform} rewards", { platform: b.label })
                }
                className={`${b.size} object-contain drop-shadow-[0_1px_3px_rgba(0,0,0,0.9)]`}
              />
              {verifiedPlatforms.has(b.key) && <PlatformCheck />}
            </span>
          ))}
          <span className="ml-auto inline-flex items-center gap-1">
            <Images className="h-3 w-3" />
            {tracked ? `${owned}/${total}` : owned}
          </span>
        </div>
        )}
      </div>
      </div>

      {/* outside the clip: its jewel and shards reach over the card's edge */}
      {rubyFrame && <RubyCardFrame tone={hasTemplate ? "neon" : "chrome"} />}

      {detailsOpen && (
        <CreatorDetails
          artist={artist}
          onClose={() => setDetailsOpen(false)}
          onOpenPanel={() => {
            setDetailsOpen(false);
            navigate(`/artist/${artist.id}?details=1`);
          }}
        />
      )}

      {/* casual themes: glowing rim (plus a light running round it while animations are
          on) and the pin in the middle of the top edge */}
      {pinned && !isPremium(accent) && (
        <>
          <span aria-hidden className={cn("card-pin-rim pointer-events-none absolute inset-0 z-20", cardRadius)} />
          <span aria-hidden className="card-pin-halo pointer-events-none absolute -inset-[2px] z-20 rounded-[18px]" />
          <div
            aria-label={t("Pinned")}
            className="pointer-events-none absolute left-1/2 top-[-15px] z-30 -translate-x-1/2"
          >
            <CasualPin />
          </div>
        </>
      )}
      {/* premium themes: their own pin outside the clip, top right (Pyre: top centre) */}
      {/* iridescent pinned: the top edge lights up (with the frame it starts after the
          cut corner) */}
      {pinned && irid && (
        <span aria-hidden className={cn("iri-pin-edge", iriFrame && "iri-pin-edge--cut")} />
      )}
      {pinned && isPremium(accent) && (
        <div
          aria-label={t("Pinned")}
          // fx-pin: the "Pin, NEW badge and corners" animation switch (index.css)
          className={cn(
            "fx-pin pointer-events-none absolute z-30",
            accent === "corruptruby"
              ? "left-1/2 top-[-24px] -translate-x-1/2"
              : irid
                ? "-right-3.5 -top-4"
                : "-right-2 -top-3",
          )}
        >
          <CardPin accent={accent} />
        </div>
      )}
      {/* last and highest: over the frames, the pin and the "?" */}
      {backed && backupMode && <BackupMark rewards={allOwned} />}
    </motion.button>
  );
}

// memo so unchanged cards don't re-render while scrolling (artists are stable refs)
export const ArtistCard = memo(ArtistCardBase);

import { useState } from "react";
import type { CoinState } from "@/api/library";
import { COIN_TEXT, METALS, NAME_IS_TITLE, coinIcon, formatValue, metalOf, packsFor } from "@/lib/achievements";
import { useLanguage, useT, useTf, useTp } from "@/lib/i18n";
import { cn } from "@/lib/utils";

/**
 * One coin of the Achievements page. Front: a four-pointed star standing out of the metal
 * (Bronze, Silver, Gold, Holo; Holo looks different in every theme, index.css .ach-*),
 * the icon struck into it; the MiCollector stays clean, no icon. Back (a click turns it):
 * the tier's name, the day it was reached and the count. Locked: dark, a ring with how
 * far it is to the next tier. A secret one says "???" until it's there.
 */
export function Coin({
  coin,
  size = "md",
  /** shown on the back of Devotion (null: hidden in SFW and safe mode) */
  creator,
  bare,
  packs,
  onSeen,
}: {
  coin: CoinState;
  size?: "md" | "lg" | "sm";
  creator?: string | null;
  /** only the coin, no words under it */
  bare?: boolean;
  /** with the booster packs its tiers bring */
  packs?: boolean;
  /** the mouse came onto a NEW coin (its badge goes) */
  onSeen?: () => void;
}) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const lang = useLanguage();
  const [turned, setTurned] = useState(false);
  const Icon = coinIcon(coin.icon);
  const PackIcon = coinIcon("BoosterPack");
  const metal = metalOf(coin.tier, coin.tiers);
  const hidden = coin.group === "secret" && coin.tier === 0;
  const maxed = coin.tier >= coin.tiers;
  // the next tier's need (or the last one's when it's all there)
  const need = coin.needs[Math.min(coin.tier, coin.needs.length - 1)];
  const prevNeed = coin.tier > 0 && !maxed ? coin.needs[coin.tier - 1] : 0;
  const part = maxed ? 1 : Math.max(0, Math.min(1, (coin.value - prevNeed) / Math.max(1, need - prevNeed)));
  const text = COIN_TEXT[coin.id] ?? { title: coin.id, what: "" };
  const title = NAME_IS_TITLE.has(coin.id) ? text.title : t(text.title);
  const tierName = coin.tier > 0 ? coin.names[coin.tier - 1] : null;
  const metalName = coin.tier > 0 ? (coin.tiers === 1 ? t("Holo") : t(METALS[coin.tier - 1])) : t("Locked");
  const date = coin.tier > 0 ? new Date(coin.dates[coin.tier - 1] * 1000).toLocaleDateString(lang) : null;
  const count = maxed
    ? formatValue(coin.id, coin.value, lang)
    : `${formatValue(coin.id, coin.value, lang)} / ${formatValue(coin.id, need, lang)}`;
  // a small one (the message in the corner) only shows its face
  const still = size === "sm";
  // a tier reached and not looked at yet
  const fresh = !!coin.fresh && !still && !!onSeen;

  // the ring: r 47 of a 100 box
  const ring = 2 * Math.PI * 47;

  return (
    <div
      onMouseEnter={fresh ? onSeen : undefined}
      className={cn(
        "ach-slot relative flex flex-col items-center text-center",
        size === "lg" ? "w-52" : size === "sm" ? "w-auto" : "w-36",
      )}
    >
      <button
        type="button"
        data-size={size}
        data-metal={metal}
        data-turned={turned || undefined}
        aria-pressed={still ? undefined : turned}
        tabIndex={still ? -1 : undefined}
        title={hidden || still ? undefined : t("Click to turn it")}
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => !hidden && !still && setTurned((v) => !v)}
        className="ach-coin relative"
      >
        {/* reached (or a tier up) and not looked at yet: goes with the mouse on it */}
        {fresh && (
          <span className="new-badge pointer-events-none absolute -right-1 -top-1 z-10 px-1.5 py-0.5 text-[10px] font-bold uppercase">
            {t("New")}
          </span>
        )}
        {/* how far to the next tier */}
        {!maxed && !hidden && !still && (
          <svg className="ach-ring pointer-events-none absolute" viewBox="0 0 100 100" aria-hidden>
            <circle cx="50" cy="50" r="47" className="ach-ring-track" />
            {part > 0 && (
              <circle
                cx="50"
                cy="50"
                r="47"
                className="ach-ring-fill"
                strokeDasharray={ring}
                strokeDashoffset={ring * (1 - part)}
              />
            )}
          </svg>
        )}
        <span className="ach-thick" aria-hidden />
        <span className="ach-turn">
          <span className="ach-face ach-front">
            <Star />
            {hidden ? (
              <span className="ach-secret">???</span>
            ) : coin.group === "crown" ? null : (
              <Icon className="ach-icon" strokeWidth={2} />
            )}
          </span>
          {!still && (
            <span className="ach-face ach-back">
              <Star back />
              <span className="ach-back-metal">{metalName}</span>
              {tierName && <span className="ach-back-name">{tierName}</span>}
              {date && <span className="ach-back-date">{date}</span>}
              <span className="ach-back-count">{count}</span>
              {creator && <span className="ach-back-creator">{creator}</span>}
            </span>
          )}
        </span>
      </button>
      {!bare && (
        <div className="mt-3 min-w-0 max-w-full">
          <p className="ach-title text-sm font-semibold leading-tight [overflow-wrap:anywhere]">
            {hidden ? "???" : title}
          </p>
          <p className="ach-tier text-xs font-medium leading-tight">
            {/* a secret one's name is its title already */}
            {coin.group === "secret" ? t("Secret") : (tierName ?? tf("Next: {name}", { name: coin.names[0] }))}
          </p>
          {!hidden && <p className="ach-what mt-1 text-[11px] leading-snug">{t(text.what)}</p>}
          {!hidden && !maxed && <p className="ach-count mt-0.5 text-[11px] tabular-nums">{count}</p>}
          {packs && !hidden && (
            <p className="ach-packs mt-1.5 flex items-center justify-center gap-1 text-[11px] font-semibold tabular-nums">
              <PackIcon className="mr-0.5 h-3.5 w-3.5 opacity-70" />
              {coin.needs.map((_, i) => (
                <span
                  key={i}
                  data-metal={metalOf(i + 1, coin.tiers)}
                  data-have={i < coin.tier ? "" : undefined}
                  title={`${t(coin.tiers === 1 ? "Holo" : METALS[i])}: ${tp("+{n} booster packs", packsFor(i + 1, coin.tiers))}`}
                >
                  {packsFor(i + 1, coin.tiers)}
                </span>
              ))}
            </p>
          )}
        </div>
      )}
    </div>
  );
}

/** The four-pointed star, its points on the inner rim. */
const STAR = "M50,4.5 C53,36 64,47 95.5,50 C64,53 53,64 50,95.5 C47,64 36,53 4.5,50 C36,47 47,36 50,4.5 Z";

/** The coin's relief: the thin rim, the four corners, the star standing out of them.
 *  The back only gets the rim (its words need the calm metal). */
function Star({ back }: { back?: boolean }) {
  return (
    <svg className="ach-star" viewBox="0 0 100 100" aria-hidden>
      <circle className="ach-st-rim" cx="50" cy="50" r="49.4" />
      <circle className="ach-st-corner" cx="50" cy="50" r="45.5" />
      {!back && (
        <>
          {[
            [26, 26],
            [74, 26],
            [26, 74],
            [74, 74],
          ].map(([x, y]) => (
            <circle key={`${x}-${y}`} cx={x} cy={y} r="15" fill="url(#ach-st-dome)" />
          ))}
          <path className="ach-st-star" d={STAR} filter="url(#ach-st-lift)" />
          <path className="ach-st-bevel" d={STAR} transform="translate(50 50) scale(0.88) translate(-50 -50)" />
        </>
      )}
    </svg>
  );
}

/** The light that strikes the icons into the metal, the star's shadow and the domed
 *  corners (once in the app, referenced by url()). */
export function CoinDefs() {
  return (
    <svg width="0" height="0" className="pointer-events-none absolute" aria-hidden>
      <defs>
        <filter id="ach-raise" x="-20%" y="-20%" width="140%" height="140%" colorInterpolationFilters="sRGB">
          <feGaussianBlur in="SourceAlpha" stdDeviation="0.7" result="blur" />
          <feSpecularLighting
            in="blur"
            surfaceScale="2.6"
            specularConstant="1.15"
            specularExponent="20"
            lightingColor="#ffffff"
            result="spec"
          >
            <feDistantLight azimuth="235" elevation="42" />
          </feSpecularLighting>
          <feComposite in="spec" in2="SourceAlpha" operator="in" result="specIn" />
          <feComposite in="SourceGraphic" in2="specIn" operator="arithmetic" k1="0" k2="1" k3="0.85" k4="0" />
        </filter>
        <filter id="ach-st-lift" x="-10%" y="-10%" width="120%" height="120%">
          <feDropShadow dx="0.5" dy="0.8" stdDeviation="0.9" floodColor="#000" floodOpacity="0.35" />
        </filter>
        <radialGradient id="ach-st-dome" cx="0.42" cy="0.4" r="0.6">
          <stop offset="0" stopColor="#fff" stopOpacity="0.16" />
          <stop offset="1" stopColor="#fff" stopOpacity="0" />
        </radialGradient>
      </defs>
    </svg>
  );
}

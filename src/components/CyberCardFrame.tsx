import { useEffect, useId, useState } from "react";
import { useFx, useFxIdle } from "@/lib/fx";

/**
 * Cyberpunk card frame for dashboard cards (when the theme's frame option is on).
 * Yellow for creators with a template, cyan for the rest. The offset "ghost" copies
 * in the other colors make it glitch (off when animations are off).
 * Drawn at 340x480 and stretched. non-scaling-stroke keeps the lines even.
 * CARD_CLIP cuts the card to the same outline, edit both together.
 */

/** Frame outline as a % polygon for clip-path (SVG points / 340 x 480). */
export const CARD_CLIP =
  "polygon(0.588% 5.833%, 8.235% 0.417%, 69.412% 0.417%, 73.529% 3.333%, 99.412% 3.333%, 99.412% 80.833%, 94.118% 84.583%, 94.118% 99.583%, 29.412% 99.583%, 25.294% 96.667%, 0.588% 96.667%)";

/**
 * The chip's contact strip along the bottom (memory card look): a dark pad that follows
 * the outline's bottom 4 units in, black at the bottom fading out toward its top, and gold
 * contacts on it across the whole width. The long ones (every third) all reach up to
 * y 450, their feet follow the pad, so over the higher left part they're shorter; a
 * short one is always 15/22 of a long one there.
 */
const PAD = "M6,446 L312,446 L318,452 L318,474 L100,474 L86,460 L6,460 Z";
/** The pad's bottom at x (its slant between x 86 and 100). */
const padBottom = (x: number) => (x >= 100 ? 474 : x <= 86 ? 460 : 460 + (x - 86));
const PINS = Array.from({ length: 44 }, (_, i) => {
  const x = 10 + i * 7;
  const foot = padBottom(x) - 2;
  const h = i % 3 === 0 ? foot - 450 : ((foot - 450) * 15) / 22;
  return { x, top: foot - h, h };
});

const OUTLINE =
  "M2,28 L28,2 L236,2 L250,16 L338,16 L338,388 L320,406 L320,478 L100,478 L86,464 L2,464 Z";

/** One color version of the frame: outline, inner line and HUD ticks. */
function Frame({ color }: { color: string }) {
  return (
    <g fill="none" stroke={color} strokeWidth={4} vectorEffect="non-scaling-stroke">
      <path d={OUTLINE} />
      {/* line inside the top-left corner */}
      <path d="M10,34 L34,10 L232,10" strokeWidth={2} opacity={0.55} vectorEffect="non-scaling-stroke" />
      {/* tabs on the right edge */}
      <rect x={322} y={296} width={14} height={30} fill={color} stroke="none" />
      <rect x={326} y={60} width={6} height={6} fill={color} stroke="none" />
      <path d="M330,404 L330,440" vectorEffect="non-scaling-stroke" />
    </g>
  );
}

/** Delay per diagonal step (s), so the cards glitch like one wave. */
const WAVE_STEP = 0.09;

export function CyberCardFrame({ tone, wave = 0 }: { tone: "yellow" | "cyan"; wave?: number }) {
  const anim = useFx("holo");
  const delay = `${(wave * WAVE_STEP).toFixed(2)}s`;
  const main = tone === "yellow" ? "#FCEE0A" : "#00F0FF";
  // the ghosts use the two other colors
  const ghostA = tone === "yellow" ? "#00F0FF" : "#FCEE0A";
  const ghostB = "#FF003C";
  // the contacts' gold, one gradient per card
  // (only letters/digits, React's id has characters url(#…) may not take)
  const gold = "cp-gold" + useId().replace(/[^a-zA-Z0-9_-]/g, "");
  return (
    <svg
      aria-hidden
      viewBox="0 0 340 480"
      preserveAspectRatio="none"
      className="pointer-events-none absolute inset-0 z-20 h-full w-full"
    >
      {anim && (
        <>
          {/* opacity comes from the keyframes. The delay puts the card in the wave. */}
          <g
            style={{
              animation: "micoll-cp-ghost-a 5.5s steps(1, end) infinite",
              animationDelay: delay,
              opacity: 0,
            }}
          >
            <Frame color={ghostA} />
          </g>
          <g
            style={{
              animation: "micoll-cp-ghost-b 5.5s steps(1, end) infinite",
              animationDelay: delay,
              opacity: 0,
            }}
          >
            <Frame color={ghostB} />
          </g>
        </>
      )}
      {/* the chip's contact strip: the dark pad, then the gold contacts on it */}
      <defs>
        <linearGradient id={gold} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#fff2b0" />
          <stop offset="0.5" stopColor="#d9a93a" />
          <stop offset="1" stopColor="#8a6418" />
        </linearGradient>
        {/* the pad: black at the bottom, see-through at the top */}
        <linearGradient id={`${gold}-pad`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#030305" stopOpacity={0} />
          <stop offset="1" stopColor="#030305" stopOpacity={0.95} />
        </linearGradient>
      </defs>
      <path d={PAD} fill={`url(#${gold}-pad)`} />
      <Frame color={main} />
      {PINS.map((p) => (
        <rect key={p.x} x={p.x - 1.6} y={p.top} width={3.2} height={p.h} fill={`url(#${gold})`} />
      ))}
    </svg>
  );
}

/**
 * Effects inside a framed card: scanlines, a shine and tape tears.
 * All in percent so it fits any tile shape. Clipped by the frame.
 */
export function CyberCardScreen({ tone, wave = 0 }: { tone: "yellow" | "cyan"; wave?: number }) {
  // shine in the opposite color (yellow card -> blue shine, blue card -> red)
  const shine = tone === "yellow" ? "rgba(0,240,255,0.38)" : "rgba(255,0,60,0.34)";
  // same wave delay as the frame glitch (the shine is random on purpose)
  const tearDelay = `${(wave * WAVE_STEP).toFixed(2)}s`;
  // one pass, then a long random wait, so the cards don't pulse together
  const [sweeping, setSweeping] = useState(false);
  const idle = useFxIdle();
  useEffect(() => {
    if (idle) return;
    // running: remove after 5s (in case onAnimationEnd never fires).
    // idle: wait 30s-3min for the next one.
    const delay = sweeping ? 5_000 : 30_000 + Math.random() * 150_000;
    const t = setTimeout(() => setSweeping(!sweeping), delay);
    return () => clearTimeout(t);
  }, [sweeping, idle]);

  return (
    <div aria-hidden className="pointer-events-none absolute inset-0 z-[15] overflow-hidden">
      {/* scanlines (multiply, very faint) */}
      <div
        className="absolute inset-0 mix-blend-multiply"
        style={{
          backgroundImage:
            "repeating-linear-gradient(180deg, rgba(0,0,0,0.1) 0px, rgba(0,0,0,0.1) 1px, transparent 1px, transparent 4px)",
          animation: "micoll-cp-crawl 6s linear infinite",
        }}
      />
      {/* the shine, only mounted for one pass */}
      {sweeping && (
        <div
          className="absolute inset-x-0 top-0 h-[14%]"
          style={{
            background: `linear-gradient(180deg, transparent, ${shine}, transparent)`,
            animation: "micoll-cp-sweep 4.2s linear 1",
          }}
          onAnimationEnd={() => setSweeping(false)}
        />
      )}
      {/* tape tears (red band + cyan line) on the same delay as the frame glitch.
          top/opacity also set here so the band isn't visible before its delay */}
      <div
        className="absolute inset-x-0 h-[1.7%] mix-blend-screen"
        style={{
          background: "rgba(255,0,60,0.18)",
          animation: "micoll-cp-tear 15s steps(1, end) infinite",
          animationDelay: tearDelay,
          top: "12%",
          opacity: 0,
        }}
      />
      <div
        className="absolute inset-x-0 h-[0.8%] mix-blend-screen"
        style={{
          background: "rgba(0,240,255,0.24)",
          animation: "micoll-cp-tear 15s steps(1, end) infinite",
          animationDelay: `${(wave * WAVE_STEP + 0.35).toFixed(2)}s`,
          top: "12%",
          opacity: 0,
        }}
      />
    </div>
  );
}

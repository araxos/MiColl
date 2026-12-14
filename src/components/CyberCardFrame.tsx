import { useEffect, useState } from "react";
import { useFx, useFxIdle } from "@/lib/fx";

/**
 * Cyberpunk card frame for dashboard cards (when the theme's frame option is on), the
 * same design as on the phone: a notch in the middle of each side, thick slots on the
 * frame line (top right step and in both notches), two thin blue traces inside with
 * yellow solder dots. Yellow frame / red slots for creators with a template, cyan / pink
 * for the rest. The offset "ghost" copies (outline and slots only) in the other colors
 * make it glitch every 12 s (off when animations are off).
 * Drawn at 340x480 and stretched. non-scaling-stroke keeps the lines even.
 * CARD_CLIP cuts the card to the same outline, edit both together.
 */

/** Frame outline as a % polygon for clip-path (SVG points / 340 x 480). */
export const CARD_CLIP =
  "polygon(0.588% 5.833%, 8.235% 0.417%, 69.412% 0.417%, 73.529% 3.333%, 99.412% 3.333%, 99.412% 34.167%, 95.882% 36.458%, 95.882% 50.625%, 99.412% 52.917%, 99.412% 80.833%, 94.118% 84.583%, 94.118% 99.583%, 29.412% 99.583%, 25.294% 96.667%, 0.588% 96.667%, 0.588% 64.792%, 4.118% 62.292%, 4.118% 47.083%, 0.588% 44.792%)";

const OUTLINE =
  "M2,28 L28,2 L236,2 L250,16 L338,16 L338,164 L326,175 L326,243 L338,254 L338,388 L320,406 L320,478 L100,478 L86,464 L2,464 L2,311 L14,299 L14,226 L2,215 Z";
/** The slots on the frame line: the top right step and both notches. */
const SLOTS = "M250,16 L338,16 M326,175 L326,243 M14,226 L14,299";
/** The inner traces. */
const TRACES = "M23,85 L23,37 L37,23 L227,23 L241,34 L317,34 L317,113 M317,311 L317,378 L303,393 L303,457 L170,457";
/** Solder dots: zero-length lines with round caps, so they stay round when stretched. */
const DOTS = "M23,85 l0,0 M317,113 l0,0 M317,311 l0,0 M170,457 l0,0";

/**
 * Template cards get "hacked" on hover: the traces turn red and these branches grow out of
 * the solder dots across the card (drawn in by their dash, index.css .cp-hack). Drawn in
 * the box's own units (no non-scaling stroke: the dash needs pathLength).
 */
const HACK = [
  "M23,85 L23,118 L48,143 L48,186",
  "M130,23 L130,48 L152,70 L232,70",
  "M317,60 L280,60 L268,48",
  "M317,113 L290,140 L290,168",
  "M317,311 L292,286 L292,262 L270,262",
  "M303,420 L272,420 L258,406 L258,372",
  "M170,457 L44,457 L30,443 L30,360",
];
/** Short stubs that sprout off the traces and the branches right after them. */
const STUBS = [
  "M60,23 L60,34",
  "M90,23 L90,30 L97,37",
  "M190,23 L190,36",
  "M255,34 L255,45 L263,53",
  "M23,60 L33,60 L39,66",
  "M48,160 L60,160",
  "M200,70 L200,82",
  "M232,70 L244,82",
  "M290,150 L278,150",
  "M317,90 L306,90",
  "M292,275 L280,275",
  "M317,350 L306,350 L300,356",
  "M258,390 L246,390",
  "M303,440 L290,440",
  "M30,400 L42,400",
  "M30,380 L20,370",
  "M90,457 L90,447",
];
/** Dots at the branches' and stubs' ends, they light up when those arrive. */
const HACK_DOTS = [...HACK, ...STUBS]
  .map((d) => `M${d.split(" ").pop()!.slice(1)} l0,0`)
  .join(" ");

/** One color version of the frame: outline and slots, the main one also the traces. */
function Frame({ color, slot, traces = false }: { color: string; slot: string; traces?: boolean }) {
  return (
    <g fill="none" vectorEffect="non-scaling-stroke">
      {traces && (
        <>
          <path
            d={TRACES}
            className="cp-trace"
            stroke="#00F0FF"
            strokeOpacity={0.45}
            strokeWidth={1.5}
            vectorEffect="non-scaling-stroke"
          />
          <path
            d={DOTS}
            className="cp-dot"
            stroke="#FCEE0A"
            strokeWidth={6}
            strokeLinecap="round"
            vectorEffect="non-scaling-stroke"
          />
        </>
      )}
      <path d={OUTLINE} stroke={color} strokeWidth={4} vectorEffect="non-scaling-stroke" />
      <path d={SLOTS} stroke={slot} strokeWidth={7} vectorEffect="non-scaling-stroke" />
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
              animation: "micoll-cp-ghost-a 12s steps(1, end) infinite",
              animationDelay: delay,
              opacity: 0,
            }}
          >
            <Frame color={ghostA} slot={ghostA} />
          </g>
          <g
            style={{
              animation: "micoll-cp-ghost-b 12s steps(1, end) infinite",
              animationDelay: delay,
              opacity: 0,
            }}
          >
            <Frame color={ghostB} slot={ghostB} />
          </g>
        </>
      )}
      {/* template cards: the hack on hover (only with the card animations on) */}
      <g className={tone === "yellow" && anim ? "cp-hack" : undefined}>
        <Frame color={main} slot={tone === "yellow" ? "#FF003C" : "#FF2BD6"} traces />
        {tone === "yellow" && anim && (
          <g fill="none">
            {HACK.map((d, i) => (
              <path
                key={d}
                d={d}
                pathLength={1}
                className="cp-hack-path"
                stroke="#FF003C"
                strokeWidth={2.2}
                style={{ transitionDelay: `${0.05 + i * 0.07}s` }}
              />
            ))}
            {/* the stubs come quick, one after the other, while the branches grow */}
            {STUBS.map((d, i) => (
              <path
                key={d}
                d={d}
                pathLength={1}
                className="cp-hack-path"
                stroke="#FF003C"
                strokeWidth={1.8}
                style={{ transitionDelay: `${0.2 + i * 0.03}s`, transitionDuration: "0.22s" }}
              />
            ))}
            <path d={HACK_DOTS} className="cp-hack-dot" stroke="#FF003C" strokeWidth={5} strokeLinecap="round" />
          </g>
        )}
      </g>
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

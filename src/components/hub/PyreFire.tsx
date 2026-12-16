import type { CSSProperties } from "react";
import { ImagePlus } from "lucide-react";
import { Thumb } from "@/components/hub/shared";
import { cn } from "@/lib/utils";

/**
 * The pieces of Pyre's Wallpaper Hub: photos with burning edges and the fire under them.
 * The torn edges (masks) and the flames are small SVGs with a noise filter, built once and
 * used as CSS images, so nothing is computed while they move (index.css .ruby-burn /
 * .ruby-fire).
 */
const svgUrl = (svg: string) => `url("data:image/svg+xml,${encodeURIComponent(svg)}")`;

/** A photo's burnt outline: a box torn by noise. Only the mask is torn, not the picture. */
const burnt = (w: number, h: number, inset: number, freq: string, scale: number, seed: number) =>
  svgUrl(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" preserveAspectRatio="none">` +
      `<filter id="b" x="0" y="0" width="${w}" height="${h}" filterUnits="userSpaceOnUse">` +
      `<feTurbulence type="fractalNoise" baseFrequency="${freq}" numOctaves="4" seed="${seed}"/>` +
      `<feDisplacementMap in="SourceGraphic" scale="${scale}" xChannelSelector="R" yChannelSelector="G"/></filter>` +
      `<rect x="${inset}" y="${inset}" width="${w - 2 * inset}" height="${h - 2 * inset}" fill="#fff" filter="url(#b)"/></svg>`,
  );
const BIG_EDGES = [3, 8, 12, 21].map((seed) => burnt(300, 200, 12, ".03 .04", 26, seed));
const SMALL_EDGES = [5, 9].map((seed) => burnt(150, 110, 7, ".05 .06", 14, seed));

/** Fire along the bottom: three layers of glow, torn upward by noise. */
const flames = (w: number, h: number, high: number, seed: number) => {
  const layers: [number, string, number, string, string, number][] = [
    [0.95, ".016 .006", 120, "#c00d45", "#ff1464", 1.6],
    [0.7, ".026 .009", 85, "#ff1464", "#ff6a6a", 1.1],
    [0.42, ".045 .014", 50, "#ff5a7a", "#ffc9a8", 0.6],
  ];
  const drawn = layers.map(([part, freq, scale, from, to, blur], i) => {
    const top = Math.round(h - high * part);
    return (
      `<linearGradient id="g${i}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${from}" stop-opacity="0"/>` +
      `<stop offset=".6" stop-color="${from}" stop-opacity=".55"/><stop offset="1" stop-color="${to}" stop-opacity=".8"/></linearGradient>` +
      `<filter id="t${i}" x="-100" y="-60" width="${w + 200}" height="${h + 160}" filterUnits="userSpaceOnUse">` +
      `<feTurbulence type="fractalNoise" baseFrequency="${freq}" numOctaves="3" seed="${seed + i * 5}"/>` +
      `<feDisplacementMap in="SourceGraphic" scale="${Math.round((scale * h) / 170)}" xChannelSelector="R" yChannelSelector="G"/>` +
      `<feGaussianBlur stdDeviation="${blur}"/></filter>` +
      `<rect x="-80" y="${top}" width="${w + 160}" height="${h - top + 60}" fill="url(#g${i})" filter="url(#t${i})"/>`
    );
  });
  return svgUrl(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" preserveAspectRatio="none">${drawn.join("")}</svg>`,
  );
};
const BIG_FIRE = flames(892, 170, 150, 4);
const SMALL_FIRE = flames(294, 74, 62, 9);

export function Fire({ small = false, className }: { small?: boolean; className?: string }) {
  return (
    <span
      aria-hidden
      className={cn("ruby-fire", small && "ruby-fire--small", className)}
      style={{ backgroundImage: small ? SMALL_FIRE : BIG_FIRE }}
    />
  );
}

/** Where a photo lies in its scene (percent) and its tilt. */
export interface Spot {
  x: number;
  y: number;
  w: number;
  h: number;
  tilt: number;
}

/** A loose photo with a burning edge. Without a picture it's a cold, charred one. */
export function BurningPhoto({ path, spot, edge, small = false }: {
  path?: string;
  spot: Spot;
  edge: number;
  small?: boolean;
}) {
  const edges = small ? SMALL_EDGES : BIG_EDGES;
  return (
    <span
      aria-hidden
      className={cn("ruby-burn", !path && "ruby-burn--cold")}
      style={
        {
          left: `${spot.x}%`,
          top: `${spot.y}%`,
          width: `${spot.w}%`,
          height: `${spot.h}%`,
          "--tilt": `${spot.tilt}deg`,
          // each one floats at its own pace
          "--float": `${6.5 + edge * 1.3}s`,
          "--late": `${edge * -2.1}s`,
        } as CSSProperties
      }
    >
      <span className="ruby-burn-edge">
        <span
          className="ruby-burn-pic"
          style={{ maskImage: edges[edge % edges.length], WebkitMaskImage: edges[edge % edges.length] }}
        >
          {path ? <Thumb path={path} size={small ? 256 : 512} /> : <ImagePlus className="h-6 w-6" />}
        </span>
      </span>
    </span>
  );
}

/** Sparks and bits of burning paper rising from the fire: left %, size px, seconds, offset
 * into its way, paper or not. */
const SPARKS: [number, number, number, number, boolean?][] = [
  [4, 3, 9, 0.1],
  [9, 8, 14, 0.55, true],
  [15, 2, 7, 0.4],
  [21, 3, 10, 0.75],
  [28, 2, 8, 0.2],
  [36, 7, 15, 0.85, true],
  [42, 3, 9, 0.5],
  [49, 2, 7.5, 0.05],
  [56, 3, 11, 0.65],
  [62, 9, 16, 0.3, true],
  [68, 2, 8, 0.9],
  [75, 3, 9.5, 0.35],
  [82, 2, 7, 0.6],
  [88, 7, 14, 0.15, true],
  [94, 3, 10, 0.8],
];

export function Sparks() {
  return (
    <span aria-hidden className="ruby-sparks">
      {SPARKS.map(([x, size, time, at, paper]) => (
        <i
          key={x}
          className={paper ? "ruby-spark-paper" : undefined}
          style={{ left: `${x}%`, width: size, height: size, animationDuration: `${time}s`, animationDelay: `${-time * at}s` }}
        />
      ))}
    </span>
  );
}

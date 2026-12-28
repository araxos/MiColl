import { useEffect, useRef, useState } from "react";
import { Moon, PackageCheck, Stamp } from "lucide-react";
import bluePackUrl from "@/assets/cards/press-pack-blue.webp";
import cyberPackUrl from "@/assets/cards/press-pack-cyberpunk.webp";
import greenPackUrl from "@/assets/cards/press-pack-green.webp";
import iriPackUrl from "@/assets/cards/press-pack-iridescent.webp";
import originalPackUrl from "@/assets/cards/press-pack-original.webp";
import purplePackUrl from "@/assets/cards/press-pack-purple.webp";
import pyrePackUrl from "@/assets/cards/press-pack-pyre.webp";
import rosePackUrl from "@/assets/cards/press-pack-rose.webp";
import sakuraPackUrl from "@/assets/cards/press-pack-sakura.webp";
import yellowPackUrl from "@/assets/cards/press-pack-yellow.webp";
import { pressCollect, pressStart, type CardsStatus } from "@/api/library";
import { PackArt } from "@/components/cards/PackArt";
import { Button } from "@/components/ui/Button";
import { HelpRow, HelpTip } from "@/components/ui/HelpTip";
import { BLOSSOM_WIND } from "@/lib/blossomWind";
import { EMBER_SEAM } from "@/lib/emberSeam";
import { useCardFx } from "@/lib/fx";
import { cardsStandStill } from "@/lib/holoCards";
import { HOLOGRAM } from "@/lib/hologram";
import { useT, useTf } from "@/lib/i18n";
import { LIGHT_SLIT } from "@/lib/lightSlit";
import { LIT_LOGO } from "@/lib/litLogo";
import { paintPress, type PressLook, type PressPicture } from "@/lib/pressPaint";
import { useSafeMode } from "@/lib/safeMode";
import { useAccent, type AccentKey } from "@/lib/theme";
import { cn } from "@/lib/utils";
import "./cards.css";
import "./wishMeter.css";
import "./packPress.css";

/** A line of the pack's title: CSS font without its size, size in hundredths of the pack's width, spacing in em. */
type TitleLine = {
  font: [weight: number, family: string];
  size: number;
  gap?: number;
  opacity?: number;
  caps?: boolean;
  /** Another colour than the ink. */
  ink?: string;
};

/** The themes' presses: the shader, a picture of the pack, and its two lines like .pack-title. */
interface Press {
  frag: string;
  pack: string;
  ink: string;
  shadow?: string;
  /** Room below the lines, in hundredths of the pack's width. */
  bottom: number;
  name: TitleLine;
  cards: TitleLine;
}
/** The plain themes share one, in their colours. */
const plain = (pack: string): Press => ({
  frag: LIT_LOGO,
  pack,
  ink: "#fff",
  bottom: 18.6,
  name: { font: [700, "Inter, system-ui"], size: 9.4, gap: -0.01 },
  cards: { font: [500, "Inter, system-ui"], size: 4.1, opacity: 0.85 },
});
const PRESSES: Record<AccentKey, Press> = {
  original: plain(originalPackUrl),
  purple: plain(purplePackUrl),
  rose: plain(rosePackUrl),
  blue: plain(bluePackUrl),
  green: plain(greenPackUrl),
  yellow: plain(yellowPackUrl),
  iridescent: {
    frag: LIGHT_SLIT,
    pack: iriPackUrl,
    ink: "#fff",
    shadow: "rgba(20, 10, 60, 0.55)",
    bottom: 18,
    name: { font: [600, '"Iri Unbounded"'], size: 8.6, gap: 0.02 },
    cards: { font: [500, '"Iri Unbounded"'], size: 4.4, opacity: 0.85 },
  },
  cyberpunk: {
    frag: HOLOGRAM,
    pack: cyberPackUrl,
    ink: "#07080c",
    bottom: 18.6,
    name: { font: [800, '"MiColl Cut"'], size: 8.6, gap: 0.02, caps: true },
    cards: { font: [600, "Orbitron"], size: 4, gap: 0.1, caps: true },
  },
  sakura: {
    frag: BLOSSOM_WIND,
    pack: sakuraPackUrl,
    ink: "#ffd3e4",
    shadow: "rgba(60, 5, 30, 0.85)",
    bottom: 18.6,
    name: { font: [800, '"MiColl Petal", "Zen Maru Gothic"'], size: 10.4, gap: 0.01, ink: "#ffe6f0", caps: true },
    cards: { font: [600, '"Zen Maru Gothic"'], size: 4.2, opacity: 0.85 },
  },
  corruptruby: {
    frag: EMBER_SEAM,
    pack: pyrePackUrl,
    ink: "#fff",
    shadow: "rgba(60, 0, 20, 0.8)",
    bottom: 18,
    name: { font: [600, '"Pyre Display"'], size: 9, gap: 0.02 },
    cards: { font: [600, "Sora"], size: 4.6, opacity: 0.85 },
  },
};

/** The pack as one picture, with its title. */
async function packPicture(press: Press, cards: string): Promise<HTMLCanvasElement> {
  const img = new Image();
  img.src = press.pack;
  const css = ({ font: [weight, family], size }: TitleLine, w: number) => `${weight} ${size * w}px ${family}, "Exo 2", sans-serif`;
  await Promise.all([
    img.decode(),
    document.fonts.load(css(press.name, 4)),
    document.fonts.load(css(press.cards, 4)),
  ]);
  const c = document.createElement("canvas");
  c.width = img.naturalWidth;
  c.height = img.naturalHeight;
  const g = c.getContext("2d");
  if (!g) throw new Error("no canvas");
  g.drawImage(img, 0, 0);
  const w = c.width / 100;
  g.textAlign = "center";
  g.textBaseline = "middle";
  if (press.shadow) {
    g.shadowColor = press.shadow;
    g.shadowBlur = 1.5 * w;
  }
  const write = (line: TitleLine, text: string, up: number) => {
    g.font = css(line, w);
    g.globalAlpha = line.opacity ?? 1;
    g.fillStyle = line.ink ?? press.ink;
    g.letterSpacing = `${(line.gap ?? 0) * line.size * w}px`;
    g.fillText(line.caps ? text.toUpperCase() : text, 50 * w, c.height - up * w);
  };
  write(press.name, "Holo", press.bottom + press.cards.size + 2.2 + press.name.size / 2);
  write(press.cards, cards, press.bottom + press.cards.size / 2);
  return c;
}

/** The machine. A PC without WebGL shows the pack filling up. */
function Machine({ look, leaving }: { look: PressLook; leaving: number }) {
  const tf = useTf();
  const accent = useAccent();
  const press = PRESSES[accent];
  const host = useRef<HTMLDivElement>(null);
  const picture = useRef<PressPicture | null>(null);
  const [flat, setFlat] = useState(false);
  const cards = tf("{n} cards", { n: 5 });
  useEffect(() => {
    if (!host.current) return;
    picture.current = paintPress(host.current, accent, press.frag, packPicture(press, cards));
    setFlat(!picture.current);
    return () => {
      picture.current?.stop();
      picture.current = null;
    };
  }, [accent, press, cards]);
  const { p, run, done, still } = look;
  useEffect(() => picture.current?.set({ p, run, done, still }), [p, run, done, still, accent, cards]);
  useEffect(() => {
    if (leaving) picture.current?.collect();
  }, [leaving]);
  if (flat)
    return (
      <div className="relative w-32 shrink-0 max-[1010px]:w-24">
        <div className="opacity-20 grayscale">
          <PackArt />
        </div>
        <div className="absolute inset-0" style={{ clipPath: `inset(${(1 - p) * 100}% -20% -20% -20%)` }}>
          <PackArt />
        </div>
      </div>
    );
  return <div ref={host} aria-hidden className="press-machine" />;
}

/** The pack press beside the packs: started once it makes one every six hours (press.rs). */
export function PackPress({ status, className }: { status: CardsStatus | null; className?: string }) {
  const t = useT();
  const tf = useTf();
  const fx = useCardFx();
  const safe = useSafeMode();
  const press = status?.press;
  const [busy, setBusy] = useState(false);
  // counts the packs that were taken out here
  const [leaving, setLeaving] = useState(0);
  // the backend says how far it is, here it only goes on from there
  const [, again] = useState(0);
  const works = !!press?.active && !press.ready;
  useEffect(() => {
    if (!works) return;
    const id = window.setInterval(() => again((n) => n + 1), 1000);
    return () => window.clearInterval(id);
  }, [works]);
  if (!press || safe) return null;

  const done = press.ready ? press.need : works ? Math.min(press.need, press.done + performance.now() - press.seenAt) : 0;
  const p = Math.max(0, done / press.need);
  const minutes = Math.max(1, Math.ceil((press.need - done) / 60_000));
  const h = Math.floor(minutes / 60);
  const act = async () => {
    if (busy) return;
    setBusy(true);
    if (press.ready) setLeaving((n) => n + 1);
    try {
      await (press.ready ? pressCollect() : pressStart());
    } catch {
      /* it stays as it is */
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className={cn("flex items-center gap-6 max-[1010px]:gap-4", className)}>
      <Machine look={{ p, run: works, done: press.ready, still: !fx || cardsStandStill() }} leaving={leaving} />
      <div className="wish-meter min-w-0 flex-1">
        <p className="ach-heading pr-8 text-lg font-semibold leading-tight">
          {t("Pack press")}
          <HelpTip label={t("Pack press")}>
            <HelpRow icon={Stamp}>{t("One more pack every 6 hours")}</HelpRow>
            <HelpRow icon={Moon}>{t("It goes on while MiColl is closed.")}</HelpRow>
            <HelpRow icon={PackageCheck}>{t("Collect it and the press starts the next one.")}</HelpRow>
          </HelpTip>
        </p>
        <p className="ach-sub mt-1.5 text-sm leading-snug tabular-nums">
          {press.ready
            ? t("Your pack is ready")
            : !works
              ? t("One more pack every 6 hours")
              : h > 0
                ? tf("{h} h {m} min left", { h, m: minutes % 60 })
                : tf("{m} min left", { m: minutes })}
        </p>
        {works ? (
          <div
            role="progressbar"
            aria-label={t("Pack press")}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.floor(p * 100)}
            className="wish-bar mt-4 h-2 max-w-60"
          >
            <div className="wish-bar-fill" data-empty={p === 0 ? "" : undefined} style={{ width: `${p * 100}%` }} />
          </div>
        ) : (
          <Button variant={press.ready ? "primary" : "outline"} className="mt-4" onClick={() => void act()} disabled={busy}>
            {press.ready ? t("Collect the pack") : t("Start the press")}
          </Button>
        )}
      </div>
    </div>
  );
}

import { useEffect, useRef, useState, type CSSProperties } from "react";
import { motion } from "framer-motion";
import { Button } from "@/components/ui/Button";
import { useDialogTheme } from "@/lib/dialogTheme";
import { FOIL_NAMES, foilOfTheme, foilSwatch } from "@/lib/holoLook";
import { useT, useTf } from "@/lib/i18n";
import { ACCENTS, useAccent } from "@/lib/theme";
import { cn } from "@/lib/utils";

/**
 * The star next to the X: the theme in use makes its own foil come a bit more often. What
 * it means is told under the mouse, a click keeps it open.
 */
export function ThemeBonus() {
  const t = useT();
  const tf = useTf();
  const dlg = useDialogTheme();
  const theme = useAccent();
  const foil = foilOfTheme(theme);
  const [over, setOver] = useState(false);
  const [kept, setKept] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!kept) return;
    const away = (e: PointerEvent) => !ref.current?.contains(e.target as Node) && setKept(false);
    window.addEventListener("pointerdown", away, true);
    return () => window.removeEventListener("pointerdown", away, true);
  }, [kept]);
  if (!foil) return null;
  // (half of cyberpunk's swatch is black, on the stage that's half a star)
  const star = foil === "neon" ? "linear-gradient(135deg,#00e5ff 30%,#ff2bd6 75%)" : foilSwatch(foil);
  const names = { foil: t(FOIL_NAMES[foil]), theme: ACCENTS.find((a) => a.key === theme)!.label };
  const title = tf("Theme bonus: {foil}", names);
  // (the shares are THEME_WEIGHT and RARE_WEIGHT in cards.rs)
  const text = tf("You use the {theme} theme, so {foil} comes a bit more often: when a pack holds a theme foil, it’s this one 33 % of the time instead of 25 %.", names);
  return (
    <div ref={ref} data-no-shot="" className="absolute right-12 top-2 z-10">
      <Button
        variant="ghost"
        size="icon"
        aria-label={`${title}. ${text}`}
        aria-expanded={over || kept}
        onMouseEnter={() => setOver(true)}
        onMouseLeave={() => setOver(false)}
        onClick={() => setKept((k) => !k)}
      >
        <span aria-hidden className="theme-bonus-star h-[22px] w-[22px]" style={{ "--foil": star } as CSSProperties} />
      </Button>
      {(over || kept) && (
        <motion.div
          initial={{ opacity: 0, y: -4 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.15 }}
          className="absolute -right-10 top-full mt-2 w-72"
        >
          <div className={cn("p-4", dlg.menu)}>
            <p className="flex items-center gap-2 text-sm font-semibold text-zinc-100">
              <span aria-hidden className="h-3.5 w-3.5 shrink-0 rounded-full ring-1 ring-white/30" style={{ background: foilSwatch(foil) }} />
              {title}
            </p>
            <p className="mt-1.5 text-sm text-zinc-300">{text}</p>
          </div>
        </motion.div>
      )}
    </div>
  );
}

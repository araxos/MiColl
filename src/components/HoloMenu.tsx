import { useEffect } from "react";
import { Check, Gem, Layers, Palette } from "lucide-react";
import { cardsShowFoil } from "@/api/library";
import { openCardWindow } from "@/lib/wishes";
import { useDialogTheme } from "@/lib/dialogTheme";
import { availableFoils, FOIL_NAMES, foilSwatch, HOLO_STRENGTH, setHoloLook, useHoloLook, type HoloPick } from "@/lib/holoLook";
import type { Shine } from "@/lib/holoCards";
import type { HoloFoil } from "@/lib/holoPicture";
import { useT } from "@/lib/i18n";
import { cn } from "@/lib/utils";

const WIDTH = 248;

const swatch = (foil: HoloFoil) => (
  <span className="h-4 w-4 shrink-0 rounded-full ring-1 ring-white/25" style={{ background: foilSwatch(foil) }} />
);

/** Right-click on the viewer's holo button: foil, strength, and the depth model if missing. */
export function HoloMenu({
  x,
  y,
  card,
  onClose,
  onAddDepth,
}: {
  x: number;
  y: number;
  /** The picture's card: it shows one of its own foils, the pick is for the preview. */
  card?: Shine;
  onClose: () => void;
  /** Set while the depth model isn't there. */
  onAddDepth?: () => void;
}) {
  const t = useT();
  const dlg = useDialogTheme();
  const { pick, strength } = useHoloLook();
  const foils = availableFoils();

  // before the viewer, there Escape closes all of it
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopImmediatePropagation();
      onClose();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);

  const row = (id: HoloPick, name: string, icon: React.ReactNode, on = pick === id, onPick = () => setHoloLook({ pick: id })) => (
    <button
      key={id}
      role="menuitemradio"
      aria-checked={on}
      onClick={onPick}
      className={cn(
        "flex w-full items-center gap-2.5 px-3 py-2 text-left text-sm text-zinc-200 transition-colors",
        dlg.menuRow,
      )}
    >
      {icon}
      <span className="min-w-0 flex-1 truncate">{name}</span>
      {on && <Check className={cn("h-4 w-4 shrink-0", dlg.accentText)} />}
    </button>
  );

  return (
    <div
      className="fixed inset-0 z-[100]"
      onClick={onClose}
      onContextMenu={(e) => {
        e.preventDefault();
        onClose();
      }}
    >
      <div
        role="menu"
        className={cn("!absolute py-1.5", dlg.menu)}
        style={{ width: WIDTH, left: Math.max(8, Math.min(x - WIDTH / 2, window.innerWidth - WIDTH - 12)), top: y + 14 }}
        onClick={(e) => e.stopPropagation()}
      >
        {card && (
          <>
            {card.foils.map((f) =>
              row(f, t(FOIL_NAMES[f]), swatch(f), card.foil === f, () => void cardsShowFoil(card.card, f).catch(() => {})),
            )}
            <button
              role="menuitem"
              onClick={() => {
                onClose();
                openCardWindow(card.card);
              }}
              className={cn(
                "flex w-full items-center gap-2.5 px-3 py-2 text-left text-sm text-zinc-200 transition-colors",
                dlg.menuRow,
              )}
            >
              <Gem className="h-4 w-4 shrink-0 text-zinc-400" />
              {t("Foils and polish…")}
            </button>
            <div className={cn("mx-3 my-1.5 border-t", dlg.divider)} />
          </>
        )}
        {!card && foils.length > 1 && (
          <>
            {row("auto", t("Matches the theme"), <Palette className="h-4 w-4 shrink-0 text-zinc-400" />)}
            {foils.map((f) =>
              row(f, t(FOIL_NAMES[f]), swatch(f)),
            )}
            <div className={cn("mx-3 my-1.5 border-t", dlg.divider)} />
          </>
        )}
        <label className="block px-3 pb-2 pt-1 text-sm text-zinc-200">
          <span className="mb-1.5 flex items-center justify-between">
            {t("Foil strength")}
            <span className={cn("font-medium tabular-nums", dlg.accentText)}>{strength} %</span>
          </span>
          <input
            type="range"
            min={HOLO_STRENGTH.min}
            max={HOLO_STRENGTH.max}
            step={5}
            value={strength}
            onChange={(e) => setHoloLook({ strength: Number(e.target.value) })}
            onDoubleClick={() => setHoloLook({ strength: HOLO_STRENGTH.normal })}
            title={t("Double-click: back to 100 %")}
            className="w-full accent-brand-500"
          />
        </label>
        {onAddDepth && (
          <>
            <div className={cn("mx-3 my-1.5 border-t", dlg.divider)} />
            <button
              role="menuitem"
              onClick={onAddDepth}
              className={cn(
                "flex w-full items-center gap-2.5 px-3 py-2 text-left text-sm text-zinc-200 transition-colors",
                dlg.menuRow,
              )}
            >
              <Layers className="h-4 w-4 shrink-0 text-zinc-400" />
              {t("Add real depth…")}
            </button>
          </>
        )}
      </div>
    </div>
  );
}

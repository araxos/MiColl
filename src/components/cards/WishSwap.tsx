import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { motion } from "framer-motion";
import { WISH_PLACES, WishFace } from "@/components/cards/WishBar";
import { Cover } from "@/components/Cover";
import { Button } from "@/components/ui/Button";
import { useDialogTheme } from "@/lib/dialogTheme";
import { cardsNow } from "@/lib/holoCards";
import { useT } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { useWishes, WISH_SWAP_EVENT } from "@/lib/wishes";
import "./cards.css";

/** All wish places are taken: which one goes for the new picture? Mounted once. */
export function WishSwap() {
  const t = useT();
  const dlg = useDialogTheme();
  const { wish } = useWishes();
  const [path, setPath] = useState<string | null>(null);
  useEffect(() => {
    const onAsk = (e: Event) => setPath((e as CustomEvent<string>).detail);
    window.addEventListener(WISH_SWAP_EVENT, onAsk);
    return () => window.removeEventListener(WISH_SWAP_EVENT, onAsk);
  }, []);
  useEffect(() => {
    if (!path) return;
    const onKey = (e: KeyboardEvent) => {
      // (nothing for the viewer below)
      e.stopImmediatePropagation();
      if (e.key !== "Escape") return;
      e.preventDefault();
      setPath(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [path]);
  if (!path) return null;
  const status = cardsNow();
  return createPortal(
    <div
      className="fixed inset-0 z-[120] flex items-center justify-center bg-black/60 p-4 backdrop-blur-sm"
      onMouseDown={(e) => e.target === e.currentTarget && setPath(null)}
    >
      <div data-tauri-drag-region className="absolute inset-x-0 top-0 h-14" />
      <motion.div
        role="dialog"
        aria-modal
        initial={{ opacity: 0, y: 12, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        className={cn("relative w-[35rem] p-5", dlg.panel)}
      >
        <div className="flex items-start gap-4">
          <div data-full="" className="album-slot w-16 shrink-0">
            <div className="album-slot-in">
              <Cover path={path} seed={path} size={256} rounded="rounded-none" />
            </div>
          </div>
          <div>
            <h2 className="text-base font-semibold text-zinc-100">{t("All wish places are taken")}</h2>
            <p className="mt-1.5 text-sm text-zinc-300">{t("Click the wish card this picture should replace. The counter stays as it is.")}</p>
          </div>
        </div>
        <div className="mt-5 grid grid-cols-5 gap-3">
          {WISH_PLACES.map((slot) => (
            <button
              key={slot}
              type="button"
              aria-label={status?.wishes.find((w) => w.slot === slot)?.title ?? undefined}
              onClick={() => {
                setPath(null);
                void wish(path, slot);
              }}
              data-full=""
              className="album-slot album-slot--pick outline-none"
            >
              <div className="album-slot-in">
                <WishFace
                  wish={status?.wishes.find((w) => w.slot === slot)}
                  resting={!!status?.restingSlots.includes(slot)}
                />
              </div>
            </button>
          ))}
        </div>
        <div className="mt-5 flex justify-end">
          <Button variant="ghost" onClick={() => setPath(null)}>
            {t("Cancel")}
          </Button>
        </div>
      </motion.div>
    </div>,
    document.body,
  );
}

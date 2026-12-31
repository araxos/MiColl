import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { motion } from "framer-motion";
import { Search, Star } from "lucide-react";
import { useAlbumOrder } from "@/components/cards/AlbumShelf";
import { WISH_PLACES } from "@/components/cards/WishBar";
import { Cover } from "@/components/Cover";
import { TileGate } from "@/components/TileGate";
import { Button } from "@/components/ui/Button";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useHideNames } from "@/lib/hideNames";
import { shineOf, useCardsStatus, useWishCheck } from "@/lib/holoCards";
import { HOLO_FOILS } from "@/lib/holoPicture";
import { useT } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { NO_WISH, useWishes, WISH_PICK_EVENT, wishSlot } from "@/lib/wishes";
import "./cards.css";

/** Every creator's cover, to wish for its card without looking for the picture. Mounted once. */
export function WishPick() {
  const [ask, setAsk] = useState<{ slot: number | null } | null>(null);
  useEffect(() => {
    const onAsk = (e: Event) => setAsk({ slot: (e as CustomEvent<number | null>).detail });
    window.addEventListener(WISH_PICK_EVENT, onAsk);
    return () => window.removeEventListener(WISH_PICK_EVENT, onAsk);
  }, []);
  return ask && <Window slot={ask.slot} onClose={() => setAsk(null)} />;
}

function Window({ slot, onClose }: { slot: number | null; onClose: () => void }) {
  const t = useT();
  const dlg = useDialogTheme();
  const hideNames = useHideNames();
  const status = useCardsStatus();
  const pages = useAlbumOrder();
  const { wish, unwish } = useWishes();
  const [filter, setFilter] = useState("");
  const [busy, setBusy] = useState(false);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // (nothing for the page below)
      e.stopImmediatePropagation();
      if (e.key !== "Escape") return;
      e.preventDefault();
      close.current();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  const covers = useMemo(() => (pages ?? []).filter((p) => p.artist.previewPath).map((p) => p.artist), [pages]);
  const checked = useWishCheck(useMemo(() => covers.map((a) => a.previewPath), [covers]));
  // the last answer stays while it looks again after a pick
  const last = useRef(checked);
  if (checked) last.current = checked;
  const no = checked ?? (last.current?.length === covers.length ? last.current : null);
  const shown = useMemo(() => {
    const f = filter.trim().toLowerCase();
    const list = covers.flatMap((artist, i) =>
      !f || artist.name.toLowerCase().includes(f) ? [{ artist, why: no?.[i] ?? null }] : [],
    );
    // those that can't be wished for last
    return [...list.filter((c) => !c.why), ...list.filter((c) => c.why)];
  }, [covers, no, filter]);

  const taken = (s: number) => !!status?.wishes.some((w) => w.slot === s) || !!status?.restingSlots.includes(s);
  const free = WISH_PLACES.filter((s) => !taken(s));
  // a taken place was clicked: its wish goes for the picked one
  const [replaces] = useState(() => slot != null && taken(slot));
  const pick = async (path: string) => {
    if (busy) return;
    setBusy(true);
    if (replaces) {
      onClose();
      await wish(path, slot!);
      return;
    }
    // the clicked place first, then the other free ones
    await wish(path, slot != null && free.includes(slot) ? slot : free[0]);
    setBusy(false);
    if (free.length <= 1) close.current();
  };

  if (!status || !pages || (covers.length > 0 && !no)) return null;
  return createPortal(
    <div
      className="fixed inset-0 z-[120] flex items-center justify-center bg-black/60 p-4 backdrop-blur-sm"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div data-tauri-drag-region className="absolute inset-x-0 top-0 h-14" />
      <motion.div
        role="dialog"
        aria-modal
        initial={{ opacity: 0, y: 12, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        className={cn("relative flex max-h-[min(44rem,calc(100vh-2rem))] w-[52rem] flex-col p-6", dlg.panel)}
      >
        <div className="flex flex-wrap items-center gap-4">
          <div className="mr-auto">
            <h2 className="text-base font-semibold text-zinc-100">{t("Which creator’s cover do you wish for?")}</h2>
            <p className="mt-0.5 text-sm tabular-nums text-zinc-400">
              {replaces
                ? t("It replaces the wish card you clicked.")
                : `${t("Wish cards")} ${WISH_PLACES.length - free.length} / ${WISH_PLACES.length}`}
            </p>
          </div>
          <div className={cn("flex h-8 w-52 items-center gap-2 px-2.5", dlg.field)}>
            <Search className="h-3.5 w-3.5 shrink-0 text-zinc-500" />
            <input
              autoFocus
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder={t("Find a creator…")}
              className="h-full w-full bg-transparent text-sm text-zinc-100 outline-none placeholder:text-zinc-500"
            />
          </div>
        </div>
        <div className="mt-5 min-h-0 flex-1 overflow-y-auto">
          <div className="grid grid-cols-[repeat(auto-fill,minmax(7.5rem,1fr))] gap-4 p-1.5">
            {shown.map(({ artist, why }) => {
              const path = artist.previewPath;
              const on = wishSlot(path);
              const wished = on != null;
              const foils = shineOf(path)?.foils.length ?? 0;
              const off = !wished && !!why;
              return (
                <TileGate key={artist.id} title={off ? t(NO_WISH[why!] ?? why!) : wished && !replaces ? t("Remove wish card") : undefined}>
                  <button
                    type="button"
                    aria-label={artist.name}
                    aria-pressed={wished}
                    disabled={off || (wished && replaces)}
                    data-full={wished ? "" : undefined}
                    onClick={() => void (wished ? unwish(on) : pick(path))}
                    className={cn("album-slot album-slot--cover group relative block w-full outline-none", off ? "opacity-35" : "album-slot--pick")}
                  >
                    <div className="album-slot-in">
                      <div className="absolute inset-0">
                        <Cover path={path} seed={artist.name} size={256} rounded="rounded-none" />
                      </div>
                      {wished && <Star className="album-slot-star fill-current" />}
                      <span className={cn("album-slot-name", hideNames && "opacity-0 transition-opacity group-hover:opacity-100")}>
                        {artist.name}
                      </span>
                      {foils > 0 && (
                        <span className="absolute right-1.5 top-1.5 rounded-full bg-black/75 px-1.5 text-[11px] font-medium leading-[18px] tabular-nums text-white">
                          {`${foils} / ${HOLO_FOILS.length}`}
                        </span>
                      )}
                    </div>
                  </button>
                </TileGate>
              );
            })}
          </div>
          {shown.length === 0 && (
            <p className="py-10 text-center text-sm text-zinc-400">
              {covers.length ? t("No creator matches.") : t("There are no pictures for cards yet.")}
            </p>
          )}
        </div>
        <div className="mt-4 flex justify-end">
          <Button variant="outline" onClick={onClose}>
            {replaces ? t("Cancel") : t("Done")}
          </Button>
        </div>
      </motion.div>
    </div>,
    document.body,
  );
}

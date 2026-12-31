/** Wishing for a picture's card (or looking at it), from the album and every right-click menu. */
import { Gem, Star, StarOff } from "lucide-react";
import { useActions } from "@/actions";
import { cardsUnwish, cardsWish } from "@/api/library";
import type { MenuItem } from "@/components/ContextMenu";
import { getSfwMode } from "@/lib/contentMode";
import { cardsNow, holoCardsOn, shineOf } from "@/lib/holoCards";
import { HOLO_FOILS } from "@/lib/holoPicture";
import { useT, useTf } from "@/lib/i18n";
import { isGifPath } from "@/lib/playGifs";
import { isSafeMode } from "@/lib/safeMode";
import { isTauri } from "@/lib/tauri";
import { isVideoPath } from "@/lib/videoThumb";

/** All places are taken: the window asks which wish goes (WishSwap). detail = the picture. */
export const WISH_SWAP_EVENT = "micoll:wishswap";

/** Pick a creator's cover for a wish place (WishPick). detail = the place, null = the first free one. */
export const WISH_PICK_EVENT = "micoll:wishpick";
export const openWishPick = (slot?: number) =>
  window.dispatchEvent(new CustomEvent<number | null>(WISH_PICK_EVENT, { detail: slot ?? null }));

/** Why a picture can't be a wish card (cards.rs has the short words). */
export const NO_WISH: Record<string, string> = {
  "wish-pulled": "You already have this card in every foil",
  "wish-wide": "Only portrait pictures are drawn right now",
  "wish-type": "Only some creator types are drawn right now",
  "wish-foreign": "Only pictures of your library can be a wish card",
  "wish-unreadable": "This picture can’t be reached right now",
  "wish-moving": "Videos and GIFs can’t be a card",
};

/** Show a card with its foils, or (without one) all cards to pick the one to polish. */
export interface CardWindowAsk {
  card?: string;
  /** Adds "Open picture". */
  onPicture?: () => void;
}
export const CARD_WINDOW_EVENT = "micoll:cardwindow";
export const openCardWindow = (card?: string, onPicture?: () => void) =>
  window.dispatchEvent(new CustomEvent<CardWindowAsk>(CARD_WINDOW_EVENT, { detail: { card, onPicture } }));

/** The place a picture is wished on (also by an edited version or a crop of it). */
export function wishSlot(...paths: (string | undefined)[]): number | undefined {
  return cardsNow()?.wishes.find((w) => paths.some((p) => p && (w.path === p || w.also.includes(p))))?.slot;
}

export function useWishes(): {
  wish: (path: string, slot?: number) => Promise<void>;
  unwish: (slot: number) => Promise<void>;
} {
  const t = useT();
  const tf = useTf();
  const { showToast } = useActions();
  const wish = async (path: string, slot?: number) => {
    const before = cardsNow();
    try {
      await cardsWish(path, slot ?? null, getSfwMode());
      // the album shows the wishes itself
      if (!before || window.location.pathname.startsWith("/cards")) return;
      const have = Math.min(before.wishesNeeded, before.wishes.length + (slot == null ? 1 : 0));
      showToast({
        tone: "success",
        title: t("Set as wish card"),
        detail:
          have < before.wishesNeeded
            ? tf("{n} of {m} chosen. The wishes count once all are.", { n: have, m: before.wishesNeeded })
            : t("All chosen: now every card can be one of them."),
      });
    } catch (e) {
      const why = `${e}`;
      if (why === "wishes-full") {
        window.dispatchEvent(new CustomEvent(WISH_SWAP_EVENT, { detail: path }));
        return;
      }
      showToast(
        NO_WISH[why]
          ? {
              tone: "warn",
              title: t(NO_WISH[why]),
              detail:
                why === "wish-wide"
                  ? t("You can change that in the settings under “Holo cards”.")
                  : why === "wish-type"
                    ? t("You can change that on the Holo cards page, next to “Open a pack”.")
                    : undefined,
            }
          : { tone: "error", title: t("Couldn’t set the wish card"), problem: why },
      );
    }
  };
  const unwish = async (slot: number) => {
    try {
      await cardsUnwish(slot);
    } catch (e) {
      showToast({ tone: "error", title: t("Couldn’t remove the wish card"), problem: `${e}` });
    }
  };
  return { wish, unwish };
}

/**
 * The menu rows of a picture (first path = what is shown): look at its card once it's
 * pulled, and wish for it while a foil is missing. Nothing for videos and GIFs, in safe mode and without holo cards.
 */
export function useWishItem(): (...paths: (string | undefined)[]) => MenuItem[] {
  const t = useT();
  const { wish, unwish } = useWishes();
  return (...paths) => {
    const path = paths.find(Boolean);
    if (!path || !isTauri() || isSafeMode() || !holoCardsOn() || !cardsNow()) return [];
    const shine = shineOf(...paths);
    const own: MenuItem[] = shine
      ? [{ label: t("Its holo card…"), icon: <Gem className="h-4 w-4" />, onClick: () => openCardWindow(shine.card) }]
      : [];
    if (shine && shine.foils.length >= HOLO_FOILS.length) return own;
    if (paths.some((p) => p && (isVideoPath(p) || isGifPath(p)))) return own;
    const slot = wishSlot(...paths);
    return [
      ...own,
      slot != null
        ? { label: t("Remove wish card"), icon: <StarOff className="h-4 w-4" />, onClick: () => void unwish(slot) }
        : { label: t("As wish card"), icon: <Star className="h-4 w-4" />, onClick: () => void wish(path) },
    ];
  };
}

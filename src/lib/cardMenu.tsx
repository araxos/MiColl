/** The right-click menu of a pulled card: its folder, and what every picture's menu has. */
import { useCallback, type MouseEvent } from "react";
import { Images } from "lucide-react";
import { useLocation, useNavigate } from "react-router-dom";
import { useActions } from "@/actions";
import { locateReward, wmRewardOf } from "@/api/library";
import { keepCardsSpot, type KeptOpening } from "@/lib/cardsSpot";
import { getSfwMode } from "@/lib/contentMode";
import { askGallery } from "@/lib/galleryAsk";
import { useT } from "@/lib/i18n";
import { pageScrollTop } from "@/lib/pageScroll";
import { useWishItem } from "@/lib/wishes";

/** Open the reward a picture is in, at that picture. The Holo cards wait as they are (`opening` = the packs lying open). */
export function useGoToFolder() {
  const t = useT();
  const navigate = useNavigate();
  const { pathname } = useLocation();
  const { showToast } = useActions();
  return useCallback(
    async (path: string, opening?: KeptOpening) => {
      try {
        const reward = await wmRewardOf(path);
        const at = reward && (await locateReward(reward[0]));
        if (!at) throw new Error(t("This file is no longer in the library. Reload and try again."));
        keepCardsSpot({ path: pathname, scroll: pageScrollTop(), sfw: getSfwMode(), opening });
        askGallery({ month: `${at.periodId}`, reward: `${reward[0]}`, path });
        navigate(`/artist/${at.artistId}/month/${at.periodId}`);
      } catch (e) {
        showToast({
          tone: "error",
          title: t("Couldn’t open the folder"),
          detail: e instanceof Error ? e.message : `${e}`,
        });
      }
    },
    [navigate, pathname, showToast, t],
  );
}

export function useCardMenu(): (e: MouseEvent, path: string, opening?: KeptOpening) => void {
  const t = useT();
  const { openMenu } = useActions();
  const goToFolder = useGoToFolder();
  const wishItem = useWishItem();
  return (e, path, opening) =>
    openMenu(e, [
      {
        label: t("Go to folder"),
        icon: <Images className="h-4 w-4" />,
        onClick: () => void goToFolder(path, opening),
      },
      ...wishItem(path),
    ]);
}

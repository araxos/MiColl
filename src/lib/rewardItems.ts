import type { ViewerItem } from "@/components/ImageViewer";
import { buildFolderOrder } from "@/lib/rewardOrder";
import type { Reward } from "@/types";

/** Fired after files were dropped into a reward (detail = its id): an open viewer reloads it. */
export const REWARD_FILLED_EVENT = "micoll:reward-filled";

/**
 * A reward's files as viewer items: its own files first, then the subfolders (A-Z), with
 * the subfolder on each one.
 */
export function rewardItems(r: Reward): ViewerItem[] {
  return buildFolderOrder(r.images).map(({ image: im, group, dir }) => {
    return {
      id: im.id,
      title: im.name ? `${r.title} — ${im.name}` : r.title,
      src: im.src,
      path: im.path,
      displayPath: im.displayPath,
      versionCount: im.versionCount,
      onOriginal: im.onOriginal,
      name: im.name ? im.name.split(/[\\/]/).pop() || im.name : undefined,
      kind: im.kind,
      favWallpaper: im.favWallpaper,
      favorite: im.favorite,
      collections: im.collections,
      group,
      groupDir: dir,
    };
  });
}

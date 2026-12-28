import { motion } from "framer-motion";
import { Ban, PlayCircle, FolderPlus, FileArchive, Users, Unlink, StickyNote } from "lucide-react";
import { cn } from "@/lib/utils";
import { useT, useTf, useTp } from "@/lib/i18n";
import { useAccent } from "@/lib/theme";
import { Cover } from "@/components/Cover";
import { HoloCover } from "@/components/HoloCover";
import { SdBadge, rewardSdState, rewardSdTitle } from "@/components/SdBadge";
import { FileCountChip } from "@/components/FileCountChip";
import { tierLabel } from "@/lib/tier";
import { ACCESS_KINDS, AccessIcon, accessLabel, type Access } from "@/lib/access";
import type { Reward } from "@/types";

export function RewardSlot({
  reward,
  index,
  onOpen,
  onAdd,
  onContextMenu,
  onTierMenu,
  isNew,
  aspect = "aspect-square",
  layoutKey,
  showTags = true,
  onTag,
}: {
  reward: Reward;
  index: number;
  onOpen: () => void;
  /** Fill a missing reward (browse for files). */
  onAdd?: () => void;
  onContextMenu?: (e: React.MouseEvent) => void;
  /** Right-click on the tier tag (sort by tier on/off, change it). */
  onTierMenu?: (e: React.MouseEvent) => void;
  /** Show the "new" badge. The grid decides (it knows what was opened this session). */
  isNew?: boolean;
  /** Tile shape, passed down by the grid so 200 tiles don't each subscribe. */
  aspect?: string;
  /**
   * Changes only when the tiles move (new order, other shape or size). framer-motion
   * measures the tile only then, not on every render (select, cover loaded, NEW gone).
   */
  layoutKey: string;
  /** Show the reward's tags as chips (Settings), passed down by the grid like aspect. */
  showTags?: boolean;
  /** A click on a tag chip (opens the Tags page with it). */
  onTag?: (tag: string) => void;
}) {
  const owned = reward.status === "owned";
  const skipped = reward.status === "skipped";
  // borrowed rewards never show "new" (the owner's card does)
  const showNew = !!isNew && owned;
  // borrowed collab reward (belongs to another creator): dashed frame + faded cover.
  // The frame is solid so it doesn't disappear on the premium wallpapers.
  const borrowed = !!reward.collabFrom;
  // the owner's folder is gone (renamed outside MiColl), say so on the tile
  const brokenLink = borrowed && reward.imageCount === 0;
  // missing slot is clickable when there's an add handler (never for borrowed ones)
  const canAdd = !owned && !skipped && !!onAdd && !borrowed;
  // play badge only if the reward is all video
  const onlyVideo =
    reward.images.length > 0 && reward.images.every((im) => im.kind === "video");
  // cover: the saved cover, or the first video for a video-only reward
  const coverPath =
    reward.cover || reward.images.find((im) => im.kind === "video")?.path || "";
  // only archives -> zip badge
  const onlyArchive =
    reward.images.length > 0 && reward.images.every((im) => im.kind === "archive");
  const cat = reward.category?.trim();
  // NSFW-ish categories get a rose tint
  const catRose = !!cat && /nsfw|18\+|r18|explicit/i.test(cat);
  // an extra: same tile shape (the grid rows are fixed), marked with a label and
  // an edge (.reward-extra in index.css)
  const isExtra = owned && !!reward.isExtra;

  // premium themes: darker frosted background + lighter text for missing slots
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const accent = useAccent();
  const premium = accent === "iridescent" || accent === "sakura" || accent === "cyberpunk";
  const missingBorder = premium
    ? canAdd
      ? "cursor-pointer border-dashed border-white/30 hover:border-white/55 hover:bg-white/10"
      : "cursor-default border-dashed border-white/25"
    : canAdd
      ? "cursor-pointer border-dashed border-zinc-700/80 hover:border-brand-500/60 hover:bg-brand-500/5"
      : "cursor-default border-dashed border-zinc-700/80";

  // MiSD marker for this reward
  const sdState = rewardSdState(reward);
  // a missing reward can carry its own preview picture (picked by the user)
  // free / paid / leaked (the month's when it has none of its own)
  const access =
    reward.access && ACCESS_KINDS.includes(reward.access as Access) ? (reward.access as Access) : null;
  const hasPreview = !owned && !skipped && !!reward.cover;
  // the tags above the title: two, the rest as "+n" (all of them on hover)
  const tags = owned && showTags ? (reward.tags ?? []) : [];
  const TAGS_SHOWN = 2;

  return (
    <motion.div layout layoutDependency={layoutKey} className="group relative" onContextMenu={onContextMenu}>
      <button
        onClick={owned ? onOpen : canAdd ? onAdd : undefined}
        data-kbd-tile
        title={canAdd ? tf("Add files for “{name}”", { name: reward.title }) : undefined}
        className={cn(
          "relative block w-full overflow-hidden rounded-xl border outline-none transition-all focus-visible:ring-2 focus-visible:ring-brand-500",
          aspect,
          // standard accents tint the tile edge, premium themes have their own
          owned ? (premium ? "border-zinc-800" : "border-brand-500/25") : missingBorder,
          // own reward that's also credited to others (see .collab-shared)
          owned && !borrowed && !!reward.collabWith?.length && "collab-shared",
          isExtra && !borrowed && "reward-extra",
          // collab styles come from index.css (.collab-*), a broken link stays amber (it's
          // an error)
          borrowed &&
            (brokenLink
              ? "!border-dashed !border-amber-400/70 shadow-[0_0_0_1px_rgba(251,191,36,0.22)]"
              : "collab-ghost"),
        )}
      >
        {owned ? (
          <>
            <div
              className={cn(
                "h-full w-full transition-all duration-500 group-hover:scale-105",
                borrowed &&
                  "opacity-55 saturate-[.45] group-hover:opacity-90 group-hover:saturate-100",
              )}
            >
              <div className="relative h-full w-full">
                <Cover path={coverPath} seed={reward.title} size={400} rounded="rounded-none" />
                <HoloCover path={coverPath} />
              </div>
            </div>
            {borrowed && (
              // color tint so it reads as "not yours" on every background
              <span
                className={cn(
                  "pointer-events-none absolute inset-0",
                  brokenLink ? "bg-amber-500/12" : "collab-wash",
                )}
              />
            )}
            {onlyVideo && (
              <span className="pointer-events-none absolute inset-0 grid place-items-center">
                <PlayCircle className="h-10 w-10 text-white/85 drop-shadow-[0_2px_6px_rgba(0,0,0,0.8)]" />
              </span>
            )}
            {onlyArchive && (
              <span className="pointer-events-none absolute inset-0 grid place-items-center">
                <FileArchive className="h-10 w-10 text-amber-300/90 drop-shadow-[0_2px_6px_rgba(0,0,0,0.8)]" />
              </span>
            )}
            {showNew && !borrowed && (
              // top left so it stands out
              <span
                title={t("New — you haven’t opened this one yet")}
                className="new-badge pointer-events-none absolute left-2 top-2 px-1.5 py-0.5 text-[10px] font-bold uppercase"
              >
                {t("New")}
              </span>
            )}
            <span
              className={cn(
                "pointer-events-none absolute right-2 top-2 flex flex-wrap items-center justify-end gap-1",
                // many chips wrap to a second row instead of running over NEW on the left
                showNew && !borrowed ? "max-w-[calc(100%-4rem)]" : "max-w-[calc(100%-1rem)]",
              )}
            >
              {isExtra && (
                // in the badge row with the collab and MiSD chips
                <span
                  className="reward-extra-chip inline-flex items-center px-1.5 py-0.5 text-[10px] font-semibold uppercase tracking-wide backdrop-blur"
                  title={t("An extra — it doesn’t stand in for this month")}
                >
                  {t("Extra")}
                </span>
              )}
              {owned && reward.isPartial && (
                // the user's mark: only part of the release is in the folder
                <span
                  className="reward-partial-chip inline-flex items-center px-1.5 py-0.5 text-[10px] font-semibold uppercase tracking-wide backdrop-blur"
                  title={t("Partial — only part of this release is in the folder")}
                >
                  {t("Partial")}
                </span>
              )}
              {!borrowed && !!reward.collabWith?.length && (
                <span
                  title={tf("Collab with {names} — also shown in their card", {
                    names: reward.collabWith.map((c) => c.artistName).join(", "),
                  })}
                  className="collab-chip inline-flex max-w-[8rem] items-center gap-1 px-1.5 py-0.5 text-[10px] font-semibold backdrop-blur"
                >
                  <Users className="h-3 w-3 shrink-0" />
                  <span className="truncate">
                    {reward.collabWith.length === 1
                      ? reward.collabWith[0].artistName
                      : tp("{n} collabs", reward.collabWith.length)}
                  </span>
                </span>
              )}
              {sdState && <SdBadge state={sdState} title={rewardSdTitle(sdState, reward)} />}
              {reward.notes && (
                // hover shows the note (the row itself is pointer-events-none)
                <span
                  title={reward.notes}
                  className="pointer-events-auto inline-flex items-center rounded-md bg-black/65 px-1 py-0.5 text-amber-200 backdrop-blur"
                >
                  <StickyNote className="h-3 w-3" />
                </span>
              )}
              {reward.imageCount > 1 && (
                // hover shows the folder's size
                <FileCountChip reward={reward} />
              )}
            </span>
            {cat && (
              <span
                className={cn(
                  "absolute left-2 top-2 inline-flex items-center rounded-md px-1.5 py-0.5 text-[10px] font-semibold uppercase tracking-wide backdrop-blur",
                  catRose ? "bg-rose-500/85 text-white" : "bg-black/65 text-zinc-100",
                )}
              >
                {cat}
              </span>
            )}
            <div className="@container pointer-events-none absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/85 to-transparent p-2 pt-6">
              {borrowed &&
                (brokenLink ? (
                  <span
                    title={`The folder for this collab is gone from disk — it was probably renamed or moved outside MiColl. Settings → Library health can remove the broken link.`}
                    className="mb-1 flex max-w-full items-center gap-1 rounded-md bg-amber-500/90 px-1.5 py-0.5 text-[10px] font-semibold text-white"
                  >
                    <Unlink className="h-3 w-3 shrink-0" />
                    <span className="truncate">{t("link broken")}</span>
                  </span>
                ) : (
                  <span
                    title={tf("Collab — this reward lives in {name}’s folder", { name: reward.collabFrom!.artistName })}
                    className="collab-chip mb-1 flex max-w-full items-center gap-1 px-1.5 py-0.5 text-[10px] font-semibold"
                  >
                    <Users className="h-3 w-3 shrink-0" />
                    <span className="truncate">{tf("from {name}", { name: reward.collabFrom!.artistName })}</span>
                  </span>
                ))}
              {tags.length > 0 && (
                // narrow tiles (under 8.5rem, a container query on the shade) keep one tag
                // and count the rest, two half-width tags would both end in "…"
                <span className="mb-1 flex min-w-0 items-center gap-1" title={tags.join(", ")}>
                  {tags.slice(0, TAGS_SHOWN).map((tag, i) => (
                    <span
                      key={tag}
                      // its own click: the Tags page with this tag, not the reward
                      onClick={
                        onTag
                          ? (e) => {
                              e.preventDefault();
                              e.stopPropagation();
                              onTag(tag);
                            }
                          : undefined
                      }
                      className={cn(
                        // the shade lets clicks through to the card, a chip takes its own
                        onTag && "pointer-events-auto cursor-pointer hover:brightness-125",
                        "reward-tag min-w-0 truncate px-1.5 py-0.5 text-[10px] font-medium leading-tight",
                        tags.length === 1 ? "max-w-full" : "max-w-[48%] @max-[8.5rem]:max-w-[72%]",
                        i > 0 && "@max-[8.5rem]:hidden",
                      )}
                    >
                      {tag}
                    </span>
                  ))}
                  {tags.length > TAGS_SHOWN && (
                    <span className="reward-tag reward-tag-more shrink-0 px-1 py-0.5 text-[10px] font-semibold leading-tight @max-[8.5rem]:hidden">
                      +{tags.length - TAGS_SHOWN}
                    </span>
                  )}
                  {tags.length > 1 && (
                    <span className="reward-tag reward-tag-more hidden shrink-0 px-1 py-0.5 text-[10px] font-semibold leading-tight @max-[8.5rem]:inline-block">
                      +{tags.length - 1}
                    </span>
                  )}
                </span>
              )}
              <span className="line-clamp-2 text-[11px] font-medium leading-tight text-white">
                {reward.title}
              </span>
            </div>
          </>
        ) : (
          <>
          {/* a missing reward with its own preview picture: shown dark, the labels on top */}
          {hasPreview && (
            <>
              <div className="absolute inset-0">
                <Cover path={reward.cover} seed={reward.title} size={400} rounded="rounded-none" />
              </div>
              <span className="pointer-events-none absolute inset-0 bg-black/65" />
            </>
          )}
          <div
            className={cn(
              "relative flex h-full w-full flex-col items-center justify-center gap-1 p-2 text-center",
              hasPreview
                ? "[text-shadow:0_1px_3px_rgba(0,0,0,0.9)]"
                : premium
                  ? "bg-zinc-950/70 backdrop-blur-md"
                  : "bg-[color-mix(in_srgb,var(--color-brand-500)_6%,#18181b)]",
            )}
          >
            {skipped ? (
              <Ban className={cn("h-5 w-5", premium ? "text-zinc-400" : "text-zinc-600")} />
            ) : (
              <span className={cn("text-2xl font-light", premium || hasPreview ? "text-zinc-300/80" : "text-zinc-700")}>
                #{index + 1}
              </span>
            )}
            <span
              className={cn(
                "text-[10px] font-semibold uppercase tracking-wide",
                // "missing" gets amber, "skipped" stays neutral
                skipped
                  ? premium
                    ? "text-zinc-300"
                    : "text-zinc-600"
                  : premium || hasPreview
                    ? "text-amber-300"
                    : "text-amber-500",
              )}
            >
              {skipped ? t("skipped") : t("missing")}
            </span>
            {cat && (
              <span
                className={cn(
                  "mt-0.5 inline-flex items-center rounded px-1.5 py-0.5 text-[9px] font-semibold uppercase tracking-wide",
                  catRose
                    ? "bg-rose-500/25 text-rose-200"
                    : premium
                      ? "bg-black/45 text-zinc-200"
                      : "bg-zinc-800 text-zinc-400",
                )}
              >
                {cat}
              </span>
            )}
            <span
              className={cn(
                "line-clamp-2 px-1 text-[10px] leading-tight",
                premium || hasPreview ? "text-zinc-200" : "text-zinc-500",
              )}
            >
              {reward.title}
            </span>
          </div>
          {canAdd && (
            // dark frosted overlay so "Add files" is readable on hover. The blur only on
            // hover: an invisible backdrop-filter still costs a GPU layer per missing tile
            <span className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center gap-1 bg-zinc-950/80 opacity-0 transition-opacity group-hover:opacity-100 group-hover:backdrop-blur-sm">
              <FolderPlus className="h-6 w-6 text-brand-200" />
              <span className="text-[11px] font-semibold uppercase tracking-wide text-brand-100">
                {t("Add files")}
              </span>
            </span>
          )}
          </>
        )}
      </button>
      {(reward.tier || access || reward.cardNote) && (
      // the tags hang over the right edge where the title shade starts: the tier, under
      // it the card note (the tier moves up to make room)
      // with tags the row above the title is taken, so the tier sits a chip higher
      <div
        className={cn(
          "pointer-events-none absolute -right-1.5 z-10 flex max-w-[75%] flex-col items-end gap-1",
          tags.length > 0 ? "bottom-[3.85rem]" : "bottom-11",
        )}
      >
      {(reward.tier || access) && (
        // outside the button, so it can hang over the right edge (the button clips);
        // it sits where the title shade starts. Look per theme: .reward-tier in index.css.
        // Tier and free/paid/leaked share one tag: the mark is then only its symbol
        // (hover it for the word); alone it's symbol and word
        <span
          className="reward-tier pointer-events-none flex max-w-full items-center gap-1 px-1.5 py-0.5 text-[11px] font-semibold leading-tight"
        >
          {access && (
            <span
              // the symbol takes the mouse so its tooltip shows (the tag lets clicks through)
              className="pointer-events-auto flex shrink-0 items-center"
              title={
                reward.accessInherited
                  ? tf("{mark} (from the month)", { mark: accessLabel(access, t) })
                  : accessLabel(access, t)
              }
            >
              <AccessIcon access={access} />
            </span>
          )}
          {reward.tier ? (
            <span
              // takes the mouse for its own right-click menu; a left click still opens
              // the reward like the card under it
              className={cn("min-w-0 truncate", onTierMenu && "pointer-events-auto cursor-pointer")}
              onClick={onTierMenu ? (owned ? onOpen : undefined) : undefined}
              onContextMenu={
                onTierMenu
                  ? (e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      onTierMenu(e);
                    }
                  : undefined
              }
              title={
                reward.tierInherited
                  ? tf("Tier: {tier} (from the month)", { tier: reward.tier })
                  : tf("Tier: {tier}", { tier: reward.tier })
              }
            >
              {tierLabel(reward.tier, tf)}
            </span>
          ) : (
            access && <span className="truncate">{accessLabel(access, t)}</span>
          )}
        </span>
      )}
      {reward.cardNote && (
        // same tag as the tier (.reward-tier per theme), the full note on hover
        <span
          className="reward-tier reward-card-note pointer-events-auto max-w-full truncate px-1.5 py-0.5 text-[11px] font-medium leading-tight"
          title={reward.cardNote}
        >
          {reward.cardNote}
        </span>
      )}
      </div>
      )}
    </motion.div>
  );
}

/**
 * Typed wrappers for the Rust commands, plus an adapter that turns the backend's
 * Artist -> Period -> Reward -> Image into the UI's Artist -> Platform -> Month -> Reward
 * (periods grouped by platform).
 */
import { invoke, fileUrl } from "@/lib/tauri";
import type { HoloFoil } from "@/lib/holoPicture";
import type {
  Artist,
  ArtistLink,
  CollabRef,
  Month,
  Platform,
  ReleaseStyle,
  Reward,
  RewardImage,
  Collection,
  TierEntry,
} from "@/types";

/* ---- backend types (serde already camelCases the fields) ---- */

interface BImage {
  id: number;
  filePath: string;
  displayPath: string;
  versionCount: number;
  onOriginal: boolean;
  relName: string;
  favWallpaper: boolean;
  favorite: boolean;
  collections: number[];
}
interface BReward {
  id: number;
  title: string;
  category: string | null;
  folderPath: string;
  coverImage: string | null;
  coverCustom: boolean;
  status: string;
  isRoot: boolean;
  isExtra: boolean;
  isPartial: boolean;
  tier: string | null;
  tierInherited?: boolean;
  access?: string | null;
  accessInherited?: boolean;
  notes: string | null;
  cardNote?: string | null;
  tags?: string[];
  imageCount: number;
  sdMarked: boolean;
  sdVolume: string | null;
  sdBackupMarked: boolean;
  sdBackup: string | null;
  sdBackupAt: string | null;
  fresh: boolean;
  /** 0 = no, 1 = wished and ours to delete, 2 = wished but the row is a template's. */
  wished: number;
  collabFrom: BCollab | null;
  collabWith: BCollab[];
  images: BImage[];
}
interface BCollab {
  artistId: number;
  artistName: string;
}
interface BRewardImages {
  rewardId: number;
  images: BImage[];
}
interface BPeriod {
  id: number;
  platform: string | null;
  year: number | null;
  month: number | null;
  number: number | null;
  yearName: string | null;
  yearPos?: number | null;
  monthPos?: number | null;
  span: number;
  label: string;
  folderPath: string;
  needsReview: boolean;
  skipped: boolean;
  verified: boolean;
  previewImage: string | null;
  officialTotal: number | null;
  openAsCards: boolean;
  tier?: string | null;
  access?: string | null;
  notes?: string | null;
  collabOnly: boolean;
  rewards: BReward[];
}
interface BArtist {
  id: number;
  name: string;
  previewImage: string | null;
  noDates: boolean;
  /** Platform names that are effectively date-less (per-platform override or default). */
  noDatesPlatforms: string[];
  /** Artist-level release style: "monthly" | "numbered" | "none" | "custom". */
  releaseStyle: string;
  /** Effective release style per platform (override, else the artist default). */
  platformStyles: { platform: string; style: string }[];
  tag: string | null;
  tags: string | null;
  aliases: string | null;
  tierList: string | null;
  links: string | null;
  notes: string | null;
  kind: string | null;
  templateSource: string | null;
  templateVerified: boolean;
  updatedAt: string | null;
  wallpaperFav: boolean;
  hidden: boolean;
  graveyard: boolean;
  periods: BPeriod[];
}

export interface RootDto {
  id: number;
  path: string;
  label: string | null;
  defaultPlatform: string | null;
}

export interface ScanSummary {
  artists: number;
  periods: number;
  rewards: number;
  images: number;
  needsReview: number;
  /** Stopped by the user: what was read until then is saved. */
  cancelled?: boolean;
}

export interface OrganizeSummary {
  moved: number;
  skipped: number;
  failed: number;
  errors: string[];
}

export interface DetectedReward {
  key: string;
  artist: string;
  platform: string | null;
  year: number | null;
  month: number | null;
  /** Drop number when this reward sits in a numbered-drops level ("#51"/51..55 run). */
  number: number | null;
  category: string | null;
  title: string;
  folder: string;
  cover: string | null;
  imageCount: number;
  /**
   * The analyzer says this folder IS its period (loose files), so the files go
   * straight into the month folder without a reward subfolder.
   */
  root: boolean;
}

/** Analyzer's per-creator release-style proposal (pre-selects the review UI). */
export interface ArtistProposal {
  name: string;
  proposedStyle: ReleaseStyle;
}

/** The folders above a reward, for when the review picks the custom style. */
export interface CustomLevels {
  year: string | null;
  month: string | null;
  category: string | null;
}

export interface ImportPlan {
  multiArtist: boolean;
  rewards: DetectedReward[];
  artists: ArtistProposal[];
  /** By reward folder. */
  levels?: Record<string, CustomLevels>;
}

export interface ResolvedReward {
  artist: string;
  platform: string | null;
  year: number | null;
  month: number | null;
  /** Drop number for numbered-release creators (period "#51"); null otherwise. */
  number?: number | null;
  category: string | null;
  title: string;
  folder: string;
  /** Drop the named reward folder — files go straight into the month folder. */
  root?: boolean;
  /** Import it as an extra (doesn't stand in for its month). */
  extra?: boolean;
  /** The tier typed in the review (optional). */
  tier?: string | null;
  /** Custom style: the typed names, year and month stay null then. */
  customYear?: string | null;
  customMonth?: string | null;
}

/** A release style choice from the import review (whole artist, or one platform if set). */
export interface StyleChoice {
  artist: string;
  style: ReleaseStyle;
  platform?: string | null;
}

/* ---- adapters -------------------------------------------------------- */

const UNSORTED = "Unsorted";

const VIDEO_RE = /\.(mp4|webm|mov|m4v|mkv|avi|wmv|flv)$/i;
// same list as IMAGE_EXTS in indexer.rs (TIFF can't be shown, so it's a file tile)
const IMAGE_RE = /\.(jpe?g|jfif|png|gif|webp|bmp|avif)$/i;
/**
 * File kind by extension. GIFs are "image". Everything we can't show
 * (archives, PSD, PDF...) is "archive" (file tile, opens in Explorer).
 */
function mediaKind(path: string): "image" | "video" | "archive" {
  if (VIDEO_RE.test(path)) return "video";
  return IMAGE_RE.test(path) ? "image" : "archive";
}

/** Backend image row -> UI RewardImage. */
function mapImage(im: BImage): RewardImage {
  const display = im.displayPath || im.filePath;
  return {
    id: String(im.id),
    // the shown image is the active version (or the original)
    src: fileUrl(display),
    // path stays the ORIGINAL (key for favourite/cover/rename/versions)
    path: im.filePath,
    displayPath: display,
    versionCount: im.versionCount ?? 0,
    onOriginal: im.onOriginal ?? true,
    name: im.relName,
    // kind comes from the original's extension
    kind: mediaKind(im.filePath),
    favWallpaper: im.favWallpaper,
    favorite: im.favorite,
    collections: (im.collections ?? []).map(String),
  };
}

const mapCollab = (c: BCollab): CollabRef => ({
  artistId: String(c.artistId),
  artistName: c.artistName,
});

function mapReward(r: BReward): Reward {
  return {
    id: String(r.id),
    title: r.title,
    category: r.category,
    folderPath: r.folderPath,
    // raw path, <Cover> loads the thumbnail
    cover: r.coverImage ?? "",
    coverCustom: !!r.coverCustom,
    status: (r.status as Reward["status"]) ?? "owned",
    isRoot: !!r.isRoot,
    isExtra: !!r.isExtra,
    isPartial: !!r.isPartial,
    tier: r.tier ?? null,
    tierInherited: !!r.tierInherited,
    access: r.access ?? null,
    accessInherited: !!r.accessInherited,
    notes: r.notes ?? null,
    cardNote: r.cardNote ?? null,
    tags: r.tags ?? [],
    sdMarked: !!r.sdMarked,
    sdVolume: r.sdVolume ?? null,
    sdBackupMarked: !!r.sdBackupMarked,
    sdBackup: r.sdBackup ?? null,
    sdBackupAt: r.sdBackupAt ?? null,
    fresh: !!r.fresh,
    wished: (r.wished ?? 0) > 0,
    wishOnly: r.wished === 1,
    collabFrom: r.collabFrom ? mapCollab(r.collabFrom) : null,
    collabWith: (r.collabWith ?? []).map(mapCollab),
    // count is always there, the image list is loaded per artist later
    imageCount: r.imageCount ?? r.images.length,
    // full size URLs for the viewer + raw paths for the filmstrip
    images: r.images.map(mapImage),
  };
}

/**
 * Label for a multi-month span, e.g. "2025-03-04" or "2025-12 -> 2026-01".
 * Single months keep "YYYY-MM" / "Misc".
 */
function spanLabel(year: number | null, month: number | null, span: number, base: string): string {
  if (span <= 1 || year == null || month == null) return base;
  // a custom name has no next month to run to
  if (year < 1000 || month > 12) return `${base} ×${span}`;
  let ey = year;
  let em = month + span - 1;
  while (em > 12) {
    em -= 12;
    ey += 1;
  }
  const pad = (n: number) => String(n).padStart(2, "0");
  return ey === year ? `${base}–${pad(em)}` : `${base} → ${ey}-${pad(em)}`;
}

function mapPeriodToMonth(p: BPeriod): Month {
  const rewards = p.rewards.map(mapReward);
  const span = p.span > 1 ? p.span : 1;
  return {
    id: String(p.id),
    year: p.year,
    month: p.month,
    number: p.number ?? null,
    yearName: p.yearName,
    yearPos: p.yearPos,
    monthPos: p.monthPos,
    label: spanLabel(p.year, p.month, span, p.label),
    plainLabel: p.label,
    span,
    skipped: !!p.skipped,
    verified: !!p.verified,
    // the user's month preview, else the first reward cover
    previewPath: p.previewImage || rewards.find((r) => r.cover)?.cover || "",
    // only an explicit period cover, null = mosaic
    coverImage: p.previewImage || null,
    // official count only from a template, null = untracked (no ratio shown)
    officialTotal: p.officialTotal ?? null,
    openAsCards: !!p.openAsCards,
    collabOnly: !!p.collabOnly,
    rewards,
    platform: p.platform,
    tier: p.tier ?? null,
    access: p.access ?? null,
    notes: p.notes ?? null,
    needsReview: p.needsReview,
  };
}

function mapArtist(a: BArtist): Artist {
  // group periods by platform
  const byPlatform = new Map<string, Month[]>();
  for (const p of a.periods) {
    const key = p.platform ?? UNSORTED;
    const arr = byPlatform.get(key) ?? [];
    arr.push(mapPeriodToMonth(p));
    byPlatform.set(key, arr);
  }
  const styleMap = new Map((a.platformStyles ?? []).map((s) => [s.platform, s.style]));
  const artistStyle = (a.releaseStyle ?? (a.noDates ? "none" : "monthly")) as ReleaseStyle;
  const platforms: Platform[] = [...byPlatform.entries()].map(([name, months], i) => {
    const releaseStyle = (styleMap.get(name) ?? artistStyle) as ReleaseStyle;
    return {
      id: `${a.id}-${i}`,
      name,
      months,
      verified: months.some((m) => m.verified),
      noDates: releaseStyle === "none",
      releaseStyle,
    };
  });

  // preview: the chosen one, else the reward covers in order (no borrowed collabs).
  // A LIST so the card can skip a cover that doesn't load (deleted, MiSD unplugged).
  // Capped because it's sent for every artist.
  const covers = platforms
    .flatMap((p) => p.months)
    .flatMap((m) => m.rewards)
    .filter((r) => !r.collabFrom && r.cover)
    .map((r) => r.cover);
  const previewCandidates = [...new Set([a.previewImage || "", ...covers].filter(Boolean))].slice(
    0,
    8,
  );
  const firstCover = previewCandidates[0] ?? "";

  let links: ArtistLink[] = [];
  if (a.links) {
    try {
      const parsed = JSON.parse(a.links);
      if (Array.isArray(parsed)) {
        links = parsed.filter((l) => l && typeof l.url === "string");
      }
    } catch {
      links = [];
    }
  }

  let tags: string[] = [];
  if (a.tags) {
    try {
      const parsed = JSON.parse(a.tags);
      if (Array.isArray(parsed)) tags = parsed.filter((t): t is string => typeof t === "string");
    } catch {
      tags = [];
    }
  }

  let aliases: string[] = [];
  if (a.aliases) {
    try {
      const parsed = JSON.parse(a.aliases);
      if (Array.isArray(parsed)) aliases = parsed.filter((t): t is string => typeof t === "string");
    } catch {
      aliases = [];
    }
  }

  // { name, platform } entries; plain names are lists from before tiers had a platform
  let tierList: TierEntry[] = [];
  if (a.tierList) {
    try {
      const parsed: unknown = JSON.parse(a.tierList);
      if (Array.isArray(parsed))
        tierList = parsed.flatMap((t): TierEntry[] =>
          typeof t === "string"
            ? [{ name: t, platform: null }]
            : t && typeof t === "object" && typeof t.name === "string"
              ? [{ name: t.name, platform: typeof t.platform === "string" ? t.platform : null }]
              : [],
        );
    } catch {
      tierList = [];
    }
  }

  return {
    id: String(a.id),
    name: a.name,
    previewPath: firstCover,
    previewAlts: previewCandidates.slice(1),
    noDates: a.noDates,
    releaseStyle: artistStyle,
    tag: a.tag,
    tags,
    aliases,
    tierList,
    links,
    notes: a.notes ?? undefined,
    kind: a.kind,
    // verified per period, the artist shows the badge if any period is verified.
    // A template without verified periods is a personal log.
    verified: platforms.some((p) => p.verified),
    personalLog: !!a.templateSource && !platforms.some((p) => p.verified),
    updatedAt: a.updatedAt ?? undefined,
    wallpaperFav: a.wallpaperFav,
    hidden: !!a.hidden,
    graveyard: !!a.graveyard,
    platforms,
  };
}

/* ---- commands ---- */

export async function getLibrary(): Promise<Artist[]> {
  const data = await invoke<BArtist[]>("get_library");
  return data.map(mapArtist);
}

/** Load one artist's images, grouped by reward id. The library loads without images. */
export async function artistImages(artistId: string): Promise<Map<string, RewardImage[]>> {
  const rows = await invoke<BRewardImages[]>("artist_images", { artistId: Number(artistId) });
  const map = new Map<string, RewardImage[]>();
  for (const row of rows) {
    map.set(String(row.rewardId), row.images.map(mapImage));
  }
  return map;
}

export async function listRoots(): Promise<RootDto[]> {
  return invoke<RootDto[]>("list_roots");
}

export async function addRoot(
  path: string,
  platform: string | null,
  label?: string,
): Promise<ScanSummary> {
  return invoke<ScanSummary>("add_root", { path, platform, label: label ?? null });
}

export async function removeRoot(id: number): Promise<void> {
  await invoke("remove_root", { id });
}

export async function clearLibrary(): Promise<void> {
  await invoke("clear_library");
}

export async function clearRoots(): Promise<void> {
  await invoke("clear_roots");
}

export async function rescan(): Promise<ScanSummary> {
  return invoke<ScanSummary>("rescan");
}

/** Managed mode: re-index every artist folder under the collection's MiColl folder. */
export async function rescanCollection(): Promise<ScanSummary> {
  return invoke<ScanSummary>("rescan_collection");
}

/** Re-index ONE creator — what F5 does from inside a creator page — or with periodId
 *  only that month (F5 on a month page). */
export async function rescanArtist(artistId: string, periodId?: string, yearOf?: string): Promise<ScanSummary> {
  return invoke<ScanSummary>("rescan_artist", {
    artistId: Number(artistId),
    periodId: periodId ? Number(periodId) : null,
    // one year: the year (and platform) of this period
    yearOf: yearOf ? Number(yearOf) : null,
  });
}

/** Re-read one reward's folder (its "Reload"). */
export async function rescanReward(rewardId: string): Promise<void> {
  await invoke("rescan_reward", { rewardId: Number(rewardId) });
}

/** Stop the running rescan after the current reward. */
export async function scanCancel(): Promise<void> {
  await invoke("scan_cancel");
}

/** How many files a rescan of this reward / month / creator reads (last known counts). */
export async function scanFileCount(scope: {
  artistId?: string;
  periodId?: string;
  rewardId?: string;
  yearOf?: string;
}): Promise<number> {
  const n = (v?: string) => (v ? Number(v) : null);
  return invoke<number>("scan_file_count", {
    artistId: n(scope.artistId),
    periodId: n(scope.periodId),
    rewardId: n(scope.rewardId),
    yearOf: n(scope.yearOf),
  });
}

export async function setRewardStatus(rewardId: string, status: string): Promise<void> {
  await invoke("set_reward_status", { rewardId: Number(rewardId), status });
}

/**
 * Credit a reward to collab creators (replaces the whole list, empty clears it).
 * Nothing moves on disk, the partners just show a read-only copy.
 */
export async function setRewardCollabs(rewardId: string, artistIds: string[]): Promise<void> {
  await invoke("set_reward_collabs", {
    rewardId: Number(rewardId),
    artistIds: artistIds.map(Number),
  });
}

/** Remove collab links whose folder is gone (never rewards or files). */
export async function clearBrokenCollabs(): Promise<number> {
  return (await invoke("clear_broken_collabs")) as number;
}

/** The waiting taskbar action ("add-rewards" from the jump list), once. */
export async function takeLaunchAction(): Promise<string | null> {
  return (await invoke<string | null>("take_launch_action")) ?? null;
}

export async function setPeriodPlatform(periodId: string, platform: string): Promise<void> {
  await invoke("set_period_platform", { periodId: Number(periodId), platform });
}

export async function setArtistNoDates(artistId: string, noDates: boolean): Promise<void> {
  await invoke("set_artist_no_dates", { artistId: Number(artistId), noDates });
}

/** Toggle "posts without dates" for a single platform (overrides the artist default). */
export async function setPlatformNoDates(
  artistId: string,
  platform: string,
  noDates: boolean,
): Promise<void> {
  await invoke("set_platform_no_dates", { artistId: Number(artistId), platform, noDates });
}

/** Set how a creator releases: monthly / numbered drops / no schedule. */
export async function setArtistReleaseStyle(artistId: string, style: ReleaseStyle): Promise<void> {
  await invoke("set_artist_release_style", { artistId: Number(artistId), style });
}

/** Per-platform release-style override (overrides the artist default). */
export async function setPlatformReleaseStyle(
  artistId: string,
  platform: string,
  style: ReleaseStyle,
): Promise<void> {
  await invoke("set_platform_release_style", { artistId: Number(artistId), platform, style });
}

/** Set how many consecutive months a period covers (multi-month reward). */
export async function setPeriodSpan(periodId: string, span: number): Promise<void> {
  await invoke("set_period_span", { periodId: Number(periodId), span });
}

/** Mark/unmark a month as an artist break (writes/removes the on-disk marker). */
/** A month's tier (null removes it): its rewards without their own tier get it. */
export async function setPeriodTier(periodId: string, tier: string | null): Promise<void> {
  await invoke("set_period_tier", { periodId: Number(periodId), tier });
}

export async function setPeriodSkipped(periodId: string, skipped: boolean): Promise<void> {
  await invoke("set_period_skipped", { periodId: Number(periodId), skipped });
}

/** Open a year's folder (found through one of its periods) in the file manager. */
export async function revealYear(periodId: string): Promise<void> {
  await invoke("reveal_year", { periodId: Number(periodId) });
}

/** Open a period's (month's) folder in the file manager — works for empty breaks. */
export async function revealPeriod(periodId: string): Promise<void> {
  await invoke("reveal_period", { periodId: Number(periodId) });
}

/** Delete a whole period (a skipped break or empty month), optionally with files. */
export async function deletePeriod(periodId: string, alsoFiles: boolean): Promise<void> {
  await invoke("delete_period", { periodId: Number(periodId), alsoFiles });
}

/** Create a new skipped month (folder + marker + DB period) for an artist/platform. */
/** Save the order custom years (year null) or a year's cards were dragged into. */
export async function reorderCustom(
  artistId: string,
  platform: string | null,
  year: number | null,
  order: number[],
): Promise<void> {
  await invoke("reorder_custom", { artistId: Number(artistId), platform, year, order });
}

/** A new break card of the custom style, by its names. */
export async function addCustomBreak(
  artistId: string,
  platform: string | null,
  yearName: string,
  monthName: string,
): Promise<void> {
  await invoke("add_custom_break", { artistId: Number(artistId), platform, yearName, monthName });
}

/** What a break over several months did (months with rewards are left out). */
export interface BreakRange {
  added: number;
  /** labels of the months that already have rewards ("2021-05") */
  taken: string[];
}

/** Make every month from one to another (both included) a break. */
export async function addBreakRange(
  artistId: string,
  platform: string | null,
  from: { year: number; month: number },
  to: { year: number; month: number },
): Promise<BreakRange> {
  return invoke<BreakRange>("add_break_range", {
    artistId: Number(artistId),
    platform,
    fromYear: from.year,
    fromMonth: from.month,
    toYear: to.year,
    toMonth: to.month,
  });
}

export async function addSkippedPeriod(
  artistId: string,
  platform: string | null,
  year: number | null,
  month: number | null,
): Promise<void> {
  await invoke("add_skipped_period", { artistId: Number(artistId), platform, year, month });
}

/** The creator's last 3 replaced covers (still on disk), newest first. */
export async function artistCoverHistory(artistId: string): Promise<string[]> {
  return invoke<string[]>("artist_cover_history", { artistId: Number(artistId) });
}

/** Set (or clear, with "") an artist's card preview image (raw absolute path). */
export async function setArtistPreview(artistId: string, image: string): Promise<void> {
  await invoke("set_artist_preview", { artistId: Number(artistId), image });
}

/** Covers whose file is gone go back to the automatic image, returns how many. */
export async function resetMissingCovers(): Promise<number> {
  return invoke<number>("reset_missing_covers");
}

/** Set (or clear, with "") a reward's cover image (raw absolute path). */
export async function setRewardCover(rewardId: string, image: string): Promise<void> {
  await invoke("set_reward_cover", { rewardId: Number(rewardId), image });
}

/** Set (or clear, with "") a month/period preview image (raw absolute path). */
export async function setPeriodPreview(periodId: string, image: string): Promise<void> {
  await invoke("set_period_preview", { periodId: Number(periodId), image });
}

/** Total on-disk size of all indexed images, in bytes. */
export async function librarySize(): Promise<number> {
  return invoke<number>("library_size");
}

export interface DuplicateImage {
  id: string;
  path: string;
  name: string;
  reward: string;
  artist: string;
  bytes: number;
  width: number;
  height: number;
  /** For grouping by reward. */
  rewardId: string;
  period: string;
  platform: string | null;
  /** How many images the reward has in all. */
  rewardImages: number;
}

/** A running duplicate scan's progress ("dup-progress" event). */
export interface DuplicateProgress {
  scan: number;
  /** look = reading each picture, compare = matching them up, hash = identical files */
  phase: "look" | "compare" | "hash";
  done: number;
  total: number;
}

/** Stop the duplicate scan with this id (the finder closed). */
export async function cancelDuplicateScan(scanId: number): Promise<void> {
  await invoke("cancel_duplicate_scan", { scanId });
}

/** Find groups of byte-identical images, optionally scoped to an artist/platform/period. */
/**
 * similar: true matches by appearance instead of bytes (finds resized copies).
 * Slower and can be wrong, so only on purpose.
 */
export async function findDuplicates(
  scope?: {
    artistId?: number;
    platform?: string;
    periodId?: number;
    rewardId?: number;
  },
  similar?: boolean,
  /** An id for this run: its progress events carry it, cancelDuplicateScan stops it. */
  scanId?: number,
): Promise<DuplicateImage[][]> {
  return invoke<DuplicateImage[][]>("find_duplicates", {
    artistId: scope?.artistId ?? null,
    platform: scope?.platform ?? null,
    periodId: scope?.periodId ?? null,
    rewardId: scope?.rewardId ?? null,
    similar: similar ?? false,
    scanId: scanId ?? null,
  });
}

export interface ArtistStorage {
  id: string;
  name: string;
  bytes: number;
  files: number;
}

/** On-disk size per artist (bytes + file count), largest first. */
export async function storageBreakdown(): Promise<ArtistStorage[]> {
  return invoke<ArtistStorage[]>("storage_breakdown");
}

export interface RenameItem {
  id: string;
  /** New base name (folder name for rewards; file stem for images — ext kept). */
  name: string;
}

/** Rename reward folders on disk (and update the DB). Collision-safe in bulk. */
export async function renameRewards(items: RenameItem[]): Promise<void> {
  await invoke("rename_rewards", { items: items.map((i) => ({ id: Number(i.id), name: i.name })) });
}

/** Rename image files on disk, preserving each file's extension. */
export async function renameImages(items: RenameItem[]): Promise<void> {
  await invoke("rename_images", { items: items.map((i) => ({ id: Number(i.id), name: i.name })) });
}

export async function setArtistTag(artistId: string, tag: string | null): Promise<void> {
  await invoke("set_artist_tag", { artistId: Number(artistId), tag });
}

/** Set an artist's freeform tags (nsfw/sfw, characters, …). */
export async function setArtistTags(artistId: string, tags: string[]): Promise<void> {
  await invoke("set_artist_tags", { artistId: Number(artistId), tags: JSON.stringify(tags) });
}

/** Clear a reward's "new" badge — sent the first time its viewer opens. */
export async function markRewardSeen(rewardId: string): Promise<void> {
  await invoke("mark_reward_seen", { rewardId: Number(rewardId) });
}

/** Clear every "new" badge at once. Returns how many were cleared. */
export async function markAllRewardsSeen(): Promise<number> {
  return invoke<number>("mark_all_rewards_seen");
}

/** The inbox folder setting (Settings → Library → Inbox), "" = off. */
export const INBOX_FOLDER_KEY = "inbox_folder";

/** A new download in the inbox folder (inbox.rs InboxItem). */
export interface InboxItem {
  path: string;
  name: string;
  /** What it's remembered by once imported. */
  key: string;
  isDir: boolean;
}

/** What's new in the inbox folder, oldest first (empty when none is set). */
export async function inboxScan(): Promise<InboxItem[]> {
  return invoke<InboxItem[]>("inbox_scan");
}

/** Remember inbox items as imported, so they aren't offered again. */
export async function inboxMarkSeen(keys: string[]): Promise<void> {
  await invoke("inbox_mark_seen", { keys });
}

/**
 * A creator link's site icon as a data: URL, null if the site has none (or can't be
 * reached). Fetched from the site itself once, then kept in the library.
 */
export async function siteIcon(host: string): Promise<string | null> {
  return invoke<string | null>("site_icon", { host });
}

/** A creator's tier list (Details → Tiers), in their order. */
export async function setArtistTiers(artistId: string, tiers: TierEntry[]): Promise<void> {
  await invoke("set_artist_tiers", { artistId: Number(artistId), tiers });
}
/**
 * Delete a tier: from the creator's list and from their rewards on that platform (null:
 * every platform without its own tier of that name). Returns how many had it.
 */
export async function removeArtistTier(artistId: string, tier: string, platform: string | null): Promise<number> {
  return invoke<number>("remove_artist_tier", { artistId: Number(artistId), tier, platform });
}

export async function setArtistAliases(artistId: string, aliases: string[]): Promise<void> {
  await invoke("set_artist_aliases", { artistId: Number(artistId), aliases: JSON.stringify(aliases) });
}

export async function setArtistLinks(artistId: string, links: ArtistLink[]): Promise<void> {
  await invoke("set_artist_links", { artistId: Number(artistId), links: JSON.stringify(links) });
}

/** Set (or clear, with empty/null) an artist's freeform notes. */
export async function setArtistNotes(artistId: string, notes: string | null): Promise<void> {
  await invoke("set_artist_notes", { artistId: Number(artistId), notes });
}

/** Set (or clear, with null) an artist's creator type/role. */
export async function setArtistKind(artistId: string, kind: string | null): Promise<void> {
  await invoke("set_artist_kind", { artistId: Number(artistId), kind });
}

export async function setWallpaper(path: string): Promise<void> {
  await invoke("set_wallpaper", { path });
}

/** How a desktop slideshow picture is laid on the screen (Windows' own names). */
export type SlideshowFit = "fill" | "fit" | "stretch";

/**
 * The desktop slideshow settings (right-click a collection's wallpaper button).
 * Used by every "set as slideshow".
 */
export interface SlideshowSettings {
  /** Minutes between pictures. */
  minutes: number;
  fit: SlideshowFit;
  shuffle: boolean;
}

/** The old behavior before there were settings. */
export const DEFAULT_SLIDESHOW: SlideshowSettings = { minutes: 10, fit: "fill", shuffle: true };

const SLIDESHOW_KEY = "wallpaper_slideshow";

/**
 * The saved settings, each field checked on its own (a bad one falls back to its default).
 */
export async function getSlideshowSettings(): Promise<SlideshowSettings> {
  let raw: Partial<SlideshowSettings> = {};
  try {
    raw = JSON.parse((await getSetting(SLIDESHOW_KEY)) ?? "{}") ?? {};
  } catch {
    /* unreadable -> defaults */
  }
  const minutes = Number(raw.minutes);
  return {
    minutes:
      Number.isInteger(minutes) && minutes >= 1 && minutes <= 1440 ? minutes : DEFAULT_SLIDESHOW.minutes,
    fit: raw.fit === "fit" || raw.fit === "stretch" || raw.fit === "fill" ? raw.fit : DEFAULT_SLIDESHOW.fit,
    shuffle: typeof raw.shuffle === "boolean" ? raw.shuffle : DEFAULT_SLIDESHOW.shuffle,
  };
}

export async function saveSlideshowSettings(s: SlideshowSettings): Promise<void> {
  await setSetting(SLIDESHOW_KEY, JSON.stringify(s));
}

/** Set a desktop slideshow from image files, with the user's settings. */
export async function setWallpaperSlideshow(paths: string[]): Promise<void> {
  const s = await getSlideshowSettings().catch(() => DEFAULT_SLIDESHOW);
  await invoke("set_wallpaper_slideshow", {
    paths,
    intervalMinutes: s.minutes,
    position: s.fit,
    shuffle: s.shuffle,
  });
}

/** Enable/disable "Wallpaper favourites" for an artist. */
export async function setArtistWallpaperFav(artistId: string, on: boolean): Promise<void> {
  await invoke("set_artist_wallpaper_fav", { artistId: Number(artistId), on });
}

/**
 * One creator's size on disk (measured in the backend). missing = files that
 * couldn't be read (deleted or on an unplugged disk).
 */
export interface ArtistSize {
  bytes: number;
  files: number;
  missing: number;
  /** Epoch millis of the newest file, 0 when nothing could be read. */
  modified: number;
}

export async function artistSize(artistId: string): Promise<ArtistSize> {
  return invoke<ArtistSize>("artist_size", { artistId: Number(artistId) });
}

/** What one creator weighs, in the library-wide sweep. */
export interface ArtistBytes {
  artistId: number;
  bytes: number;
  files: number;
}

/**
 * Every creator's size in one pass, for the "Size" sort (same measure as artistSize).
 * One stat per file, so only while that sort is on.
 */
export async function librarySizes(): Promise<ArtistBytes[]> {
  return invoke<ArtistBytes[]>("library_sizes");
}

/** Hide a creator's card from the dashboard, or bring it back. Nothing is deleted. */
export async function setArtistHidden(artistId: string, hidden: boolean): Promise<void> {
  await invoke("set_artist_hidden", { artistId: Number(artistId), hidden });
}

/** Move a creator into the graveyard, or bring them back. Nothing is deleted. */
export async function setArtistGraveyard(artistId: string, on: boolean): Promise<void> {
  await invoke("set_artist_graveyard", { artistId: Number(artistId), on });
}

/** Mark/unmark a single image (by path) as a favourite wallpaper. */
export async function setImageWallpaperFav(path: string, fav: boolean): Promise<void> {
  await invoke("set_image_wallpaper_fav", { path, fav });
}

/** Add/remove a single item (by path) to the general Favourites collection. */
export async function setImageFavorite(path: string, fav: boolean): Promise<void> {
  await invoke("set_image_favorite", { path, fav });
}

/** One creator's part of Favourites (the heart list on the start page). */
export interface FavoriteCount {
  artistId: string;
  count: number;
  /** One of the favourite pictures (not a video), for the thumbnail. */
  preview: string | null;
}
/** How many Favourites each creator has (not Fav. Wallpaper, not own collections). */
export async function favoriteCounts(): Promise<FavoriteCount[]> {
  const rows = await invoke<{ artistId: number; count: number; preview: string | null }[]>("favorite_counts");
  return rows.map((r) => ({ ...r, artistId: String(r.artistId) }));
}

/** One file in Favourites and where it lives (the "All favourites" page). */
export interface FavoriteImage {
  artistId: string;
  rewardId: string;
  image: RewardImage;
}

/** Every file in Favourites over all creators, each once. */
export async function favoriteImages(): Promise<FavoriteImage[]> {
  const rows = await invoke<{ artistId: number; rewardId: number; image: BImage }[]>("favorite_images");
  return rows.map((r) => ({
    artistId: String(r.artistId),
    rewardId: String(r.rewardId),
    image: mapImage(r.image),
  }));
}

/* ---- Wallpaper Hub: desktop slideshows over every creator ---------------- */

export interface WallSet {
  id: string;
  name: string;
  /** Minutes between pictures. */
  minutes: number;
  fit: SlideshowFit;
  shuffle: boolean;
  count: number;
  /** Up to four pictures for the card. */
  preview: string[];
  /** Running right now, on the desktop (the Wallpaper Hub turns it into: on the place it
      shows, `desktop` then still says it). */
  active: boolean;
  desktop?: boolean;
  /** Running on Windows' lock screen right now. */
  lock: boolean;
  /** It's MiColl's screen saver. */
  saver: boolean;
  /** When it last got pictures (null = never), for the menu's recent ones. */
  lastAdded: string | null;
  /** The places ("desktop", "lock", "saver") the hub doesn't show it for. */
  hiddenIn: string[];
}

export async function listWallSets(): Promise<WallSet[]> {
  const rows = await invoke<(Omit<WallSet, "id"> & { id: number })[]>("list_wall_sets");
  return (rows ?? []).map((r) => ({ ...r, id: String(r.id) }));
}

export async function createWallSet(name: string): Promise<string> {
  return String(await invoke<number>("create_wall_set", { name }));
}

export async function updateWallSet(
  id: string,
  change: { name?: string; minutes?: number; fit?: SlideshowFit; shuffle?: boolean },
): Promise<void> {
  await invoke("update_wall_set", {
    id: Number(id),
    name: change.name ?? null,
    minutes: change.minutes ?? null,
    fit: change.fit ?? null,
    shuffle: change.shuffle ?? null,
  });
}

/** Delete a slideshow (no file is touched). */
export async function deleteWallSet(id: string): Promise<void> {
  await invoke("delete_wall_set", { id: Number(id) });
}

/** The pictures (original paths) in the order they were added. */
export async function wallSetItems(id: string): Promise<string[]> {
  return (await invoke<string[]>("wall_set_items", { id: Number(id) })) ?? [];
}

/** Every saved folder order (settings key -> JSON list), for the viewer's cache. */
export async function folderOrders(): Promise<Record<string, string>> {
  return (await invoke<Record<string, string>>("folder_orders")) ?? {};
}

/**
 * Save a reward's subfolder order (or a creator's rule), null = back to A-Z. Only in
 * MiColl; automatic covers follow it.
 */
export async function setFolderOrder(scope: "reward" | "artist", id: string, order: string[] | null): Promise<void> {
  await invoke("set_folder_order", { scope, id: Number(id), order });
}

/** The slideshow's pictures as library images (for the viewer), in its order. */
export async function wallSetImages(id: string): Promise<FavoriteImage[]> {
  const rows = await invoke<{ artistId: number; rewardId: number; image: BImage }[]>("wall_set_images", {
    id: Number(id),
  });
  return (rows ?? []).map((r) => ({
    artistId: String(r.artistId),
    rewardId: String(r.rewardId),
    image: mapImage(r.image),
  }));
}

/** Add pictures, resolves to how many were new. */
export async function addToWallSet(id: string, paths: string[]): Promise<number> {
  return invoke<number>("add_to_wall_set", { id: Number(id), paths });
}

export async function removeFromWallSet(id: string, paths: string[]): Promise<number> {
  return invoke<number>("remove_from_wall_set", { id: Number(id), paths });
}

/** Where the hub shows a slideshow: "show" or "hide" it for a place, "only" for this one,
    "all" for every one. It can't be hidden everywhere (throws). */
export async function showWallSetIn(
  id: string,
  place: "desktop" | "lock" | "saver",
  how: "show" | "hide" | "only" | "all",
): Promise<void> {
  await invoke("show_wall_set_in", { id: Number(id), place, how });
}

/** Run it as the desktop slideshow (Windows runs one at a time). */
export async function activateWallSet(id: string): Promise<void> {
  await invoke("activate_wall_set", { id: Number(id) });
}

/** The next picture of the running slideshow. */
export async function wallSetNext(): Promise<void> {
  await invoke("wall_set_next");
}

/** Stop the slideshow, the picture on screen stays. */
export async function wallSetStop(): Promise<void> {
  await invoke("wall_set_stop");
}

/** Run it on Windows' lock screen (MiColl changes the picture while it's running). */
export async function lockSetStart(id: string): Promise<void> {
  await invoke("lock_set_start", { id: Number(id) });
}

/** One picture on Windows' lock screen (it ends a slideshow there). */
export async function setLockPicture(path: string): Promise<void> {
  await invoke("set_lock_picture", { path });
}

/** The next picture on the lock screen. */
export async function lockSetNext(): Promise<void> {
  await invoke("lock_set_next");
}

/** Stop it, the picture on the lock screen stays. */
export async function lockSetStop(): Promise<void> {
  await invoke("lock_set_stop");
}

/** The screen saver (screensaver.rs), set = null is off. */
export interface SaverOptions {
  set: number | null;
  /** Minutes without input before it starts. */
  after: number;
  /** Seconds between pictures. */
  every: number;
  /** Lock the PC when it ends. */
  lock: boolean;
  /** The pictures slowly grow or shrink. */
  zoom: boolean;
  /** Time and date on it. */
  clock: boolean;
  /** Every screen shows the same picture. */
  same: boolean;
}

export async function saverState(): Promise<SaverOptions & { windowsHasOwn: boolean }> {
  return invoke("saver_state");
}

export async function setSaver(options: SaverOptions): Promise<void> {
  await invoke("set_saver", { options });
}

/** Windows' own screen saver settings. */
export async function openWindowsSaver(): Promise<void> {
  await invoke("open_windows_saver");
}

/** Show the screen saver now, with this slideshow. */
export async function saverPreview(id: string): Promise<void> {
  await invoke("saver_preview", { id: Number(id) });
}

/** Which pictures are landscape, in the same order (null = can't be told). */
export async function landscapePictures(paths: string[]): Promise<(boolean | null)[]> {
  return invoke<(boolean | null)[]>("landscape_pictures", { paths });
}

/** The files of a user collection, over every creator. */
export async function collectionFiles(id: string): Promise<string[]> {
  return (await invoke<string[]>("collection_files", { id: Number(id) })) ?? [];
}

/* ---- User-made collections (the "+" tabs on a creator's page) ------------- */

export async function listCollections(): Promise<Collection[]> {
  const rows = await invoke<{ id: number; name: string }[]>("list_collections");
  return rows.map((c) => ({ id: String(c.id), name: c.name }));
}

/** Create a collection; resolves to its new id. */
export async function createCollection(name: string): Promise<string> {
  return String(await invoke<number>("create_collection", { name }));
}

export async function renameCollection(id: string, name: string): Promise<void> {
  await invoke("rename_collection", { id: Number(id), name });
}

/** Delete a collection — only the grouping; no file is touched. */
export async function deleteCollection(id: string): Promise<void> {
  await invoke("delete_collection", { id: Number(id) });
}

/** Add/remove one file (by path) to/from a collection. */
export async function setImageCollection(
  collectionId: string,
  path: string,
  on: boolean,
): Promise<void> {
  await invoke("set_image_collection", { collectionId: Number(collectionId), path, on });
}

export async function openUrl(url: string): Promise<void> {
  await invoke("open_url", { url });
}

export async function getSetting(key: string): Promise<string | null> {
  return invoke<string | null>("get_setting", { key });
}

export async function setSetting(key: string, value: string): Promise<void> {
  await invoke("set_setting", { key, value });
}

/** The settings key behind "invisible in screen sharing" — read it with `getSetting`. */
export const HIDE_FROM_CAPTURE_KEY = "hide_from_capture";

/** Hide MiColl's windows from screen sharing and recordings. Throws when Windows refuses. */
export async function setHideFromCapture(on: boolean): Promise<void> {
  await invoke("set_hide_from_capture", { on });
}

/** The settings key behind "keep running in the tray" — read it with `getSetting`. */
export const CLOSE_TO_TRAY_KEY = "close_to_tray";

/**
 * Turn "keep running in the tray" on/off. Not setSetting, the backend also
 * has to add/remove the tray icon.
 */
export async function setCloseToTray(on: boolean): Promise<void> {
  await invoke("set_close_to_tray", { on });
}

/** The tray menu's labels and what it may show (TraySync.tsx). sfw (safe mode too): the
    screen saver leaves creators tagged nsfw out. */
export async function syncTray(
  labels: { open: string; add: string; lock: string; recent: string; quit: string },
  locked: boolean,
  showRecent: boolean,
  sfw: boolean,
): Promise<void> {
  await invoke("sync_tray", { labels, locked, showRecent, sfw });
}
/** A creator page was opened (the tray's "Recently opened"). */
export async function noteRecentCreator(id: string): Promise<void> {
  await invoke("note_recent_creator", { id });
}

/** "Start with Windows" (an entry under HKCU\…\Run, this copy of MiColl). */
export async function getAutostart(): Promise<boolean> {
  return invoke<boolean>("get_autostart");
}
export async function setAutostart(on: boolean): Promise<void> {
  await invoke("set_autostart", { on });
}

/** The thumbnail cache's size now and its limit (Settings > Performance). */
export interface ThumbCacheInfo {
  bytes: number;
  /** 0 = unlimited */
  limitMb: number;
}
export async function thumbCacheInfo(): Promise<ThumbCacheInfo> {
  return invoke<ThumbCacheInfo>("thumb_cache_info");
}
/** Save the limit (MB, 0 = unlimited) and trim to it now. Returns the size afterwards. */
export async function setThumbCacheLimit(limitMb: number): Promise<number> {
  return invoke<number>("set_thumb_cache_limit", { limitMb });
}

/** Where this copy of MiColl keeps its own files. */
export interface DataLocations {
  /** True when a `micoll-portable.txt` marker put the data beside the executable. */
  portable: boolean;
  /** Library database, templates, image versions. */
  data: string;
  /** Thumbnail cache and other regenerable files. */
  cache: string;
}

export async function dataLocations(): Promise<DataLocations> {
  return invoke<DataLocations>("data_locations");
}

/* ---- portable first run ---------------------------------------------- */

/** The installed library a portable copy found next door on its first start. */
export interface PortableOffer {
  path: string;
  artists: number;
  rewards: number;
}

/** Only set when this start should ask: take over the installed library or start empty. */
export async function portableFirstRun(): Promise<PortableOffer | null> {
  return invoke<PortableOffer | null>("portable_first_run");
}

/** Copy the installed library into this portable copy (the original stays put). */
export async function portableAdopt(): Promise<void> {
  await invoke("portable_adopt");
}

/** Keep this copy's own empty library, under the given name. */
export async function portableStartFresh(name: string): Promise<void> {
  await invoke("portable_start_fresh", { name });
}

/** True when the first-run questions haven't been asked yet. */
export async function firstRunPending(): Promise<boolean> {
  return invoke<boolean>("first_run_pending");
}

/* ---- lock-screen password ------------------------------------------- */

/** Set a lock password; pass "" to remove it. */
export async function setPassword(password: string): Promise<void> {
  await invoke("set_password", { password });
}

/** Whether a lock password is currently set. */
export async function hasPassword(): Promise<boolean> {
  return invoke<boolean>("has_password");
}

/** The panic key (anywhere in Windows): its combo ("" = off) and why it isn't on. */
export interface PanicKey {
  combo: string;
  error: string | null;
}

export async function getPanicHotkey(): Promise<PanicKey> {
  return invoke<PanicKey>("get_panic_hotkey");
}

/** Another panic key ("" = off). Rejects when Windows won't take it (the old one stays). */
export async function setPanicHotkey(combo: string): Promise<void> {
  return invoke<void>("set_panic_hotkey", { combo });
}

/** Verify a password (always true when none is set). */
export async function verifyPassword(password: string): Promise<boolean> {
  return invoke<boolean>("verify_password", { password });
}

/** Set the decoy password (opens MiColl in safe mode); pass "" to remove it. */
export async function setDecoyPassword(password: string): Promise<void> {
  await invoke("set_decoy_password", { password });
}

/** Whether a decoy password is currently set. */
export async function hasDecoyPassword(): Promise<boolean> {
  return invoke<boolean>("has_decoy_password");
}

/* ---- at-rest encryption --------------------------------------------- */

export interface EncryptionState {
  enabled: boolean;
  unlocked: boolean;
}

/** Whether file encryption is enabled, and whether the session is unlocked. */
export async function encryptionState(): Promise<EncryptionState> {
  return invoke<EncryptionState>("encryption_state");
}

/** Turn on encryption + sweep-encrypt the collection. Returns a recovery code. */
export async function enableEncryption(password: string): Promise<string> {
  return invoke<string>("enable_encryption", { password });
}

/** Turn off encryption (decrypts everything back). */
export async function disableEncryption(password: string): Promise<void> {
  await invoke("disable_encryption", { password });
}

/** Encrypt any not-yet-encrypted files (idempotent; used after imports). */
export async function encryptCollection(): Promise<void> {
  await invoke("encrypt_collection");
}

/** Result of an unlock. decoy = decoy password was used -> safe mode. */
export interface UnlockResult {
  ok: boolean;
  decoy: boolean;
}

/** Unlock the session (loads the data key when encryption is on). */
export async function unlock(password: string): Promise<UnlockResult> {
  return invoke<UnlockResult>("unlock", { password });
}

/** Unlock using the recovery code instead of the password. */
export async function unlockRecovery(code: string): Promise<boolean> {
  return invoke<boolean>("unlock_recovery", { code });
}

/** Wipe the in-memory data key (called when locking). */
export async function lockSession(): Promise<void> {
  await invoke("lock");
}

export async function organizeCollection(): Promise<OrganizeSummary> {
  return invoke<OrganizeSummary>("organize_collection");
}

export interface MoveCollectionSummary {
  /** Whether an existing MiColl folder was physically relocated. */
  moved: boolean;
  /** How many indexed image paths were re-pointed to the new location. */
  images: number;
  /** The new collection root now saved. */
  newRoot: string;
  /** Everything arrived, but this old folder couldn't be removed completely. */
  leftBehind?: string;
}

/** Progress of moveCollection to another disk ("collection-move-progress"). */
export interface CollectionMoveProgress {
  /** copy, then check (every file arrived?) and clean (the old folder goes). */
  phase: "copy" | "check" | "clean";
  files: number;
  totalFiles: number;
  bytes: number;
  totalBytes: number;
}

/** Stop a running moveCollection: the copy so far is taken back. */
export async function cancelMoveCollection(): Promise<void> {
  await invoke("cancel_move_collection");
}

/**
 * Move the whole managed collection to newRoot (<old>/MiColl -> <newRoot>/MiColl)
 * and update all paths. Without a collection it just saves the new root.
 */
export async function moveCollection(newRoot: string): Promise<MoveCollectionSummary> {
  return invoke<MoveCollectionSummary>("move_collection", { newRoot });
}

/** Full-resolution original image as a base64 data URL (for the viewer). */
export async function readImage(path: string): Promise<string> {
  return invoke<string>("read_image", { src: path });
}

/** Object remover (classic): fill the masked area. PNG data URLs in and out. */
export async function editInpaint(imageB64: string, maskB64: string): Promise<string> {
  return invoke<string>("edit_inpaint", { imageB64, maskB64 });
}

/**
 * Object remover (AI): fill the masked area with local LaMa (needs the model).
 * Same as editInpaint.
 */
export async function editInpaintAi(imageB64: string, maskB64: string): Promise<string> {
  return invoke<string>("edit_inpaint_ai", { imageB64, maskB64 });
}

/**
 * Expand: put the image on a width×height canvas at (x, y) and fill the new border.
 * "ai" grows it out of the picture with LaMa, "hq" then redraws it with Stable Diffusion
 * (graphics card), "blur" puts a soft copy behind it.
 */
/** Stop the running expand at its next step (it fails with "stopped"). */
export async function cancelExpand(): Promise<void> {
  await invoke("cancel_expand");
}

export async function editExpand(
  imageB64: string,
  width: number,
  height: number,
  x: number,
  y: number,
  mode: "ai" | "hq" | "blur",
  /** HQ: a new seed draws a different result for the same picture. */
  seed: number,
  /** Shrink the picture to this size first (the output size), null = as it is. */
  fit: { w: number; h: number } | null,
  /** HQ only: someone reaches to the edge (body details mode, the picture stays untouched). */
  people = false,
  /** Several tries in one go: which one this is (the taskbar's bar runs over all of them). */
  tries: { run: number; runs: number } | null = null,
): Promise<string> {
  return invoke<string>("edit_expand", {
    imageB64,
    width,
    height,
    x,
    y,
    mode,
    seed,
    fitW: fit?.w ?? null,
    fitH: fit?.h ?? null,
    people,
    run: tries?.run ?? null,
    runs: tries?.runs ?? null,
  });
}

/** Resize to exactly width×height with a high-quality classic filter (Lanczos). */
export async function editResize(
  imageB64: string,
  width: number,
  height: number,
): Promise<string> {
  return invoke<string>("edit_resize", { imageB64, width, height });
}

/** AI upscale to width x height (Real-ESRGAN x4, tiled). Needs the "esrgan" model. */
export async function editUpscale(
  imageB64: string,
  width: number,
  height: number,
): Promise<string> {
  return invoke<string>("edit_upscale", { imageB64, width, height });
}

/**
 * Cut out the subject (background transparent). feather softens the edge in px.
 * Needs the "isnet" model. Returns a PNG data URL.
 */
export async function editCutout(imageB64: string, feather = 0): Promise<string> {
  return invoke<string>("edit_cutout", { imageB64, feather });
}

/**
 * What the viewer's holo needs to know about a picture, as a PNG data URL (always square):
 * "subject" (white = subject, "isnet" model) or "depth" (white = near, "depth" model). ratio = width * 1000 / height. Without imageB64 only a mask
 * that is there already, else null; with it (a small copy of the picture) it's made,
 * that needs the model. Fails with "skipped" when another one was asked for.
 */
export async function holoMask(
  kind: "subject" | "depth",
  path: string,
  ratio: number,
  imageB64?: string,
): Promise<string | null> {
  return invoke<string | null>("holo_mask", { kind, path, ratio, imageB64: imageB64 ?? null });
}

/**
 * The holo of a picture at rest, kept by the backend (data URL). `look` = which foil and
 * how strong. With `imageB64` (a JPEG data URL) it's stored, without it only looked up.
 */
export async function holoStill(path: string, look: number, imageB64?: string): Promise<string | null> {
  return invoke<string | null>("holo_still", { path, look, imageB64: imageB64 ?? null });
}

/* ---- holo cards (cards.rs) ---- */

/** Packs, wishes, polishes or cards changed. */
export const CARDS_EVENT = "cards-changed";

export interface HoloCard {
  id: string;
  path: string;
  /** The foil it shows, and all it has. */
  foil: HoloFoil;
  foils: HoloFoil[];
  wish: boolean;
  /** In a pack: it was there already, now it came with another foil. */
  again: boolean;
  creator: string | null;
  title: string | null;
}

export interface HoloPack {
  id: number;
  cards: HoloCard[];
  /** Polishes found in it. */
  polish: number;
}

/** A picture that was wished for. */
export interface WishCard {
  slot: number;
  path: string;
  /** Its edited versions and the covers cropped from it. */
  also: string[];
  /** The foils its card has already (0 = not pulled yet). */
  foils: number;
  creator: string | null;
  title: string | null;
}

/** How far a creator's album page is. Covers = what rewards and creators show. */
export interface AlbumInfo {
  creator: number;
  covers: number;
  coversPulled: number;
  total: number;
  pulled: number;
}

/** A place on an album page, with its card or still empty. */
export interface AlbumPlace {
  path: string;
  reward: number;
  title: string;
  period: string | null;
  cover: boolean;
  card: HoloCard | null;
  /** The wish place it's on. */
  wish: number | null;
}

export interface CardsStatus {
  packs: number;
  daily: number;
  dailyMax: number;
  /** Packs a day brings, the pictures that count for it, and how many it takes for one more (null: it's the most). */
  dailyBonus: number;
  pictures: number;
  nextBonus: number | null;
  polish: number;
  opened: number;
  wishes: WishCard[];
  /** Places of wishes that can't be shown or reached right now. */
  restingSlots: number[];
  wishesNeeded: number;
  /** Cards since the last wish (a pack counts once it's turned over), and the one that is one for sure. */
  misses: number;
  wishAt: number;
  /** From these counts on the chance for a wish goes up, and steeply. */
  wishRises: number;
  wishHot: number;
  /** The creator types with pictures ("none" = without one), and the ones that are drawn (empty = all). */
  types: { kind: string; pictures: number }[];
  onlyTypes: string[];
  total: number;
  pulled: number;
  /** The opened packs that weren't turned over completely (at most two). */
  pending: HoloPack[];
  /** Closed packs the phone took along (not in `packs`). */
  onPhone: number;
  press: PressStatus;
}

/** The packs given with the release, told only once (0 = none, or it was told). */
export async function cardsGift(): Promise<number> {
  return invoke<number>("cards_gift");
}
export async function cardsStatus(sfw: boolean): Promise<CardsStatus> {
  const s = await invoke<CardsStatus>("cards_status", { sfw });
  return { ...s, press: { ...s.press, seenAt: performance.now() } };
}

/** The pack press (press.rs). A finished pack in it doesn't count as one of `packs`. */
export interface PressStatus {
  /** It was started, that's needed only once. */
  active: boolean;
  ready: boolean;
  /** How far the pack is, of `need` (ms). Can be below 0. */
  done: number;
  need: number;
  /** When that was so (performance.now()). */
  seenAt: number;
}

export async function pressStart(): Promise<void> {
  await invoke("press_start");
}

/** Take the finished pack out, the press starts over. False: there is none. */
export async function pressCollect(): Promise<boolean> {
  return invoke<boolean>("press_collect");
}

/**
 * Draws and stores one or two packs (fewer if there aren't enough), the foil of `theme` comes a bit more often. Rejects with
 * "no-packs" or "no-cards".
 */
export async function cardsOpenPacks(count: number, sfw: boolean, theme: string): Promise<HoloPack[]> {
  return invoke<HoloPack[]>("cards_open_packs", { count, sfw, theme });
}

/** Take the closed packs back from the phone, they're opened here then. */
export async function cardsPhoneBack(): Promise<void> {
  await invoke("cards_phone_back");
}

/** Take a picture of a part of the window (CSS pixels) onto the clipboard. */
export async function windowSnapshot(area: { x: number; y: number; width: number; height: number }): Promise<void> {
  await invoke("window_snapshot", area);
}

/** Save the last one as a PNG file. */
export async function windowSnapshotSave(dest: string): Promise<void> {
  await invoke("window_snapshot_save", { dest });
}

export async function cardsAlbum(sfw: boolean): Promise<AlbumInfo[]> {
  return invoke<AlbumInfo[]>("cards_album", { sfw });
}

export async function cardsAlbumPage(creator: number, sfw: boolean): Promise<AlbumPlace[]> {
  return invoke<AlbumPlace[]>("cards_album_page", { creator, sfw });
}

/**
 * Wish for a picture (on `slot`, else the first free place), returns the place. Rejects
 * with "wishes-full", "wish-pulled" (it has every foil), "wish-wide", "wish-type", "wish-foreign" or "wish-unreadable".
 */
export async function cardsWish(path: string, slot: number | null, sfw: boolean): Promise<number> {
  return invoke<number>("cards_wish", { path, slot, sfw });
}

/** Draw only from creators of these types (empty = all). */
export async function cardsSetTypes(types: string[]): Promise<void> {
  await invoke("cards_set_types", { types });
}

/** The settings key behind "only portrait pictures" — read it with `getSetting`. */
export const CARDS_UPRIGHT_KEY = "cards_upright";

/** Draw only portrait and square pictures (not setSetting: the backend looks at the shapes). */
export async function cardsSetUpright(on: boolean): Promise<void> {
  await invoke("cards_set_upright", { on });
}

/** All pulled cards, the newest first. */
export async function cardsMine(sfw: boolean): Promise<HoloCard[]> {
  return invoke<HoloCard[]>("cards_mine", { sfw });
}

/** A card as it came out of a pack, with the foil it came in. `pull` names the pull (a card can come again). */
export interface HoloPull extends HoloCard {
  pull: string;
  /** unix seconds */
  at: number;
}

/** The last cards that were pulled, the newest first. */
export async function cardsRecent(sfw: boolean, most: number): Promise<HoloPull[]> {
  return invoke<HoloPull[]>("cards_recent", { sfw, most });
}

/** Use a polish on a card, returns the foil it got (it shows it from now on). */
export async function cardsPolish(card: string): Promise<HoloFoil> {
  return invoke<HoloFoil>("cards_polish", { card });
}

/** Show another of the foils a card has. */
export async function cardsShowFoil(card: string, foil: HoloFoil): Promise<void> {
  await invoke("cards_show_foil", { card, foil });
}

/** The ids of the favourite cards, the last added one first. */
export async function cardsFavs(): Promise<string[]> {
  return invoke<string[]>("cards_favs");
}
export async function cardsSetFav(card: string, on: boolean): Promise<void> {
  await invoke("cards_set_fav", { card, on });
}

/** An import is done and its files are where they stay: its rewards may hold packs now (CARDS_FOUND_EVENT). */
export async function cardsImportDone(): Promise<void> {
  await invoke("cards_import_done");
}

/** Packs were found in an import, the payload is how many. */
export const CARDS_FOUND_EVENT = "cards-found";

/** Why each of these pictures can't be a wish card ("wish-pulled", …), null = it can. */
export async function cardsWishCheck(paths: string[], sfw: boolean): Promise<(string | null)[]> {
  return invoke<(string | null)[]>("cards_wish_check", { paths, sfw });
}

export async function cardsUnwish(slot: number): Promise<void> {
  await invoke("cards_unwish", { slot });
}

/** All cards of these packs were turned over: from now on they shine. */
export async function cardsRevealed(packs: number[]): Promise<void> {
  await invoke("cards_revealed", { packs });
}

/** Every file that shines, with its card. */
export async function cardsShining(): Promise<{ path: string; card: string; foil: HoloFoil; foils: HoloFoil[] }[]> {
  return invoke("cards_shining");
}

/** The local AI models the editor can use. */
export type AiModel = "lama" | "esrgan" | "isnet" | "depth" | "sd15";

/** Load an AI model into memory now (instant when it's loaded already). */
export async function aiWarm(model: AiModel): Promise<void> {
  return invoke<void>("ai_warm", { model });
}

export interface AiModelStatus {
  ready: boolean;
  sizeMb: number | null;
  /** The exact URL the download fetches. */
  url: string;
  /** The folder the model is kept in. */
  folder: string;
}

/** Is a local AI model downloaded? */
export async function aiModelStatus(model: AiModel): Promise<AiModelStatus> {
  return invoke<AiModelStatus>("ai_model_status", { model });
}

/**
 * Download an AI model once. Progress comes through the ai-model-progress event
 * ({ model, done, total } in bytes).
 */
export async function aiModelDownload(model: AiModel): Promise<void> {
  await invoke("ai_model_download", { model });
}

/**
 * Shrink a rough brushed area to just the object inside. strength (0..1) = more
 * sensitive (for faint watermarks). Returns the selection as a rose PNG data URL.
 */
export async function editDetect(
  imageB64: string,
  maskB64: string,
  strength = 0.5,
): Promise<string> {
  return invoke<string>("edit_detect", { imageB64, maskB64, strength });
}

/**
 * Save an edited image: "copy" = <name>_edited.png next to it, "overwrite" = replace it.
 */
export async function editSave(
  imageB64: string,
  srcPath: string,
  mode: "copy" | "overwrite",
): Promise<string> {
  return invoke<string>("edit_save", { imageB64, srcPath, mode });
}

/**
 * Save a cropped cover as _cover_<ts>.png and return its path
 * (then call setRewardCover / setPeriodPreview / setArtistPreview).
 */
export interface CoverMigration {
  moved: number;
  binned: number;
  deferred: number;
  errors: string[];
}

/** One-time: move old cover crops out of the reward folders into the covers folder. */
export async function migrateCoverCrops(): Promise<CoverMigration> {
  return invoke<CoverMigration>("migrate_cover_crops");
}

/** Save a cropped cover. `from` = the picture it was cut from (kept, see crops.rs). */
export async function saveCoverCrop(imageB64: string, from: string): Promise<string> {
  return invoke<string>("save_cover_crop", { imageB64, from });
}

/** Attach a saved copy to the same reward as the original. False if not indexed. */
export async function indexAddedImage(referencePath: string, newPath: string): Promise<boolean> {
  return invoke<boolean>("index_added_image", { referencePath, newPath });
}

/* ---- Alts: other versions of a reward, zips in its _Alts folder -------- */

export interface RewardAlt {
  name: string;
  path: string;
  size: number;
}

export interface AltsAdded {
  added: number;
  /** what couldn't be added, and why */
  failed: string[];
  /** added, but worth knowing (an original that couldn't be removed) */
  notes: string[];
}

/** The reward's alts (empty when its folder isn't on this PC). */
export async function listRewardAlts(rewardId: string): Promise<RewardAlt[]> {
  return invoke<RewardAlt[]>("list_reward_alts", { rewardId: Number(rewardId) });
}

/**
 * MOVE zips and folders in as alts: a folder is packed into a zip, then goes to the
 * Recycle Bin. Emits "alt-progress" {name, done, total} while packing.
 */
export async function addRewardAlts(rewardId: string, paths: string[]): Promise<AltsAdded> {
  return invoke<AltsAdded>("add_reward_alts", { rewardId: Number(rewardId), paths });
}

/** An alt to the Recycle Bin. */
export async function removeRewardAlt(path: string): Promise<void> {
  await invoke("remove_reward_alt", { path });
}

/* ---- Image versions (non-destructive edit history) -------------------- */

export interface ImageVersion {
  id: number;
  origPath: string;
  filePath: string;
  label: string | null;
  createdAt: string | null;
}

/**
 * Save the edit as a new VERSION of the original (never overwrites it).
 * The version becomes the active view.
 */
export async function saveImageVersion(
  origPath: string,
  imageB64: string,
  label?: string,
): Promise<ImageVersion> {
  return invoke<ImageVersion>("save_image_version", { origPath, imageB64, label: label ?? null });
}

/**
 * Add a picture from disk (edited elsewhere) as a version of the original. The file is
 * copied, the new version becomes the active view.
 */
export async function addImageVersionFromFile(origPath: string, srcPath: string): Promise<ImageVersion> {
  return invoke<ImageVersion>("add_image_version_from_file", { origPath, srcPath });
}

/** "Add bulk versions": what a folder holds for a reward's pictures, by file name. */
export interface BulkVersionPlan {
  matches: { origPath: string; origName: string; files: string[] }[];
  missing: string[];
  unused: string[];
  unclear: string[];
}

export async function bulkVersionsPlan(rewardId: number, folder: string): Promise<BulkVersionPlan> {
  return invoke<BulkVersionPlan>("bulk_versions_plan", { rewardId, folder });
}

/** Add the found versions (each file a version of its picture, the last one is shown). */
export async function bulkVersionsAdd(
  pairs: { origPath: string; srcPath: string }[],
): Promise<{ added: number; pictures: number; errors: string[] }> {
  return invoke("bulk_versions_add", { pairs });
}

/** List an image's versions plus which one is active (null = original). */
export async function listImageVersions(
  origPath: string,
): Promise<{ versions: ImageVersion[]; activeId: number | null }> {
  return invoke("list_image_versions", { origPath });
}

/**
 * Versions of many images at once, by original path (images without versions are left out).
 */
export async function imageVersionsFor(
  origPaths: string[],
): Promise<Record<string, { versions: ImageVersion[]; activeId: number | null }>> {
  return invoke("image_versions_for", { origPaths });
}

/** Setting for which file MEGA uploads: "original" (default) or "newest". */
export const MEGA_VERSION_KEY = "mega_upload_version";

/** Switch the displayed version; `null` reverts to the original. */
export async function setActiveVersion(origPath: string, versionId: number | null): Promise<void> {
  await invoke("set_active_version", { origPath, versionId });
}

/** Delete a single version (and trash its app-data file). */
export async function deleteImageVersion(versionId: number): Promise<void> {
  await invoke("delete_image_version", { versionId });
}

/** How many versions the pictures of a reward have, and how many of them
 *  "Remove watermark" made. */
export async function rewardVersionCount(rewardId: number): Promise<{ all: number; watermark: number }> {
  return invoke<{ all: number; watermark: number }>("reward_version_count", { rewardId });
}

/** Delete the versions of a reward's pictures: all, or only the "Watermark removed" ones
 *  (files to the recycle bin, the originals stay). Returns how many went. */
export async function deleteRewardVersions(rewardId: number, onlyWatermark: boolean): Promise<number> {
  return invoke<number>("delete_reward_versions", { rewardId, onlyWatermark });
}

/** Open a file with its default app (for files MiColl can't show: PSD, PDF...). */
export async function openWithDefault(path: string): Promise<void> {
  return invoke<void>("open_with_default", { path });
}

export async function showInExplorer(path: string): Promise<void> {
  await invoke("show_in_explorer", { path });
}

/** Extract a dropped .zip/.rar/.7z to a temp folder; returns a folder to import from. */
export async function extractArchive(path: string, permanent = false): Promise<string> {
  return invoke<string>("extract_archive", { path, permanent });
}

/** Delete an archive's temporary unpack folder (from extractArchive without permanent). */
export async function discardExtracted(path: string): Promise<void> {
  await invoke("discard_extracted", { path });
}

/**
 * After an import into the managed collection: clear what's left of the dropped folder
 * (folders that are empty now or hold only Windows' own files). Real files stay.
 */
export async function clearImportSource(path: string): Promise<boolean> {
  return invoke<boolean>("clear_import_source", { path });
}

/** Send a file/folder to the OS recycle bin. */
export async function trashPath(path: string, reason?: "import"): Promise<void> {
  // "import" = the dropped archive after its import, the history logs it
  await invoke("trash_path", { path, reason: reason ?? null });
}

/** One file/folder an action touched (history.rs Item). */
export interface HistoryItem {
  name: string;
  /** The name before a rename. */
  was?: string;
  from?: string;
  to?: string;
  /** The reward / image / creator id (renames, moves, imports), a version's id. */
  id?: number;
  /** From the phone: the reward the file landed in. */
  back?: number;
  /**
   * A mark (tier, extra, partial, status, notes, cover): which one, and its value before
   * and after ("" = none, flags "0" / "1", a reward cover "<picked 0/1>|<path>").
   */
  field?: string;
  before?: string;
  after?: string;
}

/** One row of the activity history (history.rs Row). */
export interface HistoryRow {
  id: number;
  /** UTC "YYYY-MM-DD HH:MM:SS" */
  at: string;
  action: "delete" | "move" | "rename" | "merge" | "trash" | "import" | "phone" | "mark" | "relink";
  kind: string;
  artist: string | null;
  place: string | null;
  /** deletes: "trash" = to the Recycle Bin, "kept" = only removed from MiColl */
  files: "trash" | "kept" | null;
  /** how many items it touched (items may hold fewer) */
  count: number;
  items: HistoryItem[];
  /** already taken back */
  undone: boolean;
  /** a rename or move that can be taken back */
  undoable: boolean;
}

/** What an undo took back. */
export interface UndoDone {
  action: string;
  kind: string;
  /** the names it has again */
  names: string[];
}

/**
 * Take back a history row: the newest one (Ctrl+Z) or a given one. Fails with a code:
 * undo:nothing, undo:already, undo:not-yet:<action>, undo:changed:<name>,
 * undo:taken:<path>.
 */
export async function undoHistory(id?: number): Promise<UndoDone> {
  return invoke<UndoDone>("undo_history", { id: id ?? null });
}

/** Where a reward lives now (for the history's links), null if it's gone or the id now
 *  belongs to a reward with another name (ids get reused). */
export async function locateReward(
  id: number,
  name?: string,
): Promise<{ artistId: number; periodId: number } | null> {
  return invoke<{ artistId: number; periodId: number } | null>("locate_reward", { id, name: name ?? null });
}

/** The activity history, newest first. before = the last id of the previous page. */
export async function listHistory(before?: number, limit = 100): Promise<HistoryRow[]> {
  return invoke<HistoryRow[]>("list_history", { before: before ?? null, limit });
}

/** Empty the history log (nothing else changes). */
export async function clearHistory(): Promise<void> {
  await invoke("clear_history");
}

/** Write a consistent snapshot of the library database to `dest`. */
export async function backupDatabase(dest: string): Promise<void> {
  await invoke("backup_database", { dest });
}

/** Replace the live library database with `src` and reopen it (locks the session). */
export async function restoreDatabase(src: string): Promise<void> {
  await invoke("restore_database", { src });
}

/** A LAN share link for a file: a scannable QR (SVG) + the URL it encodes. */
export interface ShareInfo {
  url: string;
  qrSvg: string;
  expiresSecs: number;
}
/** Publish a file on the local network and get a QR + URL to open on the phone. */
export async function shareToPhone(path: string): Promise<ShareInfo> {
  return invoke<ShareInfo>("share_to_phone", { path });
}
/** Zip a reward's files and publish that on the LAN (QR + URL). */
export async function shareFolderToPhone(srcs: string[], name: string): Promise<ShareInfo> {
  return invoke<ShareInfo>("share_folder_to_phone", { srcs, name });
}
/** Invalidate all active share links (call when the share dialog closes). */
export async function stopSharing(): Promise<void> {
  await invoke("stop_sharing");
}

/** The phone bridge (the MiColl phone app's connection), see bridge.rs. */
export interface PhoneBridgeInfo {
  running: boolean;
  /** for typing on the phone: ip:port/k/key */
  address: string;
  /** the other addresses of this PC */
  others: string[];
  qrSvg: string;
  /** the served folder */
  folder: string;
  /** public networks the PC is on: the bridge only answers there when allowed */
  publicNetworks: { id: string; name: string; allowed: boolean }[];
}
/** Turn the phone bridge on (or get its QR again). */
export async function phoneBridgeStart(): Promise<PhoneBridgeInfo> {
  return invoke<PhoneBridgeInfo>("phone_bridge_start");
}
export async function phoneBridgeStop(): Promise<void> {
  await invoke("phone_bridge_stop");
}
/** New pairing key, every phone has to scan the new QR code. */
export async function phoneBridgeNewKey(): Promise<PhoneBridgeInfo> {
  return invoke<PhoneBridgeInfo>("phone_bridge_new_key");
}
/** Let the bridge answer on a public network after all (or take that back). */
export async function phoneBridgeTrustNetwork(id: string, allow: boolean): Promise<PhoneBridgeInfo> {
  return invoke<PhoneBridgeInfo>("phone_bridge_trust_network", { id, allow });
}
/**
 * Put files on the clipboard like Explorer does (Ctrl+V into Discord, Telegram...).
 * Returns the count.
 */
export async function copyFilesToClipboard(srcs: string[]): Promise<number> {
  return invoke<number>("copy_files_to_clipboard", { srcs });
}
/**
 * Drag files out of MiColl (Explorer, the desktop, a chat): a native Windows drag that
 * only offers COPY, so the originals never move. Call while the mouse button is held.
 */
export async function dragOut(srcs: string[]): Promise<void> {
  draggingOut = true;
  try {
    await invoke("drag_out", { srcs });
  } finally {
    draggingOut = false;
  }
}

let draggingOut = false;
/** Our own drag-out is running (the drop zone ignores it, or it would import a copy). */
export const isDraggingOut = (): boolean => draggingOut;

/** Put a single still on the clipboard as a picture (for pasting into a chat/editor). */
export async function copyImageToClipboard(src: string): Promise<void> {
  await invoke("copy_image_to_clipboard", { src });
}
/** Open the Windows share sheet (Nearby sharing, Mail, Phone Link, …) for these files. */
export async function windowsShare(srcs: string[], name: string): Promise<void> {
  await invoke("windows_share", { srcs, name });
}
/**
 * Name our audio sessions "MiColl" in the volume mixer (otherwise "WebView2").
 * Call it when playback starts.
 */
export async function claimAudioName(): Promise<number> {
  return invoke<number>("claim_audio_name");
}
/** Save a decrypted copy of a media file to `dest` (the "Save a copy…" action). */
export async function exportFile(src: string, dest: string): Promise<void> {
  await invoke("export_file", { src, dest });
}
/** Save decrypted copies of a reward's files into `destDir/<name>/`. Returns count. */
export async function exportFiles(srcs: string[], destDir: string, name: string): Promise<number> {
  return invoke<number>("export_files", { srcs, destDir, name });
}

/** Whether MEGAcmd is installed + logged in (drives the MEGA upload UI). */
export interface MegaStatus {
  installed: boolean;
  loggedIn: boolean;
  account: string | null;
  /** Raw mega-whoami details, for the diagnostics box. */
  raw?: string | null;
}
export async function megaStatus(): Promise<MegaStatus> {
  return invoke<MegaStatus>("mega_status");
}
/** Upload a decrypted copy of `src` to the user's MEGA account under `folder`. */
export async function megaUpload(src: string, folder: string): Promise<void> {
  await invoke("mega_upload", { src, folder });
}
/** Upload a reward's decrypted files to MEGA under `folder/<name>/`. */
export async function megaUploadFiles(srcs: string[], folder: string, name: string): Promise<void> {
  await invoke("mega_upload_files", { srcs, folder, name });
}
/** Open the interactive MEGAcmd app (so the user can run `login`). */
export async function openMegacmd(): Promise<void> {
  await invoke("open_megacmd");
}

/**
 * How to shrink before upload: one of pct / width / height. Keeps the ratio, never bigger.
 */
export interface ResizeSpec {
  pct?: number;
  width?: number;
  height?: number;
}
export interface MegaUploadSummary {
  uploaded: number;
  resized: number;
}
/** Pixel dimensions per path ((0,0) for videos/unreadable) — decrypt-aware. */
export async function mediaDimensions(paths: string[]): Promise<[number, number][]> {
  return invoke<[number, number][]>("media_dimensions", { paths });
}
/**
 * Upload to MEGA with optional downscale and mega-progress events
 * ({ phase: "resize" | "upload", done, total }). name = subfolder.
 */
export async function megaUploadMedia(
  srcs: string[],
  folder: string,
  name?: string,
  resize?: ResizeSpec,
  /**
   * Optional new file names (with extension), same order as srcs.
   * Only the uploaded copies are renamed.
   */
  names?: (string | null)[],
): Promise<MegaUploadSummary> {
  return invoke<MegaUploadSummary>("mega_upload_media", {
    srcs,
    folder,
    name: name ?? null,
    resize: resize ?? null,
    names: names ?? null,
  });
}

/**
 * The folder behind a card, for "Copy path": a creator's, a month's, or (no id) the
 * collection's.
 */
export async function folderPathOf(kind: "artist" | "period" | "year" | "collection", id?: string): Promise<string> {
  return invoke<string>("folder_path_of", { kind, id: id ? Number(id) : null });
}

/** Open an artist's own folder (its contents) in the file manager. */
export async function revealArtist(artistId: string): Promise<void> {
  await invoke("reveal_artist", { artistId: Number(artistId) });
}

/** Delete one platform of an artist (optionally trashing its folder). */
export async function deletePlatform(
  artistId: string,
  platform: string,
  alsoFiles: boolean,
): Promise<void> {
  await invoke("delete_platform", { artistId: Number(artistId), platform, alsoFiles });
}

export async function deleteRewards(rewardIds: string[], alsoFiles: boolean): Promise<void> {
  await invoke("delete_rewards", { rewardIds: rewardIds.map(Number), alsoFiles });
}

/**
 * Add a wish (a "missing" reward). Creates the creator and period if needed.
 * Nothing on disk, when the files arrive the indexer turns it into an owned reward.
 */
export async function addWish(
  creator: string,
  title: string,
  platform: string | null,
  year: number | null,
  month: number | null,
): Promise<number> {
  return invoke<number>("add_wish", { creator, title, platform, year, month });
}

/** Put a reward on the wishlist, or take it off, without deleting the row. */
/**
 * Mark rewards as extras or not. Returns how many changed.
 * Extras stay in the month but aren't used for the month mosaic.
 */
export async function setRewardsExtra(rewardIds: string[], extra: boolean): Promise<number> {
  return invoke<number>("set_rewards_extra", { rewardIds: rewardIds.map(Number), extra });
}

/** Mark rewards as partial (only part of the release is there) or complete. */
export async function setRewardsPartial(rewardIds: string[], partial: boolean): Promise<number> {
  return invoke<number>("set_rewards_partial", { rewardIds: rewardIds.map(Number), partial });
}

/** Mark rewards free / paid / leaked, null removes the mark. Returns how many changed. */
export async function setRewardsAccess(rewardIds: string[], access: string | null): Promise<number> {
  return invoke<number>("set_rewards_access", { rewardIds: rewardIds.map(Number), access });
}

/** A month's free / paid / leaked mark (null removes it): its rewards without their own get it. */
export async function setPeriodAccess(periodId: string, access: string | null): Promise<void> {
  await invoke("set_period_access", { periodId: Number(periodId), access });
}

/** Set a reward's notes, null or blank clears them. */
/** The longest card note (db::CARD_NOTE_MAX). */
export const CARD_NOTE_MAX = 20;

/** A short note on rewards' cards, null or "" removes it. Returns how many changed. */
export async function setRewardsCardNote(rewardIds: string[], note: string | null): Promise<number> {
  return invoke<number>("set_rewards_card_note", { rewardIds: rewardIds.map(Number), note });
}

/** The longest tag and the most per reward (db::TAG_MAX, db::TAGS_PER_REWARD). */
export const TAG_MAX = 40;
export const TAGS_PER_REWARD = 50;

/** Give rewards exactly these tags ([] clears them). Returns how many changed. */
export async function setRewardsTags(rewardIds: string[], tags: string[]): Promise<number> {
  return invoke<number>("set_rewards_tags", { rewardIds: rewardIds.map(Number), tags });
}

/** Add and remove tags on several rewards, each keeps its other tags. How many changed. */
export async function changeRewardsTags(rewardIds: string[], add: string[], remove: string[]): Promise<number> {
  return invoke<number>("change_rewards_tags", { rewardIds: rewardIds.map(Number), add, remove });
}

/** Every reward tag in the library with how many rewards carry it, the most used first. */
export async function getRewardTags(): Promise<{ tag: string; count: number }[]> {
  return invoke<{ tag: string; count: number }[]>("reward_tags");
}

/**
 * Rename a tag on every reward that has it, null deletes it everywhere. A name that's
 * already a tag merges the two. Returns how many rewards changed.
 */
export async function replaceRewardTag(tag: string, to: string | null): Promise<number> {
  return invoke<number>("replace_reward_tag", { tag, to });
}

export async function setPeriodNotes(periodId: string, notes: string | null): Promise<void> {
  await invoke("set_period_notes", { periodId: Number(periodId), notes });
}

export async function setRewardNotes(rewardId: string, notes: string | null): Promise<void> {
  await invoke("set_reward_notes", { rewardId: Number(rewardId), notes });
}

/** Set the tier of rewards, null or "" removes it. Returns how many changed. */
export async function setRewardsTier(rewardIds: string[], tier: string | null): Promise<number> {
  return invoke<number>("set_rewards_tier", { rewardIds: rewardIds.map(Number), tier });
}

export async function setWished(rewardId: string, wished: 0 | 1 | 2): Promise<void> {
  await invoke("set_wished", { rewardId: Number(rewardId), wished });
}

/**
 * Copy an image into MiColl's data folder as a wish cover (not into the collection,
 * there it would count as owned).
 */
export async function importWishCover(src: string): Promise<string> {
  return invoke<string>("import_wish_cover", { src });
}

/** Delete a whole artist (works for empty/manually-created ones). */
export async function deleteArtist(artistId: string, alsoFiles: boolean): Promise<void> {
  await invoke("delete_artist", { artistId: Number(artistId), alsoFiles });
}

/**
 * Rename a creator (also renames the folder and updates the paths).
 * Fails if another creator has that name.
 */
export async function renameArtist(artistId: string, newName: string): Promise<void> {
  await invoke("rename_artist", { artistId: Number(artistId), newName });
}

/** Add a platform (folder + tab) to an existing artist. */
export async function addArtistPlatform(artistId: string, platform: string): Promise<void> {
  await invoke("add_artist_platform", { artistId: Number(artistId), platform });
}

/**
 * What a delete of images left: files that couldn't go to the Recycle Bin keep their
 * image in MiColl (kept), with the programs that hold them open.
 */
export interface ImagesDeleted {
  kept: string[];
  openIn: { app: string; files: number }[];
  failed: string[];
}

type RawImagesDeleted = { kept: number[]; openIn: { app: string; files: number }[]; failed: string[] };
const toDeleted = (r: RawImagesDeleted | undefined): ImagesDeleted =>
  r ? { ...r, kept: r.kept.map(String) } : { kept: [], openIn: [], failed: [] };

export async function deleteImage(imageId: string, alsoFiles: boolean): Promise<ImagesDeleted> {
  return toDeleted(await invoke<RawImagesDeleted>("delete_image", { imageId: Number(imageId), alsoFiles }));
}

/** Delete several images/videos at once (a viewer multi-selection). */
export async function deleteImages(imageIds: string[], alsoFiles: boolean): Promise<ImagesDeleted> {
  return toDeleted(
    await invoke<RawImagesDeleted>("delete_images", { imageIds: imageIds.map(Number), alsoFiles }),
  );
}

/** How many files a fill copied in, skipped (name clash → "skip") and failed. */
export interface FillReport {
  added: number;
  skipped: number;
  failed: number;
  /**
   * Only for moveSources: sources that stayed (the recycle bin refused, or something in
   * them wasn't copied). The copy worked.
   */
  keptSources: string[];
  /**
   * Every file arrived and was checked (nothing skipped, failed or unreadable). Only then
   * may a source be removed, also an archive that was unpacked for this.
   */
  allArrived: boolean;
  /** Cancelled by the user: the copies were taken back, nothing changed. */
  cancelled: boolean;
}

/** Stop a running fillReward (by its job): what it copied so far is taken back. */
export async function cancelFill(job: number): Promise<void> {
  await invoke("cancel_fill", { job });
}

/**
 * After a managed import: the loose dropped files go to the Recycle Bin, each only when an
 * identical copy is in the library now. Returns the loose files that stayed.
 */
export async function trashImportedOriginals(paths: string[]): Promise<string[]> {
  return invoke<string[]>("trash_imported_originals", { paths });
}

/** What the user chose for an incoming file that clashes with an existing one. */
export type ConflictChoice = "replace" | "rename" | "skip";

/** An incoming file that would overwrite an existing one. rel = key for the answer. */
export interface FillConflict {
  rel: string;
  name: string;
}

export interface FillPlan {
  conflicts: FillConflict[];
}

/**
 * Setting: a folder dropped on a reward lands as a subfolder with its name ("true", the
 * default) or only brings its contents ("false").
 */
export const KEEP_FOLDERS_KEY = "fill_keep_folders";

/** Dry run: list the files that clash with existing ones, so the UI can ask. */
export async function fillRewardPlan(
  rewardId: string,
  paths: string[],
  keepFolders?: string[],
  into?: string,
): Promise<FillPlan> {
  return invoke<FillPlan>("fill_reward_plan", { rewardId: Number(rewardId), paths, keepFolders, into });
}

/**
 * Fill a missing reward: copy the files into its month folder and index them (-> owned).
 * resolutions = the choice per clashing file. Returns add/skip/fail counts.
 */
export async function fillReward(
  rewardId: string,
  paths: string[],
  resolutions?: Record<string, ConflictChoice>,
  /**
   * Move the sources to the recycle bin after copying (used by the import's merge answer).
   */
  moveSources?: boolean,
  /** Tags the "fill-progress" events (see FillProgress). */
  job?: number,
  /** Dropped folders that land as a subfolder of the reward, keeping their name. */
  keepFolders?: string[],
  /** A folder of the reward the files go into (full path), else the reward itself. */
  into?: string,
): Promise<FillReport> {
  return invoke<FillReport>("fill_reward", {
    rewardId: Number(rewardId),
    paths,
    resolutions,
    moveSources,
    job,
    keepFolders,
    into,
  });
}

/**
 * "fill-progress" event of fill_reward: copy = bytes, encrypt = files, index = no count
 * (the last step).
 */
export interface FillProgress {
  job: number | null;
  phase: "copy" | "encrypt" | "index";
  done: number;
  total: number;
}

/** Create a new (empty) reward folder under a period — the "New folder" action. */
export async function createReward(periodId: string, name: string): Promise<number> {
  return invoke<number>("create_reward", { periodId: Number(periodId), name });
}

/** A card with its own name ("Videos") in a year of a monthly platform. Returns its period. */
export async function addNamedCard(
  artistId: string,
  platform: string | null,
  /** null = in Misc */
  year: number | null,
  name: string,
): Promise<number> {
  return invoke<number>("add_named_card", { artistId: Number(artistId), platform, year, name });
}

/** ensurePeriod with the custom style's names. No year = the "Misc" bucket. */
export async function ensureCustomPeriod(
  artistId: string,
  platform: string | null,
  yearName: string | null,
  monthName: string | null,
): Promise<number> {
  return invoke<number>("ensure_custom_period", {
    artistId: Number(artistId),
    platform,
    yearName,
    monthName,
  });
}

/** Rename a custom year, or with month one of its cards. The folder follows. */
export async function renameCustomPeriod(
  artistId: string,
  platform: string | null,
  year: number,
  month: number | null,
  name: string,
): Promise<void> {
  await invoke("rename_custom_period", { artistId: Number(artistId), platform, year, month, name });
}

/** Add a "missing" placeholder card (no folder yet). Only without a template. */
export async function createMissingReward(periodId: string, name: string): Promise<number> {
  return invoke<number>("create_missing_reward", { periodId: Number(periodId), name });
}

/** Find or create the period for platform/year/month, returns its id. */
export async function ensurePeriod(
  artistId: string,
  platform: string | null,
  year: number | null,
  month: number | null,
  number: number | null = null,
): Promise<number> {
  return invoke<number>("ensure_period", {
    artistId: Number(artistId),
    platform: platform ?? null,
    year: year ?? null,
    month: month ?? null,
    number: number ?? null,
  });
}

/** Move whole reward folders into a different period (month/platform). */
export async function moveRewards(rewardIds: string[], destPeriodId: string, job?: string): Promise<number> {
  return invoke<number>("move_rewards", {
    rewardIds: rewardIds.map(Number),
    destPeriodId: Number(destPeriodId),
    // tags the "move-progress" events for the progress toast
    job: job ?? null,
  });
}

/** How far a move is: the folders ("files"), then the library's rows ("library"). */
export interface MoveProgress {
  job: string;
  phase: "files" | "library";
  done: number;
  total: number;
  item: string;
}

/**
 * Merge reward folders into another reward. keepFolder = as subfolder, else only the files.
 */
export async function mergeRewards(
  rewardIds: string[],
  destRewardId: string,
  keepFolder = false,
): Promise<number> {
  return invoke<number>("merge_rewards", {
    rewardIds: rewardIds.map(Number),
    destRewardId: Number(destRewardId),
    keepFolder,
  });
}

/** Move individual media files into a different reward's folder. */
export async function moveImages(imageIds: string[], destRewardId: string): Promise<number> {
  return invoke<number>("move_images", {
    imageIds: imageIds.map(Number),
    destRewardId: Number(destRewardId),
  });
}

/** What an import brings in (the line at the bottom of the import review). */
export interface ImportStats {
  images: number;
  videos: number;
  /** archives and other files that get a tile */
  other: number;
  bytes: number;
}
export async function importStats(folders: string[]): Promise<ImportStats> {
  return invoke<ImportStats>("import_stats", { folders });
}

/**
 * The review's preview of one reward folder: its pictures and videos (without the
 * subfolders in `skip`, which are rewards of their own), at most `limit`, and the total.
 */
export async function previewMedia(
  folder: string,
  skip: string[],
  limit: number,
): Promise<{ files: string[]; total: number }> {
  const [files, total] = await invoke<[string[], number]>("preview_media", { folder, skip, limit });
  return { files, total };
}

/** Per-file size (bytes) + last-modified (ms) — for the viewer's sort by size/date. */
export interface MediaStat {
  path: string;
  size: number;
  modified: number;
}
export async function mediaStats(paths: string[]): Promise<MediaStat[]> {
  if (paths.length === 0) return [];
  return invoke<MediaStat[]>("media_stats", { paths });
}

/** Windows file properties (Title/Subject/Rating/Tags/Comments) — Explorer's "Details". */
export interface FileProps {
  title: string;
  subject: string;
  /** 0 = unrated, else 1–5 stars. */
  rating: number;
  tags: string[];
  comments: string;
}
export async function readFileProps(path: string): Promise<FileProps> {
  return invoke<FileProps>("read_file_props", { path });
}
export async function writeFileProps(path: string, data: FileProps): Promise<void> {
  await invoke("write_file_props", { path, data });
}

/**
 * Which metadata fields to delete. The lower group is "notable" (camera, location, author).
 */
export interface PropFields {
  title: boolean;
  subject: boolean;
  rating: boolean;
  tags: boolean;
  comments: boolean;
  authors: boolean;
  copyright: boolean;
  camera: boolean;
  dateTaken: boolean;
  gps: boolean;
}
/** Per-field aggregate across the selected files (count + a sample value). */
export interface MetaFieldSummary {
  key: string;
  present: number;
  sample: string;
}
/** A file's metadata footprint — `present` is the list of field keys it carries. */
export interface MetaFile {
  path: string;
  name: string;
  unusual: boolean;
  present: string[];
}
export interface MetaSummary {
  total: number;
  encrypted: number;
  fields: MetaFieldSummary[];
  files: MetaFile[];
}
/** Read + aggregate the current metadata across files (for the delete preview). */
export async function summarizeFileProps(paths: string[]): Promise<MetaSummary> {
  if (paths.length === 0) return { total: 0, encrypted: 0, fields: [], files: [] };
  return invoke<MetaSummary>("summarize_file_props", { paths });
}
/**
 * Delete the chosen metadata fields from many files. Returns the count (encrypted files
 * skipped).
 */
export async function clearFileProps(paths: string[], fields: PropFields): Promise<number> {
  if (paths.length === 0) return 0;
  return invoke<number>("clear_file_props", { paths, fields });
}

/* ---- Library health / re-linking ------------------------------------- */

export interface HealthArtist {
  id: string;
  name: string;
  missing: number;
}
/** A missing folder (the broken root) and how many files sit under it. */
export interface BrokenRoot {
  path: string;
  count: number;
}
export interface HealthReport {
  checked: number;
  missing: number;
  /** Files on the (currently unplugged) MiSD disk — safe, not lost. */
  sdOffline: number;
  artists: HealthArtist[];
  brokenRoots: BrokenRoot[];
  /** Collab links whose folder is gone (renamed outside MiColl). Only the link is stale. */
  brokenCollabs: BrokenCollab[];
  /**
   * MiSD backup folders nothing points to anymore. Only listed, never deleted.
   * Empty while the disk is unplugged.
   */
  orphanBackups: string[];
  /**
   * Rewards whose folder isn't their own (a month's, a year's or a creator's folder, or a
   * path with "." / ".."): deleting or moving one would take more with it. Only listed.
   */
  misplaced?: { id: string; title: string; artist: string; folderPath: string }[];
}
export interface BrokenCollab {
  rewardId: number;
  title: string;
  ownerName: string;
  partnerName: string;
  folderPath: string;
}
/** Scan all indexed images for files missing on disk. */
export async function libraryHealth(): Promise<HealthReport> {
  return invoke<HealthReport>("library_health");
}
/** Re-point every stored path under `oldPrefix` to `newPrefix`. Returns images re-linked. */
export async function relinkLibrary(oldPrefix: string, newPrefix: string): Promise<number> {
  return invoke<number>("relink_library", { oldPrefix, newPrefix });
}
/** Delete DB rows for images whose files are truly gone. Returns the count pruned. */
export async function pruneMissing(): Promise<number> {
  return invoke<number>("prune_missing");
}

/**
 * Put loose dropped files into a temp reward folder for the import.
 * Returns the folder, or null if nothing needed that (folder/archive dropped).
 */
/**
 * A big copy sends "fill-progress" (phase "copy") tagged with job, cancelFill(job) stops it
 * (rejects with "cancelled").
 */
export async function stageFilesForImport(paths: string[], job?: number): Promise<string | null> {
  return invoke<string | null>("stage_files_for_import", { paths, job });
}

/**
 * Delete the temp staging folder of an import. Safe with any path, the backend only
 * deletes its own temp folders and only when nothing indexed is inside.
 * Returns true if something was removed.
 */
export async function discardStaging(path: string): Promise<boolean> {
  return invoke<boolean>("discard_staging", { path });
}

export async function analyzeImport(path: string): Promise<ImportPlan> {
  return invoke<ImportPlan>("analyze_import", { path });
}

/**
 * An incoming reward whose name already exists in that period.
 * The review asks before importing (otherwise the folders merge).
 */
export interface ImportClash {
  /** Source folder of the incoming row — the review tree's row identity. */
  folder: string;
  /** The name both sides carry. */
  title: string;
  /** The reward already sitting there (the merge target). */
  rewardId: number;
  /** Where that reward's files live now. */
  existingFolder: string;
  /** Human-readable shelf, e.g. "Nora · Patreon · 2026-03". */
  location: string;
}

/** An incoming reward whose files are already in the library (another folder name). */
export interface ImportKnown {
  /** Source folder of the incoming row. */
  folder: string;
  title: string;
  /** The reward that already has these files. */
  rewardId: number;
  existingTitle: string;
  /** Human-readable shelf, e.g. "Nora · Patreon · 2026-03". */
  location: string;
  /** How many of its files are already there, of how many. */
  matched: number;
  files: number;
}

/** Which incoming rewards are already in the library by their files (same names and sizes). */
export async function importKnown(rewards: ResolvedReward[]): Promise<ImportKnown[]> {
  return invoke<ImportKnown[]>("import_known", { rewards });
}

/** Check a reviewed import against the library before anything is written. */
export async function importClashes(rewards: ResolvedReward[]): Promise<ImportClash[]> {
  return invoke<ImportClash[]>("import_clashes", { rewards });
}

/** Throws when the import doesn't fit on the collection's drive (nothing is written yet). */
export async function importRoom(rewards: ResolvedReward[]): Promise<void> {
  await invoke("import_room", { folders: rewards.map((r) => r.folder) });
}

export async function commitImport(
  rewards: ResolvedReward[],
  source: string,
  styles: StyleChoice[] = [],
): Promise<ScanSummary> {
  return invoke<ScanSummary>("commit_import", { rewards, source, styles });
}

export interface CreateArtistArgs {
  name: string;
  /** Absolute path to an image to use as the artist card preview (optional). */
  preview: string | null;
  /** Base folder to scaffold the hierarchy under (null → managed collection root). */
  baseDir: string | null;
  /** Platforms to create empty folders for (e.g. ["Patreon"]). */
  platforms: string[];
  /** Years to create under each platform (only used by the "monthly" style). */
  years: number[];
  /** Whether to create 12 month subfolders under each year. */
  months: boolean;
  /** The custom style's years, folders with these names go under each platform. */
  yearNames?: string[];
  /** How the creator releases. Only "monthly" and "custom" get folders below the platform. */
  releaseStyle: ReleaseStyle;
  /** Creator type(s), comma-separated (e.g. "Artist,Animator"). Null → none. */
  kind?: string | null;
}

/** Returns the new creator's id. */
export async function createArtist(args: CreateArtistArgs): Promise<string> {
  const id = await invoke<number>("create_artist", {
    name: args.name,
    preview: args.preview,
    baseDir: args.baseDir,
    platforms: args.platforms,
    years: args.years,
    months: args.months,
    yearNames: args.yearNames ?? [],
    releaseStyle: args.releaseStyle,
    kind: args.kind ?? null,
  });
  return String(id);
}

/* ---- artist templates ------------------------------------------------ */

export interface TemplatePreview {
  fileName: string;
  artist: string;
  /** Optional descriptive label (e.g. "Patreon 2025"), shown in the list. */
  label: string | null;
  kind: string | null;
  verified: boolean;
  platforms: number;
  periods: number;
  rewards: number;
  links: number;
  version: string | null;
  /** "Last updated" date from the template's meta (free text). */
  updated: string | null;
  /** Whether this specific template (by label) is currently applied to its artist. */
  applied?: boolean;
  /** Size of the file on disk — almost entirely its inline covers. */
  bytes?: number;
  /** A `.orig` backup sits next to it: its covers were shrunk and can be put back. */
  hasOriginal?: boolean;
  /** Why it can't be applied (saved anyway to fix later), null = fine. */
  problem?: string | null;
}

/** Width of inline template covers. Full size covers made a template 78 MB. */
export const TEMPLATE_COVER_PX = 512;

/**
 * Check a template's JSON, save it, return a summary. When editing, pass the old
 * file name so a rename replaces it.
 */
export async function importTemplate(json: string, replaceFile?: string, anyway = false): Promise<TemplatePreview> {
  return invoke<TemplatePreview>("import_template", { json, replaceFile: replaceFile ?? null, anyway });
}

/** What keeps a template from being applied (a month twice on a platform), null = fine. */
export async function templateProblem(json: string): Promise<string | null> {
  return invoke<string | null>("template_problem", { json });
}

/** Import a template from a file on disk (file-picker / drag-and-drop path). */
export async function importTemplateFile(path: string): Promise<TemplatePreview> {
  return invoke<TemplatePreview>("import_template_file", { path });
}

/** Write a template's JSON to a chosen path (the "Download" button). */
export async function exportTemplate(path: string, raw: string): Promise<void> {
  await invoke("export_template", { path, raw });
}

/* ---- signing & licensing ---------------------------------------------- */

/** True only on the owner's PC (signing key installed). Enables verified mode. */
export async function canSign(): Promise<boolean> {
  return invoke<boolean>("can_sign");
}

/** Sign a template (the only way to get the verified check). Owner only. */
export async function signTemplate(json: string): Promise<string> {
  return invoke<string>("sign_template", { json });
}

/** Issue a premium-theme unlock key for a buyer (owner-only). */
export async function issueThemeKey(
  pack: string,
  buyer: string,
  /** Test key: an end date (YYYY-MM-DD) or a number of days. Neither = permanent. */
  trial?: { expires?: string; days?: number },
): Promise<string> {
  return invoke<string>("issue_theme_key", {
    pack,
    buyer,
    expires: trial?.expires ?? null,
    days: trial?.days ?? null,
  });
}

/** What a pasted key turns out to be. `until` is the last day a test key works. */
export interface ThemeLicenseInfo {
  /** The pack this key unlocks. */
  pack: string;
  buyer: string;
  trial: boolean;
  until: string | null;
}

/** Check a pasted theme key, returns the buyer name or an error message. */
export async function verifyThemeLicense(token: string): Promise<ThemeLicenseInfo> {
  return invoke<ThemeLicenseInfo>("verify_theme_license", { token });
}

/**
 * Short fingerprint of a key (shown next to the buyer, used for the revocation list).
 * Also works for keys that are no longer valid.
 */
export async function themeKeyFingerprint(token: string): Promise<string> {
  return invoke<string>("theme_key_fingerprint", { token });
}

/* ---- MiSD (external disk) ---- */

export interface SdStatus {
  configured: boolean;
  root: string | null;
  label: string | null;
  /** The disk is connected (its identity marker was found). */
  available: boolean;
  /** Rewards queued for the next transport (move). */
  marked: number;
  /** Rewards currently living on the disk. */
  transported: number;
  /** Rewards queued for the next backup (copy, keep the local files). */
  backupMarked: number;
  /** Rewards that have a verified copy on the disk and are still local. */
  backups: number;
  /** Transports keep an offline preview for the rewards they move away. */
  previews: boolean;
}

export interface SdSummary {
  moved: number;
  failed: number;
  errors: string[];
  /** The user stopped the job. `moved` is finished and safe; the rest is still queued. */
  cancelled: boolean;
}

/** Configure (or re-label) the MiSD folder on the external disk. */
export async function sdSetup(path: string, label: string): Promise<SdStatus> {
  return invoke<SdStatus>("sd_setup", { path, label });
}

/** Current MiSD state; also auto-heals a changed Windows drive letter. */
export async function sdStatus(): Promise<SdStatus> {
  return invoke<SdStatus>("sd_status");
}

/** A creator with rewards waiting in one of the MiSD queues. */
export interface SdQueuedCreator {
  name: string;
  moves: number;
  backups: number;
}

/** Who the next transport/backup would touch, by name — for the confirmation. */
export async function sdQueuedCreators(): Promise<SdQueuedCreator[]> {
  return invoke<SdQueuedCreator[]>("sd_queued_creators");
}

/** A reward waiting in a MiSD queue (the transport window). */
export interface SdQueuedReward {
  id: number;
  artistId: number;
  periodId: number;
  title: string;
  artist: string;
  platform: string | null;
  period: string;
  /** move = transport (removed here after the check), copy = backup (stays here too) */
  mode: "move" | "copy";
  bytes: number;
  files: number;
  /** Inside another queued reward's folder: it goes along, its size is counted there. */
  nested: boolean;
}

/** What the next transport/backup takes, with how and how big. */
export async function sdQueuedRewards(): Promise<SdQueuedReward[]> {
  return invoke<SdQueuedReward[]>("sd_queued_rewards");
}

/** Cheap connectivity probe (used before opening an SD reward). */
export async function sdAvailable(): Promise<boolean> {
  return invoke<boolean>("sd_available");
}

/** Which MiSD queue a mark goes into: move the files, or copy and keep them. */
export type SdMode = "move" | "backup";

/** Queue/unqueue rewards (by ids, period or artist). The two queues are separate. */
export async function sdMark(opts: {
  rewardIds?: number[];
  periodId?: number;
  artistId?: number;
  marked: boolean;
  mode?: SdMode;
}): Promise<number> {
  return invoke<number>("sd_mark", {
    rewardIds: opts.rewardIds ?? null,
    periodId: opts.periodId ?? null,
    artistId: opts.artistId ?? null,
    marked: opts.marked,
    mode: opts.mode ?? "move",
  });
}

/** A standing MiSD order on one year of one platform. */
export interface SdYearRule {
  /** null = the periods whose platform is still unconfirmed. */
  platform: string | null;
  /** null = "Misc" — the periods filed under no year at all. */
  year: number | null;
  mode: SdMode;
}

/**
 * Queue a whole year of a platform, with rule set also save a rule so later
 * rewards there get queued too.
 */
export async function sdMarkYear(opts: {
  artistId: number;
  platform: string | null;
  year: number | null;
  marked: boolean;
  mode?: SdMode;
  /** Also set/remove the rule (default true, see sd_mark_year in lib.rs). */
  rule?: boolean;
}): Promise<number> {
  return invoke<number>("sd_mark_year", {
    artistId: opts.artistId,
    platform: opts.platform,
    year: opts.year,
    marked: opts.marked,
    mode: opts.mode ?? "move",
    rule: opts.rule ?? true,
  });
}

/** Turn a year rule on/off on its own (mode null removes it), queued stuff stays. */
export async function sdYearRule(opts: {
  artistId: number;
  platform: string | null;
  year: number | null;
  mode: SdMode | null;
}): Promise<void> {
  return invoke<void>("sd_year_rule", {
    artistId: opts.artistId,
    platform: opts.platform,
    year: opts.year,
    mode: opts.mode,
  });
}

/** Every standing year rule this creator has. */
export async function sdYearRules(artistId: number): Promise<SdYearRule[]> {
  return invoke<SdYearRule[]>("sd_year_rules", { artistId });
}

/**
 * Move all marked rewards to the MiSD disk (SHA-256 checked, previews kept). thenBackup:
 * sdBackupNow runs right after, so both have to fit on the disk or nothing starts.
 */
export async function sdTransport(thenBackup = false): Promise<SdSummary> {
  return invoke<SdSummary>("sd_transport", { thenBackup });
}

/** Bring rewards back from the MiSD disk (undefined = everything). */
export async function sdReturn(rewardIds?: number[]): Promise<SdSummary> {
  return invoke<SdSummary>("sd_return", { rewardIds: rewardIds ?? null });
}

/** Copy all rewards queued for backup to the disk (same check), local files stay. */
export async function sdBackupNow(): Promise<SdSummary> {
  return invoke<SdSummary>("sd_backup_now");
}

/**
 * Stop the running MiSD job. The current reward is finished first, so nothing is half
 * moved.
 */
export async function sdCancel(): Promise<void> {
  return invoke<void>("sd_cancel");
}

/** Remove MiSD backup copies (undefined = all). Local files are never touched. */
export async function sdBackupDrop(rewardIds?: number[]): Promise<SdSummary> {
  return invoke<SdSummary>("sd_backup_drop", { rewardIds: rewardIds ?? null });
}

/** List all imported templates. */
export async function listTemplates(): Promise<TemplatePreview[]> {
  return invoke<TemplatePreview[]>("list_templates");
}

/**
 * A template's JSON, loaded when needed (templates can be huge, the list doesn't include
 * it).
 */
export async function readTemplate(fileName: string): Promise<string> {
  return invoke<string>("read_template", { fileName });
}

export interface ShrinkResult {
  covers: number;
  before: number;
  after: number;
}

/**
 * Shrink a template's inline covers to TEMPLATE_COVER_PX.
 * The original is kept as <name>.orig. Templates signed by someone else are refused.
 */
export async function shrinkTemplateCovers(
  fileName: string,
  maxPx = TEMPLATE_COVER_PX,
): Promise<ShrinkResult> {
  return invoke<ShrinkResult>("shrink_template_covers", { fileName, maxPx });
}

/** Put back the file kept before the covers were shrunk. */
export async function restoreTemplateCovers(fileName: string): Promise<void> {
  await invoke("restore_template_covers", { fileName });
}

/** A downscaled image as a base64 data URL (used for template covers). */
export async function getThumbnail(src: string, size = TEMPLATE_COVER_PX): Promise<string> {
  return invoke<string>("get_thumbnail", { src, size });
}

/* ---- daily backups ---- */

export interface BackupInfo {
  /** File name, `micoll-YYYYMMDD.db`. */
  name: string;
  /** The date from that name, ISO. */
  day: string;
  bytes: number;
  /** Has a WAL sidecar, which a restore has to take along. */
  hasWal: boolean;
  /** A copy of the library made right before a restore (unix seconds), not a daily one. */
  beforeRestore?: number;
}

/** The daily snapshots MiColl takes at startup, newest first. */
export async function listBackups(): Promise<BackupInfo[]> {
  return invoke<BackupInfo[]>("list_backups");
}

/** Make one of the daily snapshots the live library again (locks the session). */
export async function restoreBackup(name: string): Promise<void> {
  await invoke("restore_backup", { name });
}

/** Open the snapshots folder in the file manager. */
export async function revealBackups(): Promise<void> {
  await invoke("reveal_backups");
}

/** Reveal a template's .json file in the OS file manager (Shift+right-click). */
export async function revealTemplate(fileName: string): Promise<void> {
  await invoke("reveal_template", { fileName });
}

/** Delete a template file from the templates folder. */
export async function deleteTemplate(fileName: string): Promise<void> {
  await invoke("delete_template", { fileName });
}

/**
 * Deactivate a template: removes its totals/missing rewards and the verified badge
 * (if no templates are left). The file stays.
 */
export async function deactivateTemplate(json: string): Promise<void> {
  await invoke("deactivate_template", { json });
}

/** Apply a template to the library (optionally scaffolding empty folders). */
export async function applyTemplate(
  json: string,
  createFolders: boolean,
  baseDir: string | null = null,
): Promise<ScanSummary> {
  return invoke<ScanSummary>("apply_template", { json, createFolders, baseDir });
}

/* ---- watermark remover (WatermarkDialog.tsx) ------------------------------- */

/** A picture something comes off. */
export interface WmItem {
  id: string;
  /** The file shown (for the thumbnail). */
  path: string;
  /** Found only through the other pictures of the reward. */
  guessed: boolean;
  /** Same mark anywhere: not sure it's the mark (left out unless ticked). */
  unsure: boolean;
}

export interface WmScan {
  items: WmItem[];
  /** Pictures looked at, and the rest of the reward (videos, GIFs, other files). */
  pictures: number;
  skipped: number;
  /** Pictures left out: they have a "Watermark removed" version already. */
  done: number;
  /** The watermark was taken from the clearest picture and laid onto the others. */
  shared: boolean;
  /** The file name of that picture. */
  templateFrom: string | null;
  /** Same mark anywhere: the file names of the pictures it wasn't found on. */
  missed: string[];
}

/** Progress of a scan or removal ("wm-progress"). */
export interface WmProgress {
  job: number;
  phase: "scan" | "check" | "mark" | "again" | "remove";
  done: number;
  total: number;
}

/** Look for a line of text in these corners ("tl" "tr" "bl" "br" "bc") of a reward's pictures. */
export async function wmScan(rewardId: number, corners: string[], job: number): Promise<WmScan> {
  return invoke<WmScan>("wm_scan", { rewardId, corners, job });
}

/** Same mark anywhere: look for a framed mark on every picture of the reward. mask = its
 *  pixels in the frame (grey PNG data URL), stroke = its strokes' width (0 = painted by
 *  hand, measured there). */
export async function wmScanMark(
  rewardId: number,
  mark: { path: string; x: number; y: number; mask: string; stroke: number },
  job: number,
): Promise<WmScan> {
  return invoke<WmScan>("wm_scan_mark", { rewardId, ...mark, job });
}

/** Before/after of one picture (the spot around the watermark), nothing saved. */
export async function wmPreview(job: number, imageId: string): Promise<{ before: string; after: string }> {
  return invoke("wm_preview", { job, imageId });
}

/** Remove it from these pictures, each saved as a version (the original stays). */
export async function wmApply(
  job: number,
  imageIds: string[],
): Promise<{ done: number; failed: string[]; stopped: boolean }> {
  return invoke("wm_apply", { job, imageIds });
}

/** Undo a job: the pictures show what they showed before. Returns how many. */
export async function wmUndo(job: number): Promise<number> {
  return invoke<number>("wm_undo", { job });
}

/* ---- Tools ▸ Upscale all pictures ---- */

export interface UpscaleInfo {
  /** Pictures that get upscaled. */
  pictures: number;
  /** Files left out (videos, GIFs, other files). */
  skipped: number;
}

export async function upscaleRewardInfo(rewardId: number): Promise<UpscaleInfo> {
  return invoke<UpscaleInfo>("upscale_reward_info", { rewardId });
}

/**
 * Upscale every picture of a reward by factor (2-4), each from what it shows now, saved
 * as a version and switched on. Progress: "upscale-progress" { job, done, total }.
 */
export async function upscaleReward(
  rewardId: number,
  factor: number,
  job: number,
): Promise<{ done: number; failed: string[]; stopped: boolean }> {
  return invoke("upscale_reward", { rewardId, factor, job });
}

export async function upscaleStop(): Promise<void> {
  await invoke("upscale_stop");
}

/** Every picture of the job shows what it showed before again. */
export async function upscaleUndo(job: number): Promise<number> {
  return invoke<number>("upscale_undo", { job });
}

export async function wmStop(): Promise<void> {
  await invoke("wm_stop");
}

export async function wmClose(job: number): Promise<void> {
  await invoke("wm_close", { job });
}

/** A picture of a reward for "Same mark anywhere": what it shows now. */
export interface WmPic {
  id: string;
  path: string;
}

/** The reward's pictures, to frame the mark on one of them. */
export async function wmPictures(rewardId: number): Promise<WmPic[]> {
  return invoke<WmPic[]>("wm_pictures", { rewardId });
}

/** The mark picked out of a frame (full-size px): its pixels (grey PNG, the frame's
 *  size) and its strokes' width. */
export interface WmMark {
  mask: string;
  stroke: number;
}

export async function wmMarkAuto(path: string, x: number, y: number, w: number, h: number): Promise<WmMark> {
  return invoke<WmMark>("wm_mark_auto", { path, x, y, w, h });
}

/** The label of a version the watermark was taken off (lib.rs WM_VERSION_LABEL, never translated). */
export const WM_VERSION_LABEL = "Watermark removed";

/**
 * The editor's watermark tool, "Text in a corner": the line of text as a selection (rose
 * PNG). path = the original (its reward's other pictures help), strength 0..1.
 */
export async function editWmText(imageB64: string, path: string, corners: string[], strength: number): Promise<string> {
  return invoke<string>("edit_wm_text", { imageB64, path, corners, strength });
}

/** The editor's watermark tool, "Frame a mark": the mark in the frame (rose PNG of its size). */
export async function editWmMark(imageB64: string, x: number, y: number, w: number, h: number): Promise<WmMark> {
  return invoke<WmMark>("edit_wm_mark", { imageB64, x, y, w, h });
}

/** Take the selected watermark off. stroke = the mark's strokes' width (0 = measured). */
export async function editWmRemove(
  imageB64: string,
  maskB64: string,
  path: string,
  kind: "text" | "mark",
  stroke: number,
): Promise<string> {
  return invoke<string>("edit_wm_remove", { imageB64, maskB64, path, kind, stroke });
}

/** The reward a picture (or one of its versions) belongs to: [id, title]. */
export async function wmRewardOf(path: string): Promise<[number, string] | null> {
  return invoke<[number, string] | null>("wm_reward_of", { path });
}

/* ---- achievements --------------------------------------------------------- */

/** A coin (or a higher tier of one) that was just reached. */
export interface EarnedCoin {
  coin: string;
  /** 1 = Bronze … 4 = Holo; a single-tier coin is 1 */
  tier: number;
  name: string;
}

export interface CoinState {
  id: string;
  group: "main" | "bonus" | "secret" | "crown";
  /** lucide icon name for the front */
  icon: string;
  /** tier reached, 0 = locked */
  tier: number;
  /** how many tiers there are (1 or 4) */
  tiers: number;
  value: number;
  needs: number[];
  /** tier names, English in every language */
  names: string[];
  /** when each reached tier was reached (unix seconds), lowest first */
  dates: number[];
  /** a tier reached that wasn't looked at on the page yet (NEW) */
  fresh?: boolean;
}

export interface AchievementsOverview {
  coins: CoinState[];
  /** reached by this look (the library changed since the last one) */
  earned: EarnedCoin[];
  firstVisit: boolean;
  /** the creator Devotion counts */
  bestCreator: string | null;
  bestCreatorNsfw: boolean;
}

/** Everything the Achievements page shows (stores what the library reached). */
export async function achievementsOverview(): Promise<AchievementsOverview> {
  return invoke<AchievementsOverview>("achievements_overview");
}

/** The page was seen once. */
export async function achievementsSeen(): Promise<void> {
  return invoke("achievements_seen");
}

/** The coins with a tier not looked at yet (the dot on the Achievements button). */
export async function achievementsFresh(): Promise<string[]> {
  return invoke<string[]>("achievements_fresh");
}

/** A coin was looked at: its NEW badge goes (every window hears ACHIEVEMENTS_FRESH_EVENT). */
export async function achievementsCoinSeen(coin: string): Promise<void> {
  return invoke("achievements_coin_seen", { coin });
}

/** A coin's NEW badge went (Tauri event to every window). */
export const ACHIEVEMENTS_FRESH_EVENT = "achievements-fresh";
/** The page loaded the coins (it may have reached some on the way): look again. */
export const ACHIEVEMENTS_LOOKED = "micoll:achievements-looked";

/** Count something only the window sees (told by the event too). */
export async function achievementsCount(
  key: "waifu" | "update_checks" | "locks" | "own_template",
): Promise<EarnedCoin[]> {
  return invoke<EarnedCoin[]>("achievements_count", { key });
}

/** Seconds a video played (Cinema). */
export async function achievementsWatched(seconds: number): Promise<EarnedCoin[]> {
  return invoke<EarnedCoin[]>("achievements_watched", { seconds });
}

/** Look at the library after it changed; what it reached comes as ACHIEVEMENTS_EVENT. */
export async function achievementsCheck(): Promise<void> {
  return invoke("achievements_check");
}

/** The screen saver is on (a new coin's message waits). */
export async function achievementsQuiet(): Promise<boolean> {
  return invoke("achievements_quiet");
}

/** The event with the coins just reached (EarnedCoin[]). */
export const ACHIEVEMENTS_EVENT = "achievements-earned";

import { addNamedCard, createReward, ensureCustomPeriod, ensurePeriod } from "@/api/library";
import type { Month } from "@/types";

/** The longest name a named card can have (NAMED_CARD_MAX in lib.rs). */
export const NAMED_CARD_MAX = 15;

/**
 * A card the user named, beside the months of a monthly platform (or in its Misc).
 * Its month number counts up from 13.
 */
export function isNamedCard(m: Month): boolean {
  return (m.year == null || m.year >= 1000) && m.month != null && m.month > 12 && !m.yearName;
}

/** A year/month/card that doesn't exist yet. */
export interface NewPeriod {
  artistId: string;
  platform: string | null;
  /** null = the "Misc" bucket (a real destination). */
  year: number | null;
  month: number | null;
  /** Custom style: the typed names, set instead of year and month. */
  custom?: { year: string | null; month: string | null };
  /** Monthly style: a new card with this name in the year (or in Misc). */
  card?: string;
}

/** What was picked in the move window. New things are only made when the move starts. */
export interface MoveDest {
  rewardId?: string;
  periodId?: string;
  newPeriod?: NewPeriod;
  /** Moving files: a new folder of this name in the period (periodId or newPeriod). */
  newFolder?: string;
}

/** Make the period, returns its id. */
export async function makePeriod(np: NewPeriod): Promise<string> {
  // the tab without a platform isn't one called "Unsorted"
  const plat = np.platform === "Unsorted" ? null : np.platform;
  if (np.card) return String(await addNamedCard(np.artistId, plat, np.year, np.card));
  if (np.custom) return String(await ensureCustomPeriod(np.artistId, plat, np.custom.year, np.custom.month));
  return String(await ensurePeriod(np.artistId, plat, np.year, np.month));
}

/** The reward that files move into: the picked one, or the new folder (made here). */
export async function destReward(dest: MoveDest): Promise<string | null> {
  if (dest.rewardId) return dest.rewardId;
  if (!dest.newFolder) return null;
  const periodId = dest.newPeriod ? await makePeriod(dest.newPeriod) : dest.periodId;
  return periodId ? String(await createReward(periodId, dest.newFolder)) : null;
}

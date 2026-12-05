import { achievementsOverview, type AchievementsOverview } from "@/api/library";

/**
 * The last Achievements overview, so the page shows at once when it's opened (and
 * refreshes behind it) instead of an empty area while the library is counted.
 */
let last: AchievementsOverview | null = null;
let loading: Promise<AchievementsOverview> | null = null;

export function cachedAchievements(): AchievementsOverview | null {
  return last;
}

/** Fetch the overview (one request at a time) and keep it. */
export function loadAchievements(): Promise<AchievementsOverview> {
  loading ??= achievementsOverview()
    .then((o) => {
      last = o;
      return o;
    })
    .finally(() => {
      loading = null;
    });
  return loading;
}

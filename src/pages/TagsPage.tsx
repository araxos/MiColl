import { useMemo, useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { Search, Tags, X } from "lucide-react";
import { Layout } from "@/components/Layout";
import { RewardGrid } from "@/components/RewardGrid";
import { useData } from "@/store";
import { useDialogTheme } from "@/lib/dialogTheme";
import { isPremium, useAccent } from "@/lib/theme";
import { useSfwMode, tagsAreNsfw } from "@/lib/contentMode";
import { useShowHidden } from "@/lib/showHidden";
import { useGraveyardMode } from "@/lib/graveyard";
import { cn } from "@/lib/utils";
import { tagsPath } from "@/lib/tagsPath";
import { useT, useTf, useTp } from "@/lib/i18n";
import { ownRewards, type Artist, type Reward } from "@/types";

/**
 * Tags: every reward with the picked tags, from all creators, grouped by creator. More
 * than one tag = rewards with all of them. The picked tags live in the URL
 * (/tags?tag=Bunny&tag=Halloween), so a chip on a card can link here.
 */

const low = (s: string) => s.toLowerCase();

interface Hit {
  reward: Reward;
  monthId: string;
}

export function TagsPage({ onLock }: { onLock?: () => void }) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const { artists } = useData();
  const navigate = useNavigate();
  const dlg = useDialogTheme();
  const sfw = useSfwMode();
  const showHidden = useShowHidden();
  const graveyard = useGraveyardMode();
  const [params] = useSearchParams();
  const [filter, setFilter] = useState("");
  // iridescent: the dialog box is light glass, unreadable on the bright wallpaper, so the
  // month header's dark glass (MonthDetailPage headerBox)
  const accent = useAccent();
  const box = accent === "iridescent"
    ? "rounded-none border border-white/10 bg-zinc-900/32 shadow-lg shadow-black/20 backdrop-blur-xl"
    : dlg.box;

  const picked = useMemo(() => {
    const out: string[] = [];
    for (const tag of params.getAll("tag")) if (tag && !out.some((o) => low(o) === low(tag))) out.push(tag);
    return out;
  }, [params]);
  const pick = (tags: string[]) => navigate(tagsPath(tags), { replace: true });

  // the same creators as the start page (SFW, hidden, graveyard), their own rewards only
  const tagged = useMemo(() => {
    const out: { artist: Artist; hits: Hit[] }[] = [];
    for (const a of artists) {
      if ((sfw && tagsAreNsfw(a.tags)) || (!showHidden && a.hidden) || !!a.graveyard !== graveyard) continue;
      const hits: Hit[] = [];
      for (const p of a.platforms)
        for (const m of p.months)
          for (const r of ownRewards(m)) if (r.tags?.length) hits.push({ reward: r, monthId: m.id });
      if (hits.length) out.push({ artist: a, hits });
    }
    return out;
  }, [artists, sfw, showHidden, graveyard]);

  /** Tags with how many rewards carry them, the most used first. */
  const countTags = (hits: Hit[]) => {
    const by = new Map<string, { tag: string; count: number }>();
    for (const h of hits)
      for (const tag of h.reward.tags ?? []) {
        const e = by.get(low(tag));
        if (e) e.count += 1;
        else by.set(low(tag), { tag, count: 1 });
      }
    return [...by.values()].sort((a, b) => b.count - a.count || a.tag.localeCompare(b.tag));
  };

  const allHits = useMemo(() => tagged.flatMap((g) => g.hits), [tagged]);
  const allTags = useMemo(() => countTags(allHits), [allHits]);

  // the rewards with every picked tag, per creator (A-Z)
  const groups = useMemo(() => {
    if (!picked.length) return [];
    const want = picked.map(low);
    return tagged
      .map((g) => ({
        artist: g.artist,
        hits: g.hits.filter((h) => {
          const has = new Set((h.reward.tags ?? []).map(low));
          return want.every((w) => has.has(w));
        }),
      }))
      .filter((g) => g.hits.length)
      .sort((a, b) => a.artist.name.localeCompare(b.artist.name));
  }, [tagged, picked]);
  const results = useMemo(() => groups.flatMap((g) => g.hits), [groups]);

  // the chips to pick from: everything, or with tags picked only what narrows the result
  const offered = useMemo(() => {
    const base = picked.length ? countTags(results) : allTags;
    const f = low(filter.trim());
    return base.filter((x) => !picked.some((p) => low(p) === low(x.tag)) && (!f || low(x.tag).includes(f)));
  }, [picked, results, allTags, filter]);

  const summary = picked.length
    ? tp("{what} from {n} creators", groups.length, { what: tp("{n} rewards", results.length) })
    : tp("{n} tags", allTags.length);

  return (
    <Layout onLock={onLock}>
      {/* as close to the top bar as the Wallpaper Hub's */}
      <div className={cn("mx-auto w-full max-w-6xl px-6 pb-16", isPremium(accent) ? "pt-3" : "pt-6")}>
        {allTags.length === 0 ? (
          <div className={cn("flex flex-col items-center gap-3 px-6 py-14 text-center text-white", box)}>
            <Tags className="h-8 w-8" />
            <p className="max-w-md text-sm">
              {t(
                "No tags yet. Right-click a reward and pick Mark › Add tags… to give it a character, an outfit or an occasion. Here you then find every reward with that tag, from all your creators.",
              )}
            </p>
          </div>
        ) : (
          <>
            {/* the picked tags (X drops one) and the ones that can be added */}
            <div className={cn("mb-8 p-4", box)}>
              <div className="flex flex-wrap items-center gap-2">
                {!picked.length && (
                  <p className="text-[11px] font-semibold uppercase tracking-wide text-zinc-200">{t("Pick a tag")}</p>
                )}
                {picked.map((tag) => (
                  <span
                    key={low(tag)}
                    className={cn("inline-flex items-center gap-1 py-1 pl-2.5 pr-1 text-sm", dlg.controlOn)}
                  >
                    {tag}
                    <button
                      type="button"
                      aria-label={tf("Remove {tag}", { tag })}
                      onClick={() => pick(picked.filter((p) => p !== tag))}
                      className="rounded p-0.5 opacity-70 hover:bg-white/10 hover:opacity-100"
                    >
                      <X className="h-3.5 w-3.5" />
                    </button>
                  </span>
                ))}
                {picked.length > 1 && (
                  <button
                    type="button"
                    onClick={() => pick([])}
                    className="px-1.5 text-xs text-zinc-400 hover:text-zinc-100"
                  >
                    {t("Remove all")}
                  </button>
                )}
                {/* how many tags, with some picked how many rewards */}
                <span className="ml-auto text-sm text-zinc-200">{summary}</span>
                <div className={cn("flex h-8 w-56 max-w-full items-center gap-2 px-2.5", dlg.field)}>
                  <Search className="h-3.5 w-3.5 shrink-0 text-zinc-500" />
                  <input
                    value={filter}
                    onChange={(e) => setFilter(e.target.value)}
                    placeholder={t("Find a tag…")}
                    className="h-full w-full bg-transparent text-sm text-zinc-100 outline-none placeholder:text-zinc-500"
                  />
                </div>
              </div>
              {picked.length > 0 && (
                <p className="mb-2 mt-4 text-[11px] font-semibold uppercase tracking-wide text-zinc-200">
                  {t("Narrow it down")}
                </p>
              )}
              {offered.length ? (
                <div className="mt-3 flex max-h-48 flex-wrap gap-1.5 overflow-y-auto">
                  {offered.map((x) => (
                    <button
                      key={low(x.tag)}
                      type="button"
                      onClick={() => {
                        pick([...picked, x.tag]);
                        setFilter("");
                      }}
                      className={cn("inline-flex items-center gap-1.5 px-2.5 py-1 text-sm", dlg.control)}
                    >
                      {x.tag}
                      <span className="text-xs opacity-60">{x.count}</span>
                    </button>
                  ))}
                </div>
              ) : (
                <p className="mt-3 text-sm text-zinc-400">
                  {filter.trim() ? t("No tag matches.") : t("These rewards have no other tags.")}
                </p>
              )}
            </div>

            {picked.length > 0 && groups.length === 0 && (
              <p className="mt-10 text-center text-sm text-zinc-400">{t("No reward has all of these tags.")}</p>
            )}
            {groups.map((g) => (
              <TagGroup key={g.artist.id} artist={g.artist} hits={g.hits} onOpen={() => navigate(`/artist/${g.artist.id}`)} />
            ))}
          </>
        )}
      </div>
    </Layout>
  );
}

/** One creator's rewards: name and count, the grid's Select button on the right. */
function TagGroup({ artist, hits, onOpen }: { artist: Artist; hits: Hit[]; onOpen: () => void }) {
  const [host, setHost] = useState<HTMLElement | null>(null);
  return (
    <section className="mb-10">
      <div className="mb-3 flex items-center gap-3">
        <button
          type="button"
          onClick={onOpen}
          className="text-left text-lg font-semibold text-zinc-100 transition-colors hover:text-brand-300"
        >
          {artist.name}
          <span className="ml-2 text-sm font-normal text-zinc-500">{hits.length}</span>
        </button>
        <div className="h-px flex-1 bg-zinc-800" />
        <div ref={setHost} className="flex shrink-0 items-center gap-2" />
      </div>
      <RewardGrid items={hits} artistId={artist.id} toolbarHost={host} hideNewFolder />
    </section>
  );
}

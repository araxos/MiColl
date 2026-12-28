import { useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import { Gem, Layers, Search, Sparkles } from "lucide-react";
import type { AlbumInfo, CardsStatus } from "@/api/library";
import { Cover } from "@/components/Cover";
import { TileGate } from "@/components/TileGate";
import { Button } from "@/components/ui/Button";
import { HelpRow, HelpTip } from "@/components/ui/HelpTip";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useHideNames } from "@/lib/hideNames";
import { useAlbum } from "@/lib/holoCards";
import { HOLO_FOILS } from "@/lib/holoPicture";
import { useT, useTf } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { openCardWindow } from "@/lib/wishes";
import { useData } from "@/store";
import type { Artist } from "@/types";

/** The creators with a page, A-Z (also the order in which the pages are flipped). */
export function useAlbumOrder(): { artist: Artist; info: AlbumInfo }[] | null {
  const album = useAlbum();
  const { artists } = useData();
  return useMemo(() => {
    if (!album) return null;
    const by = new Map(artists.map((a) => [Number(a.id), a]));
    return album
      .flatMap((info) => {
        const artist = by.get(info.creator);
        return artist ? [{ artist, info }] : [];
      })
      .sort((a, b) => a.artist.name.localeCompare(b.artist.name));
  }, [album, artists]);
}

/** "Covers 3 / 12" with its bar. */
export function Progress({ label, n, of, className }: { label: string; n: number; of: number; className?: string }) {
  const dlg = useDialogTheme();
  return (
    <div className={className}>
      <div className="ach-sub flex justify-between gap-3 text-xs">
        <span className="truncate">{label}</span>
        <span className="shrink-0 tabular-nums">
          <b className="ach-heading font-semibold">{n}</b> / {of}
        </span>
      </div>
      <div className="mt-1 h-1 overflow-hidden rounded-full bg-white/10">
        <div className={cn("h-full rounded-full", dlg.accent)} style={{ width: `${of ? (n / of) * 100 : 0}%` }} />
      </div>
    </div>
  );
}

const SORT_KEY = "micoll.albumSort";

/** The album's pages, one per creator. */
export function AlbumShelf({ status }: { status: CardsStatus | null }) {
  const t = useT();
  const tf = useTf();
  const dlg = useDialogTheme();
  const navigate = useNavigate();
  const hideNames = useHideNames();
  const pages = useAlbumOrder();
  const [filter, setFilter] = useState("");
  const [most, setMost] = useState(() => localStorage.getItem(SORT_KEY) === "most");
  const sort = (on: boolean) => {
    localStorage.setItem(SORT_KEY, on ? "most" : "name");
    setMost(on);
  };
  const shown = useMemo(() => {
    const f = filter.trim().toLowerCase();
    const list = (pages ?? []).filter((p) => !f || p.artist.name.toLowerCase().includes(f));
    return most ? [...list].sort((a, b) => b.info.pulled - a.info.pulled) : list;
  }, [pages, filter, most]);

  return (
    <section>
      <div className="mb-4 flex flex-wrap items-center gap-3">
        <div className="album-head mr-auto flex items-center pr-8">
          <h2 className="ach-heading text-lg font-semibold">{t("Album")}</h2>
          {status && (
            <span title={t("Cards pulled")} className="ach-sub ml-2.5 text-sm font-medium tabular-nums">
              {`${status.pulled} / ${status.total}`}
            </span>
          )}
          <HelpTip label={t("Album")}>
            <HelpRow icon={Sparkles}>
              {t("Pull a picture’s card and it shines on the dashboard and in the galleries.")}
            </HelpRow>
            <HelpRow icon={Layers}>
              {tf("A card you have can come again, in a foil it doesn’t have yet. With all {n} it’s complete.", {
                n: HOLO_FOILS.length,
              })}
            </HelpRow>
          </HelpTip>
        </div>
        {!!status?.pulled && status.polish > 0 && (
          <Button size="sm" variant="outline" className="whitespace-nowrap" onClick={() => openCardWindow()}>
            <Gem className={cn("h-3.5 w-3.5", dlg.accentText)} />
            {t("Polish a card")}
            <span title={t("Foil polishes")} className="tabular-nums opacity-75">
              {status.polish}
            </span>
          </Button>
        )}
        <div className="flex gap-1.5">
          {[false, true].map((m) => (
            <button
              key={`${m}`}
              type="button"
              aria-pressed={most === m}
              onClick={() => sort(m)}
              className={cn("h-8 px-3 text-sm", most === m ? dlg.controlOn : dlg.control)}
            >
              {m ? t("Most cards") : t("Name")}
            </button>
          ))}
        </div>
        <div className={cn("album-search flex h-8 w-52 items-center gap-2 px-2.5", dlg.field)}>
          <Search className="h-3.5 w-3.5 shrink-0 text-zinc-500" />
          <input
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder={t("Find a creator…")}
            className="h-full w-full bg-transparent text-sm text-zinc-100 outline-none placeholder:text-zinc-500"
          />
        </div>
      </div>
      {pages && shown.length === 0 && (
        <p className="album-hint py-10 text-center text-sm">
          {pages.length ? t("No creator matches.") : t("There are no pictures for cards yet.")}
        </p>
      )}
      <div className="grid grid-cols-[repeat(auto-fill,minmax(17rem,1fr))] gap-3">
        {shown.map(({ artist, info }) => (
          <TileGate key={artist.id}>
            <button
              type="button"
              onClick={() => navigate(`/cards/${artist.id}`)}
              className={cn("album-page-tile group flex w-full items-center gap-4 p-3 text-left outline-none", dlg.box)}
            >
              <div className="relative aspect-[5/7] w-16 shrink-0 overflow-hidden rounded-md">
                <Cover path={artist.previewPath} seed={artist.name} size={256} rounded="rounded-none" />
              </div>
              <div className="min-w-0 flex-1 space-y-2">
                <p
                  className={cn(
                    "ach-heading truncate text-sm font-semibold",
                    hideNames && "opacity-0 transition-opacity group-hover:opacity-100",
                  )}
                >
                  {artist.name}
                </p>
                <Progress label={t("Covers")} n={info.coversPulled} of={info.covers} />
                <Progress label={t("All pictures")} n={info.pulled} of={info.total} />
              </div>
            </button>
          </TileGate>
        ))}
      </div>
    </section>
  );
}

import { useEffect, useMemo, useState } from "react";
import { AnimatePresence } from "framer-motion";
import { ChevronLeft, ChevronRight, Image as ImageIcon, Images, LayoutGrid } from "lucide-react";
import { useNavigate, useParams } from "react-router-dom";
import { useActions } from "@/actions";
import type { AlbumPlace } from "@/api/library";
import { Progress, useAlbumOrder } from "@/components/cards/AlbumShelf";
import { Place } from "@/components/cards/Place";
import { WishBar } from "@/components/cards/WishBar";
import { ImageViewer, type ViewerItem } from "@/components/ImageViewer";
import { Layout } from "@/components/Layout";
import { Button } from "@/components/ui/Button";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useFavItem, useGoToFolder } from "@/lib/cardMenu";
import { useAlbumPage, useCardsStatus } from "@/lib/holoCards";
import { useT, useTf } from "@/lib/i18n";
import { fileUrl } from "@/lib/tauri";
import { isPremium, useAccent } from "@/lib/theme";
import { cn } from "@/lib/utils";
import { openCardWindow, useWishes, useWishItem } from "@/lib/wishes";
import { useData } from "@/store";
import type { RewardImage } from "@/types";

// covers or everything, for all pages until MiColl closes
let showAll = false;

/** A creator's page in the card album: a place for every picture, filled once it's pulled. */
export function AlbumPage({ onLock }: { onLock?: () => void }) {
  const t = useT();
  const tf = useTf();
  const dlg = useDialogTheme();
  const plate = isPremium(useAccent()) ? dlg.panel : "notes-cas-plate";
  const navigate = useNavigate();
  const id = Number(useParams().creatorId);
  const { artists } = useData();
  const { openMenu } = useActions();
  const status = useCardsStatus();
  const pages = useAlbumOrder();
  const places = useAlbumPage(id);
  const { wish, unwish } = useWishes();
  const wishItem = useWishItem();
  const goToFolder = useGoToFolder();
  const favItem = useFavItem();
  const [all, setAll] = useState(showAll);
  const show = (on: boolean) => {
    showAll = on;
    setAll(on);
  };

  const at = pages?.findIndex((p) => Number(p.artist.id) === id) ?? -1;
  const page = at >= 0 ? pages![at] : undefined;
  const flip = (by: number) => {
    const to = pages && at >= 0 ? pages[(at + by + pages.length) % pages.length] : undefined;
    if (to && to !== page) navigate(`/cards/${to.artist.id}`, { replace: true });
  };

  // the album has no page for this creator (hidden meanwhile): back to the shelf
  useEffect(() => {
    if (pages && !page) navigate("/cards", { replace: true });
  }, [pages, page, navigate]);

  const groups = useMemo(() => {
    const out: { key: string; title: string; places: AlbumPlace[] }[] = [];
    if (!all) return [{ key: "covers", title: "", places: (places ?? []).filter((p) => p.cover) }];
    for (const p of places ?? []) {
      const last = out[out.length - 1];
      if (last?.key === `${p.reward}`) last.places.push(p);
      else out.push({ key: `${p.reward}`, title: [p.title, p.period].filter(Boolean).join(" · "), places: [p] });
    }
    return out;
  }, [places, all]);

  // the viewer: the pulled cards of what is shown, or one picture that isn't pulled yet
  const [viewer, setViewer] = useState<{ paths: string[]; at: number } | null>(null);
  const images = useMemo(() => {
    const by = new Map<string, RewardImage>();
    const artist = artists.find((a) => Number(a.id) === id);
    for (const pl of artist?.platforms ?? [])
      for (const m of pl.months) for (const r of m.rewards) for (const im of r.images) if (im.path) by.set(im.path, im);
    return by;
  }, [artists, id]);
  const items = useMemo<ViewerItem[]>(
    () =>
      (viewer?.paths ?? []).map((path) => {
        const im = images.get(path);
        const file = path.split(/[\\/]/).pop() ?? path;
        return {
          id: im?.id ?? path,
          title: file,
          src: im?.src ?? fileUrl(path),
          path,
          displayPath: im?.displayPath,
          versionCount: im?.versionCount,
          onOriginal: im?.onOriginal,
          name: file,
          kind: "image",
          favorite: im?.favorite,
          favWallpaper: im?.favWallpaper,
          collections: im?.collections,
        };
      }),
    [viewer, images],
  );
  const openPicture = (path: string) => {
    const paths = groups.flatMap((g) => g.places.filter((p) => p.card).map((p) => p.path));
    setViewer({ paths, at: Math.max(0, paths.indexOf(path)) });
  };

  // the arrow keys flip the pages
  useEffect(() => {
    if (viewer) return;
    const onKey = (e: KeyboardEvent) => {
      if ((e.key !== "ArrowLeft" && e.key !== "ArrowRight") || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
      const el = e.target as HTMLElement | null;
      if (el?.closest("input,textarea,[contenteditable]") || document.querySelector(".fixed.inset-0")) return;
      e.preventDefault();
      flip(e.key === "ArrowLeft" ? -1 : 1);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const single = (pages?.length ?? 0) < 2;
  return (
    <Layout onLock={onLock}>
      <div className="mx-auto max-w-6xl space-y-5 px-6 py-5 2xl:px-10">
        <section className={cn("px-8 py-6", plate)}>
          <div className="flex flex-wrap items-center gap-x-8 gap-y-5">
            <Button variant="outline" onClick={() => navigate("/cards")}>
              <LayoutGrid className="h-4 w-4" />
              {t("All pages")}
            </Button>
            <div className="flex min-w-[16rem] flex-1 items-center gap-2">
              <Button variant="ghost" size="icon" aria-label={t("Previous page")} title={t("Previous page")} disabled={single} onClick={() => flip(-1)}>
                <ChevronLeft className="h-5 w-5" />
              </Button>
              <h1 className="ach-heading min-w-0 flex-1 truncate text-center text-xl font-semibold">{page?.artist.name ?? " "}</h1>
              <Button variant="ghost" size="icon" aria-label={t("Next page")} title={t("Next page")} disabled={single} onClick={() => flip(1)}>
                <ChevronRight className="h-5 w-5" />
              </Button>
            </div>
            <Progress label={t("Covers")} n={page?.info.coversPulled ?? 0} of={page?.info.covers ?? 0} className="w-44" />
            <Progress label={t("All pictures")} n={page?.info.pulled ?? 0} of={page?.info.total ?? 0} className="w-44" />
          </div>
        </section>

        <WishBar status={status} className={cn("px-8 py-5", plate)} />

        <div className="flex flex-wrap items-center gap-3">
          <div className="flex gap-1.5">
            {[false, true].map((a) => (
              <button
                key={`${a}`}
                type="button"
                aria-pressed={all === a}
                onClick={() => show(a)}
                className={cn("h-8 px-3 text-sm", all === a ? dlg.controlOn : dlg.control)}
              >
                {a ? t("All pictures") : t("Covers")}
              </button>
            ))}
          </div>
          <p className="album-hint text-sm">{t("Hover an empty place to see its picture, click it to make it a wish card.")}</p>
        </div>

        {places && !all && groups[0].places.length === 0 && (
          <p className="album-hint py-10 text-center text-sm">{t("No picture of this creator is a cover.")}</p>
        )}
        {places &&
          groups.map((g) => (
            <section key={g.key} className={all ? "album-group" : undefined}>
              {all && (
                <h2 className="ach-heading album-head mb-3 flex items-baseline gap-3 text-sm font-semibold">
                  <span className="truncate">{g.title}</span>
                  <span className="ach-sub shrink-0 text-xs font-medium tabular-nums">
                    {tf("{n} of {m}", { n: g.places.filter((p) => p.card).length, m: g.places.length })}
                  </span>
                </h2>
              )}
              <div className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-4">
                {g.places.map((p) => (
                  <Place
                    key={p.path}
                    place={p}
                    named={!all}
                    onOpen={() => openCardWindow(p.card?.id, () => openPicture(p.path))}
                    onWish={() => void (p.wish != null ? unwish(p.wish) : wish(p.path))}
                    onMenu={(e) =>
                      openMenu(e, [
                        {
                          label: t("Open picture"),
                          icon: <ImageIcon className="h-4 w-4" />,
                          onClick: () => (p.card ? openPicture(p.path) : setViewer({ paths: [p.path], at: 0 })),
                        },
                        {
                          label: t("Go to folder"),
                          icon: <Images className="h-4 w-4" />,
                          onClick: () => void goToFolder(p.path),
                        },
                        ...(p.card ? [favItem(p.card.id)] : []),
                        ...wishItem(p.path),
                      ])
                    }
                  />
                ))}
              </div>
            </section>
          ))}
      </div>

      <AnimatePresence>
        {viewer && items.length > 0 && (
          <ImageViewer items={items} startIndex={viewer.at} onClose={() => setViewer(null)} />
        )}
      </AnimatePresence>
    </Layout>
  );
}

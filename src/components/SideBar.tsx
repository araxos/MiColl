import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { HoloIcon } from "@/components/HoloPicture";
import { cardsSpotPath } from "@/lib/cardsSpot";
import { Gift, GripVertical, LayoutDashboard, NotebookPen, Settings, Tags, Trophy, Wallpaper } from "lucide-react";
import { useLocation, useNavigate } from "react-router-dom";
import { AppLogo } from "@/components/AppLogo";
import { useT } from "@/lib/i18n";
import { useReturnToDashboard } from "@/lib/nav";
import { scrollPageToTop } from "@/lib/pageScroll";
import {
  moveDockPage,
  setDockCards,
  setDockNotes,
  setDockTags,
  setDockWallpapers,
  setSidebarText,
  useDockCards,
  useDockNotes,
  useDockOrder,
  useDockTags,
  useDockWallpapers,
  useSidebar,
  useSidebarText,
  type DockPage,
} from "@/lib/sidebar";
import { useDragReorder } from "@/lib/useDragReorder";
import { setWishlistButton, useWishlistButton } from "@/lib/wishlistButton";
import { setAchievementsOn, useAchievementsOn, useFreshCoins } from "@/lib/achievements";
import { setGraveyardButton, setGraveyardMode, useGraveyardButton, useGraveyardMode } from "@/lib/graveyard";
import { GraveyardIcon } from "@/lib/graveyardIcon";
import { useCardsStatus, useHoloCards } from "@/lib/holoCards";
import { useSafeMode } from "@/lib/safeMode";
import { isTauri } from "@/lib/tauri";
import { toggleOnClass, useAccent } from "@/lib/theme";
import { cn } from "@/lib/utils";

/**
 * The Dock: the bar on the left of every page: the logo (hides it), the app's main pages
 * (Dashboard, Wallpaper Hub, Tags, Holo cards, Notes, Achievements), the wishlist and the graveyard, and
 * the bar's own settings at the bottom. With the mouse on the page buttons it opens over the
 * page with their names (if they're on); the top bar stays uncovered. The theme looks are
 * in index.css (.side-*).
 */
export function SideBar() {
  return useSidebar() ? <Rail /> : null;
}

function Rail() {
  const text = useSidebarText();
  return (
    <nav
      data-text={text || undefined}
      className="side-rail relative z-40 flex w-12 shrink-0 flex-col"
    >
      <div
        {...(isTauri() ? { "data-tauri-drag-region": true } : {})}
        // the logo at the same spot as in the top bar (its border included)
        className="flex h-[52px] shrink-0 items-center pb-px pl-2"
      >
        <AppLogo />
      </div>
      <div className="relative min-h-0 flex-1">
        <div className="side-panel absolute inset-y-0 left-0 w-12 overflow-hidden pl-1.5 pr-[5px] pt-3">
          <PageList />
          <SideSettings />
        </div>
      </div>
    </nav>
  );
}

/** The gear at the bar's bottom: a small panel next to it with the bar's own settings:
 *  the names, which pages show and (dragging their rows) in which order. */
function SideSettings() {
  const t = useT();
  const text = useSidebarText();
  const wallpapers = useDockWallpapers();
  const tags = useDockTags();
  const cards = useDockCards();
  const holoCards = useHoloCards();
  const notes = useDockNotes();
  const achievements = useAchievementsOn();
  const wishlist = useWishlistButton();
  const graveyard = useGraveyardButton();
  const order = useDockOrder();
  const [open, setOpen] = useState(false);
  const { start, dragId, dropAt } = useDragReorder("dock-pages", "y", open, (id, at) =>
    moveDockPage(id as DockPage, at.id as DockPage, at.side),
  );
  // no switch on the dashboard, it always shows
  const rows: Record<DockPage, { label: string; checked?: boolean; onChange?: (v: boolean) => void }> = {
    dashboard: { label: t("Dashboard") },
    wallpapers: { label: t("Wallpaper Hub"), checked: wallpapers, onChange: setDockWallpapers },
    tags: { label: t("Tags"), checked: tags, onChange: setDockTags },
    cards: { label: t("Holo cards"), checked: cards, onChange: setDockCards },
    notes: { label: t("Notes"), checked: notes, onChange: setDockNotes },
    // off: no page and no messages, counting goes on
    achievements: { label: t("Achievements"), checked: achievements, onChange: setAchievementsOn },
    wishlist: { label: t("Wishlist"), checked: wishlist, onChange: setWishlistButton },
    graveyard: {
      label: t("Graveyard"),
      checked: graveyard,
      onChange: (v) => {
        // a hidden graveyard isn't left switched on
        if (!v) setGraveyardMode(false);
        setGraveyardButton(v);
      },
    },
  };
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open]);

  return (
    <>
      <button
        type="button"
        title={t("Sidebar settings")}
        aria-label={t("Sidebar settings")}
        aria-expanded={open}
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => setOpen((o) => !o)}
        className="side-item side-gear absolute bottom-2 left-1.5 flex h-9 w-9 items-center justify-center rounded-lg"
      >
        <Settings className="h-[18px] w-[18px]" />
      </button>
      {open &&
        createPortal(
          <>
            {/* click-away layer */}
            <div
              className="fixed inset-0 z-[70]"
              onClick={() => setOpen(false)}
              onContextMenu={(e) => {
                e.preventDefault();
                setOpen(false);
              }}
            />
            <div className="side-pop fixed bottom-2 left-14 z-[71] min-w-[13rem] p-1.5">
              <SettingRow label={t("Hide text")} checked={!text} onChange={(v) => setSidebarText(!v)} />
              {/* which pages the Dock shows, and their order */}
              <div className="side-pop-rule mx-2 my-1 h-px" />
              <p className="px-2.5 pb-1 pt-1.5 text-[11px] font-semibold uppercase tracking-wide opacity-60">
                {t("Show in the bar")}
              </p>
              {order.filter((id) => id !== "cards" || holoCards).map((id) => (
                <div
                  key={id}
                  data-reorder="dock-pages"
                  data-reorder-id={id}
                  data-drop={dropAt?.id === id ? dropAt.side : undefined}
                  title={t("Drag to change the order")}
                  onPointerDown={(e) => start(e, id)}
                  className={cn(
                    "side-pop-sort relative touch-none",
                    dragId ? "cursor-grabbing" : "cursor-grab",
                    dragId === id && "opacity-40",
                  )}
                >
                  <SettingRow grip {...rows[id]} />
                </div>
              ))}
            </div>
          </>,
          document.body,
        )}
    </>
  );
}

function SettingRow({
  label,
  checked = false,
  onChange,
  grip = false,
}: {
  label: string;
  checked?: boolean;
  /** Without it the row has no switch (it can only be moved). */
  onChange?: (v: boolean) => void;
  /** A handle in front: the row can be dragged. */
  grip?: boolean;
}) {
  const accent = useAccent();
  const name = (
    <span className="flex items-center gap-1.5">
      {grip && <GripVertical className="-ml-1 h-3.5 w-3.5 shrink-0 opacity-45" />}
      {label}
    </span>
  );
  if (!onChange)
    return (
      <div className="side-pop-row flex w-full items-center whitespace-nowrap px-2.5 py-2 text-sm font-medium">
        {name}
      </div>
    );
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      onMouseDown={(e) => e.preventDefault()}
      onClick={() => onChange(!checked)}
      className={cn(
        "side-pop-row flex w-full items-center justify-between gap-6 whitespace-nowrap px-2.5 py-2 text-left text-sm font-medium",
        grip && "cursor-[inherit]",
      )}
    >
      {name}
      <span
        data-on={checked || undefined}
        className={cn(
          "micoll-switch relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-colors",
          checked ? toggleOnClass(accent) : "bg-zinc-700",
        )}
      >
        <span
          className={cn(
            "micoll-switch-knob inline-block h-4 w-4 transform rounded-full bg-white transition-transform",
            checked ? "translate-x-[18px]" : "translate-x-0.5",
          )}
        />
      </span>
    </button>
  );
}

/**
 * The logo in the top bar while the bar is hidden: under the mouse the page buttons slide
 * down below it.
 */
export function LogoMenu() {
  const ref = useRef<HTMLElement | null>(null);
  const text = useSidebarText();
  // Off until the mouse was somewhere else: it's still on the logo after the click that
  // hid the bar, and on the list after a pick.
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    if (armed) return;
    const onMove = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) setArmed(true);
    };
    window.addEventListener("pointermove", onMove);
    return () => window.removeEventListener("pointermove", onMove);
  }, [armed]);

  return (
    <nav
      ref={ref}
      data-armed={armed || undefined}
      data-text={text || undefined}
      className="side-peek relative shrink-0"
    >
      <AppLogo />
      <div className="side-drop-clip absolute">
        <div className="side-drop w-11 overflow-hidden p-[3px]">
          <PageList onPick={() => setArmed(false)} />
        </div>
      </div>
    </nav>
  );
}

interface Page {
  path: string;
  Icon: typeof Gift;
  title: string;
  here: boolean;
  go?: () => void;
}

/** The main pages as buttons, the panel around them opens with the mouse on the list. */
function PageList({ onPick }: { onPick?: () => void }) {
  const t = useT();
  const navigate = useNavigate();
  const returnToDashboard = useReturnToDashboard();
  const { pathname } = useLocation();
  const safe = useSafeMode();
  const showWallpapers = useDockWallpapers();
  const showTags = useDockTags() && !safe;
  const showCards = [useDockCards(), useHoloCards(), !safe].every(Boolean);
  const cards = useCardsStatus();
  const packs = (cards?.packs ?? 0) + (cards?.pending.length ?? 0);
  const pressed = !!cards?.press.ready;
  const showNotes = useDockNotes();
  const order = useDockOrder();
  const showAchievements = useAchievementsOn();
  // coins not looked at yet: a dot on the trophy
  const freshCoins = useFreshCoins();
  const showWishlist = useWishlistButton() && !safe;
  const showGraveyard = useGraveyardButton() && !safe;
  const graveyardMode = useGraveyardMode();
  const onWallpapers = pathname.startsWith("/wallpapers");
  const onNotes = pathname.startsWith("/notes");
  const onAchievements = pathname.startsWith("/achievements");
  const onWishlist = pathname.startsWith("/wishlist");
  const onTags = pathname.startsWith("/tags");
  const onCards = pathname.startsWith("/cards");
  // the graveyard is the dashboard in another mode, lit only there
  const graveyardLit = graveyardMode && pathname === "/";
  // the pages next to the dashboard; Dashboard from one of them goes back to where it was
  const aside = onWallpapers || onTags || onCards || onNotes || onAchievements || onWishlist;

  // a hidden page is left out
  const all: Record<DockPage, Page | false> = {
    // creators, settings… hang under the dashboard
    dashboard: {
      path: "/",
      Icon: LayoutDashboard,
      title: t("Dashboard"),
      here: !aside && !graveyardLit,
      // the dashboard leaves the graveyard
      go: graveyardLit ? () => setGraveyardMode(false) : undefined,
    },
    wallpapers: showWallpapers && {
      path: "/wallpapers",
      Icon: Wallpaper,
      title: t("Wallpaper Hub"),
      here: onWallpapers,
    },
    // rewards by tag, across creators
    tags: showTags && { path: "/tags", Icon: Tags, title: t("Tags"), here: onTags },
    // packs with the pictures' holo cards
    cards: showCards && { path: "/cards", Icon: HoloIcon as typeof Gift, title: t("Holo cards"), here: onCards },
    notes: showNotes && { path: "/notes", Icon: NotebookPen, title: t("Notes"), here: onNotes },
    achievements: showAchievements && {
      path: "/achievements",
      Icon: Trophy,
      title: t("Achievements"),
      here: onAchievements,
    },
    wishlist: showWishlist && { path: "/wishlist", Icon: Gift, title: t("Wishlist"), here: onWishlist },
    graveyard: showGraveyard && {
      path: "graveyard",
      Icon: GraveyardIcon as typeof Gift,
      title: t("Graveyard"),
      here: graveyardLit,
      // a switch, not a page: on the dashboard it turns it on and off
      go: () => {
        if (pathname === "/") {
          setGraveyardMode(!graveyardMode);
        } else {
          setGraveyardMode(true);
          navigate("/");
        }
      },
    },
  };
  const pages = order.map((id) => all[id]).filter((p): p is Page => !!p);

  return (
    <div className="side-list flex flex-col gap-1.5">
      {pages.map(({ path, Icon, title, here, go }) => (
        <button
          key={path}
          type="button"
          data-current={here || undefined}
          aria-current={here ? "page" : undefined}
          aria-label={title}
          // a click leaves no focus here (a key would then act on the button)
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => {
            onPick?.();
            if (go) go();
            else if (pathname === path) scrollPageToTop();
            else if (path === "/" && aside) returnToDashboard();
            else navigate(path === "/cards" && !onCards ? cardsSpotPath() : path);
          }}
          className="side-item relative flex h-9 w-full shrink-0 items-center gap-3 overflow-hidden whitespace-nowrap rounded-lg px-2 text-left text-sm font-medium"
        >
          <span className="relative shrink-0">
            <Icon className="h-[18px] w-[18px]" />
            {path === "/cards" && (packs > 0 || pressed) && (
              <span title={pressed ? t("A pack is ready in the pack press") : t("Packs to open")} className="conn-dot-hit" style={{ top: -6, right: -7 }}>
                <span className="conn-dot" />
              </span>
            )}
            {path === "/achievements" && freshCoins > 0 && (
              <span title={t("New coins")} className="conn-dot-hit" style={{ top: -6, right: -7 }}>
                <span className="conn-dot" />
              </span>
            )}
          </span>
          <span className="side-label">{title}</span>
        </button>
      ))}
    </div>
  );
}

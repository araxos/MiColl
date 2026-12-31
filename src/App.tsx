import { useCallback, useEffect, useState } from "react";
import { AnimatePresence } from "framer-motion";
import { Navigate, Route, Routes } from "react-router-dom";
import { DataProvider } from "@/store";
import { CoverCropMigration } from "@/components/CoverCropMigration";
import { InboxWatcher } from "@/components/InboxWatcher";
import { SlideshowDialogsHost } from "@/components/AddToSlideshow";
import { UpdatePrompt } from "@/components/UpdatePrompt";
import { OverlayScrollManager } from "@/components/OverlayScrollManager";
import { ActionsProvider } from "@/actions";
import { LockScreen } from "@/components/LockScreen";
import { LaunchActions } from "@/components/LaunchActions";
import { TopBar } from "@/components/Layout";
import { AppWallpaper } from "@/components/AppWallpaper";
import { DropZone } from "@/components/DropZone";
import { SideBar } from "@/components/SideBar";
import { CommandPalette } from "@/components/CommandPalette";
import { DuplicatesPanel } from "@/components/DuplicatesPanel";
import { WatermarkHost } from "@/components/WatermarkDialog";
import { UpscaleHost } from "@/components/UpscaleDialog";
import { DUPLICATES_EVENT, type DuplicateScope } from "@/lib/duplicates";
import { StartPage } from "@/pages/StartPage";
import { WishlistPage } from "@/pages/WishlistPage";
import { TagsPage } from "@/pages/TagsPage";
import { CardsPage } from "@/pages/CardsPage";
import { AlbumPage } from "@/pages/AlbumPage";
import { RecentCardsPage } from "@/pages/RecentCardsPage";
import { FavoriteCardsPage } from "@/pages/FavoriteCardsPage";
import { CardWindow } from "@/components/cards/CardWindow";
import { WishPick } from "@/components/cards/WishPick";
import { WishSwap } from "@/components/cards/WishSwap";
import { CardsSync, useHoloCards } from "@/lib/holoCards";
import { FavoritesPage } from "@/pages/FavoritesPage";
import { WallpaperHubPage } from "@/pages/WallpaperHubPage";
import { NotesPage } from "@/pages/NotesPage";
import { AchievementsPage } from "@/pages/AchievementsPage";
import { CoinDefs } from "@/components/achievements/Coin";
import { CoinNotice } from "@/components/achievements/CoinNotice";
import { PackNotice } from "@/components/cards/PackNotice";
import { ArtistPage } from "@/pages/ArtistPage";
import { MonthDetailPage } from "@/pages/MonthDetailPage";
import { SettingsPage } from "@/pages/SettingsPage";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isTauri } from "@/lib/tauri";
import { folderOrders } from "@/api/library";
import { fillFolderOrderCache } from "@/lib/imageSort";
import { enterSafeMode, leaveSafeMode, useSafeMode } from "@/lib/safeMode";
import {
  firstRunPending,
  getSetting,
  hasPassword,
  lockSession,
  portableFirstRun,
  verifyThemeLicense,
  type PortableOffer,
} from "@/api/library";
import { PortableSetupGate } from "@/components/PortableSetupGate";
import { FirstRunWizard } from "@/components/FirstRunWizard";
import {
  applyAccent,
  getAccent,
  packUnlocked,
  setLicensee,
  setPackLicence,
  setPackUnlocked,
  setTrialUntil,
  THEME_PACKS,
  type ThemePack,
  useAccent,
} from "@/lib/theme";
import { loadPrefs } from "@/lib/prefs";
import { applyAppIcon } from "@/lib/appIcon";
import { clearThumbMemo } from "@/hooks/useThumb";
import { LOCK_SETTINGS_EVENT } from "@/lib/lock";
import { getModeHotkey, eventToCombo, toggleSfwMode } from "@/lib/contentMode";
import { getSearchHotkey } from "@/lib/searchHotkey";
import { dismissSplash, splashReady } from "@/lib/splash";
import { setPhoneBridgeActive } from "@/lib/phoneBridge";
import { PhoneUploads } from "@/components/PhoneUploads";
import { TraySync } from "@/components/TraySync";
import { GridKeys } from "@/components/GridKeys";

export default function App() {
  const [locked, setLocked] = useState(false);
  const [booted, setBooted] = useState(false); // gate the first paint until we know
  // the saved settings are in localStorage; nothing that reads them mounts before this
  const [prefsReady, setPrefsReady] = useState(false);
  // only set on a portable copy's first start when there's an installed library to adopt
  const [portableOffer, setPortableOffer] = useState<PortableOffer | null>(null);
  // new library: show the first-run questions first
  const [firstRun, setFirstRun] = useState(false);
  const [autoMinutes, setAutoMinutes] = useState(0); // 0 = never
  const [sleepLock, setSleepLock] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [dupScope, setDupScope] = useState<DuplicateScope | null>(null);

  const safe = useSafeMode();
  // (no packs in safe mode)
  const holoCards = useHoloCards() && !safe;

  // the phone bridge only runs while MiColl is open and unlocked (when it's switched on)
  const bridgeActive = isTauri() && booted && !locked && !safe && !firstRun && !portableOffer;
  useEffect(() => setPhoneBridgeActive(bridgeActive), [bridgeActive]);

  // keep the splash up until the dashboard (or the lock screen) can show. The portable
  // question and the first-run wizard don't load the library, they replace the splash.
  useEffect(() => {
    if (portableOffer || firstRun) dismissSplash();
    else if (booted) splashReady("app");
  }, [booted, portableOffer, firstRun]);

  // the saved subfolder orders, so the viewer opens a reward in its order right away
  useEffect(() => {
    if (!isTauri() || !booted) return;
    void folderOrders()
      .then(fillFolderOrderCache)
      .catch(() => {});
  }, [booted]);

  // window/taskbar icon, applied at boot and when the accent changes ("auto" follows the
  // theme)
  const accent = useAccent();
  useEffect(() => {
    void applyAppIcon();
  }, [accent]);

  // lock: clear the data key + cached thumbnails. Safe mode also ends here.
  const lockNow = useCallback(() => {
    void lockSession().catch(() => {});
    clearThumbMemo();
    leaveSafeMode();
    setLocked(true);
  }, []);

  // duplicate finder, opened with an event from anywhere
  useEffect(() => {
    const onDup = (e: Event) => setDupScope((e as CustomEvent<DuplicateScope>).detail ?? {});
    window.addEventListener(DUPLICATES_EVENT, onDup);
    return () => window.removeEventListener(DUPLICATES_EVENT, onDup);
  }, []);

  // global search: its shortcut (Ctrl+K unless changed in Settings › Shortcuts) or the
  // "micoll:search" event
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (eventToCombo(e) === getSearchHotkey()) {
        e.preventDefault();
        setSearchOpen((o) => !o);
      }
    };
    const openIt = () => setSearchOpen(true);
    window.addEventListener("keydown", onKey);
    window.addEventListener("micoll:search", openIt);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("micoll:search", openIt);
    };
  }, []);

  // F11 = real fullscreen (only in Tauri, in the browser F11 belongs to the browser)
  useEffect(() => {
    if (!isTauri()) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "F11" || e.ctrlKey || e.altKey || e.metaKey) return;
      e.preventDefault();
      const win = getCurrentWindow();
      void win
        .isFullscreen()
        .then((on) => win.setFullscreen(!on))
        .catch(() => {});
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // start locked if a password is set (checked before the first paint).
  // A portable copy first asks which library to use, so the lock check waits for that.
  useEffect(() => {
    let alive = true;
    if (!isTauri()) {
      setPrefsReady(true);
      setBooted(true);
      return;
    }
    (async () => {
      try {
        // load the library's saved settings first, lots of code reads them from localStorage
        await loadPrefs();
        // then the license, then the accent. applyAccent would downgrade a premium accent
        // if the license isn't known yet.
        await reconcileLicence();
        applyAccent(getAccent());
      } finally {
        // also on an error, so the app never stays empty
        if (alive) setPrefsReady(true);
      }
      try {
        const offer = await portableFirstRun();
        if (!alive) return;
        if (offer) {
          setPortableOffer(offer);
          return; // the gate takes over; `booted` stays false behind it
        }
      } catch {
        /* not portable or older build, continue */
      }
      try {
        if (await firstRunPending()) {
          if (alive) setFirstRun(true);
          return; // the wizard takes over; nothing to lock yet either
        }
      } catch {
        /* older backend, continue */
      }
      try {
        if (await hasPassword()) {
          if (alive) setLocked(true);
        }
      } catch {
        /* ignore */
      }
      if (alive) setBooted(true);
    })();
    return () => {
      alive = false;
    };
  }, []);

  /**
   * Premium unlock: the license in the DB is the real source, localStorage is just a copy
   * for the first paint. Checked on every start.
   */
  const reconcilePack = async (pack: ThemePack) => {
    // the name and end date in Settings are the first pack's
    const main = pack === THEME_PACKS[0];
    const lock = () => {
      if (packUnlocked(pack.id)) setPackUnlocked(pack.id, false);
      if (main) {
        setLicensee(null);
        setTrialUntil(null);
      } else {
        setPackLicence(pack.id, null);
      }
    };
    try {
      const token = await getSetting(pack.setting);
      if (!token || !token.trim()) {
        lock();
        return;
      }
      // this is also where revoked keys and expired test keys stop working
      const lic = await verifyThemeLicense(token);
      // a key only counts for its own pack
      if (lic.pack !== pack.id) {
        lock();
        return;
      }
      if (!packUnlocked(pack.id)) setPackUnlocked(pack.id, true);
      if (main) {
        setLicensee(lic.buyer);
        setTrialUntil(lic.trial ? lic.until : null);
      } else {
        setPackLicence(pack.id, { buyer: lic.buyer, until: lic.trial ? (lic.until ?? null) : null });
      }
    } catch {
      lock();
    }
  };
  const reconcileLicence = async () => {
    await Promise.all(THEME_PACKS.map(reconcilePack));
  };

  const loadLockCfg = useCallback(async () => {
    if (!isTauri()) return;
    try {
      const [a, s] = await Promise.all([
        getSetting("lock_auto_minutes"),
        getSetting("lock_on_sleep"),
      ]);
      setAutoMinutes(Number(a ?? "0") || 0);
      setSleepLock(s === "true");
    } catch {
      /* ignore */
    }
  }, []);

  useEffect(() => {
    void loadLockCfg();
    window.addEventListener(LOCK_SETTINGS_EVENT, loadLockCfg);
    return () => window.removeEventListener(LOCK_SETTINGS_EVENT, loadLockCfg);
  }, [loadLockCfg]);

  // SFW/NSFW hotkey (set in Settings)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const combo = getModeHotkey();
      if (!combo) return;
      const t = e.target as HTMLElement | null;
      if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable)) return;
      if (eventToCombo(e) === combo) {
        e.preventDefault();
        toggleSfwMode();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // auto-lock after N minutes without input
  useEffect(() => {
    if (locked || autoMinutes <= 0) return;
    let timer: number | undefined;
    const arm = () => {
      if (timer) window.clearTimeout(timer);
      timer = window.setTimeout(() => lockNow(), autoMinutes * 60_000);
    };
    const events = ["mousemove", "mousedown", "keydown", "wheel", "touchstart"];
    events.forEach((e) => window.addEventListener(e, arm, { passive: true }));
    arm();
    return () => {
      if (timer) window.clearTimeout(timer);
      events.forEach((e) => window.removeEventListener(e, arm));
    };
  }, [locked, autoMinutes, lockNow]);

  // lock after sleep: a timer whose gap gets huge when the PC was asleep
  useEffect(() => {
    if (locked || !sleepLock) return;
    let last = Date.now();
    const id = window.setInterval(() => {
      const now = Date.now();
      if (now - last > 30_000) lockNow(); // big gap ⇒ the PC was asleep
      last = now;
    }, 5_000);
    return () => window.clearInterval(id);
  }, [locked, sleepLock, lockNow]);

  // the portable question has to be answered first, then the app reloads
  if (portableOffer) {
    return (
      <PortableSetupGate offer={portableOffer} onDone={() => window.location.reload()} />
    );
  }

  // no reload here, a new password shouldn't lock you out right away
  if (firstRun) {
    return (
      <FirstRunWizard
        onDone={() => {
          setFirstRun(false);
          setBooted(true);
        }}
      />
    );
  }

  return (
    <DataProvider>
      <ActionsProvider>
        {/* the providers already load the library; the rest waits for the settings */}
        {!prefsReady ? (
          <div className="h-screen bg-zinc-950" />
        ) : (
        <div className="flex h-screen flex-col overflow-hidden bg-zinc-950">
          <div className="relative flex-1 overflow-hidden">
            {/* wallpaper + premium FX, mounted once behind everything so WebGL isn't
                rebuilt */}
            <AppWallpaper />
            {!booted && <div className="absolute inset-0 z-50 bg-zinc-950" />}
            <DropZone />
            <CoverCropMigration active={booted && !locked && !safe} />
            <UpdatePrompt active={booted && !locked && !safe} />
            <InboxWatcher active={booted && !locked && !safe} />
            <SlideshowDialogsHost />
            <PhoneUploads />
            {/* the floating scrollbar of every panel, dialog and list */}
            <OverlayScrollManager />
            <LaunchActions active={booted && !locked && !safe} />
            <TraySync locked={!booted || locked} safe={safe} onLock={lockNow} />
            <GridKeys />
            <CommandPalette open={searchOpen} onClose={() => setSearchOpen(false)} />
            {dupScope && (
              <DuplicatesPanel scope={dupScope} onClose={() => setDupScope(null)} />
            )}
            {/* the watermark remover, opened with an event (reward menu, editor) */}
            <WatermarkHost />
            <UpscaleHost />
            {/* the coins' light and the message when one is reached */}
            <CoinDefs />
            <CoinNotice active={booted && !locked} />
            {/* packs found in an import */}
            <PackNotice active={booted && !locked} />
            <CardsSync />
            {!locked && holoCards && <WishPick />}
            {!locked && holoCards && <WishSwap />}
            {!locked && holoCards && <CardWindow />}
            <AnimatePresence>
              {locked && (
                <LockScreen
                  key="lock"
                  onUnlock={(decoy) => {
                    if (decoy) enterSafeMode();
                    else leaveSafeMode();
                    setLocked(false);
                  }}
                />
              )}
            </AnimatePresence>

            {/* the left bar and the top bar are mounted once here, the pages only fill the
                top bar (see Layout) */}
            <div className="app-content relative z-10 flex h-full">
              <SideBar />
              <div className="relative flex min-w-0 flex-1 flex-col">
              <TopBar onLock={lockNow} />
            <Routes>
              <Route path="/" element={<StartPage onLock={lockNow} />} />
              <Route path="/wishlist" element={<WishlistPage onLock={lockNow} />} />
              <Route path="/tags" element={<TagsPage onLock={lockNow} />} />
              <Route path="/cards" element={holoCards ? <CardsPage onLock={lockNow} locked={locked} /> : <Navigate replace to="/" />} />
              <Route
                path="/cards/recent"
                element={holoCards ? <RecentCardsPage onLock={lockNow} /> : <Navigate replace to="/" />}
              />
              <Route
                path="/cards/favorites"
                element={holoCards ? <FavoriteCardsPage onLock={lockNow} /> : <Navigate replace to="/" />}
              />
              <Route
                path="/cards/:creatorId"
                element={holoCards ? <AlbumPage onLock={lockNow} /> : <Navigate replace to="/" />}
              />
              <Route path="/favorites" element={<FavoritesPage onLock={lockNow} />} />
              <Route path="/wallpapers" element={<WallpaperHubPage onLock={lockNow} />} />
              <Route path="/notes" element={<NotesPage onLock={lockNow} />} />
              <Route path="/achievements" element={<AchievementsPage onLock={lockNow} />} />
              <Route path="/artist/:artistId" element={<ArtistPage onLock={lockNow} />} />
              <Route
                path="/artist/:artistId/month/:monthId"
                element={<MonthDetailPage onLock={lockNow} />}
              />
              {/* no settings in safe mode (guard is on the route so typed URLs don't work
                  either) */}
              <Route
                path="/settings"
                element={safe ? <Navigate replace to="/" /> : <SettingsPage onLock={lockNow} />}
              />
            </Routes>
              </div>
            </div>
          </div>
        </div>
        )}
      </ActionsProvider>
    </DataProvider>
  );
}

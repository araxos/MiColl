import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { open } from "@tauri-apps/plugin-dialog";
import { useFileDrop } from "@/lib/fileDrop";
import { getVersion } from "@tauri-apps/api/app";
import { downloadDir } from "@tauri-apps/api/path";
import { listen } from "@tauri-apps/api/event";
import { ProgressModal } from "@/components/ProgressModal";
import { fmtBytes } from "@/components/RewardDetails";
import { INBOX_CHANGED_EVENT } from "@/components/InboxWatcher";
import {
  ChevronLeft,
  FolderPlus,
  FolderOpen,
  RefreshCw,
  Trash2,
  HardDrive,
  Boxes,
  FolderInput,
  Check,
  ChevronDown,
  Activity,
  BellRing,
  CloudUpload,
  Lock,
  Palette,
  Languages,
  Layers,
  Sparkles,
  DatabaseBackup,
  History,
  Eye,
  Keyboard,
  Volume2,
  Info,
  Image as ImageIcon,
  MessageSquare,
  Search,
  RotateCcw,
  Type,
  SquareDashed,
  Square,
  SquareCheck,
  Flame,
  X,
  Smartphone,
  SlidersHorizontal,
  ShieldCheck,
} from "lucide-react";
import { Layout } from "@/components/Layout";
import { Button } from "@/components/ui/Button";
import { Badge } from "@/components/ui/Badge";
import { ImportReviewTree } from "@/components/ImportReviewTree";
import { PlatformSettings } from "@/components/PlatformSettings";
import { ConfirmDialog } from "@/components/ConfirmDialog";
import { TemplatesPanel } from "@/components/TemplatesPanel";
import { ThemeUnlockDialog } from "@/components/ThemeUnlockDialog";
import { SecurityPanel } from "@/components/SecurityPanel";
import { BackupPanel } from "@/components/BackupPanel";
import { HistoryPanel } from "@/components/HistoryPanel";
import { SdPanel } from "@/components/SdPanel";
import { PhonePanel } from "@/components/PhonePanel";
import { ContentPanel } from "@/components/ContentPanel";
import { ShortcutsPanel } from "@/components/ShortcutsPanel";
import { VersionPanel } from "@/components/VersionPanel";
import { FeedbackPanel } from "@/components/FeedbackPanel";
import { LanguagePanel } from "@/components/LanguagePanel";
import { HealthPanel } from "@/components/HealthPanel";
import { useData } from "@/store";
import { useActions } from "@/actions";
import * as api from "@/api/library";
import { ACCENTS, accentUnlocked, applyAccent, getAccent, useAccent, useLicensee, useTrialUntil, isPremium, packOf, packUnlocked, premiumUnlocked, THEME_PACKS, usePackLicence, useVisiblePacks, type AccentDef, type AccentKey } from "@/lib/theme";
import { SALES_OPEN } from "@/lib/sales";
import { cn } from "@/lib/utils";
import { Toggle } from "@/components/ui/Toggle";
import { setHoloCards, useHoloCards } from "@/lib/holoCards";
import { isTauri } from "@/lib/tauri";
import { collectionDir, rootFromPicked } from "@/lib/collection";
import { version as PKG_VERSION } from "../../package.json";
import { useT, useTf, useTp } from "@/lib/i18n";
import {
  getCardFx,
  setCardFx,
  getFxGroup,
  setFxGroup,
  FX_COMMON_GROUPS,
  FX_PREMIUM_GROUPS,
  FX_THEME_ONLY,
  type FxGroup,
} from "@/lib/fx";
import { getHoloFreq, setHoloFreq, HOLO_FREQ_LABELS, type HoloFreq } from "@/lib/holoFreq";
import { getGlassButtons, setGlassButtons } from "@/lib/glassButtons";
import { getTemplateFont, setTemplateFont, useTemplateFont } from "@/lib/templateFont";
import { getClassIconOpacity, setClassIconOpacity } from "@/lib/classIconOpacity";
import {
  CARD_NAME_MAX,
  CARD_NAME_MIN,
  getCardNameSize,
  setCardNameSize,
} from "@/lib/cardNameSize";
import {
  getWallpaper,
  setWallpaper,
  getWallpaperDim,
  setWallpaperDim,
  isWallpaperPreset,
  WALLPAPER_PRESET_PREFIX,
  MAX_DIM,
} from "@/lib/wallpaper";
import { themeWallpapers } from "@/lib/wallpaperPresets";
import { getHideNames, setHideNames } from "@/lib/hideNames";
import { getViewerStartsInGrid, setViewerStartsInGrid } from "@/lib/viewerStart";
import { getCardPlus, setCardPlus } from "@/lib/cardPlus";
import { getCardMeta, setCardMeta } from "@/lib/cardMeta";
import { getTierSort, setTierSort } from "@/lib/tierSort";
import { getRewardTagChips, setRewardTagChips } from "@/lib/rewardTagChips";
import { getShowHidden, setShowHidden } from "@/lib/showHidden";
import { getWindowButtons, setWindowButtons } from "@/lib/windowButtons";
import { getStripCreator, setStripCreator } from "@/lib/stripCreator";
import { getAnimatedBg, setAnimatedBg } from "@/lib/animatedBg";
import { getClassicLuxe, setClassicLuxe, useClassicLuxe } from "@/lib/classicLuxe";
import { getCyberFrame, setCyberFrame } from "@/lib/cyberFrame";
import { getSakuraFrame, setSakuraFrame } from "@/lib/sakuraFrame";
import { getRubyFrame, setRubyFrame } from "@/lib/rubyFrame";
import { getRubyAltLogo, setRubyAltLogo, useRubyAltLogo } from "@/lib/rubyLogo";
import { getIriAltIcon, setIriAltIcon, useIriAltIcon } from "@/lib/iriAltIcon";
import { getIriFrame, setIriFrame } from "@/lib/iriFrame";
import { gpuInfo } from "@/lib/gpuInfo";
import { getOptimizeLargeImages, setOptimizeLargeImages } from "@/lib/optimizeLarge";
import { getPlayGifs, setPlayGifs } from "@/lib/playGifs";
import { coinSoundOn, playCoinClink, setCoinSoundOn } from "@/lib/coinSound";
import { packSoundOn, playPackSample, setPackSoundOn } from "@/lib/packSound";
import { getIdlePause, setIdlePause, type IdlePause } from "@/lib/perf";
import {
  getTileShape,
  resetTileShapes as resetTileShapeStorage,
  setTileShape,
  TILE_SCOPES,
  TILE_SHAPES,
  type TileScope,
  type TileShape,
} from "@/lib/tileShape";
import { useDialogTheme } from "@/lib/dialogTheme";
import { ThemedSelect } from "@/components/ThemedSelect";
import { autoAppIcon, barred, listedAppIcons, setAppIconChoice, useAppIconChoice } from "@/lib/appIcon";
import { useConcise, setConcise } from "@/lib/concise";
import { resetAllWarnings } from "@/lib/warnings";
import { useUpNavigate } from "@/lib/nav";
import { spaceText } from "@/lib/space";
import { useLocation } from "react-router-dom";

/**
 * One settings section: a link in the left rail and a search target.
 * keywords = words users would search for that aren't in the heading
 * ("password" -> Security, "sd card" -> MiSD). Keep them up to date.
 */
interface NavSection {
  id: string;
  label: string;
  Icon: typeof Lock;
  keywords: string;
  /** Sections that only exist in the desktop app. */
  desktopOnly?: boolean;
}

/** The idle pause options. The selected one's hint is shown under the heading. */
const IDLE_PAUSE_OPTIONS: [IdlePause, string, string][] = [
  ["minimized", "When minimized", "Keeps animating behind other windows."],
  ["unfocused", "When not active", "Another window in front, MiColl still on screen."],
  ["inactive", "Both", "Either of the two above — the quietest."],
  ["off", "Never", "Always animate, whatever it costs."],
];

// limit of the thumbnail cache in MB, 0 = unlimited
const THUMB_CACHE_LIMITS: [number, string][] = [
  [250, "250 MB"],
  [500, "500 MB"],
  [1024, "1 GB"],
  [2048, "2 GB"],
  [5120, "5 GB"],
  [0, "Unlimited"],
];

const fmtCacheSize = (b: number) =>
  b < 1024 * 1024 * 1024 ? `${Math.round(b / (1024 * 1024))} MB` : `${(b / (1024 * 1024 * 1024)).toFixed(1)} GB`;

const SECTIONS: NavSection[] = [
  {
    id: "appearance",
    label: "Appearance",
    Icon: Palette,
    keywords:
      "theme accent colour color premium look holo cards packs album collect trading card portrait landscape vertical horizontal upright only sand grain crystal glints classic unlock beta iridescent sakura cyberpunk animation animations motion background wallpaper custom picture image dim darken brightness reset hide creator names card shapes reward tiles tile shape format ratio square card poster banner portrait 4x5 4x6 5x10 10x5 creator page month page app icon taskbar logo colour rose purple blue green yellow overview grid gallery thumbnails tiles open reward folder explorer viewer first picture start mode",
  },
  {
    id: "performance",
    label: "Performance",
    Icon: Activity,
    keywords:
      "performance cpu processor fan noise battery power idle background minimized minimised inactive unfocused animations pause holo frequency glint shimmer webview webview2 usage load lag stutter slow gif gifs play animated optimize optimise large images downscale preview huge resolution graphics gpu renderer driver hardware acceleration thumbnail thumbnails cache disk space storage size limit megabytes gigabytes unlimited software swiftshader webgl frosted buttons blur backdrop glass line seam edge black stripe artifact tray taskbar notification area system close quit hide minimize background running resident autostart startup start with windows boot sign in login",
  },
  {
    id: "content",
    label: "Content",
    Icon: Eye,
    keywords: "sfw nsfw content mode adult blur safe for work",
  },
  {
    id: "sound",
    label: "Sound",
    Icon: Volume2,
    keywords: "sound sounds audio clink coin achievement achievements mute quiet volume noise",
  },
  {
    id: "shortcuts",
    label: "Shortcuts",
    Icon: Keyboard,
    keywords: "shortcut shortcuts hotkey hotkeys keyboard keys key combo ctrl k global search find open",
  },
  {
    id: "platforms",
    label: "Platforms",
    Icon: Layers,
    keywords: "patreon ko-fi kofi gumroad fansly onlyfans release style monthly numbered custom",
  },
  {
    id: "templates",
    label: "Templates",
    Icon: Sparkles,
    keywords: "template verified official total released periods apply import personal log",
    desktopOnly: true,
  },
  {
    id: "library",
    label: "Library",
    Icon: FolderOpen,
    keywords:
      "folder folders add root roots managed collection organize move rescan reindex health missing files clear database warnings reset drop subfolder keep contents inbox downloads download new import automatic",
  },
  {
    id: "history",
    label: "History",
    Icon: History,
    keywords:
      "history log activity protocol deleted delete removed moved move renamed rename merged recycle bin trash where did my files go missing lost undo",
    desktopOnly: true,
  },
  {
    id: "security",
    label: "Security & lock",
    Icon: Lock,
    keywords:
      "password lock unlock auto-lock encryption encrypt decrypt recovery code key privacy screen share sharing stream record recording screenshot capture discord obs hide invisible",
    desktopOnly: true,
  },
  {
    id: "backup",
    label: "Backup DB",
    Icon: DatabaseBackup,
    keywords: "database backup restore snapshot save copy export",
    desktopOnly: true,
  },
  {
    id: "misd",
    label: "MiSD",
    Icon: HardDrive,
    keywords: "sd card external disk drive transport offline preview bring back volume storage space backup mode status",
    desktopOnly: true,
  },
  {
    id: "phone",
    label: "Phone app",
    Icon: Smartphone,
    keywords:
      "phone mobile android app bridge wifi wi-fi wlan lan network qr code pair pairing key connect download companion",
    desktopOnly: true,
  },
  {
    id: "sharing",
    label: "Sharing",
    Icon: CloudUpload,
    keywords: "mega upload cloud phone share send version versions edited edit original newest latest",
    desktopOnly: true,
  },
  {
    id: "feedback",
    label: "Feedback",
    Icon: MessageSquare,
    keywords:
      "feedback bug report idea suggestion contact support anonymous write message error log logs logging crash diagnostics problem",
  },
  {
    id: "language",
    label: "Language",
    Icon: Languages,
    keywords:
      "language languages translate translation translated locale localisation localization region english deutsch german espanol spanish francais french portugues portuguese italiano italian polski polish russian japanese chinese system",
  },
  {
    id: "version",
    label: "Version",
    Icon: Info,
    keywords:
      "about build release update updates updater upgrade install automatic automatically check changelog new latest license licenses third-party open source credits attribution",
  },
];

/** The rail's groups, each with its sections as tabs on top. */
interface NavGroup {
  id: string;
  label: string;
  Icon: typeof Lock;
  sections: string[];
}

const GROUPS: NavGroup[] = [
  { id: "look", label: "Look", Icon: Palette, sections: ["appearance", "performance"] },
  {
    id: "collection",
    label: "Collection",
    Icon: FolderOpen,
    sections: ["library", "content", "platforms", "templates", "history"],
  },
  { id: "safety", label: "Security & data", Icon: ShieldCheck, sections: ["security", "backup"] },
  { id: "devices", label: "Devices & sharing", Icon: Smartphone, sections: ["misd", "phone", "sharing"] },
  {
    id: "general",
    label: "General",
    Icon: SlidersHorizontal,
    sections: ["language", "sound", "shortcuts", "feedback", "version"],
  },
];

const groupOf = (sectionId: string) => GROUPS.find((g) => g.sections.includes(sectionId)) ?? GROUPS[0];

/** The open tab, kept while the app runs. */
const TAB_KEY = "micoll.settingsTab";

export function SettingsPage({ onLock }: { onLock: () => void }) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const upNavigate = useUpNavigate();
  const location = useLocation();
  const { backed, refresh, artists } = useData();
  const { openMenu, showToast } = useActions();
  const [roots, setRoots] = useState<api.RootDto[]>([]);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  const [review, setReview] = useState<api.ImportPlan | null>(null);
  const [source, setSource] = useState("");

  // managed library state
  const [managed, setManaged] = useState(false);
  const [collectionRoot, setCollectionRoot] = useState("");
  const [confirmOrganize, setConfirmOrganize] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  const [confirmCovers, setConfirmCovers] = useState(false);
  const [healthOpen, setHealthOpen] = useState(false);
  // a newly picked collection folder waiting for "move / just switch"
  const [pendingRoot, setPendingRoot] = useState<string | null>(null);

  // appearance
  const [accent, setAccent] = useState<AccentKey>(getAccent());
  // per-accent styles for the tile shape picker
  const dlg = useDialogTheme();
  const [premium, setPremium] = useState(premiumUnlocked());
  /** Who the theme key was issued to (stays visible, makes sharing awkward). */
  const licensee = useLicensee();
  /** A test key says so on the plate. */
  const trialUntil = useTrialUntil();
  /** The same two for the Pyre pack, which has a key of its own. */
  const pyreLicence = usePackLicence("corruptruby");
  const packs = useVisiblePacks();
  const [unlockOpen, setUnlockOpen] = useState(false);
  // which pack the dialog opens on, and if it also takes a key for an unlocked pack
  const [unlockPack, setUnlockPack] = useState(THEME_PACKS[0].id);
  const [unlockAddKey, setUnlockAddKey] = useState(false);
  const openUnlock = (pack = THEME_PACKS[0].id, addKey = false) => {
    setUnlockPack(pack);
    setUnlockAddKey(addKey);
    setUnlockOpen(true);
  };
  // the premium accent clicked while locked, applied right after unlocking
  const [pendingAccent, setPendingAccent] = useState<AccentKey | null>(null);
  const chooseAccent = (key: AccentKey) => {
    if (!accentUnlocked(key)) {
      setPendingAccent(key);
      openUnlock(packOf(key)?.id);
      return;
    }
    setAccent(key);
    applyAccent(key);
  };
  // cyberpunk card frame is in the swatch's right-click menu (only for that theme)
  const [cyberFrame, setCyberFrameOn] = useState(getCyberFrame());
  const [sakuraFrame, setSakuraFrameOn] = useState(getSakuraFrame());
  const [rubyFrame, setRubyFrameOn] = useState(getRubyFrame());
  const rubyAltLogo = useRubyAltLogo();
  const iriAltIcon = useIriAltIcon();
  const [iriFrame, setIriFrameOn] = useState(getIriFrame());
  // template display font, read as hook, the click reads the live value (menu stays open)
  const templateFont = useTemplateFont();
  const accentMenu = (e: React.MouseEvent, key: AccentKey) => {
    // all frames share the same menu
    const frame =
      key === "cyberpunk"
        ? {
            is: cyberFrame,
            read: getCyberFrame,
            write: (v: boolean) => {
              setCyberFrameOn(v);
              setCyberFrame(v);
            },
            info: "Yellow frame with a template, cyan without. Replaces the card's holo effects.",
          }
        : key === "sakura"
          ? {
              is: sakuraFrame,
              read: getSakuraFrame,
              write: (v: boolean) => {
                setSakuraFrameOn(v);
                setSakuraFrame(v);
              },
              info: "Petal-cut cards with a blossom in the notch — deep rose with a template, pale without. Replaces the card's holo effects with silk and drifting petals.",
            }
          : key === "corruptruby"
            ? {
                is: rubyFrame,
                read: getRubyFrame,
                write: (v: boolean) => {
                  setRubyFrameOn(v);
                  setRubyFrame(v);
                },
                info: "Cut-corner cards with chrome shards and corner sigils — neon pink with a template, chrome and crimson without. Replaces the running light.",
              }
          : key === "iridescent"
            ? {
                is: iriFrame,
                read: getIriFrame,
                write: (v: boolean) => {
                  setIriFrameOn(v);
                  setIriFrame(v);
                },
                info: "Liquid-drop cards with a travelling prism rim — full spectrum with a template, pale shell without. Replaces the card's holo effects with drifting caustics.",
              }
            : null;
    // classic themes: "OG - Look" = the plain old background instead of the sand/crystal
    // one (classicLuxe off). One switch for all classic themes, off by default.
    if (!frame) {
      const og = { label: "OG - Look", icon: <SquareCheck className="h-4 w-4" /> };
      const notOg = { label: "OG - Look", icon: <Square className="h-4 w-4" /> };
      const isOg = !getClassicLuxe();
      openMenu(e, [
        {
          ...(isOg ? og : notOg),
          keepOpen: true,
          toggled: isOg ? notOg : og,
          // read the live value, the item can be clicked several times (keepOpen)
          onClick: () => setClassicLuxe(!getClassicLuxe()),
        },
        {
          label: t(
            "The plain MiColl background, without the sand-and-crystal backdrop and the glassy panels. Applies to all classic themes.",
          ),
          info: true,
        },
      ]);
      return;
    }
    // locked themes still show their menu, plus a line that it isn't unlocked yet
    const isLocked = !accentUnlocked(key);
    const on = { label: t("Turn off the card frame"), icon: <SquareDashed className="h-4 w-4" /> };
    const off = { label: t("Card frame on the dashboard"), icon: <SquareDashed className="h-4 w-4" /> };
    // the premium themes each have a display font for template cards
    const hasFace =
      key === "iridescent" || key === "cyberpunk" || key === "sakura" || key === "corruptruby";
    const fontOn = { label: t("Turn off the template font"), icon: <Type className="h-4 w-4" /> };
    const fontOff = { label: t("Template font on card names"), icon: <Type className="h-4 w-4" /> };
    const logoOn = { label: t("Turn off the alternate logo"), icon: <Flame className="h-4 w-4" /> };
    const logoOff = { label: t("Alternate MiColl logo"), icon: <Flame className="h-4 w-4" /> };
    const iriLogoOn = { label: t("Turn off the alternate logo"), icon: <Sparkles className="h-4 w-4" /> };
    const iriLogoOff = { label: t("Alternate MiColl logo"), icon: <Sparkles className="h-4 w-4" /> };
    openMenu(e, [
      {
        ...(frame.is ? on : off),
        keepOpen: true,
        toggled: frame.is ? off : on,
        // read the live value, the item can be clicked several times (keepOpen)
        onClick: () => frame.write(!frame.read()),
      },
      { label: t(frame.info), info: true },
      ...(key === "corruptruby"
        ? [
            {
              ...(rubyAltLogo ? logoOn : logoOff),
              keepOpen: true,
              toggled: rubyAltLogo ? logoOff : logoOn,
              onClick: () => setRubyAltLogo(!getRubyAltLogo()),
            },
            { label: t("Swaps the MiColl logo for a silver flame M."), info: true as const },
          ]
        : []),
      ...(key === "iridescent"
        ? [
            {
              ...(iriAltIcon ? iriLogoOn : iriLogoOff),
              keepOpen: true,
              toggled: iriAltIcon ? iriLogoOff : iriLogoOn,
              onClick: () => setIriAltIcon(!getIriAltIcon()),
            },
            {
              label: t("Swaps the MiColl logo top left for the holo outline M, its colours running through it."),
              info: true as const,
            },
          ]
        : []),
      ...(hasFace
        ? [
            {
              ...(templateFont ? fontOn : fontOff),
              keepOpen: true,
              toggled: templateFont ? fontOff : fontOn,
              onClick: () => setTemplateFont(!getTemplateFont()),
            },
            {
              label:
                key === "iridescent"
                  ? "Creator cards with a template write their name in KDA. Off puts them back in the theme's normal font — and brings the verified check back."
                  : key === "corruptruby"
                    ? "Creator cards with a template write their name in Playfair Display. Off puts them back in the theme's normal font."
                  : key === "sakura"
                    ? "Creator cards write their name in MiColl Petal. Off puts them back in the theme's normal font — and brings the verified check back."
                    : "Creator cards with a template write their name in MiColl Cut. Off puts them back in the theme's normal font — and brings the verified check back.",
              info: true,
            },
          ]
        : []),
      ...(isLocked
        ? [
            {
              label: tf("{name} is locked — these take effect once you unlock the premium themes.", {
                name: t(ACCENTS.find((a) => a.key === key)?.label ?? "This theme"),
              }),
              info: true as const,
            },
          ]
        : []),
    ]);
  };
  const holoCards = useHoloCards();
  const [cardFx, setCardFxOn] = useState(getCardFx());
  const toggleCardFx = (on: boolean) => {
    setCardFxOn(on);
    setCardFx(on);
  };
  // the single effects under "Animations" (click the row, not the switch)
  const [fxOpen, setFxOpen] = useState(false);
  const [holoFreq, setHoloFreqOn] = useState<HoloFreq>(getHoloFreq());
  const changeHoloFreq = (v: HoloFreq) => {
    setHoloFreqOn(v);
    setHoloFreq(v);
  };
  const [nameSize, setNameSizeStep] = useState(getCardNameSize());
  const changeNameSize = (v: number) => {
    setNameSizeStep(v);
    setCardNameSize(v);
  };
  const [classIcons, setClassIconsPct] = useState(getClassIconOpacity());
  const changeClassIcons = (v: number) => {
    setClassIconsPct(v);
    setClassIconOpacity(v);
  };
  const [wallpaper, setWallpaperPath] = useState(getWallpaper());
  const changeWallpaper = (p: string) => {
    setWallpaperPath(p);
    setWallpaper(p);
  };
  const [wallDim, setWallDimPct] = useState(getWallpaperDim());
  const changeWallDim = (v: number) => {
    setWallDimPct(v);
    setWallpaperDim(v);
  };
  /**
   * What the wallpaper dropdown shows. A custom file shows as custom, nothing saved =
   * the theme default, "Shader still" is its own saved choice.
   */
  const themeWalls = themeWallpapers(accent);
  const presetLabel = t(
    !wallpaper
      ? (themeWalls.list.find((p) => p.id === themeWalls.fallback)?.label ?? "Custom picture")
      : (themeWalls.list.find((p) => wallpaper === `${WALLPAPER_PRESET_PREFIX}${p.id}`)?.label ??
          "Custom picture"),
  );

  const pickWallpaper = async () => {
    const picked = await open({
      multiple: false,
      title: t("Choose a wallpaper"),
      filters: [{ name: "Images", extensions: ["jpg", "jpeg", "png", "webp", "avif", "gif", "bmp"] }],
    });
    if (typeof picked === "string") changeWallpaper(picked);
  };
  // or drop a picture on the wallpaper box
  const wallDrop = useFileDrop("image", t("Use as wallpaper"), (p) => changeWallpaper(p[0]), { enabled: backed });
  const [hideNames, setHideNamesOn] = useState(getHideNames());
  // saved as "show +", shown here as "hide", flipped only here
  const [cardPlus, setCardPlusOn] = useState(getCardPlus);
  const toggleHidePlus = (hide: boolean) => {
    setCardPlusOn(!hide);
    setCardPlus(!hide);
  };
  const [tierSort, setTierSortOn] = useState(getTierSort);
  const toggleTierSort = (on: boolean) => {
    setTierSortOn(on);
    setTierSort(on);
  };
  const [tagChips, setTagChipsOn] = useState(getRewardTagChips);
  const toggleTagChips = (on: boolean) => {
    setTagChipsOn(on);
    setRewardTagChips(on);
  };
  const [cardMeta, setCardMetaOn] = useState(getCardMeta);
  const toggleCardMeta = (on: boolean) => {
    setCardMetaOn(on);
    setCardMeta(on);
  };
  const [winButtons, setWinButtonsOn] = useState(getWindowButtons);
  const toggleWinButtons = (one: boolean) => {
    setWinButtonsOn(one ? "one" : "both");
    setWindowButtons(one ? "one" : "both");
  };
  const [showHidden, setShowHiddenOn] = useState(getShowHidden);
  const toggleShowHiddenRow = (on: boolean) => {
    setShowHiddenOn(on);
    setShowHidden(on);
  };
  const hiddenCreators = artists.filter((a) => a.hidden).length;
  const [stripCreator, setStripCreatorOn] = useState(getStripCreator);
  const toggleStripCreator = (on: boolean) => {
    setStripCreatorOn(on);
    setStripCreator(on);
  };
  const toggleHideNames = (on: boolean) => {
    setHideNamesOn(on);
    setHideNames(on);
  };
  const [viewerGrid, setViewerGridOn] = useState(getViewerStartsInGrid);
  const toggleViewerGrid = (on: boolean) => {
    setViewerGridOn(on);
    setViewerStartsInGrid(on);
  };
  const [animatedBg, setAnimatedBgOn] = useState(getAnimatedBg());
  const toggleAnimatedBg = (on: boolean) => {
    setAnimatedBgOn(on);
    setAnimatedBg(on);
  };
  const [optimizeLarge, setOptimizeLargeOn] = useState(getOptimizeLargeImages());
  const toggleOptimizeLarge = (on: boolean) => {
    setOptimizeLargeOn(on);
    setOptimizeLargeImages(on);
  };
  const appIcon = useAppIconChoice();
  // one shape per page type, the dashboard is always 4:6
  const [tileShapes, setTileShapesState] = useState<Record<TileScope, TileShape>>({
    year: getTileShape("year"),
    month: getTileShape("month"),
  });
  const changeTileShape = (scope: TileScope, key: TileShape) => {
    setTileShapesState((s) => ({ ...s, [scope]: key }));
    setTileShape(scope, key);
  };
  const resetTileShapes = () => {
    resetTileShapeStorage();
    setTileShapesState({
      year: getTileShape("year"),
      month: getTileShape("month"),
    });
  };
  const [playGifs, setPlayGifsOn] = useState(getPlayGifs());
  const [coinSound, setCoinSound] = useState(coinSoundOn);
  const toggleCoinSound = (on: boolean) => {
    setCoinSound(on);
    setCoinSoundOn(on);
  };
  const [packSound, setPackSound] = useState(packSoundOn);
  const togglePackSound = (on: boolean) => {
    setPackSound(on);
    setPackSoundOn(on);
  };
  const togglePlayGifs = (on: boolean) => {
    setPlayGifsOn(on);
    setPlayGifs(on);
  };
  // "Keep running in the tray", saved in the DB, the command also adds/removes the tray
  // icon
  const [closeToTray, setCloseToTrayOn] = useState(false);
  useEffect(() => {
    if (!backed) return;
    let alive = true;
    api.getSetting(api.CLOSE_TO_TRAY_KEY)
      .then((v) => alive && setCloseToTrayOn(v === "true"))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [backed]);
  // holo cards only from portrait pictures
  const [cardsUpright, setCardsUpright] = useState(false);
  useEffect(() => {
    if (!backed) return;
    let alive = true;
    api.getSetting(api.CARDS_UPRIGHT_KEY)
      .then((v) => alive && setCardsUpright(v === "true"))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [backed]);
  const toggleCardsUpright = (on: boolean) => {
    setCardsUpright(on);
    api.cardsSetUpright(on).catch(() => setCardsUpright(!on));
  };
  const toggleCloseToTray = (on: boolean) => {
    setCloseToTrayOn(on);
    api.setCloseToTray(on).catch((e) => {
      setCloseToTrayOn(!on); // the tray couldn't be built — don't claim it worked
      setStatus(tf("Couldn’t change the tray option: {error}", { error: String(e) }));
    });
  };
  // the thumbnail cache: how big it is now and its limit (MB, 0 = unlimited)
  const [thumbCache, setThumbCache] = useState<api.ThumbCacheInfo | null>(null);
  useEffect(() => {
    if (!backed) return;
    let alive = true;
    api.thumbCacheInfo()
      .then((v) => alive && setThumbCache(v))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [backed]);
  const changeThumbCacheLimit = (limitMb: number) => {
    const before = thumbCache;
    setThumbCache((c) => c && { ...c, limitMb });
    api.setThumbCacheLimit(limitMb)
      .then((bytes) => setThumbCache({ bytes, limitMb }))
      .catch((e) => {
        setThumbCache(before);
        setStatus(tf("Couldn’t change the cache limit: {error}", { error: String(e) }));
      });
  };
  // "Start with Windows": an entry in the registry, not a setting (Windows reads it)
  const [autostart, setAutostartOn] = useState(false);
  useEffect(() => {
    if (!backed) return;
    let alive = true;
    api.getAutostart()
      .then((v) => alive && setAutostartOn(v))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [backed]);
  const toggleAutostart = (on: boolean) => {
    setAutostartOn(on);
    api.setAutostart(on).catch((e) => {
      setAutostartOn(!on);
      setStatus(tf("Couldn’t change the start with Windows: {error}", { error: String(e) }));
    });
  };
  // which file MEGA uploads by default (saved in the DB)
  const [megaVersion, setMegaVersionOn] = useState<"original" | "newest">("original");
  useEffect(() => {
    if (!backed) return;
    let alive = true;
    api.getSetting(api.MEGA_VERSION_KEY)
      .then((v) => alive && setMegaVersionOn(v === "newest" ? "newest" : "original"))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [backed]);
  const changeMegaVersion = (v: "original" | "newest") => {
    setMegaVersionOn(v);
    api.setSetting(api.MEGA_VERSION_KEY, v).catch(() => {});
  };
  const [glassButtons, setGlassButtonsOn] = useState(getGlassButtons);
  const toggleGlassButtons = (on: boolean) => {
    setGlassButtonsOn(on);
    setGlassButtons(on);
  };
  const [idlePause, setIdlePauseOn] = useState<IdlePause>(getIdlePause);
  const changeIdlePause = (v: IdlePause) => {
    setIdlePauseOn(v);
    setIdlePause(v);
  };
  // read once, the renderer can't change while running
  const gpu = gpuInfo();

  const renderSwatch = (a: AccentDef) => {
    const active = accent === a.key;
    const locked = !accentUnlocked(a.key);
    const fill = a.swatch ?? `linear-gradient(135deg, ${a.from}, ${a.to})`;
    return (
      <button
        key={a.key}
        onClick={() => chooseAccent(a.key)}
        onContextMenu={(e) => accentMenu(e, a.key)}
        title={
          a.key === "corruptruby"
            ? (locked
                ? tf("{name} — premium, unlock with a theme key.", { name: t(a.label) }) + " "
                : "") +
              tf("Right-click {name} for its card frame and template font options", {
                name: t(a.label),
              })
            : a.key === "cyberpunk" || a.key === "sakura" || a.key === "iridescent"
            ? (locked
                ? tf("{name} — premium, unlock with a theme key.", { name: t(a.label) }) + " "
                : "") +
              (a.key === "sakura"
                ? tf("Right-click {name} for its card frame option", { name: t(a.label) })
                : tf("Right-click {name} for its card frame and template font options", {
                    name: t(a.label),
                  }))
            : tf("{name} — right-click for the OG look", { name: t(a.label) })
        }
        className={cn(
          "group relative flex items-center gap-2.5 rounded-xl border px-3 py-2 transition-colors",
          active
            ? "border-white/40 bg-white/10 shadow-lg"
            : irid
              ? "border-white/15 bg-white/10 backdrop-blur-md hover:bg-white/20"
              : "appearance-chip border-zinc-800 bg-zinc-900 micoll-hover",
        )}
        // selected: a light tint of the theme itself
        style={active ? { boxShadow: `0 0 0 1px rgba(255,255,255,0.06), 0 8px 22px -10px ${a.from}` } : undefined}
      >
        {active && (
          <span
            aria-hidden
            className="pointer-events-none absolute inset-0 rounded-xl opacity-20"
            style={{ background: fill }}
          />
        )}
        <span
          className={`relative flex h-6 w-6 items-center justify-center rounded-full shadow-inner ring-1 ring-white/20 ${locked ? "opacity-60 saturate-50" : ""}`}
          style={{ background: fill }}
        >
          {active && <Check className="h-3.5 w-3.5 text-white drop-shadow-[0_1px_2px_rgba(0,0,0,0.8)]" strokeWidth={3} />}
          {locked && <Lock className="h-3 w-3 text-white drop-shadow-[0_1px_2px_rgba(0,0,0,0.9)]" strokeWidth={2.5} />}
        </span>
        {/* cyberpunk font is wider, one size smaller so "Yellow" fits */}
        <span
          className={cn(
            "relative",
            cyber ? "text-xs" : "text-sm",
            active ? "font-medium text-zinc-50" : locked ? "text-zinc-400" : "text-zinc-300",
          )}
        >
          {t(a.label)}
        </span>
      </button>
    );
  };

  const loadRoots = useCallback(async () => {
    if (!backed) return;
    const [r, enabled, root, keep, inbox] = await Promise.all([
      api.listRoots(),
      api.getSetting("managed_enabled"),
      api.getSetting("collection_root"),
      api.getSetting(api.KEEP_FOLDERS_KEY),
      api.getSetting(api.INBOX_FOLDER_KEY),
    ]);
    setRoots(r);
    setManaged(enabled === "true");
    setCollectionRoot(root ?? "");
    setKeepFolders(keep !== "false");
    setInboxFolder(inbox ?? "");
  }, [backed]);

  useEffect(() => {
    void loadRoots();
  }, [loadRoots]);

  // a folder dropped on a reward: keep it as a subfolder (default) or only its contents
  const [keepFolders, setKeepFolders] = useState(true);
  const toggleKeepFolders = async (on: boolean) => {
    setKeepFolders(on);
    await api.setSetting(api.KEEP_FOLDERS_KEY, on ? "true" : "false");
  };

  // the inbox: a folder MiColl looks in for new downloads (InboxWatcher)
  const [inboxFolder, setInboxFolder] = useState("");
  const chooseInbox = async () => {
    const picked = await open({
      directory: true,
      multiple: false,
      title: t("Choose the folder you save your downloads to"),
      defaultPath: inboxFolder || (await downloadDir().catch(() => undefined)),
    });
    if (typeof picked !== "string") return;
    setInboxFolder(picked);
    await api.setSetting(api.INBOX_FOLDER_KEY, picked);
    window.dispatchEvent(new CustomEvent(INBOX_CHANGED_EVENT));
  };
  const clearInbox = async () => {
    setInboxFolder("");
    await api.setSetting(api.INBOX_FOLDER_KEY, "");
  };

  const toggleManaged = async (on: boolean) => {
    setManaged(on);
    await api.setSetting("managed_enabled", on ? "true" : "false");
  };

  const chooseCollectionFolder = async () => {
    const picked = await open({
      directory: true,
      multiple: false,
      title: t("Choose where the MiColl collection should live"),
    });
    if (typeof picked !== "string") return;
    const root = rootFromPicked(picked);
    // first choice (or same folder) -> just save. Changing it asks to move the folder too.
    if (collectionRoot && collectionRoot !== root) {
      setPendingRoot(root);
    } else {
      setCollectionRoot(root);
      await api.setSetting("collection_root", root);
    }
  };

  const copyCollectionPath = async () => {
    try {
      await navigator.clipboard.writeText(collectionDir(collectionRoot));
      showToast({ tone: "success", title: t("Copied to clipboard"), detail: collectionDir(collectionRoot) });
    } catch {
      /* clipboard refused, nothing to say */
    }
  };

  // "Move it here": move the MiColl folder to the new root. To another disk it's a copy
  // that takes a while: a progress window with Stop meanwhile.
  const [moveProgress, setMoveProgress] = useState<api.CollectionMoveProgress | null>(null);
  const doMoveCollection = async () => {
    if (!pendingRoot) return;
    const target = pendingRoot;
    setPendingRoot(null);
    setBusy(true);
    setStatus(null);
    // shown right away: counting a big collection before the copy takes a moment too
    setMoveProgress({ phase: "copy", files: 0, totalFiles: 0, bytes: 0, totalBytes: 0 });
    const unlisten = await listen<api.CollectionMoveProgress>("collection-move-progress", (e) =>
      setMoveProgress(e.payload),
    ).catch(() => null);
    try {
      const r = await api.moveCollection(target);
      setCollectionRoot(r.newRoot);
      await Promise.all([loadRoots(), refresh()]);
      setStatus(
        (r.moved
          ? tf("Moved your collection to {path} ({files} re-linked).", {
              path: collectionDir(r.newRoot),
              files: tp("{n} files", r.images),
            })
          : tf("Collection folder set to {path}.", { path: collectionDir(r.newRoot) })) +
          (r.leftBehind
            ? " " + tf("The old folder {path} couldn’t be removed completely — everything in it is in the new place, delete it yourself.", { path: r.leftBehind })
            : ""),
      );
    } catch (e) {
      setStatus(tf("Error: {error}", { error: String(e) }));
    } finally {
      unlisten?.();
      setMoveProgress(null);
      setBusy(false);
    }
  };

  // "Just switch": only change the setting, files stay
  const doSwitchCollectionOnly = async () => {
    const picked = pendingRoot;
    setPendingRoot(null);
    if (!picked) return;
    setCollectionRoot(picked);
    await api.setSetting("collection_root", picked);
    setStatus(
      tf("Collection folder set to {path}. Existing files were left in place.", { path: collectionDir(picked) }),
    );
  };

  const doOrganize = async () => {
    setBusy(true);
    setStatus(null);
    try {
      const s = await api.organizeCollection();
      // content is in the collection now, the old folders are stale
      await api.clearRoots();
      await Promise.all([loadRoots(), refresh()]);
      setStatus(
        `Organized: moved ${s.moved}, skipped ${s.skipped}` +
          (s.failed ? `, failed ${s.failed} (${s.errors.join("; ")})` : "."),
      );
    } catch (e) {
      setStatus(tf("Error: {error}", { error: String(e) }));
    } finally {
      setBusy(false);
      setConfirmOrganize(false);
    }
  };

  const chooseFolder = async () => {
    const picked = await open({ directory: true, multiple: false, title: t("Choose a folder to import") });
    if (typeof picked !== "string") return;
    setBusy(true);
    setStatus(null);
    try {
      const plan = await api.analyzeImport(picked);
      setSource(picked);
      setReview(plan);
    } catch (e) {
      setStatus(tf("Error: {error}", { error: String(e) }));
    } finally {
      setBusy(false);
    }
  };

  const doImport = async (
    rewards: api.ResolvedReward[],
    opts: { styles: api.StyleChoice[] },
  ) => {
    setBusy(true);
    setStatus(null);
    try {
      await api.importRoom(rewards);
      const s = await api.commitImport(rewards, source, opts.styles);
      if (managed && collectionRoot) {
        // managed mode: move the new content into the collection and remove the old folder
        await api.organizeCollection();
        await api.clearRoots();
      }
      setReview(null);
      await Promise.all([loadRoots(), refresh()]);
      setStatus(
        managed && collectionRoot
          ? tf("Imported & moved {rewards} into your collection.", { rewards: tp("{n} rewards", s.rewards) })
          : s.needsReview
            ? tf("Imported {rewards} across {creators} — {n} still need a platform.", {
                rewards: tp("{n} rewards", s.rewards),
                creators: tp("{n} creators", s.artists),
                n: s.needsReview,
              })
            : tf("Imported {rewards} across {creators}.", {
                rewards: tp("{n} rewards", s.rewards),
                creators: tp("{n} creators", s.artists),
              }),
      );
    } catch (e) {
      setStatus(tf("Error: {error}", { error: String(e) }));
    } finally {
      setBusy(false);
      void api.cardsImportDone().catch(() => {});
    }
  };

  const doRescan = async () => {
    setBusy(true);
    setStatus(null);
    try {
      const s = await api.rescan();
      await refresh();
      setStatus(
        tf("Rescanned: {creators}, {rewards}, {images}.", {
          creators: tp("{n} creators", s.artists),
          rewards: tp("{n} rewards", s.rewards),
          images: tp("{n} images", s.images),
        }),
      );
    } catch (e) {
      setStatus(tf("Error: {error}", { error: String(e) }));
    } finally {
      setBusy(false);
    }
  };

  const doRescanCollection = async () => {
    setBusy(true);
    setStatus(null);
    try {
      const s = await api.rescanCollection();
      await Promise.all([loadRoots(), refresh()]);
      setStatus(
        tf("Rescanned collection: {creators}, {rewards}, {images}.", {
          creators: tp("{n} creators", s.artists),
          rewards: tp("{n} rewards", s.rewards),
          images: tp("{n} images", s.images),
        }),
      );
    } catch (e) {
      setStatus(tf("Error: {error}", { error: String(e) }));
    } finally {
      setBusy(false);
    }
  };

  const doRemove = async (id: number) => {
    setBusy(true);
    try {
      await api.removeRoot(id);
      await Promise.all([loadRoots(), refresh()]);
    } finally {
      setBusy(false);
    }
  };

  const doResetCovers = async () => {
    setBusy(true);
    setStatus(null);
    try {
      const n = await api.resetMissingCovers();
      await refresh();
      setStatus(n > 0 ? t("Missing covers reset.") : t("No missing covers found."));
    } catch (e) {
      setStatus(tf("Error: {error}", { error: String(e) }));
    } finally {
      setBusy(false);
      setConfirmCovers(false);
    }
  };

  const doClear = async () => {
    setBusy(true);
    setStatus(null);
    try {
      await api.clearLibrary();
      await Promise.all([loadRoots(), refresh()]);
      setStatus("Library cleared. Add a folder to import fresh.");
    } catch (e) {
      setStatus(tf("Error: {error}", { error: String(e) }));
    } finally {
      setBusy(false);
      setConfirmClear(false);
    }
  };

  // frosted glass panel for each section
  const glass =
    "settings-glass rounded-2xl border border-white/10 bg-zinc-900/55 p-5 shadow-xl shadow-black/20 backdrop-blur-lg";
  // light frosted inner cards on iridescent
  const irid = accent === "iridescent";
  const sak = accent === "sakura";
  const cyber = accent === "cyberpunk";
  const ruby = accent === "corruptruby";
  /** The license plate per premium theme, basic accents keep the simple chip. */
  const platePremium = irid || sak || cyber || ruby;
  // sliders: iridescent/sakura have their own style, others use the brand color
  const rangeClass =
    accent === "iridescent"
      ? "iri-range"
      : accent === "sakura"
        ? "sak-range"
        : accent === "corruptruby"
          ? "ruby-range"
          : "accent-brand-500";
  // these motion settings only affect premium themes, so they're greyed out on others
  const fxLive = isPremium(accent);
  // classic themes animate too (rising glints), unless the OG look is on
  const classicLuxeOn = useClassicLuxe();
  const bgLive = fxLive || classicLuxeOn;
  const bgHint = t("Not with the OG look (right-click a classic theme)");
  const fxHint = fxLive
    ? undefined
    : t("Only affects the premium themes (sakura, cyberpunk, iridescent)");
  const iriInner = "glass-box border-white/15 bg-white/10 backdrop-blur-md";
  // inner rows: light frosted on iridescent, dark on the others
  const cardInner = cn(
    "rounded-xl border p-4",
    irid ? iriInner : "glass-box border-zinc-800 bg-zinc-900/40",
  );
  /** Empty/hint box: same surface with a dashed border. */
  const iriDashed = "border-white/25 bg-white/5 backdrop-blur-md";
  /** Icon square in a list row (frosted on iridescent). */
  const iriTile = "bg-white/15 text-white ring-1 ring-inset ring-white/20";
  /** Inline <code> (frosted on iridescent, rose glass on sakura, see .sak-code). */
  const codeChip = irid
    ? "rounded bg-white/15 text-white ring-1 ring-inset ring-white/20"
    : sak
      ? "sak-code"
      : ruby
        ? "ruby-code"
        : "rounded bg-zinc-800 text-zinc-200";

  // the premium themes (their search field gets its own glass look)
  const premiumAccent =
    accent === "iridescent" || accent === "sakura" || accent === "cyberpunk" || ruby;
  // "No descriptions" (see lib/concise.ts): data-concise on the page + settings-desc on
  // texts
  const concise = useConcise();
  // the installed version for the box under the quick links (package.json in the browser)
  const [appVersion, setAppVersion] = useState(PKG_VERSION);
  useEffect(() => {
    if (!isTauri()) return;
    getVersion()
      .then(setAppVersion)
      .catch(() => {});
  }, []);

  /* ---- search + quick-links ------------------------------------------ */

  const [query, setQuery] = useState("");
  // every word must match
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const searching = terms.length > 0;
  /** Does the section heading or keywords match? Then the whole section shows. */
  const metaHit = useCallback(
    (id: string) => {
      if (!terms.length) return true;
      const s = SECTIONS.find((x) => x.id === id);
      if (!s) return true;
      // both names, the keywords are English only
      const hay = `${s.label} ${t(s.label)} ${s.keywords}`.toLowerCase();
      return terms.every((t) => hay.includes(t));
    },
    // `terms` is rebuilt each render from `query`; keying on the joined string keeps
    // the callback stable while the query itself doesn't change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [terms.join(" "), t],
  );
  /** Sections that exist right now. */
  const present = SECTIONS.filter((s) => !s.desktopOnly || backed);
  /** Sections with something left to show (filled in below). Empty = not searching. */
  const [shownIds, setShownIds] = useState<string[]>([]);
  const shown = searching ? present.filter((s) => shownIds.includes(s.id)) : present;

  /**
   * Filter down to single settings by the text on screen.
   * The unit is a section's direct child (one setting box). Panels that are a
   * single child (MiSD, Security...) are shown whole.
   * Runs after every render because panels fill in async.
   */
  useEffect(() => {
    const alive: string[] = [];
    for (const s of present) {
      const sec = document.getElementById(s.id);
      if (!sec) continue;
      const units = Array.from(sec.children).filter(
        (el): el is HTMLElement =>
          el instanceof HTMLElement &&
          // heading and intro always stay
          !/^H[12]$/.test(el.tagName) &&
          !(el.tagName === "P" && el.classList.contains("settings-desc")),
      );
      const hits = searching
        ? units.filter((u) => terms.every((t) => (u.textContent ?? "").toLowerCase().includes(t)))
        : units;
      // single settings win, keywords only count when nothing on screen matched
      // (e.g. "gpu" still finds Performance)
      const whole = !searching || (hits.length === 0 && metaHit(s.id));
      for (const u of units) u.hidden = !whole && !hits.includes(u);
      const any = whole || hits.length > 0;
      // not searching: only the open tab (the search shows every hit)
      sec.hidden = !any || (!searching && s.id !== openId);
      if (any) alive.push(s.id);
    }
    // only write when it changed (no dependency list)
    setShownIds((prev) => (prev.join("|") === alive.join("|") ? prev : alive));
  });

  // the open tab. While searching every hit shows and the rail follows the top one on
  // screen
  const [activeId, setActiveIdRaw] = useState<string>(() => {
    try {
      return sessionStorage.getItem(TAB_KEY) ?? "appearance";
    } catch {
      return "appearance";
    }
  });
  const setActiveId = useCallback((id: string) => {
    setActiveIdRaw(id);
    try {
      sessionStorage.setItem(TAB_KEY, id);
    } catch {
      /* ignore */
    }
  }, []);
  // a tab that isn't there (browser, not backed): the first one that is
  const openId = present.some((s) => s.id === activeId) ? activeId : (present[0]?.id ?? "appearance");
  const openGroup = groupOf(openId);
  // the last tab per group, so a group opens where it was left
  const lastTab = useRef<Record<string, string>>({});
  lastTab.current[openGroup.id] = openId;
  const contentRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!searching) return;
    const els = shown
      .map((s) => document.getElementById(s.id))
      .filter((e): e is HTMLElement => !!e);
    if (!els.length) return;
    const io = new IntersectionObserver(
      (entries) => {
        const visible = entries
          .filter((e) => e.isIntersecting)
          .sort((a, b) => a.boundingClientRect.top - b.boundingClientRect.top);
        if (visible[0]) setActiveId(visible[0].target.id);
      },
      // bias toward the top of the viewport
      { rootMargin: "-72px 0px -60% 0px", threshold: 0 },
    );
    els.forEach((e) => io.observe(e));
    return () => io.disconnect();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shown.map((s) => s.id).join(","), backed, searching]);

  const goTo = (id: string) => {
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    setActiveId(id);
    if (searching) {
      document
        .getElementById(id)
        ?.scrollIntoView({ behavior: reduced ? "auto" : "smooth", block: "start" });
      return;
    }
    // another tab starts at the top, with the tabs in view (the page scrolls under the
    // toolbar, so not "above the window" but "above the scroll area")
    requestAnimationFrame(() => contentRef.current?.scrollIntoView({ block: "start" }));
  };
  // a group opens its last tab (or its first)
  const openGroupAt = (g: NavGroup) => {
    const ids = g.sections.filter((id) => shown.some((s) => s.id === id));
    if (!ids.length) return;
    const last = lastTab.current[g.id];
    goTo(searching || !last || !ids.includes(last) ? ids[0] : last);
  };
  /** A rail entry / a tab: the picked one in the accent (same look in both places). */
  const navBtn = (on: boolean) =>
    cn(
      "flex items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-sm transition-colors",
      on
        ? ruby
          ? "ruby-chip ruby-chip--on font-medium"
          : premiumAccent
            ? cn("bg-white/10 font-medium text-zinc-100", sak && "sak-nav-on")
            : // normal themes: the picked one in the accent, not plain grey
              "bg-brand-500/20 font-medium text-brand-50 ring-1 ring-inset ring-brand-300/30 [&>svg]:text-brand-200"
        : premiumAccent
          ? "text-zinc-400 hover:bg-white/5 hover:text-zinc-200"
          : "text-zinc-400 hover:bg-brand-500/10 hover:text-zinc-100",
    );
  // the groups with something to show (all of them, or those with a hit)
  const shownGroups = GROUPS.filter((g) => g.sections.some((id) => shown.some((s) => s.id === id)));
  const tabs = openGroup.sections
    .map((id) => present.find((s) => s.id === id))
    .filter((s): s is NavSection => !!s);

  // /settings#history (top bar button): jump to that section. Again a bit later,
  // the panels above fill in async and push it down
  useEffect(() => {
    const id = location.hash.slice(1);
    if (!id) return;
    const jump = () => {
      document.getElementById(id)?.scrollIntoView({ block: "start" });
      setActiveId(id);
    };
    const raf = requestAnimationFrame(jump);
    const late = window.setTimeout(jump, 400);
    return () => {
      cancelAnimationFrame(raf);
      window.clearTimeout(late);
    };
  }, [location.key, location.hash, backed]);

  // collection tools, each in its own box below Library (as data so search can filter them)
  const tools = [
    { id: "history", node: <HistoryPanel backed={backed} /> },
    { id: "security", node: <SecurityPanel backed={backed} /> },
    { id: "backup", node: <BackupPanel backed={backed} onLock={onLock} /> },
    { id: "misd", node: <SdPanel backed={backed} /> },
    { id: "phone", node: <PhonePanel backed={backed} /> },
  ];
  // the rail's parts: back, the search, the groups (the open one with its tabs), Simple Mode
  const backBtn = (
    <button
      // Back goes to the previous page, the dashboard only if there is none
      onClick={() => upNavigate("/", () => true)}
      title={t("Back")}
      className={cn(navBtn(false), "w-full")}
    >
      <ChevronLeft className="h-4 w-4 shrink-0" />
      <span className="truncate font-medium text-zinc-100">{t("Settings")}</span>
    </button>
  );
  // searches only these settings (Ctrl+K searches the library)
  const searchBox = (
          <div className="relative min-w-0">
            {/* z-10 so the icon isn't covered by the input (backdrop-blur makes it a
                stacking context).
                white only where grey would disappear */}
            <Search
              className={cn(
                "pointer-events-none absolute left-3 top-1/2 z-10 h-4 w-4 -translate-y-1/2",
                irid ? "text-white" : premiumAccent ? "text-zinc-500" : "text-brand-200/80",
              )}
            />
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") setQuery("");
              }}
              placeholder={t("Search settings…")}
              aria-label={t("Search settings")}
              className={cn(
                // no dark drop shadow on iridescent: it drew a thin black edge round the light field
                "h-9 w-full pl-9 pr-8 text-sm text-zinc-100 outline-none transition-colors placeholder:text-white",
                !irid && "shadow-lg shadow-black/20",
                premiumAccent
                  ? accent === "iridescent"
                    ? // frosted like the rail it sits in (a dark field looked like a hole)
                      "rounded-lg border border-white/25 bg-white/15 backdrop-blur-md focus:border-white/50 focus:bg-white/20"
                    : accent === "sakura"
                      ? "rounded-lg border border-[#f9a8d4]/30 bg-zinc-900/50 backdrop-blur-md focus:border-[#f9a8d4]/70"
                      : ruby
                        ? "rounded-lg border border-[#ff7aa8]/50 bg-[#080206]/70 backdrop-blur-md focus:border-[#ffd6e4] focus:shadow-[0_0_10px_#ff1464]"
                        : "rounded-none border border-[#fcee0a]/50 bg-zinc-950/60 backdrop-blur-md focus:border-[#fcee0a]/80"
                  : // normal themes: a lighter glass tinted with the accent instead of near-black
                    "rounded-lg border border-brand-300/30 bg-brand-500/10 shadow-[inset_0_1px_0_rgba(255,255,255,0.07)] backdrop-blur-md placeholder:text-brand-100/70 focus:border-brand-300/60 focus:bg-brand-500/15",
              )}
            />
            {query && (
              <button
                onClick={() => setQuery("")}
                title={t("Clear (Esc)")}
                className={cn(
                  "absolute right-2 top-1/2 -translate-y-1/2 rounded p-1 transition-colors",
                  // white where grey would disappear, hover brightens the plate
                  irid
                    ? "text-white hover:bg-white/15"
                    : "text-zinc-500 hover:bg-white/10 hover:text-zinc-200",
                )}
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>

  );
  const simpleToggle = (
    <label
      className={cn(navBtn(false), "w-full cursor-pointer justify-between")}
      title={t("Simple mode — hide the explanatory text, keep only headings and controls")}
    >
      <span className="truncate">{t("Simple Mode")}</span>
      <Toggle checked={concise} onChange={setConcise} />
    </label>
  );
  // a group, and under the open one its tabs (while searching: the sections with a hit)
  const groupList = shown.length === 0 ? (
    <p className="px-2.5 py-1.5 text-sm text-zinc-500">{t("No matches")}</p>
  ) : (
    <ul className="space-y-0.5">
      {shownGroups.map((g) => {
        const open = openGroup.id === g.id;
        const subs = g.sections
          .map((id) => (searching ? shown : present).find((s) => s.id === id))
          .filter((s): s is NavSection => !!s);
        return (
          <li key={g.id}>
            <button
              onClick={() => openGroupAt(g)}
              title={subs.map((s) => t(s.label)).join(" · ")}
              className={cn("w-full", navBtn(open && subs.length <= 1))}
            >
              <g.Icon className="h-4 w-4 shrink-0" />
              <span className="truncate">{t(g.label)}</span>
            </button>
            {open && subs.length > 1 && (
              <ul className="mb-1 ml-[1.05rem] mt-0.5 space-y-0.5 border-l border-white/10 pl-2">
                {subs.map((s) => (
                  <li key={s.id}>
                    <button onClick={() => goTo(s.id)} className={cn(navBtn(openId === s.id), "w-full py-1")}>
                      <s.Icon className="h-3.5 w-3.5 shrink-0" />
                      <span className="truncate">{t(s.label)}</span>
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </li>
        );
      })}
    </ul>
  );
  const railBox = "settings-rail rounded-2xl border border-white/10 bg-zinc-900/55 p-2 shadow-xl shadow-black/20 backdrop-blur-lg";

  return (
    <Layout onLock={onLock} titleSlot={<span className="font-medium text-zinc-100">{t("Settings")}</span>}>
      {/* data-drop-block: nothing to import into here */}
      <div
        className="settings-body mx-auto max-w-5xl px-6 pb-6 pt-6"
        data-concise={concise ? "1" : undefined}
        data-drop-block=""
      >
        <div className="flex gap-6">
        {/* the rail: everything to get around in one place, it stays while the page
            scrolls. Hidden on narrow windows (the same parts sit on top there). */}
        <div className="sticky top-4 hidden h-fit max-h-[calc(100vh-7rem)] w-56 shrink-0 space-y-3 overflow-y-auto lg:block">
          <nav className={cn(railBox, "space-y-2")}>
            {backBtn}
            {searchBox}
            {groupList}
            <div className="border-t border-white/10 pt-2">{simpleToggle}</div>
          </nav>
          {/* the installed version at a glance, a click opens Version */}
          <button
            onClick={() => goTo("version")}
            title={t("Version")}
            className="settings-version flex w-full items-baseline justify-between gap-2 rounded-2xl border border-white/10 bg-zinc-900/55 px-4 py-3 text-left shadow-xl shadow-black/20 backdrop-blur-lg transition-colors hover:bg-zinc-900/70"
          >
            <span className="settings-title text-sm font-bold tracking-tight text-zinc-50">MiColl</span>
            <span className="font-mono text-xs text-zinc-400">v{appVersion}</span>
          </button>
        </div>

        <div ref={contentRef} className="min-w-0 flex-1 scroll-mt-4 space-y-6">
        {/* narrow window: no rail, its parts on top (the groups, then the open one's tabs) */}
        <div className={cn(railBox, "space-y-2 lg:hidden")}>
          <div className="flex items-center gap-2">
            <div className="w-36 shrink-0">{backBtn}</div>
            <div className="min-w-0 flex-1">{searchBox}</div>
            <div className="w-44 shrink-0">{simpleToggle}</div>
          </div>
          {!searching && (
            <>
              <div className="flex flex-wrap gap-1 border-t border-white/10 pt-2">
                {shownGroups.map((g) => (
                  <button key={g.id} onClick={() => openGroupAt(g)} className={navBtn(openGroup.id === g.id)}>
                    <g.Icon className="h-4 w-4 shrink-0" />
                    <span>{t(g.label)}</span>
                  </button>
                ))}
              </div>
              {tabs.length > 1 && (
                <div className="flex flex-wrap gap-1">
                  {tabs.map((s) => (
                    <button key={s.id} onClick={() => goTo(s.id)} className={navBtn(openId === s.id)}>
                      <s.Icon className="h-4 w-4 shrink-0" />
                      <span>{t(s.label)}</span>
                    </button>
                  ))}
                </div>
              )}
            </>
          )}
        </div>
        {searching && shown.length === 0 && (
          <div className={cn(glass, "text-center text-sm text-zinc-400")}>
            {tf("No settings match “{query}”.", { query: query.trim() })}
          </div>
        )}
        {/* appearance */}
        {(
        <section id="appearance" className={cn(glass, "scroll-mt-4")}>
        <h1 className="flex items-center gap-2 settings-title text-2xl font-bold tracking-tight text-zinc-50">
          <Palette className="h-6 w-6 text-brand-300" />
          {t("Appearance")}
        </h1>
        <p className="settings-desc mt-1 text-sm text-zinc-400">
          {t("Pick an accent color — it recolors the whole app instantly.")}
        </p>
        {/* the basic accents get their own box too, like the pack below */}
        <div className={cn("mt-4 flex flex-wrap gap-3", cardInner, "p-3")}>
          {ACCENTS.filter((a) => a.tier === "basic").map(renderSwatch)}
        </div>
        {/* The premium themes are sold together, so they're one box with their name,
            unlock button and license plate. A second pack would be another box. */}
        {packs.map((pack) => (
        <div
          key={pack.id}
          className={cn(
            "mt-6 rounded-xl border p-3",
            irid
              ? iriInner
              : ruby
                ? "border-[#ff7aa8]/35 bg-[#ff1464]/[0.05]"
                : sak
                  ? "sak-pack"
                  : "border-yellow-300/20 bg-yellow-300/[0.03]",
          )}
        >
        <div className="mb-3">
        <div className="flex items-center gap-3">
          <span
            className={cn(
              "text-xs font-bold uppercase tracking-widest",
              ruby
                ? "text-[#ffd6e4] [text-shadow:0_0_10px_#ff1464]"
                : "text-yellow-300 [text-shadow:0_0_10px_rgba(250,204,21,0.85)]",
            )}
          >
            ✦ {pack.name}
          </span>
          <BetaTag />
          <div
            className={cn(
              "h-px flex-1 bg-gradient-to-r to-transparent",
              ruby ? "from-[#ff7aa8]/60" : "from-yellow-300/40",
            )}
          />
          <button
            // Alt+click: the key box even when this pack is unlocked (a hidden pack's key)
            onClick={(e) => {
              setPendingAccent(null);
              openUnlock(pack.id, e.altKey);
            }}
            className={`rounded-full border px-3 py-1 text-xs transition-colors ${
              packUnlocked(pack.id)
                ? "border-emerald-400/30 text-emerald-300/90 hover:bg-emerald-500/10"
                : "border-yellow-300/40 text-yellow-200 hover:bg-yellow-300/10"
            }`}
          >
            {packUnlocked(pack.id) ? t("Unlocked ✓") : SALES_OPEN ? t("Unlock — $5") : t("Unlock — coming soon")}
          </button>
        </div>
        </div>
        <div className="flex flex-wrap items-stretch gap-3">
          {ACCENTS.filter((a) => pack.accents.includes(a.key)).map(renderSwatch)}
          {(pack === THEME_PACKS[0] ? premium && licensee : pyreLicence) && (
            /* ml-auto puts it at the right end of the row. Square so it reads like a plate,
               not a button. */
            /* iridescent: dark ink plate + pastel sheen on top, otherwise the text was
               unreadable
               over the bright wallpaper */
            <div
              className={cn(
                "ml-auto border border-l-2",
                // one line, each premium theme has its own plate class
                platePremium
                  ? "flex max-w-[22rem] items-center gap-2.5 px-4 py-2.5 backdrop-blur-md"
                  : "flex max-w-[16rem] flex-col justify-center border-white/10 px-3 py-1.5",
                irid && "iri-licence border-white/20",
                sak && "sak-licence border-[#f9a8d4]/30",
                cyber && "cp-licence border-[#fcee0a]/40",
                ruby && "border-[#ff7aa8]/45",
              )}
              // each premium theme: dark ink plate + a wash in its color (the ink keeps the
              // text readable)
              style={
                irid
                  ? {
                      borderLeftColor: "#B5B0E8",
                      // sheen on top, ink below
                      background:
                        "linear-gradient(100deg, rgba(181,176,232,0.20), rgba(156,203,240,0.12) 55%, rgba(255,255,255,0.04)), linear-gradient(rgba(26,22,52,0.70), rgba(26,22,52,0.70))",
                      boxShadow: "inset 0 1px 0 rgba(255,255,255,0.16)",
                    }
                  : sak
                    ? {
                        borderLeftColor: "#F9A8D4",
                        background:
                          "linear-gradient(100deg, rgba(249,168,212,0.22), rgba(255,214,233,0.10) 60%, rgba(255,255,255,0.03)), linear-gradient(rgba(42,20,33,0.72), rgba(42,20,33,0.72))",
                        boxShadow: "inset 0 1px 0 rgba(255,236,245,0.18)",
                      }
                    : ruby
                      ? {
                          borderLeftColor: "#FF1464",
                          background:
                            "linear-gradient(100deg, rgba(255,20,100,0.2), rgba(255,20,100,0.05) 62%, transparent), linear-gradient(rgba(8,2,6,0.82), rgba(8,2,6,0.82))",
                          boxShadow: "0 0 10px rgba(255,20,100,0.4)",
                        }
                    : cyber
                      ? {
                          borderLeftColor: "#FCEE0A",
                          background:
                            "linear-gradient(100deg, rgba(252,238,10,0.14), rgba(0,229,255,0.10) 62%, transparent), linear-gradient(rgba(6,8,14,0.80), rgba(6,8,14,0.80))",
                          boxShadow:
                            "inset 0 0 0 1px rgba(252,238,10,0.14), inset 0 0 8px rgba(0,229,255,0.12)",
                        }
                      : {
                          borderLeftColor: "var(--color-brand-500)",
                          background:
                            "linear-gradient(100deg, color-mix(in srgb, var(--color-brand-500) 16%, transparent), transparent 85%)",
                        }
              }
            >
              <span
                className={cn(
                  "shrink-0 text-[9px] font-semibold uppercase leading-none tracking-[0.18em]",
                  irid
                    ? "text-white/70"
                    : sak
                      ? "text-[#ffd6e8]/80"
                      : ruby
                        ? "text-[#ff7aa8]"
                        : cyber
                          ? "text-[#fcee0a]/80"
                          : "text-zinc-500",
                )}
              >
                {(pack === THEME_PACKS[0] ? trialUntil : pyreLicence?.until)
                  ? tf("Test key — until {date}", {
                      date: (pack === THEME_PACKS[0] ? trialUntil : pyreLicence?.until) ?? "",
                    })
                  : t("Licensed to")}
              </span>
              {/* engraved line between label and name */}
              {platePremium && (
                <span
                  aria-hidden
                  className={cn(
                    "h-3.5 w-px shrink-0",
                    irid
                      ? "bg-white/25"
                      : sak
                        ? "bg-[#ffd6e8]/30"
                        : ruby
                          ? "bg-[#ff7aa8]/45"
                          : "bg-[#fcee0a]/35",
                  )}
                />
              )}
              <span
                className={cn(
                  "truncate font-semibold leading-none",
                  irid
                    ? "text-sm tracking-[0.06em] text-white"
                    : sak || ruby
                      ? "text-sm tracking-[0.06em] text-[#fff2f8]"
                      : cyber
                        ? "font-mono text-sm uppercase tracking-[0.08em] text-[#eaffff]"
                        : "mt-1.5 text-[13px] tracking-wide text-zinc-100",
                )}
              >
                {pack === THEME_PACKS[0] ? licensee : pyreLicence?.buyer}
              </span>
            </div>
          )}
        </div>
        </div>
        ))}
        <div className={cn("mt-4 flex items-center justify-between gap-3", cardInner, !bgLive && "opacity-60")}>
          <div className="min-w-0">
            <h2 className="text-sm font-semibold text-zinc-100">{t("Animated background")}</h2>
            <p className="settings-desc mt-0.5 text-sm text-zinc-400">
              {fxLive
                ? t(
                    "The flowing premium backdrop (iridescent foil, cyberpunk, sakura) is rendered live and can be CPU-heavy without GPU acceleration. Turn it off for a static gradient and lower CPU use.",
                  )
                : t("The crystal glints in the background slowly rise and fade. Turn it off for a still backdrop.")}
              {!bgLive && <span className="text-zinc-500"> {bgHint}.</span>}
            </p>
          </div>
          <Toggle
            checked={animatedBg}
            onChange={toggleAnimatedBg}
            disabled={!bgLive}
            title={bgLive ? undefined : bgHint}
          />
        </div>
        {/* custom wallpaper with a dark veil */}
        <div className={cn("mt-3", cardInner)} {...wallDrop}>
          <div className="flex items-center justify-between gap-3">
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-zinc-100">{t("Wallpaper")}</h2>
              <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                {t(
                  "Use your own picture as the background of the whole app, instead of the theme’s. It stays where it is on disk — MiColl only remembers where to find it.",
                )}
                {!backed && <span className="text-zinc-500"> {t("Picking a file needs the desktop app.")}</span>}
              </p>
            </div>
            <div className="flex shrink-0 items-center gap-2">
              {/* the theme's own stills as a dropdown (our own menu, not a native select) */}
              {themeWalls.list.length > 0 && (
                <button
                  onClick={(e) =>
                    openMenu(
                      e,
                      themeWalls.list.map((p) => {
                        // every preset saves its own id, empty = the theme default
                        const value = `${WALLPAPER_PRESET_PREFIX}${p.id}`;
                        const current =
                          wallpaper === value ||
                          (!wallpaper && p.id === themeWalls.fallback);
                        return {
                          label: t(p.label),
                          hint: current ? "Current" : undefined,
                          icon: current ? (
                            <Check className="h-4 w-4" />
                          ) : (
                            <ImageIcon className="h-4 w-4" />
                          ),
                          onClick: () => changeWallpaper(value),
                        };
                      }),
                    )
                  }
                  title={t(
                    cyber
                      ? "The cyberpunk theme’s own backgrounds"
                      : sak
                        ? "The sakura theme’s own backgrounds"
                        : ruby
                          ? "The Pyre theme’s own backgrounds"
                          : "The iridescent theme’s own backgrounds",
                  )}
                  className={cn(
                    "flex h-9 items-center gap-2 rounded-lg border border-zinc-800 px-3 text-sm font-medium transition-colors",
                    "appearance-chip",
                    dlg.menuRow,
                  )}
                >
                  {presetLabel}
                  <ChevronDown className="h-4 w-4 opacity-70" />
                </button>
              )}
              <Button variant="outline" onClick={() => void pickWallpaper()} disabled={!backed}>
                <ImageIcon className="h-4 w-4" />
                {t("Custom")}
              </Button>
              {/* Reset only for a custom picture */}
              {wallpaper && !isWallpaperPreset(wallpaper) && (
                <Button variant="ghost" onClick={() => changeWallpaper("")} title={t("Back to the theme’s background")}>
                  <X className="h-4 w-4" />
                  {t("Reset")}
                </Button>
              )}
            </div>
          </div>
          {/* the path, only for a custom picture */}
          {wallpaper && !isWallpaperPreset(wallpaper) && (
            <p className="mt-2 truncate font-mono text-xs text-zinc-500" title={wallpaper}>
              {wallpaper}
            </p>
          )}

          <div className="mt-4 flex items-center justify-between gap-3">
            <h2 className="text-sm font-semibold text-zinc-100">{t("Dim")}</h2>
            <span
              className={cn(
                "shrink-0 rounded-md px-2 py-1 text-xs font-medium tabular-nums",
                irid
                  ? "bg-white/15 text-white ring-1 ring-inset ring-white/25"
                  : "bg-zinc-800 text-zinc-200",
              )}
            >
              {wallDim === 0 ? t("Off") : `${wallDim}%`}
            </span>
          </div>
          <p className="settings-desc mt-0.5 text-sm text-zinc-400">
            {tf(
              "Darkens the background so cards and text stay readable over a bright picture. Stops at {max}% — past that there’d be nothing left to see.",
              { max: MAX_DIM },
            )}
          </p>
          <input
            type="range"
            min={0}
            max={MAX_DIM}
            step={5}
            value={wallDim}
            onChange={(e) => changeWallDim(Number(e.target.value))}
            className={cn("mt-3 w-full", rangeClass)}
          />
          <div
            className={cn(
              "flex justify-between text-[10px] font-medium uppercase tracking-wide",
              irid ? "text-white/75" : "text-zinc-600",
            )}
          >
            <span>{t("Off")}</span>
            <span>{t("Subtle")}</span>
            <span>{t("Dark")}</span>
          </div>
        </div>
        <div className={cn("mt-3", cardInner)}>
          <div className="flex items-center justify-between gap-3">
            {/* the row itself opens the single effects, the switch stays the main switch */}
            <button
              type="button"
              onClick={() => setFxOpen((o) => !o)}
              aria-expanded={fxOpen}
              className="group min-w-0 flex-1 cursor-pointer text-left outline-none"
            >
              <h2 className="flex items-center gap-1.5 text-sm font-semibold text-zinc-100">
                {t("Animations")}
                <ChevronDown
                  className={cn(
                    "h-4 w-4 opacity-60 transition-transform group-hover:opacity-100",
                    fxOpen && "rotate-180",
                  )}
                />
              </h2>
              <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                {t(
                  "All decorative motion: card holo, sparkle and glitch, theme shimmer, the glowing pin and SFW dot, and the floating class icons (♥, stars, …) on hover. Click here to turn single effects off. The animated background has its own toggle above.",
                )}
              </p>
            </button>
            <Toggle checked={cardFx} onChange={toggleCardFx} />
          </div>
          {fxOpen && <FxGroupList mainOn={cardFx} />}
        </div>
        <div className={cn("mt-3", cardInner)}>
          <div className="flex items-center justify-between gap-3">
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-zinc-100">{t("Holo cards")}</h2>
              <p className="settings-desc mt-0.5 text-sm text-zinc-400">{t("Every day brings a pack with cards of your pictures. A picture whose card you pulled shines like a trading card. Off: no packs, no album and no holos, and your cards stay saved.")}</p>
            </div>
            <Toggle checked={holoCards} onChange={setHoloCards} />
          </div>
          {holoCards && (
            <div className="mt-4 flex items-center justify-between gap-3">
              <div className="min-w-0">
                <h3 className="text-sm font-semibold text-zinc-100">{t("Only portrait pictures")}</h3>
                <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                  {t("Packs, wishes and the album leave out landscape pictures, square ones stay. Landscape cards you already have are kept.")}
                </p>
              </div>
              <Toggle checked={cardsUpright} onChange={toggleCardsUpright} />
            </div>
          )}
        </div>
        {/* holo frequency moved to Performance */}
        {/* class icon visibility (0% removes it) */}
        <div className={cn("mt-3", cardInner)}>
          <div className="flex items-center justify-between gap-3">
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-zinc-100">{t("Class icons")}</h2>
              <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                {t(
                  "How strongly the class icon (♥, star, …) shows in the corner of a creator card. Lower values let it sit quietly over a busy cover; 0% hides it completely. The class itself is unaffected — sorting, filtering and the right-click menu keep working.",
                )}
              </p>
            </div>
            <span
              className={cn(
                "shrink-0 rounded-md px-2 py-1 text-xs font-medium tabular-nums",
                irid
                  ? "bg-white/15 text-white ring-1 ring-inset ring-white/25"
                  : "bg-zinc-800 text-zinc-200",
              )}
            >
              {classIcons === 0 ? t("Hidden") : `${classIcons}%`}
            </span>
          </div>
          <input
            type="range"
            min={0}
            max={100}
            step={5}
            value={classIcons}
            onChange={(e) => changeClassIcons(Number(e.target.value))}
            className={cn("mt-3 w-full", rangeClass)}
          />
          <div
            className={cn(
              "flex justify-between text-[10px] font-medium uppercase tracking-wide",
              irid ? "text-white/75" : "text-zinc-600",
            )}
          >
            <span>{t("Hidden")}</span>
            <span>{t("Faint")}</span>
            <span>{t("Full")}</span>
          </div>
        </div>
        {/* app icon (taskbar) */}
        <div className={cn("mt-3", cardInner)}>
          <div className="min-w-0">
            <h2 className="text-sm font-semibold text-zinc-100">{t("App icon")}</h2>
            <p className="settings-desc mt-0.5 text-sm text-zinc-400">
              {t(
                "The icon on MiColl’s taskbar button and title bar. Left on “Match theme” it follows the accent, so the taskbar changes colour with the app; pick one to pin it instead. The three premium artworks belong to the premium themes and unlock with them. The pinned shortcut and the installed program keep the icon they were built with — that one isn’t MiColl’s to change while it’s running.",
              )}
            </p>
          </div>
          {/* one row that scrolls sideways, negative margin so the selected glow isn't
              clipped */}
          <div className="-mx-1 mt-3 flex gap-2 overflow-x-auto px-1 pb-1.5">
            {/* the first tile shows what the accent would give */}
            {[{ key: "auto" as const, label: t("Match theme"), url: autoAppIcon().url }, ...listedAppIcons()].map(
              (opt, i) => {
                const on = appIcon === opt.key;
                // premium icons without license: shown but not selectable
                const locked = opt.key !== "auto" && barred(opt);
                return (
                  <button
                    key={opt.key}
                    onClick={() => (locked ? openUnlock() : setAppIconChoice(opt.key))}
                    title={
                      locked
                        ? tf("{name} — unlocks with the premium themes", { name: t(opt.label) })
                        : i === 0
                          ? t("Follow the accent — the icon changes with the theme")
                          : tf("Always use the {name} icon", { name: t(opt.label) })
                    }
                    aria-pressed={on}
                    className={cn(
                      // shrink-0 so the row can scroll
                      "relative flex w-[6.5rem] shrink-0 flex-col items-center gap-1.5 px-2 py-2.5 transition-colors",
                      dlg.field,
                      // selected = colored edge (index.css), the artwork stays readable
                      on ? "pick-on text-white" : cn("appearance-chip", dlg.menuRow),
                    )}
                  >
                    <img
                      src={opt.url}
                      alt=""
                      draggable={false}
                      className={cn(
                        "h-10 w-10 object-contain",
                        i === 0 && "opacity-90",
                        locked && "opacity-40 grayscale",
                      )}
                    />
                    <span
                      className={cn(
                        "flex w-full items-center justify-center gap-1 truncate text-center text-[11px] font-medium",
                        locked && "text-zinc-500",
                      )}
                    >
                      {locked && <Lock className="h-3 w-3 shrink-0" />}
                      {t(opt.label)}
                    </span>
                  </button>
                );
              },
            )}
          </div>
        </div>

        {/* card shape per page type, each button previews the ratio */}
        <div className={cn("mt-3", cardInner)}>
          <div className="flex items-start justify-between gap-3">
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-zinc-100">{t("Card shapes")}</h2>
              <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                {t(
                  "The shape of the reward tiles in each grid. Square fits the most on screen but crops every cover to its middle; the taller shapes keep more of a standing figure, and Banner suits landscape art. Each place is set on its own — a creator page mixes rewards in among year and month cards, so a flatter shape works there while a month page can go tall. The dashboard’s creator cards are always 4 : 6. How wide the cards are stays on Ctrl+wheel over the grid itself.",
                )}
              </p>
            </div>
            <button
              onClick={resetTileShapes}
              title={t("Back to the defaults: Square on a creator page, Poster on a month page")}
              className={cn(
                "appearance-chip flex shrink-0 items-center gap-1.5 px-2.5 py-1.5 text-xs font-medium text-zinc-300 transition-colors",
                dlg.field,
                dlg.menuRow,
              )}
            >
              <RotateCcw className="h-3.5 w-3.5" />
              {t("Reset")}
            </button>
          </div>
          {TILE_SCOPES.map((scope) => (
            <div key={scope.key} className="mt-3">
              <div
                className={cn(
                  "text-[11px] font-semibold uppercase tracking-wide",
                  irid ? "text-white/75" : "text-zinc-400",
                )}
                title={t(scope.hint)}
              >
                {t(scope.label)}
              </div>
              {/* 5 fixed columns, never wrapping */}
              <div className="mt-1.5 grid grid-cols-5 gap-2">
                {TILE_SHAPES.map((s) => {
                  const on = s.key === tileShapes[scope.key];
                  return (
                    <button
                      key={s.key}
                      onClick={() => changeTileShape(scope.key, s.key)}
                      title={t(s.hint)}
                      aria-pressed={on}
                      className={cn(
                        "flex min-w-0 items-center gap-2 px-2.5 py-2 text-left transition-colors",
                        dlg.field,
                        on
                          ? // Iridescent: the colour rides the edge, not the fill
                            // (`.pick-on`) — the same choice the app-icon picker
                            // already made, and for the same reason. A filled
                            // pastel here lands on a pastel wash and the little
                            // ratio preview inside, which is the whole point of the
                            // button, goes with it.
                            irid || ruby
                            ? "pick-on text-white"
                            : (dlg.primary ?? "border-transparent bg-brand-500 text-white")
                          : cn("appearance-chip", dlg.menuRow),
                      )}
                    >
                      <span
                        className={cn(
                          "w-4 shrink-0 rounded-[3px] border",
                          s.aspect,
                          on
                            ? // Unfilled on iridescent: the button is no longer a
                              // solid block, so a dark wash inside the preview would
                              // be the only heavy thing on the row.
                              ruby
                              ? "border-[#ff1464] bg-[#ff1464]/20"
                              : irid
                                ? "border-current bg-white/20"
                                : "border-current bg-black/15"
                            : "border-zinc-500 bg-zinc-700/60",
                        )}
                      />
                      <span className="min-w-0">
                        <span className="block truncate text-[13px] font-semibold">{t(s.label)}</span>
                        <span
                          className={cn(
                            "block text-[11px] tabular-nums",
                            on ? "opacity-70" : "text-zinc-400",
                          )}
                        >
                          {s.ratio}
                        </span>
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>
          ))}
        </div>
        <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
          <div className="min-w-0">
            <h2 className="text-sm font-semibold text-zinc-100">{t("Open rewards in the overview")}</h2>
            <p className="settings-desc mt-0.5 text-sm text-zinc-400">
              {t(
                "Going into a reward shows every file as a tile first — the way Explorer shows a folder — and you pick which one to open. Off by default: a reward opens on its first picture, full size. Either way the viewer’s overview button (or G) switches between the two whenever you like, without changing this.",
              )}
            </p>
          </div>
          <Toggle checked={viewerGrid} onChange={toggleViewerGrid} />
        </div>
        <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
          <div className="min-w-0">
            <h2 className="text-sm font-semibold text-zinc-100">{t("Hide creator names")}</h2>
            <p className="settings-desc mt-0.5 text-sm text-zinc-400">
              {t(
                "Creator cards show no name until you hover over them — handy for discreet browsing or screen-sharing.",
              )}
            </p>
          </div>
          <Toggle checked={hideNames} onChange={toggleHideNames} />
        </div>
        {/* name size on the creator cards, 7 steps, 4 = the tuned size */}
        <div className={cn("mt-3", cardInner)}>
          <div className="flex items-center justify-between gap-3">
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-zinc-100">
                {t("Name size on creator cards")}
              </h2>
              <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                {t(
                  "How big the creator’s name is on the dashboard cards, in seven steps. 4 is the standard size; long names still shrink to fit.",
                )}
              </p>
            </div>
            <span
              className={cn(
                "shrink-0 rounded-md px-2 py-1 text-xs font-medium tabular-nums",
                irid
                  ? "bg-white/15 text-white ring-1 ring-inset ring-white/25"
                  : "bg-zinc-800 text-zinc-200",
              )}
            >
              {nameSize} / {CARD_NAME_MAX}
            </span>
          </div>
          <input
            type="range"
            min={CARD_NAME_MIN}
            max={CARD_NAME_MAX}
            step={1}
            value={nameSize}
            onChange={(e) => changeNameSize(Number(e.target.value))}
            className={cn("mt-3 w-full", rangeClass)}
          />
          <div
            className={cn(
              "flex justify-between text-[10px] font-medium uppercase tracking-wide",
              irid ? "text-white/75" : "text-zinc-600",
            )}
          >
            <span>{t("Very small")}</span>
            <span>{t("Default")}</span>
            <span>{t("Very large")}</span>
          </div>
        </div>
        <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
          <div className="min-w-0">
            <h2 className="text-sm font-semibold text-zinc-100">{t("Hide add button on creator cards")}</h2>
            <p className="settings-desc mt-0.5 text-sm text-zinc-400">
              {t(
                "The plus (“+”) that appears in a card’s corner on hover and opens a folder picker. Turn this on for a cleaner cover — dropping a folder or an archive straight onto the card adds rewards just the same.",
              )}
            </p>
          </div>
          <Toggle checked={!cardPlus} onChange={toggleHidePlus} />
        </div>
        <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
          <div className="min-w-0">
            <h2 className="text-sm font-semibold text-zinc-100">
              {t("Platforms and reward count on cards")}
            </h2>
            <p className="settings-desc mt-0.5 text-sm text-zinc-400">
              {t(
                "The row that slides up under a creator’s name on hover — their platform logos and how many rewards you have. Turn it off to hide it and keep the cover clean; the name then sits a little lower and the shading behind it is lighter. Everything it says is on the creator’s own page anyway.",
              )}
            </p>
          </div>
          <Toggle checked={cardMeta} onChange={toggleCardMeta} />
        </div>
        <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
          <div className="min-w-0">
            <h2 className="text-sm font-semibold text-zinc-100">{t("Sort rewards by tier")}</h2>
            <p className="settings-desc mt-0.5 text-sm text-zinc-400">
              {t(
                "Rewards with a tier move to the front of their month, in the creator’s tier order. Turn it off to keep them in the order they have.",
              )}
            </p>
          </div>
          <Toggle checked={tierSort} onChange={toggleTierSort} />
        </div>
        <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
          <div className="min-w-0">
            <h2 className="text-sm font-semibold text-zinc-100">{t("Show tags on reward cards")}</h2>
            <p className="settings-desc mt-0.5 text-sm text-zinc-400">
              {t("A reward’s tags show as small chips above its title. Turned off, they still work for finding rewards.")}
            </p>
          </div>
          <Toggle checked={tagChips} onChange={toggleTagChips} />
        </div>
        <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
          <div className="min-w-0">
            <h2 className="text-sm font-semibold text-zinc-100">{t("Show hidden creators")}</h2>
            <p className="settings-desc mt-0.5 text-sm text-zinc-400">
              {t(
                "Right-clicking a creator card offers Hide creator, which takes it off the dashboard for good — nothing is deleted, and it stays hidden after a restart. Turn this on to put those cards back in the grid, faded, so you can open them or right-click to bring one back permanently.",
              )}{" "}
              {hiddenCreators === 0
                ? t("Nothing is hidden right now.")
                : tf("{n} creators are hidden.", { n: hiddenCreators })}{" "}
              {t("The same switch sits on the settings gear’s right-click menu.")}
            </p>
          </div>
          <Toggle checked={showHidden} onChange={toggleShowHiddenRow} />
        </div>
        {/* it's visible right above the page */}
        {backed && (
          <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-zinc-100">
                {t("One window button instead of two")}
              </h2>
              <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                {t(
                  "The top right corner carries the two buttons every window has: minimize, then close, each doing what its icon says the moment you click it. Turn this on to fold them into a single button — one click runs your default, a double-click runs the other one, and right-clicking it chooses which way round. Off by default: the combined button has to wait a moment on every click in case a second one follows, and a button that means two things has to be learned first.",
                )}
              </p>
            </div>
            <Toggle checked={winButtons === "one"} onChange={toggleWinButtons} />
          </div>
        )}
        {/* "Optimize large images" and "Play GIFs" moved to Performance */}
        </section>
        )}

        {/* performance */}
        {(
          <section id="performance" className={cn(glass, "scroll-mt-4")}>
            <h1 className="settings-title mb-4 flex items-center gap-2 text-2xl font-bold tracking-tight text-zinc-50">
              <Activity className="h-6 w-6 text-brand-300" />
              {t("Performance")}
            </h1>
            {/* dropdown next to the heading, the selected hint is shown below */}
            <div className={cn("flex items-center justify-between gap-3", cardInner)}>
              <div className="min-w-0">
                <h2 className="text-sm font-semibold text-zinc-100">
                  {t("Pause animations when MiColl is in the background")}
                </h2>
                <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                  {t(
                    "The moving parts — the wallpaper, the card effects, the shimmer — are what keep the window busy, and they cost the same whether or not anyone is watching them. This turns them off while MiColl is out of the way, exactly like the Animations switch under Appearance, and turns them back on the moment you come back. Nothing about how the app looks in use changes.",
                  )}
                </p>
                <p className="mt-1 text-xs text-zinc-500">
                  {t(IDLE_PAUSE_OPTIONS.find(([v]) => v === idlePause)?.[2] ?? "")}
                </p>
              </div>
              <ThemedSelect
                value={idlePause}
                onChange={(v) => changeIdlePause(v as IdlePause)}
                options={IDLE_PAUSE_OPTIONS.map(([value, label]) => ({ value, label: t(label) }))}
                title={t("When to pause the animations")}
                ink="text-zinc-100"
                className={cn("h-9 w-44 shrink-0 px-3 text-sm", dlg.field)}
                minWidth={176}
              />
            </div>

            {/* next to the pause setting, both are about MiColl in the background */}
            {backed && (
              <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
                <div className="min-w-0">
                  <h2 className="text-sm font-semibold text-zinc-100">{t("Keep running in the tray")}</h2>
                  <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                    {t(
                      "The window button at the top right hides MiColl instead of quitting it, and the app keeps running behind a small icon in the notification area — Windows tucks that under the chevron next to the clock unless you drag it out. Click the icon to come back. Right-click it for a menu: add rewards, lock MiColl, jump to a recently opened creator, or quit for real. Off by default: with it off, closing the window ends the program and nothing sits in the tray.",
                    )}
                  </p>
                </div>
                <Toggle checked={closeToTray} onChange={toggleCloseToTray} />
              </div>
            )}
            {backed && (
              <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
                <div className="min-w-0">
                  <h2 className="text-sm font-semibold text-zinc-100">{t("Start with Windows")}</h2>
                  <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                    {t(
                      "MiColl starts when you sign in to Windows: quietly in the tray when “Keep running in the tray” is on, otherwise minimized to the taskbar. Off by default.",
                    )}
                  </p>
                </div>
                <Toggle checked={autostart} onChange={toggleAutostart} />
              </div>
            )}

            <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
              <div className="min-w-0">
                <h2 className="text-sm font-semibold text-zinc-100">{t("Play GIFs")}</h2>
                <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                  {t(
                    "Animated GIFs play and loop — including when a GIF is used as a card cover. A looping GIF is the one animation the pause above can’t reach, so turn this off if your covers are mostly animated. Off shows a still first frame instead.",
                  )}
                </p>
              </div>
              <Toggle checked={playGifs} onChange={togglePlayGifs} />
            </div>

            {/* holo frequency (rarer = quieter fans) */}
            <div className={cn("mt-3", cardInner, !fxLive && "opacity-60")}>
              <div className="flex items-center justify-between gap-3">
                <div className="min-w-0">
                  <h2 className="text-sm font-semibold text-zinc-100">{t("Holo frequency")}</h2>
                  <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                    {t(
                      "How often the iridescent creator cards play their holographic glint. The two lowest levels also freeze the always-on shimmer loops (card borders, month auras, band drift) — that’s the big fan-saver.",
                    )}
                    {!fxLive && <span className="text-zinc-500"> {fxHint}.</span>}
                  </p>
                </div>
                <span
                  className={cn(
                    "shrink-0 rounded-md px-2 py-1 text-xs font-medium",
                    irid
                      ? "bg-white/15 text-white ring-1 ring-inset ring-white/25"
                      : "bg-zinc-800 text-zinc-200",
                  )}
                >
                  {t(HOLO_FREQ_LABELS[holoFreq])}
                </span>
              </div>
              <input
                type="range"
                min={1}
                max={5}
                step={1}
                value={holoFreq}
                onChange={(e) => changeHoloFreq(Number(e.target.value) as HoloFreq)}
                disabled={!fxLive || !cardFx}
                title={fxHint ?? (!cardFx ? t("Animations are turned off under Appearance") : undefined)}
                className={cn("mt-3 w-full disabled:opacity-40", rangeClass)}
              />
              <div
                className={cn(
                  "flex justify-between text-[10px] font-medium uppercase tracking-wide",
                  irid ? "text-white/75" : "text-zinc-600",
                )}
              >
                <span>{t("Rare")}</span>
                <span>{t("Normal")}</span>
                <span>{t("Frequent")}</span>
              </div>
            </div>

            {/* frosted buttons (iridescent only) */}
            {irid && (
              <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
                <div className="min-w-0">
                  <h2 className="text-sm font-semibold text-zinc-100">{t("Frosted buttons")}</h2>
                  <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                    {t(
                      "Blurs the wallpaper behind the small pills (Import folder, + Platform, Break…). Off by default: the bars they sit in are already frosted, and blurring on top of that can draw a thin dark line down a button’s edge — which one, and whether at all, shifts with the window size. Turn it on if you prefer the look and don’t see the line.",
                    )}
                  </p>
                </div>
                <Toggle checked={glassButtons} onChange={toggleGlassButtons} />
              </div>
            )}

            <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
              <div className="min-w-0">
                <h2 className="text-sm font-semibold text-zinc-100">{t("Optimize large images")}</h2>
                <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                  {t(
                    "Very large images (over 3000 px on the long side, e.g. 3000×4500) can make the viewer scroll slowly and load slowly. When on, the viewer shows a lighter downscaled preview of only those images — the original files are never resized or modified.",
                  )}
                </p>
              </div>
              <Toggle checked={optimizeLarge} onChange={toggleOptimizeLarge} />
            </div>

            {backed && thumbCache && (
              <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
                <div className="min-w-0">
                  <h2 className="text-sm font-semibold text-zinc-100">{t("Thumbnail cache")}</h2>
                  <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                    {t(
                      "The small covers in the grids and the viewer’s lighter previews are saved on this PC so they load instantly next time. Over the limit, the ones you haven’t looked at for the longest are deleted and simply made again when you need them. Your own files are never touched, and the covers saved for rewards on a MiSD disk are always kept.",
                    )}
                  </p>
                  <p className="mt-1 text-xs text-zinc-500">
                    {tf("Uses {size} right now.", { size: fmtCacheSize(thumbCache.bytes) })}
                  </p>
                </div>
                <ThemedSelect
                  value={String(thumbCache.limitMb)}
                  onChange={(v) => changeThumbCacheLimit(Number(v))}
                  options={THUMB_CACHE_LIMITS.map(([mb, label]) => ({ value: String(mb), label: t(label) }))}
                  title={t("Limit for the thumbnail cache")}
                  ink="text-zinc-100"
                  className={cn("h-9 w-44 shrink-0 px-3 text-sm", dlg.field)}
                  minWidth={176}
                />
              </div>
            )}

            {/* the renderer (software = shader on the CPU) */}
            <div className={cn("mt-3", cardInner)}>
              <div className="min-w-0">
                <h2 className="text-sm font-semibold text-zinc-100">{t("Graphics")}</h2>
                <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                  {gpu.unavailable ? (
                    <>
                      {t(
                        "This machine gives MiColl no WebGL at all. The iridescent wallpaper and the card holo can’t draw, so they quietly don’t — everything else works normally.",
                      )}
                    </>
                  ) : gpu.software ? (
                    <>
                      <span className="font-medium text-amber-300">
                        {t("No GPU acceleration — drawing in software.")}
                      </span>{" "}
                      {t(
                        "Every effect is being rendered by the processor, which is why MiColl can sit at several percent doing nothing. Turning Animated background off under Appearance is the single biggest saving here; updating the graphics driver is the real fix.",
                      )}
                    </>
                  ) : (
                    <>
                      {t(
                        "The effects are drawn by the graphics card, which is the cheap case. If MiColl still feels heavy, Animated background under Appearance is the largest single cost.",
                      )}
                    </>
                  )}
                </p>
                <p className="mt-1.5 break-words font-mono text-xs text-zinc-500">{gpu.renderer}</p>
              </div>
            </div>
          </section>
        )}

        {/* content mode (SFW/NSFW) */}
        {(
          <section id="content" className={cn(glass, "scroll-mt-4")}>
            <ContentPanel />
          </section>
        )}

        {/* sounds: the clink of a new coin */}
        <section id="sound" className={cn(glass, "scroll-mt-4")}>
          <div className="flex items-center gap-2">
            <Volume2 className="h-6 w-6 text-brand-300" />
            <h1 className="settings-title text-2xl font-bold tracking-tight text-zinc-50">{t("Sound")}</h1>
          </div>
          <div className={cn("mt-5 flex items-center justify-between gap-3", cardInner)}>
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-zinc-100">{t("Coin sound")}</h2>
              <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                {t("A soft clink when you reach a new coin in Achievements.")}{" "}
                <button
                  type="button"
                  onClick={() => playCoinClink(false, true)}
                  className={cn("font-medium underline-offset-2 hover:underline", dlg.accentText)}
                >
                  {t("Play it")}
                </button>
              </p>
            </div>
            <Toggle checked={coinSound} onChange={toggleCoinSound} />
          </div>
          {holoCards && (
            <div className={cn("mt-3 flex items-center justify-between gap-3", cardInner)}>
              <div className="min-w-0">
                <h2 className="text-sm font-semibold text-zinc-100">{t("Pack sounds")}</h2>
                <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                  {t("Quiet sounds when you cut a pack open and turn its cards over, and a chime for gold.")}{" "}
                  <button
                    type="button"
                    onClick={playPackSample}
                    className={cn("font-medium underline-offset-2 hover:underline", dlg.accentText)}
                  >
                    {t("Play it")}
                  </button>
                </p>
              </div>
              <Toggle checked={packSound} onChange={togglePackSound} />
            </div>
          )}
        </section>

        {/* key combos (global search) */}
        <section id="shortcuts" className={cn(glass, "scroll-mt-4")}>
          <ShortcutsPanel />
        </section>

        {(
          <div id="platforms" className="scroll-mt-4">
            <PlatformSettings glass={glass} irid={irid} />
          </div>
        )}

        {backed && (
          <section id="templates" className={cn(glass, "scroll-mt-4")}>
            <TemplatesPanel
              backed={backed}
              managed={managed}
              collectionRoot={collectionRoot}
              onApplied={refresh}
            />
          </section>
        )}

        {(
        <section id="library" className={cn(glass, "scroll-mt-4")}>
        <h1 className="flex items-center gap-2 settings-title text-2xl font-bold tracking-tight text-zinc-50">
          <FolderOpen className="h-6 w-6 text-brand-300" />
          {t("Library")}
        </h1>
        <p className="settings-desc mt-1 text-sm text-zinc-400">
          {managed
            ? t(
                "Managed mode is on — content lives in your MiColl collection. Adding new content moves it into the collection automatically.",
              )
            : t(
                "MiColl reads your folders directly and never moves your files. Point them at any disk — your rewards can live wherever you like.",
              )}
        </p>

        {!backed ? (
          <div className={cn("mt-6 rounded-xl border border-dashed p-6 text-center text-sm", irid ? iriDashed + " text-white/80" : "border-zinc-800 bg-zinc-900/40 text-zinc-400")}>
            {t("Library management runs in the desktop app. Launch MiColl with")}{" "}
            <code className={cn(codeChip, "px-1.5 py-0.5")}>npm run tauri dev</code>
            {/* the space is part of the string (German continues with a comma) */}
            {t(" to add folders and index real content.")}
          </div>
        ) : (
          <>
            <div className="mt-6 flex items-center gap-2">
              {/* only unmanaged mode ("Add folder"), managed mode uses Import folder / drag
                  and drop */}
              {!managed && (
                <Button variant="primary" onClick={chooseFolder} disabled={busy}>
                  <FolderPlus className={`h-4 w-4 ${busy ? "animate-pulse" : ""}`} />
                  {busy ? t("Scanning…") : t("Add folder")}
                </Button>
              )}
              {!managed && (
                <Button variant="outline" onClick={doRescan} disabled={busy || roots.length === 0}>
                  <RefreshCw className={`h-4 w-4 ${busy ? "animate-spin" : ""}`} />
                  {t("Rescan all")}
                </Button>
              )}
              {managed && (
                <Button
                  variant="outline"
                  onClick={doRescanCollection}
                  disabled={busy || !collectionRoot}
                  title={t("Re-index every creator folder in your MiColl collection")}
                >
                  <RefreshCw className={`h-4 w-4 ${busy ? "animate-spin" : ""}`} />
                  {t("Rescan collection")}
                </Button>
              )}
              <Button
                variant="outline"
                onClick={() => setHealthOpen(true)}
                disabled={busy}
                title={t("Find missing files and re-link moved folders")}
              >
                <Activity className="h-4 w-4" />
                {t("Library health")}
              </Button>
              <Button
                variant="outline"
                onClick={async () => {
                  await resetAllWarnings();
                  setStatus("All warnings reset — dismissed prompts will show again.");
                }}
                disabled={busy}
                title={t("Re-enable every “don’t show again” warning")}
              >
                <BellRing className="h-4 w-4" />
                {t("Reset warnings")}
              </Button>
              <Button
                variant="outline"
                onClick={() => setConfirmCovers(true)}
                disabled={busy}
                title={t("Covers whose image file is gone go back to the automatic image")}
              >
                <RotateCcw className="h-4 w-4" />
                {t("Reset missing covers")}
              </Button>
              <Button
                variant="ghost"
                onClick={() => setConfirmClear(true)}
                disabled={busy}
                className="ml-auto text-rose-300 hover:bg-rose-500/10 hover:text-rose-200"
              >
                <Trash2 className="h-4 w-4" />
                {t("Clear library")}
              </Button>
            </div>

            {status && <p className="mt-3 text-sm text-brand-300">{spaceText(status, tf)}</p>}

            <div className={cn("mt-6 flex items-center justify-between gap-3", cardInner)}>
              <div className="min-w-0">
                <h2 className="text-sm font-semibold text-zinc-100">
                  {t("Drop the creator’s name from imported rewards")}
                </h2>
                <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                  {t("Content often arrives named")}{" "}
                  <code className={cn(codeChip, "px-1 py-0.5")}>
                    [Creator] - [Reward]
                  </code>
                  {t(
                    ". MiColl already reads the creator out of that and files the import under them, so the name says it twice. With this on the creator part is removed from the reward name — brackets and the dash joining them included — leaving",
                  )}{" "}
                  <code className={cn(codeChip, "px-1 py-0.5")}>[Reward]</code>
                  {t(
                    ", which is also what the folder ends up called. Off by default: it rewrites the name your files arrived with. Only applies to names that actually repeat the creator, and never leaves a reward without a name.",
                  )}
                </p>
              </div>
              <Toggle checked={stripCreator} onChange={toggleStripCreator} />
            </div>

            {managed ? (
              <div className={cn("mt-5 flex items-start gap-2 rounded-xl border p-4 text-sm", irid ? iriInner + " text-white/80" : "glass-box border-zinc-800 bg-zinc-900/40 text-zinc-400")}>
                <Boxes className="mt-0.5 h-4 w-4 shrink-0 text-zinc-500" />
                <span>
                  {t(
                    "In managed mode there are no separate source folders — everything is stored in your MiColl collection",
                  )}
                  {collectionRoot ? "" : t(" (choose a collection folder below first)")}
                  {t(
                    ". To add content, use Import folder on the dashboard or drop a folder onto the window — either way it’s moved into the collection automatically.",
                  )}
                </span>
              </div>
            ) : (
              <>
                <div className="mt-5 space-y-2">
                  {roots.length === 0 ? (
                    <div className={cn("rounded-xl border border-dashed p-8 text-center text-sm", irid ? iriDashed + " text-white/70" : "border-zinc-800 bg-zinc-900/40 text-zinc-500")}>
                      {t("No library folders yet. Add one to start indexing.")}
                    </div>
                  ) : (
                    roots.map((r) => (
                      <div
                        key={r.id}
                        className={cn("flex items-center gap-3 rounded-xl border p-3", irid ? iriInner : "glass-box border-zinc-800 bg-zinc-900")}
                      >
                        <div className={cn("flex h-9 w-9 shrink-0 items-center justify-center rounded-lg", irid ? iriTile : sak ? "sak-tile" : ruby ? "ruby-tile" : "bg-zinc-800 text-zinc-300")}>
                          <HardDrive className="h-4 w-4" />
                        </div>
                        <div className="min-w-0 flex-1">
                          <div className="truncate text-sm text-zinc-100">{r.path}</div>
                          <div className="mt-0.5">
                            {r.defaultPlatform ? (
                              <Badge tone="brand">{r.defaultPlatform}</Badge>
                            ) : (
                              <Badge tone="amber">{t("platform: ask per folder")}</Badge>
                            )}
                          </div>
                        </div>
                        <Button
                          variant="ghost"
                          size="icon"
                          title={t("Remove from library")}
                          onClick={() => doRemove(r.id)}
                          disabled={busy}
                        >
                          <Trash2 className="h-4 w-4" />
                        </Button>
                      </div>
                    ))
                  )}
                </div>

                <div className={cn("mt-8 flex items-start gap-2 rounded-xl border p-4 text-sm", irid ? iriInner + " text-white/80" : "glass-box border-zinc-800 bg-zinc-900/40 text-zinc-400")}>
                  <FolderOpen className="mt-0.5 h-4 w-4 shrink-0 text-zinc-500" />
                  <span>
                    {t("Tip: pick any folder — a single creator (e.g.")}{" "}
                    <code className={cn(codeChip, "px-1 py-0.5")}>Bonnie</code>
                    {t(
                      ") or a whole library of creators. MiColl detects platform / year / month wherever it can and shows you a review screen to confirm and fill in anything it couldn’t determine.",
                    )}
                  </span>
                </div>
              </>
            )}

            {/* managed collection (optional, off by default) */}
            <div className={cn("glass-box mt-6 rounded-xl border border-zinc-800 bg-zinc-900/40 p-4", irid && iriInner)}>
              <div className="flex items-start gap-3">
                {/* just the icon, no tile behind it */}
                <div className={cn("flex h-9 w-9 shrink-0 items-center justify-center", irid ? "text-white" : "text-zinc-300")}>
                  <Boxes className="h-5 w-5" />
                </div>
                <div className="min-w-0 flex-1">
                  <div className="flex items-center justify-between gap-3">
                    <div className="flex items-center gap-2">
                      <h2 className="text-base font-semibold text-zinc-100">{t("Managed collection")}</h2>
                      <span className="inline-flex items-center rounded-full border border-emerald-500/40 bg-emerald-500/10 px-2 py-0.5 text-xs font-medium text-emerald-300">
                        {t("Recommended")}
                      </span>
                    </div>
                    <Toggle checked={managed} onChange={toggleManaged} />
                  </div>
                  <p className="settings-desc mt-1 text-sm text-zinc-400">
                    <b className="text-zinc-300">{t("Recommended.")}</b>{" "}
                    {t("When on, MiColl keeps your rewards in one tidy collection folder organized as")}{" "}
                    <code className={cn(codeChip, "px-1 py-0.5")}>
                      {t("MiColl / Creator / Platform / Year / Month / Reward")}
                    </code>{" "}
                    {t(
                      "— handy if you’d rather not have files scattered across your PC. You can place it on another disk.",
                    )}
                  </p>

                  {managed && (
                    <div className="mt-4 space-y-3">
                      <div className={cn("glass-box flex items-center gap-2 rounded-lg border border-zinc-800 bg-zinc-950 p-2.5", irid && iriInner)}>
                        <FolderInput className="h-4 w-4 shrink-0 text-zinc-500" />
                        {collectionRoot ? (
                          // the real folder (root\MiColl), a click copies it
                          <button
                            type="button"
                            onClick={() => void copyCollectionPath()}
                            title={t("Click to copy")}
                            className="min-w-0 flex-1 truncate text-left text-sm text-zinc-200 hover:text-zinc-50"
                          >
                            {collectionDir(collectionRoot)}
                          </button>
                        ) : (
                          <span className="min-w-0 flex-1 truncate text-sm text-zinc-500">
                            {t("No collection folder chosen yet")}
                          </span>
                        )}
                        <Button
                          variant="outline"
                          size="sm"
                          onClick={chooseCollectionFolder}
                          disabled={busy}
                        >
                          {collectionRoot ? t("Change…") : t("Choose…")}
                        </Button>
                      </div>
                      <div className="flex items-center justify-between gap-3">
                        <p className="settings-desc text-xs text-zinc-500">
                          {t("Relocates files into the collection (moved, not copied).")}
                        </p>
                        <Button
                          variant="primary"
                          size="sm"
                          disabled={busy || !collectionRoot}
                          onClick={() => setConfirmOrganize(true)}
                        >
                          <FolderInput className="h-4 w-4" />
                          {t("Organize collection now")}
                        </Button>
                      </div>
                    </div>
                  )}
                </div>
              </div>
            </div>

            {/* dropping a folder on a reward */}
            {backed && (
              <div className={cn("glass-box mt-3 rounded-xl border border-zinc-800 bg-zinc-900/40 p-4", irid && iriInner)}>
                <div className="flex items-start justify-between gap-3">
                  <div className="min-w-0">
                    <h2 className="text-base font-semibold text-zinc-100">{t("Keep dropped folders")}</h2>
                    <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                      {t(
                        "A folder you drop on a reward lands inside it as a subfolder, with its name — like copying it in Explorer. Turn off to bring only the files from inside the folder. Loose files and archives always go straight in.",
                      )}
                    </p>
                  </div>
                  <Toggle checked={keepFolders} onChange={(v) => void toggleKeepFolders(v)} />
                </div>
              </div>
            )}

            {/* the inbox: new downloads in a folder are offered for import */}
            {backed && (
              <div className={cn("glass-box mt-3 rounded-xl border border-zinc-800 bg-zinc-900/40 p-4", irid && iriInner)}>
                <h2 className="text-base font-semibold text-zinc-100">{t("Inbox folder")}</h2>
                <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                  {t(
                    "Save your downloads to this folder and MiColl offers to import them — when it starts and whenever you come back to its window. Downloads that aren’t finished yet are left alone.",
                  )}
                </p>
                <div className="mt-3 flex flex-wrap items-center gap-2">
                  {inboxFolder ? (
                    <code className={cn("min-w-0 max-w-full truncate px-2 py-1 text-xs", codeChip)} title={inboxFolder}>
                      {inboxFolder}
                    </code>
                  ) : (
                    <span className="text-xs text-zinc-500">{t("No inbox folder — off")}</span>
                  )}
                  <Button variant="outline" size="sm" onClick={() => void chooseInbox()}>
                    <FolderInput className="h-4 w-4" />
                    {inboxFolder ? t("Change…") : t("Choose…")}
                  </Button>
                  {inboxFolder && (
                    <Button variant="outline" size="sm" onClick={() => void clearInbox()}>
                      <X className="h-4 w-4" />
                      {t("Turn off")}
                    </Button>
                  )}
                </div>
              </div>
            )}

          </>
        )}
        </section>
        )}

        {/* Security, Backup and MiSD each have their own box */}
        {backed &&
          tools.map((t) => (
            <section key={t.id} id={t.id} className={cn(glass, "scroll-mt-4")}>
              {t.node}
            </section>
          ))}

        {/* sharing: original or newest version for MEGA uploads */}
        {backed && (
          <section id="sharing" className={cn(glass, "scroll-mt-4")}>
            <h1 className="flex items-center gap-2 settings-title text-2xl font-bold tracking-tight text-zinc-50">
              <CloudUpload className="h-6 w-6 text-brand-300" />
              {t("Sharing")}
            </h1>
            <div className={cn("mt-5 flex items-center justify-between gap-3", cardInner)}>
              <div className="min-w-0">
                <h2 className="text-sm font-semibold text-zinc-100">{t("MEGA uploads edited images as")}</h2>
                <p className="settings-desc mt-0.5 text-sm text-zinc-400">
                  {t(
                    "When an image has versions from the editor, this picks which file goes up by default — the untouched original, or the newest version. The upload dialog still lets you choose another one each time; images without versions always go up as they are.",
                  )}
                </p>
              </div>
              <ThemedSelect
                value={megaVersion}
                onChange={(v) => changeMegaVersion(v as "original" | "newest")}
                options={[
                  { value: "original", label: t("Original file") },
                  { value: "newest", label: t("Newest version") },
                ]}
                title={t("Which file MEGA uploads by default")}
                ink="text-zinc-100"
                className={cn("h-9 w-44 shrink-0 px-3 text-sm", dlg.field)}
                minWidth={176}
              />
            </div>
          </section>
        )}

        {/* feedback, then version */}
        {(
          <section id="feedback" className={cn(glass, "scroll-mt-4")}>
            <FeedbackPanel />
          </section>
        )}

        {/* language, then version (about the app itself) */}
        {(
          <section id="language" className={cn(glass, "scroll-mt-4")}>
            <LanguagePanel />
          </section>
        )}

        {(
          <section id="version" className={cn(glass, "scroll-mt-4")}>
            <VersionPanel />
          </section>
        )}
        </div>
        </div>
      </div>

      {review && (
        <ImportReviewTree
          plan={review}
          busy={busy}
          sourcePath={source}
          onConfirm={doImport}
          onCancel={() => setReview(null)}
        />
      )}

      {confirmOrganize && (
        <ConfirmDialog
          title={t("Organize collection now?")}
          confirmLabel={t("Move files")}
          busy={busy}
          body={
            <>
              {t("This will")} <b>{t("move")}</b>{" "}
              {t("all indexed reward folders into")}{" "}
              <code className={cn(codeChip, "px-1 py-0.5")}>
                {collectionDir(collectionRoot)}
              </code>
              {t(
                ", arranged as Artist / Platform / Year / Month / Reward. Originals are relocated (not copied), so this isn’t auto-undoable.",
              )}
            </>
          }
          onConfirm={doOrganize}
          onCancel={() => setConfirmOrganize(false)}
        />
      )}

      {moveProgress && (
        <ProgressModal
          title={t("Moving your collection…")}
          detail={
            moveProgress.phase === "copy"
              ? moveProgress.totalFiles === 0
                ? undefined
                : tf("{done} of {total}", {
                  done: fmtBytes(moveProgress.bytes),
                  total: fmtBytes(moveProgress.totalBytes),
                })
              : moveProgress.phase === "check"
                ? t("Checking that every file arrived…")
                : t("Removing the old folder…")
          }
          done={moveProgress.files}
          total={moveProgress.totalFiles}
          note={t("To another disk every file is copied and checked first. Stopping removes the copy, your collection stays where it was.")}
          onCancel={moveProgress.phase === "copy" ? () => void api.cancelMoveCollection() : undefined}
          cancelLabel={t("Stop")}
          cancelPendingLabel={t("Stopping…")}
        />
      )}
      {pendingRoot && (
        <ConfirmDialog
          title={t("Move your collection here?")}
          confirmLabel={t("Move it here")}
          extraLabel={t("Just switch (don’t move)")}
          onExtra={() => void doSwitchCollectionOnly()}
          busy={busy}
          body={
            <>
              {t("Relocate your existing collection from")}{" "}
              <code className={cn(codeChip, "px-1 py-0.5")}>{collectionDir(collectionRoot)}</code>{" "}
              {t("to")}{" "}
              <code className={cn(codeChip, "px-1 py-0.5")}>{collectionDir(pendingRoot)}</code>?
              {t("The whole folder is")} <b>{t("moved")}</b>{" "}
              {t("(not copied) and every file is re-linked. Choose")}{" "}
              <b>{t("Just switch")}</b>{" "}
              {t("to only point new content at the new folder and leave existing files where they are.")}
            </>
          }
          onConfirm={() => void doMoveCollection()}
          onCancel={() => setPendingRoot(null)}
        />
      )}

      {confirmCovers && (
        <ConfirmDialog
          title={t("Reset missing covers?")}
          confirmLabel={t("Reset covers")}
          busy={busy}
          body={t(
            "Creators, months and rewards whose cover image no longer exists go back to the automatic image. Covers on a disk that isn’t connected right now stay as they are. Your files aren’t touched.",
          )}
          onConfirm={() => void doResetCovers()}
          onCancel={() => setConfirmCovers(false)}
        />
      )}

      {confirmClear && (
        <ConfirmDialog
          title={t("Clear the whole library?")}
          confirmLabel={t("Clear everything")}
          busy={busy}
          body={
            <>
              {t("Removes all indexed artists, periods, rewards and library folders from MiColl’s")}{" "}
              {t("database.")} <b>{t("Your files on disk are not touched")}</b>{" "}
              {t("— you can re-add folders afterwards. Useful for clearing out test data.")}
            </>
          }
          onConfirm={doClear}
          onCancel={() => setConfirmClear(false)}
        />
      )}

      {healthOpen && <HealthPanel onClose={() => setHealthOpen(false)} />}

      {unlockOpen && (
        <ThemeUnlockDialog
          initialPack={unlockPack}
          addKey={unlockAddKey}
          onUnlocked={() => {
            setPremium(premiumUnlocked());
            if (pendingAccent && accentUnlocked(pendingAccent)) {
              setAccent(pendingAccent);
              applyAccent(pendingAccent);
            }
          }}
          onClose={() => {
            setUnlockOpen(false);
            setPendingAccent(null);
            // re-sync after unlock / key removal
            setPremium(premiumUnlocked());
            setAccent(getAccent());
          }}
        />
      )}
    </Layout>
  );
}

/**
 * Beta badge next to the premium themes (they're not finished yet).
 * Own tooltip instead of title (same style as the MiSD badge).
 */
function BetaTag() {
  const t = useT();
  const ref = useRef<HTMLSpanElement>(null);
  const [tip, setTip] = useState<{ left: number; top: number } | null>(null);
  const show = () => {
    const r = ref.current?.getBoundingClientRect();
    if (r) setTip({ left: r.left + r.width / 2, top: r.top });
  };
  return (
    <>
      <span
        ref={ref}
        onMouseEnter={show}
        onMouseLeave={() => setTip(null)}
        tabIndex={0}
        onFocus={show}
        onBlur={() => setTip(null)}
        // amber and quieter than the gold "✦ Premium"
        className="cursor-help rounded-full border border-amber-300/40 bg-amber-300/10 px-2 py-0.5 text-[10px] font-bold uppercase tracking-widest text-amber-200 outline-none focus-visible:ring-2 focus-visible:ring-amber-300/60"
      >
        {t("Beta")}
      </span>
      {tip &&
        createPortal(
          <div
            style={{ left: tip.left, top: tip.top - 8 }}
            className="pointer-events-none fixed z-[120] max-w-[22rem] -translate-x-1/2 -translate-y-full rounded-md bg-black/90 px-2.5 py-1.5 text-[11px] font-medium leading-relaxed text-white shadow-lg ring-1 ring-white/15"
          >
            {t(
              "The premium themes are not all at the same stage: they were built one after another, parts of them are still unfinished, and all three keep changing.",
            )}
          </div>,
          document.body,
        )}
    </>
  );
}

/** What each effect group is called and does (Settings → Animations). */
const FX_GROUP_TEXT: Record<FxGroup, { label: string; desc: string }> = {
  tags: {
    label: "Class icons on hover",
    desc: "The ♥, stars and other class icons that fly out when you hover a creator card.",
  },
  covers: {
    label: "Holo covers on hover",
    desc: "The holo of a picture whose card you pulled moves under the mouse. Without it, it just shines.",
  },
  cards: {
    label: "Pin, NEW badge and corners",
    desc: "The glow around pinned cards, the shine on NEW badges and the type corner of a card.",
  },
  sfw: { label: "SFW dot", desc: "The glow of the dot next to the logo while SFW mode is on." },
  logo: {
    label: "Logo",
    desc: "The logo's shimmer or glitch in the top bar, and the breathing mark on an empty dashboard.",
  },
  holo: {
    label: "Card holo and frames",
    desc: "The holographic sheen, sparkles and frame effects on creator and month cards.",
  },
  vhs: {
    label: "VHS effect on cards",
    desc: "The scanlines, light sweep and tape tears on cards with the cyberpunk frame.",
  },
  shimmer: { label: "Theme shimmer", desc: "" },
  editor: {
    label: "Editor loading effects",
    desc: "The theme's animation while the editor works on a picture. The progress still shows.",
  },
};

/** "Theme shimmer" covers different things per premium theme. */
const SHIMMER_DESC: Record<string, string> = {
  iridescent: "The flowing pearl foil on titles, lines, progress bars, the licence and active buttons.",
  sakura: "The blooming switches and the shimmer on progress bars and the licence.",
  cyberpunk: "Flickering lines, switch cells, the licence scan and the Create Card glitch.",
  corruptruby: "The glowing ruby lines and sparks.",
};

/** The premium theme's own look for its section: its font, name and colour. */
const PREMIUM_FX_LOOK: Record<string, { name: string; font: string; title: string }> = {
  iridescent: {
    name: "Iridescent",
    font: '"Iri Unbounded", "Exo 2", sans-serif',
    title: "bg-gradient-to-r from-[#a78bfa] via-[#f0abfc] to-[#5eead4] bg-clip-text text-transparent",
  },
  sakura: { name: "Sakura", font: '"Zen Maru Gothic", sans-serif', title: "text-pink-300" },
  cyberpunk: { name: "Cyberpunk", font: '"Orbitron", sans-serif', title: "text-[#fcee0a]" },
  corruptruby: { name: "Pyre", font: "inherit", title: "text-[#ff4d86]" },
};

/**
 * The single effects under the Animations switch. Every theme's groups first, then the
 * active premium theme's own (in its font). With the main switch off they're greyed out
 * but keep their state, it applies again when the main switch comes back on.
 */
function FxGroupList({ mainOn }: { mainOn: boolean }) {
  const accent = useAccent();
  const irid = accent === "iridescent";
  const t = useT();
  const tf = useTf();
  // re-read after a change (the switches live in lib/fx)
  const [, setV] = useState(0);
  const flip = (g: FxGroup, on: boolean) => {
    setFxGroup(g, accent, on);
    setV((v) => v + 1);
  };
  const look = PREMIUM_FX_LOOK[accent];
  const divider = irid ? "border-white/15" : "border-zinc-800";
  const row = (g: FxGroup, font?: string) => (
    <div key={g} className="flex items-center justify-between gap-3 py-2" style={font ? { fontFamily: font } : undefined}>
      <div className="min-w-0">
        <div className="text-sm text-zinc-200">{t(FX_GROUP_TEXT[g].label)}</div>
        <p className="settings-desc mt-0.5 text-xs text-zinc-500">
          {t(g === "shimmer" ? SHIMMER_DESC[accent] : FX_GROUP_TEXT[g].desc)}
        </p>
      </div>
      <Toggle
        checked={getFxGroup(g, accent)}
        onChange={(on) => flip(g, on)}
        disabled={!mainOn}
        title={mainOn ? undefined : t("Turn on Animations first")}
      />
    </div>
  );
  return (
    <div className={cn("mt-3 border-t pt-2", divider, !mainOn && "opacity-60")}>
      {!mainOn && (
        <p className="py-1 text-xs text-zinc-500">
          {t("Animations are off. Your choices here are kept and apply again when you turn them on.")}
        </p>
      )}
      {FX_COMMON_GROUPS.map((g) => row(g))}
      {look && (
        <div className={cn("mt-2 border-t pt-2", divider)} style={{ fontFamily: look.font }}>
          <div className={cn("inline-block text-[11px] font-semibold uppercase tracking-[0.18em]", look.title)}>
            {tf("Only in {theme}", { theme: look.name })}
          </div>
          {FX_PREMIUM_GROUPS.filter((g) => (FX_THEME_ONLY[g] ?? accent) === accent).map((g) =>
            row(g, look.font),
          )}
        </div>
      )}
    </div>
  );
}

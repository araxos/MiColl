import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { motion, Reorder, useDragControls } from "framer-motion";
import { confirm, open } from "@tauri-apps/plugin-dialog";
import {
  Plus,
  Trash2,
  X,
  Save,
  Minus,
  ChevronDown,
  ChevronRight,
  Image as ImageIcon,
  ArrowDownUp,
  BadgeCheck,
  Coffee,
  Sparkles,
  Hash,
  Tag as TagIcon,
  Crown,
  AlertTriangle,
  CalendarPlus,
  GripVertical,
} from "lucide-react";
import { Button } from "@/components/ui/Button";
import { ConfirmDialog } from "@/components/ConfirmDialog";
import { COVER_DROP_EVENT, type CoverDropDetail } from "@/components/DropZone";
import { ThemedSelect } from "@/components/ThemedSelect";
import { useAccent } from "@/lib/theme";
import { useDialogTheme } from "@/lib/dialogTheme";
import { isTauri } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useT, useTf, useTp, useMonthsShort } from "@/lib/i18n";
import { customMonthNames, customYearNames, sortCustomMonths, uniqueNames } from "@/lib/customOrder";
import { saveTemplateWindowBounds, takeTemplatePayload, TEMPLATES_SAVED } from "@/lib/templateWindow";
import { dismissSplash } from "@/lib/splash";
import { NameCombo } from "@/components/NameCombo";
import { CREATOR_TYPES, creatorTypeDefs } from "@/lib/creatorTypes";
import { PLATFORMS } from "@/lib/platforms";
import { isMiscPlatform } from "@/lib/platformRegistry";
import { platformKey } from "@/lib/tier";
import { useData } from "@/store";
import { useActions } from "@/actions";
import * as api from "@/api/library";
import { type Artist, type ArtistLink, ownRewards } from "@/types";

/* ---- editor working model -------------------------------------------- */

let _uid = 0;
const uid = () => `e${++_uid}`;

interface EReward {
  title: string;
  /** kept from older templates, no field for it anymore */
  category: string;
  /** an extra: lies in the month, isn't one of its rewards */
  extra: boolean;
}
interface EPeriod {
  id: string;
  year: string; // "" = no year, on a custom platform the year's name
  month: string; // "" = whole year / Misc, on a custom platform the card's name
  span: string; // consecutive months covered (>=1)
  skipped: boolean; // artist break — no rewards
  verified: boolean; // verify just this period (needs the code unlocked)
  cover: string; // inline month cover (data URL), "" = none
  tier: string; // the month's tier, "" = none
  count: string;
  named: boolean;
  rewards: EReward[];
  /** a named card in a dated year ("Videos", month 13+): its name, only to show it */
  cardName?: string;
}
interface EPlatform {
  id: string;
  name: string;
  /** no field anymore (the links say it), kept so a saved template doesn't lose it */
  url: string;
  verified: boolean; // verify every period on this platform (code unlocked)
  custom: boolean; // own names instead of year and month
  /** the platform's tiers in the creator's order (lowest first) */
  tiers: string[];
  /** the tier new months get ("" = none), one of tiers */
  tier: string;
  periods: EPeriod[];
}

/** New months start with name fields instead of a count (the editor's switch). */
const NAMES_KEY = "micoll.templateNamesDefault";
/** "Start from" → Blank template, while the "replace?" question is open. */
const BLANK = "__blank__";
const blankReward = (): EReward => ({ title: "", category: "", extra: false });

/** A new row. year is passed in so it continues from the last one (see lastYear). */
const blankPeriod = (year = String(new Date().getFullYear()), named = false): EPeriod => ({
  id: uid(),
  year,
  month: "",
  span: "1",
  skipped: false,
  verified: false,
  cover: "",
  tier: "",
  count: "1",
  named,
  rewards: named ? [blankReward()] : [],
});

/**
 * The month a new row of this year gets: the one after the newest it has, else the first
 * gap. An empty year starts at this month (this year) or January. "" = not a dated year
 * (the row stays a whole year), null = all 12 months are taken.
 */
/** The months (1–12) a year's rows take, a release over several months takes them all. */
function usedMonths(periods: EPeriod[], year: string): Set<number> {
  const y = year.trim();
  const used = new Set<number>();
  for (const pr of periods) {
    if (pr.year.trim() !== y) continue;
    const m = Number(pr.month);
    if (!(m >= 1 && m <= 12)) continue;
    const span = Math.max(1, Number(pr.span) || 1);
    for (let k = m; k < m + span && k <= 12; k++) used.add(k);
  }
  return used;
}

function freeMonth(periods: EPeriod[], year: string): string | null {
  const y = year.trim();
  if (!/^\d{4}$/.test(y)) return "";
  const used = usedMonths(periods, y);
  if (used.size === 0) {
    const now = new Date();
    return String(Number(y) === now.getFullYear() ? now.getMonth() + 1 : 1);
  }
  const newest = Math.max(...used);
  if (newest < 12) return String(newest + 1);
  for (let k = 1; k <= 12; k++) if (!used.has(k)) return String(k);
  return null;
}

/**
 * Put a new dated row where it belongs (newest first): before the first row that is
 * older. The other rows keep their order.
 */
function insertDated(periods: EPeriod[], pr: EPeriod): EPeriod[] {
  const at = periods.findIndex((x) => periodOrder(x) < periodOrder(pr));
  return at < 0 ? [...periods, pr] : [...periods.slice(0, at), pr, ...periods.slice(at)];
}

const blankPlatform = (name = "Patreon", year?: string, named = false): EPlatform => {
  const pr = blankPeriod(year, named);
  return {
    id: uid(),
    name,
    url: "",
    verified: false,
    custom: false,
    tiers: [],
    tier: "",
    periods: [{ ...pr, month: freeMonth([], pr.year) ?? "" }],
  };
};

/** Sort key for a period: newest first, undated at the bottom. */
const periodOrder = (pr: EPeriod): number => {
  if (!pr.year.trim()) return -Infinity;
  return Number(pr.year) * 100 + (pr.month.trim() ? Number(pr.month) : 0);
};
const sortPeriods = (arr: EPeriod[]): EPeriod[] =>
  [...arr].sort((a, b) => periodOrder(b) - periodOrder(a));

/** Short label for a period (drop target caption). */
const periodChip = (pr: EPeriod, t: (s: string) => string, custom = false): string => {
  if (pr.skipped) return t("Break");
  if (!pr.year.trim()) return t("Any");
  if (!pr.month.trim()) return pr.year;
  if (custom) {
    const named = `${pr.year} › ${pr.month}`;
    return Number(pr.span) > 1 ? `${named} ×${pr.span}` : named;
  }
  const base = `${pr.year}-${String(Number(pr.month)).padStart(2, "0")}`;
  return Number(pr.span) > 1 ? `${base} ×${pr.span}` : base;
};

/** The rewards a row counts (extras don't). */
const rowTotal = (pr: EPeriod): number =>
  pr.skipped
    ? 0
    : pr.named
      ? pr.rewards.filter((r) => !r.extra).length
      : Math.max(0, Number(pr.count) || 0);

/** Year group of a period. Undated rows get their own group. */
const yearKey = (pr: EPeriod): string => (pr.year.trim() ? pr.year.trim() : "—");

/** Split a platform's periods into year groups (the rows keep their order). */
function groupByYear(periods: EPeriod[]): { year: string; periods: EPeriod[] }[] {
  const out: { year: string; periods: EPeriod[] }[] = [];
  const at = new Map<string, { year: string; periods: EPeriod[] }>();
  for (const pr of periods) {
    const k = yearKey(pr);
    let g = at.get(k);
    if (!g) {
      g = { year: k, periods: [] };
      at.set(k, g);
      out.push(g);
    }
    g.periods.push(pr);
  }
  return out;
}

/** Build the editor model from an indexed artist: its months with their rewards' names. */
function fromArtist(a: Artist): {
  name: string;
  kind: string | null;
  links: ArtistLink[];
  platforms: EPlatform[];
} {
  return {
    name: a.name,
    kind: a.kind ?? null,
    links: a.links?.length ? a.links.map((l) => ({ ...l })) : [],
    platforms: a.platforms.map((p) => {
      const custom = p.releaseStyle === "custom";
      // the creator's tiers on this platform in their order, then ones only months have
      const used = p.months.map((m) => (m.skipped ? "" : (m.tier ?? "").trim())).filter(Boolean);
      const tiers = uniqueNames([
        ...(a.tierList ?? []).filter((e) => e.platform && platformKey(e.platform) === platformKey(p.name)).map((e) => e.name),
        ...used,
      ]);
      // new months get the tier most months have
      const counts = new Map<string, number>();
      for (const u of used) counts.set(u.toLowerCase(), (counts.get(u.toLowerCase()) ?? 0) + 1);
      const top = [...counts.entries()].sort((x, y) => y[1] - x[1])[0]?.[0];
      return {
        id: uid(),
        name: p.name,
        url: a.links?.find((l) => l.label.toLowerCase() === p.name.toLowerCase())?.url ?? "",
        verified: false,
        custom,
        tiers,
        tier: top ? (tiers.find((x) => x.toLowerCase() === top) ?? "") : "",
        // custom rows stay in their order, applying makes the names in that order
        periods: (custom ? (rows: EPeriod[]) => rows : sortPeriods)(
          (custom ? sortCustomMonths(p.months) : p.months).map((m) => {
            // only the creator's own rewards (no borrowed collabs), extras marked
            const own = ownRewards(m);
            const rewards: EReward[] = m.skipped
              ? []
              : own.map((r) => ({ title: r.title, category: r.category ?? "", extra: !!r.isExtra }));
            return {
              id: uid(),
              year: m.yearName ?? (m.year != null ? String(m.year) : ""),
              month: !custom
                ? m.month != null
                  ? String(m.month)
                  : ""
                : m.month == null
                  ? ""
                  : m.month > 12
                    ? (m.plainLabel ?? m.label)
                    : String(m.month).padStart(2, "0"),
              span: String(m.span ?? 1),
              skipped: !!m.skipped,
              verified: false,
              cover: "",
              tier: m.tier ?? "",
              count: String(own.filter((r) => !r.isExtra).length),
              named: rewards.length > 0,
              rewards,
              ...(!custom && m.month != null && m.month > 12 ? { cardName: m.plainLabel ?? m.label } : {}),
            };
          }),
        ),
      };
    }),
  };
}

/* ---- component ------------------------------------------------------- */

/** Unwrap a signed file to its template JSON, plain JSON passes through. */
function unwrapSigned(json: string): string {
  try {
    const o = JSON.parse(json) as Record<string, unknown>;
    if (o && typeof o === "object" && "micollSigned" in o && typeof o.payload === "string") {
      const bin = atob(o.payload);
      return new TextDecoder().decode(Uint8Array.from(bin, (c) => c.charCodeAt(0)));
    }
  } catch {
    /* let the normal parser handle the error */
  }
  return json;
}

/** Build the editor model from an existing template's JSON. */
function fromRaw(json: string) {
  const o = JSON.parse(unwrapSigned(json)) as Record<string, unknown>;
  const a = (o.artist ?? {}) as Record<string, unknown>;
  const rawPlatforms = (o.platforms ?? []) as Record<string, unknown>[];
  const platforms: EPlatform[] = rawPlatforms.map((p) => {
    const rawPeriods = (p.periods ?? []) as Record<string, unknown>[];
    const custom = rawPeriods.some((pr) => typeof pr.yearName === "string" && pr.yearName.trim());
    return {
      id: uid(),
      name: typeof p.name === "string" ? p.name : "",
      url: typeof p.url === "string" ? p.url : "",
      verified: !!p.verified,
      custom,
      tiers: Array.isArray(p.tiers)
        ? uniqueNames((p.tiers as unknown[]).filter((x): x is string => typeof x === "string").map((x) => x.trim()))
        : [],
      tier: typeof p.tier === "string" ? p.tier.trim() : "",
      periods: (custom ? (rows: EPeriod[]) => rows : sortPeriods)(
        rawPeriods.map((pr) => {
          const rewards = Array.isArray(pr.rewards) ? (pr.rewards as Record<string, unknown>[]) : [];
          const named = rewards.length > 0;
          return {
            id: uid(),
            year: typeof pr.yearName === "string" ? pr.yearName : pr.year != null ? String(pr.year) : "",
            month: typeof pr.monthName === "string" ? pr.monthName : pr.month != null ? String(pr.month) : "",
            span: String((pr.span as number) ?? 1),
            skipped: !!pr.skipped,
            verified: !!pr.verified,
            cover: typeof pr.cover === "string" ? pr.cover : "",
            tier: typeof pr.tier === "string" ? pr.tier : "",
            count: String((pr.count as number) ?? (named ? rewards.filter((r) => !r.extra).length : 1)),
            named,
            rewards: named
              ? rewards.map((r) => ({
                  title: typeof r.title === "string" ? r.title : "",
                  category: typeof r.category === "string" ? r.category : "",
                  extra: !!r.extra,
                }))
              : [],
          };
        }),
      ),
    };
  });
  const links = Array.isArray(a.links)
    ? (a.links as Record<string, unknown>[]).map((l) => ({
        label: typeof l.label === "string" ? l.label : "",
        url: typeof l.url === "string" ? l.url : "",
      }))
    : [];
  return {
    name: typeof a.name === "string" ? a.name : "",
    label: typeof o.label === "string" ? o.label : "",
    kind: typeof a.type === "string" ? a.type : null,
    links,
    platforms: platforms.length ? platforms : [blankPlatform()],
    masterVerified: !!o.verified,
  };
}

/**
 * The editor in its own window (?template=<id>): the template to edit waits in
 * localStorage. A save tells the main window, which reloads its list.
 */
export function TemplateEditorWindow({ id }: { id: string }) {
  const payload = useMemo(() => takeTemplatePayload(id), [id]);
  // the start logo is for the app: the editor shows right away
  useEffect(() => dismissSplash(), []);
  // remember where the window is, it opens there next time
  useEffect(() => {
    let timer: number | undefined;
    const offs: (() => void)[] = [];
    let alive = true;
    void import("@tauri-apps/api/window").then(async ({ getCurrentWindow }) => {
      const win = getCurrentWindow();
      const keep = () => {
        window.clearTimeout(timer);
        timer = window.setTimeout(async () => {
          try {
            // not minimized (far off screen) or maximized: that's no size to come back to
            if ((await win.isMinimized()) || (await win.isMaximized())) return;
            const scale = await win.scaleFactor();
            const pos = (await win.outerPosition()).toLogical(scale);
            const size = (await win.innerSize()).toLogical(scale);
            saveTemplateWindowBounds({ x: pos.x, y: pos.y, w: size.width, h: size.height });
          } catch {
            /* ignore */
          }
        }, 500);
      };
      const a = await win.onMoved(keep);
      const b = await win.onResized(keep);
      if (alive) offs.push(a, b);
      else {
        a();
        b();
      }
    });
    return () => {
      alive = false;
      window.clearTimeout(timer);
      offs.forEach((f) => f());
    };
  }, []);
  return (
    <TemplateEditor
      windowed
      initial={payload ?? undefined}
      onClose={() => {
        void import("@tauri-apps/api/window").then(({ getCurrentWindow }) => getCurrentWindow().close());
      }}
      onSaved={async (msg) => {
        const { emit } = await import("@tauri-apps/api/event");
        await emit(TEMPLATES_SAVED, { msg });
      }}
    />
  );
}

export function TemplateEditor({
  onClose,
  onSaved,
  initial,
  windowed = false,
}: {
  onClose: () => void;
  onSaved: (msg: string) => void | Promise<void>;
  /**
   * If set, the editor opens with this template.
   * fileName lets a rename replace the file instead of making a copy.
   */
  initial?: { raw: string; fileName?: string };
  /** In its own window: it fills it and has the window's buttons. */
  windowed?: boolean;
}) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const months = useMonthsShort();
  const dlg = useDialogTheme();
  const { artists } = useData();
  const { showToast } = useActions();
  const [sourceId, setSourceId] = useState("");
  const [name, setName] = useState("");
  const [label, setLabel] = useState("");
  const [kind, setKind] = useState<string | null>(null);
  const [links, setLinks] = useState<ArtistLink[]>([]);
  const [namesDefault, setNamesDefault] = useState(() => {
    try {
      return localStorage.getItem(NAMES_KEY) === "1";
    } catch {
      return false;
    }
  });
  const [platforms, setPlatforms] = useState<EPlatform[]>(() => [blankPlatform(undefined, undefined, namesDefault)]);
  const [canSign, setCanSign] = useState(false);
  const [signChecked, setSignChecked] = useState(false);
  const [masterVerified, setMasterVerified] = useState(true);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  // year for new periods: the last typed one (updated by the year inputs)
  const [lastYear, setLastYear] = useState(String(new Date().getFullYear()));
  // collapsed year groups (platformId:year), only view state
  const [folded, setFolded] = useState<Set<string>>(() => new Set());
  // months with their details open (new ones open right away)
  const [openRows, setOpenRows] = useState<Set<string>>(() => new Set(platforms.flatMap((p) => p.periods.map((pr) => pr.id))));
  // the cover slot a picture is dragged over (own window only)
  const [dropKey, setDropKey] = useState<string | null>(null);
  // "close without saving?"
  const [asking, setAsking] = useState(false);
  // a month twice: "save anyway?" (it can't be applied until it's fixed)
  const [problem, setProblem] = useState<string | null>(null);
  // "Start from" a creator over what was already typed: asks first
  const [pendingSource, setPendingSource] = useState<string | null>(null);
  // platforms whose tier list is unfolded
  const [tiersOpen, setTiersOpen] = useState<Set<string>>(() => new Set());
  // "Add year": the platform and the year being typed
  const [yearAdd, setYearAdd] = useState<{ pid: string; year: string } | null>(null);
  const toggleFold = (key: string) =>
    setFolded((prev) => {
      const next = new Set(prev);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  const toggleRow = (id: string) =>
    setOpenRows((prev) => {
      const next = new Set(prev);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  const setNamesDefaultSaved = (on: boolean) => {
    setNamesDefault(on);
    try {
      if (on) localStorage.setItem(NAMES_KEY, "1");
      else localStorage.removeItem(NAMES_KEY);
    } catch {
      /* ignore */
    }
  };

  /**
   * A new month row, open so it can be filled in. On a dated platform it takes the
   * year's next free month; null (and a warning) when the year has all 12 already.
   */
  const newPeriod = (p: EPlatform, year: string): EPeriod | null => {
    const pr = { ...blankPeriod(year, namesDefault), tier: p.tier };
    if (!p.custom) {
      const month = freeMonth(p.periods, year);
      if (month === null) {
        showToast({
          tone: "warn",
          title: tf("{year} already has all 12 months", { year: year.trim() }),
          detail: t("A 13th month can’t be added. Add it to another year, or change one of the months."),
        });
        return null;
      }
      pr.month = month;
    }
    setOpenRows((s) => new Set(s).add(pr.id));
    return pr;
  };

  // verified mode only where the signing key is installed (owner's PC),
  // saving then signs the file. Everyone else makes personal logs.
  useEffect(() => {
    api
      .canSign()
      .then(setCanSign)
      .catch(() => setCanSign(false))
      .finally(() => setSignChecked(true));
  }, []);
  const unlocked = canSign;

  // keep the latest onClose for the window/key handlers
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  // lock the page behind the editor (<main> scrolls, not <body>), not in its own window
  useEffect(() => {
    if (windowed) return;
    const scroller = document.querySelector<HTMLElement>("main");
    const prevMain = scroller?.style.overflow ?? "";
    const prevBody = document.body.style.overflow;
    if (scroller) scroller.style.overflow = "hidden";
    document.body.style.overflow = "hidden";
    return () => {
      if (scroller) scroller.style.overflow = prevMain;
      document.body.style.overflow = prevBody;
    };
  }, [windowed]);

  // several creator types possible, kind is a comma separated string
  const activeKindKeys = creatorTypeDefs(kind).map((d) => d.key);
  const toggleKind = (key: string) => {
    const next = activeKindKeys.includes(key)
      ? activeKindKeys.filter((k) => k !== key)
      : [...activeKindKeys, key];
    setKind(next.length ? next.join(", ") : null);
  };

  // editing a template: fill the model from its JSON
  const [ready, setReady] = useState(!initial);
  useEffect(() => {
    if (!initial) return;
    try {
      const m = fromRaw(initial.raw);
      setName(m.name);
      setLabel(m.label);
      setKind(m.kind);
      setLinks(m.links);
      setPlatforms(m.platforms);
      // continue from the template's last year
      const newest = m.platforms.flatMap((p) => (p.custom ? [] : p.periods)).find((pr) => pr.year.trim());
      if (newest) setLastYear(newest.year.trim());
      // verified state is kept, but only survives saving where it can be re-signed
      setMasterVerified(m.masterVerified);
    } catch {
      /* ignore broken JSON */
    }
    setReady(true);
  }, [initial]);

  const today = useMemo(() => new Date().toISOString().slice(0, 10), []);

  const loadFrom = (id: string) => {
    setSourceId(id);
    // "Blank template": everything the last start brought (or was typed) goes
    if (!id) {
      setName("");
      setLabel("");
      setKind(null);
      setLinks([]);
      setPlatforms([blankPlatform(undefined, undefined, namesDefault)]);
      setOpenRows(new Set());
      setTiersOpen(new Set());
      setLastYear(String(new Date().getFullYear()));
      return;
    }
    const a = artists.find((x) => x.id === id);
    if (!a) return;
    const m = fromArtist(a);
    setName(m.name);
    setKind(m.kind);
    setLinks(m.links);
    setPlatforms(m.platforms.length ? m.platforms : [blankPlatform(undefined, undefined, namesDefault)]);
    setOpenRows(new Set());
    const newest = m.platforms.flatMap((p) => (p.custom ? [] : p.periods)).find((pr) => pr.year.trim());
    if (newest) setLastYear(newest.year.trim());
  };

  /* --- changes --- */
  const patchPlatform = (pid: string, patch: Partial<EPlatform>) =>
    setPlatforms((ps) => ps.map((p) => (p.id === pid ? { ...p, ...patch } : p)));
  const patchPeriod = (pid: string, prid: string, patch: Partial<EPeriod>) =>
    setPlatforms((ps) =>
      ps.map((p) =>
        p.id !== pid
          ? p
          : { ...p, periods: p.periods.map((pr) => (pr.id === prid ? { ...pr, ...patch } : pr)) },
      ),
    );
  // sort periods newest first (manual, so rows don't jump while typing)
  const sortPlatformPeriods = (pid: string) =>
    setPlatforms((ps) => ps.map((p) => (p.id === pid ? { ...p, periods: sortPeriods(p.periods) } : p)));

  // the library's creator of this template (same name)
  const libraryArtist = () => artists.find((x) => x.name.trim().toLowerCase() === name.trim().toLowerCase());
  // the names to offer: the creator's on that platform, then the template's own rows
  const libraryMonths = (p: EPlatform) => {
    const plat = libraryArtist()?.platforms.find((x) => x.name.trim().toLowerCase() === p.name.trim().toLowerCase());
    return plat?.releaseStyle === "custom" ? plat.months : [];
  };
  const yearNames = (p: EPlatform) =>
    uniqueNames([...customYearNames(libraryMonths(p)), ...p.periods.map((pr) => pr.year)]);
  const monthNames = (p: EPlatform, year: string) => {
    const want = year.trim().toLowerCase();
    const here = p.periods.filter((pr) => pr.year.trim().toLowerCase() === want);
    return uniqueNames([
      ...customMonthNames(libraryMonths(p), year),
      ...here.map((pr) => pr.month),
      ...p.periods.map((pr) => pr.month),
    ]);
  };
  // tiers to offer: the creator's on this platform, then the ones used here
  const tierNames = (p: EPlatform) => {
    const plat = p.name.trim().toLowerCase();
    const own = (libraryArtist()?.tierList ?? [])
      .filter((x) => !x.platform || x.platform.trim().toLowerCase() === plat)
      .map((x) => x.name);
    return uniqueNames([...p.tiers, ...own, ...platforms.flatMap((q) => q.periods.map((pr) => pr.tier))]);
  };

  // own names <-> dates: real dates carry over, words can't be a date
  const setPlatformCustom = (p: EPlatform, custom: boolean) =>
    patchPlatform(p.id, {
      custom,
      periods: p.periods.map((pr) => {
        if (custom) {
          return { ...pr, month: pr.month.trim() ? pr.month.trim().padStart(2, "0") : "" };
        }
        const dated = /^\d{4}$/.test(pr.year.trim());
        const month = Number(pr.month);
        return {
          ...pr,
          year: dated ? pr.year.trim() : "",
          month: dated && month >= 1 && month <= 12 ? String(month) : "",
        };
      }),
    });

  // a month's rewards: a count, or their names
  const setNamed = (pid: string, pr: EPeriod, named: boolean) =>
    patchPeriod(pid, pr.id, {
      named,
      rewards:
        named && pr.rewards.length === 0
          ? Array.from({ length: Math.max(1, Number(pr.count) || 1) }, blankReward)
          : pr.rewards,
      // back to a count: the names say how many
      count: !named && pr.rewards.some((r) => r.title.trim())
        ? String(pr.rewards.filter((r) => r.title.trim() && !r.extra).length)
        : pr.count,
    });

  // pick a month cover -> saved inline (data URL)
  const pickCover = async (pid: string, prid: string) => {
    const picked = await open({
      multiple: false,
      title: t("Choose a cover image for this month"),
      filters: [{ name: "Image", extensions: ["png", "jpg", "jpeg", "webp", "gif"] }],
    });
    if (typeof picked !== "string") return;
    void setCoverFromPath(pid, prid, picked);
  };

  const setCoverFromPath = async (pid: string, prid: string, path: string) => {
    try {
      // downscaled, full images made templates huge
      const dataUrl = await api.getThumbnail(path, api.TEMPLATE_COVER_PX);
      patchPeriod(pid, prid, { cover: dataUrl });
    } catch {
      /* ignore unreadable image */
    }
  };

  // drop a picture on a cover slot. In the app window DropZone re-emits drops on
  // data-drop-cover elements with the platformId:periodId key
  useEffect(() => {
    const onCoverDrop = (e: Event) => {
      const { key, path } = (e as CustomEvent<CoverDropDetail>).detail ?? {};
      if (!key || !path) return;
      const [pid, prid] = key.split(":");
      if (!pid || !prid) return;
      void setCoverFromPath(pid, prid, path);
    };
    window.addEventListener(COVER_DROP_EVENT, onCoverDrop);
    return () => window.removeEventListener(COVER_DROP_EVENT, onCoverDrop);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // own window: no DropZone there, the window takes the drops itself (only on a cover)
  useEffect(() => {
    if (!windowed || !isTauri()) return;
    const IMAGE_RE = /\.(png|jpe?g|webp|gif|bmp|avif)$/i;
    const keyAt = (pos: { x: number; y: number }): string | null => {
      const dpr = window.devicePixelRatio || 1;
      const el = document.elementFromPoint(pos.x / dpr, pos.y / dpr) as HTMLElement | null;
      return el?.closest<HTMLElement>("[data-drop-cover]")?.dataset.dropCover ?? null;
    };
    let unlisten: (() => void) | undefined;
    let alive = true;
    void import("@tauri-apps/api/webview").then(({ getCurrentWebview }) =>
      getCurrentWebview()
        .onDragDropEvent((event) => {
          const p = event.payload;
          if (p.type === "enter" || p.type === "over") setDropKey(keyAt(p.position));
          else if (p.type === "leave") setDropKey(null);
          else if (p.type === "drop") {
            setDropKey(null);
            const key = keyAt(p.position);
            const img = p.paths?.find((f) => IMAGE_RE.test(f));
            if (!key || !img) return;
            window.dispatchEvent(new CustomEvent(COVER_DROP_EVENT, { detail: { key, path: img } }));
          }
        })
        .then((u) => {
          if (alive) unlisten = u;
          else u();
        }),
    );
    return () => {
      alive = false;
      unlisten?.();
    };
  }, [windowed]);

  /* --- save --- */
  const buildJson = (): string => {
    const verified = unlocked && masterVerified;
    const obj: Record<string, unknown> = {
      micollTemplate: 1,
      ...(label.trim() ? { label: label.trim() } : {}),
      verified,
      artist: {
        name: name.trim(),
        ...(kind ? { type: kind } : {}),
        links: links
          .filter((l) => l.url.trim())
          .map((l) => ({ label: l.label.trim(), url: l.url.trim() })),
      },
      platforms: platforms
        .filter((p) => p.name.trim())
        .map((p) => ({
          name: p.name.trim(),
          ...(p.url.trim() ? { url: p.url.trim() } : {}),
          ...(unlocked && p.verified ? { verified: true } : {}),
          ...(p.tiers.length ? { tiers: p.tiers } : {}),
          ...(p.tier.trim() ? { tier: p.tier.trim() } : {}),
          periods: p.periods.map((pr) => {
            const o: Record<string, unknown> = {};
            if (p.custom) {
              if (pr.year.trim()) o.yearName = pr.year.trim();
              if (pr.year.trim() && pr.month.trim()) o.monthName = pr.month.trim();
            } else {
              if (pr.year.trim()) o.year = Number(pr.year);
              if (pr.month.trim()) o.month = Number(pr.month);
            }
            const span = Math.max(1, Number(pr.span) || 1);
            if (span > 1) o.span = span;
            if (unlocked && pr.verified) o.verified = true;
            if (pr.cover) o.cover = pr.cover;
            if (pr.skipped) {
              o.skipped = true; // a break — no rewards
              return o;
            }
            if (pr.tier.trim()) o.tier = pr.tier.trim();
            if (pr.named && pr.rewards.some((r) => r.title.trim())) {
              o.rewards = pr.rewards
                .filter((r) => r.title.trim())
                .map((r) => ({
                  title: r.title.trim(),
                  ...(r.category.trim() ? { category: r.category.trim() } : {}),
                  ...(r.extra ? { extra: true } : {}),
                }));
            } else {
              o.count = Math.max(0, Number(pr.count) || 0);
            }
            return o;
          }),
        })),
      meta: { version: "1.0.0", author: "self", updated: today },
    };
    return JSON.stringify(obj, null, 2);
  };

  // unsaved changes: the template now against how it opened
  const json = buildJson();
  const jsonRef = useRef(json);
  jsonRef.current = json;
  const baseline = useRef<string | null>(null);
  useEffect(() => {
    if (ready && signChecked && baseline.current === null) baseline.current = jsonRef.current;
  }, [ready, signChecked]);
  const isDirty = () => baseline.current !== null && jsonRef.current !== baseline.current;
  // for the dot in the title (re-rendered on every change anyway)
  const dirty = baseline.current !== null && json !== baseline.current;

  // closing for real (after saving, or nothing to lose)
  const closing = useRef(false);
  const closeNow = () => {
    closing.current = true;
    onCloseRef.current();
  };
  const requestClose = () => {
    if (busy) return;
    if (isDirty()) setAsking(true);
    else closeNow();
  };
  const requestCloseRef = useRef(requestClose);
  requestCloseRef.current = requestClose;

  // own window: Alt+F4 and the taskbar's close ask too
  useEffect(() => {
    if (!windowed || !isTauri()) return;
    let unlisten: (() => void) | undefined;
    let alive = true;
    void import("@tauri-apps/api/window").then(({ getCurrentWindow }) =>
      getCurrentWindow()
        .onCloseRequested((e) => {
          if (closing.current || !isDirty()) return;
          e.preventDefault();
          setAsking(true);
        })
        .then((u) => {
          if (alive) unlisten = u;
          else u();
        }),
    );
    return () => {
      alive = false;
      unlisten?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [windowed]);

  // Esc: closes the question, else asks to close the editor. Ctrl+S saves.
  // (An open list swallows its Esc itself, see ThemedSelect / NameCombo.)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "s") {
        e.preventDefault();
        if (!asking && !problem && !pendingSource) void saveRef.current();
        return;
      }
      if (e.key !== "Escape" || e.defaultPrevented) return;
      if (problem) setProblem(null);
      else if (pendingSource) setPendingSource(null);
      else if (asking) setAsking(false);
      else if (yearAdd) setYearAdd(null);
      else requestCloseRef.current();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [asking, problem, pendingSource, yearAdd]);

  const minimize = () =>
    void import("@tauri-apps/api/window").then(({ getCurrentWindow }) => getCurrentWindow().minimize());

  /**
   * Save. false = it didn't (a missing name, an error …), the editor stays open. anyway:
   * the user said save it even with a problem (a month twice), to fix it later.
   */
  const save = async (anyway = false): Promise<boolean> => {
    if (!name.trim()) {
      setErr(t("Please enter a creator name."));
      return false;
    }
    if (platforms.some((p) => isMiscPlatform(p.name))) {
      setErr(t("“Misc” can’t be a platform."));
      return false;
    }
    // a template that can't be applied yet: ask before saving it like that
    let why: string | null = null;
    try {
      why = await api.templateProblem(buildJson());
    } catch (e) {
      setErr(`${e}`);
      return false;
    }
    if (why && !anyway) {
      setProblem(why);
      return false;
    }
    // only verified templates need a signature, personal logs stay plain JSON
    const wantsVerified =
      unlocked &&
      (masterVerified || platforms.some((p) => p.verified || p.periods.some((pr) => pr.verified)));
    if (wantsVerified) {
      const covers = platforms.reduce((n, p) => n + p.periods.filter((pr) => pr.cover).length, 0);
      if (covers > 0) {
        // verified templates get shared, so no inline covers (paywalled artwork)
        const ok = await confirm(
          tf("This verified template embeds {covers}, which will be distributed with the file.", {
            covers: tp("{n} inline cover images", covers),
          }) +
            "\n\n" +
            t("Use only public/promo images as covers — never artwork from paywalled rewards.") +
            "\n\n" +
            t("Sign and save anyway?"),
          { title: t("Covers ship with the template"), kind: "warning" },
        );
        if (!ok) return false;
      }
    }
    setBusy(true);
    setErr(null);
    try {
      let out = buildJson();
      if (wantsVerified) out = await api.signTemplate(out);
      const saved = await api.importTemplate(out, initial?.fileName, !!why);
      // made here from nothing (not an import, not an edit): the secret coin "I Need Structure"
      if (!initial) void api.achievementsCount("own_template").catch(() => {});
      closing.current = true;
      await onSaved(
        why
          ? tf("Saved “{artist}”, but it can’t be applied until it’s fixed.", { artist: saved.artist })
          : tf(
              wantsVerified
                ? "Saved verified (signed) template for “{artist}” ({rewards})."
                : "Saved personal template for “{artist}” ({rewards}).",
              { artist: saved.artist, rewards: tp("{n} rewards", saved.rewards) },
            ),
      );
      // the app window's panel closes the editor itself, a window closes here
      if (windowed) onCloseRef.current();
      return true;
    } catch (e) {
      closing.current = false;
      setErr(`${e}`);
      return false;
    } finally {
      setBusy(false);
    }
  };

  const saveRef = useRef(save);
  saveRef.current = save;

  // a month listed twice on a platform (it couldn't be applied): its rows go red at once
  const doubled = useMemo(() => {
    const seen = new Map<string, string[]>();
    for (const p of platforms) {
      const plat = p.name.trim().toLowerCase();
      if (!plat) continue;
      for (const pr of p.periods) {
        const year = pr.year.trim().toLowerCase();
        const month = p.custom
          ? year
            ? pr.month.trim().toLowerCase()
            : ""
          : pr.month.trim()
            ? String(Number(pr.month))
            : "";
        const key = `${plat}|${p.custom ? "c" : "d"}|${year}|${month}`;
        seen.set(key, [...(seen.get(key) ?? []), pr.id]);
      }
    }
    const out = new Set<string>();
    for (const ids of seen.values()) if (ids.length > 1) ids.forEach((i) => out.add(i));
    return out;
  }, [platforms]);

  // "Add year": every month of that year that isn't in here yet
  const addYear = (p: EPlatform, year: string) => {
    const y = year.trim();
    if (!/^\d{4}$/.test(y)) return;
    const used = usedMonths(p.periods, y);
    const missing = Array.from({ length: 12 }, (_, i) => 12 - i).filter((m) => !used.has(m));
    if (!missing.length) {
      showToast({
        tone: "warn",
        title: tf("{year} already has all 12 months", { year: y }),
        detail: t("A 13th month can’t be added. Add it to another year, or change one of the months."),
      });
      return;
    }
    let periods = p.periods;
    for (const m of missing) periods = insertDated(periods, { ...blankPeriod(y, namesDefault), month: String(m), tier: p.tier });
    patchPlatform(p.id, { periods });
    setLastYear(y);
    // show the year, its months stay closed (12 open rows are too much)
    setFolded((prev) => {
      const next = new Set(prev);
      next.delete(`${p.id}:${y}`);
      return next;
    });
    setYearAdd(null);
  };

  // own window: the title (taskbar) shows the dot too
  useEffect(() => {
    if (!windowed || !isTauri()) return;
    const name_ = initial ? t("Edit template") : t("Create template");
    void import("@tauri-apps/api/window").then(({ getCurrentWindow }) =>
      getCurrentWindow()
        .setTitle(`${dirty ? "• " : ""}MiColl — ${name_}`)
        .catch(() => {}),
    );
  }, [windowed, dirty, initial, t]);

  /* --- looks --- */
  const accent = useAccent();
  const cyber = accent === "cyberpunk";
  const label_ = "mb-1.5 block text-xs font-medium uppercase tracking-wide text-zinc-500";
  const inp = cn("h-8 px-2 text-xs text-zinc-100 outline-none placeholder:text-zinc-500", dlg.field);
  const inpLg = cn("h-9 w-full px-3 text-sm text-zinc-100 outline-none placeholder:text-zinc-500", dlg.field);
  const row = cn(cyber ? "rounded-none" : "rounded-lg", "border", dlg.soft);
  // switches (break, extra, count/names): off has to read as off. The standard accents'
  // control is already tinted, so there off is plain and on is filled
  const std = !["cyberpunk", "iridescent", "sakura", "corruptruby"].includes(accent);
  const toggleOff = std
    ? "rounded-lg border border-zinc-700 bg-zinc-900 text-zinc-400 micoll-hover hover:text-zinc-100"
    : cyber
      ? "rounded-none border border-[#fcee0a]/25 bg-zinc-950/60 text-zinc-400 hover:border-[#fcee0a]/60 hover:text-[#fcee0a]"
      : dlg.control;
  const toggleOn = std
    ? "rounded-lg border border-brand-400 bg-brand-500 text-white shadow-[0_0_12px] shadow-brand-500/40"
    : dlg.controlOn;
  const toggle = (on: boolean) => (on ? toggleOn : toggleOff);
  const iconBtn = (on: boolean) => cn("inline-flex h-8 w-8 shrink-0 items-center justify-center", toggle(on));
  // the year bar stays at the top while its months scroll by, so it needs its own fill
  const yearBar =
    accent === "cyberpunk"
      ? "rounded-none border border-[#fcee0a]/50 bg-zinc-950 shadow-[0_0_14px_rgba(252,238,10,0.12)]"
      : accent === "iridescent"
        ? "rounded-xl border border-white/25 bg-[#1d1a26] shadow-lg shadow-black/30"
        : accent === "sakura"
          ? "rounded-xl border border-[#f9a8d4]/40 bg-[#21121b] shadow-lg shadow-black/30"
          : accent === "corruptruby"
            ? "rounded-xl border border-[#ff7aa8]/45 bg-[#16070d] shadow-[0_0_14px_rgba(255,20,100,0.2)]"
            : "rounded-xl border border-zinc-700 bg-zinc-900 shadow-lg shadow-black/30";
  const linkBtn = cn("inline-flex items-center gap-1 text-xs hover:opacity-80", dlg.accentText);
  const monthOptions = useMemo(
    () => [{ value: "", label: "—" }, ...months.map((mn, idx) => ({ value: String(idx + 1), label: mn }))],
    [months],
  );
  const sourceOptions = useMemo(
    () => [
      { value: "", label: t("Blank template") },
      ...artists.map((a) => ({ value: a.id, label: tf("{name} — names and counts from disk", { name: a.name }) })),
    ],
    [artists, t, tf],
  );
  // a named card in a dated year (month 13+, "Videos"): its name from the library
  const cardName = (p: EPlatform, pr: EPeriod): string | undefined => {
    const plat = libraryArtist()?.platforms.find((x) => x.name.trim().toLowerCase() === p.name.trim().toLowerCase());
    const m = plat?.months.find((x) => String(x.year ?? "") === pr.year.trim() && String(x.month ?? "") === pr.month.trim());
    return m ? (m.plainLabel ?? m.label) : undefined;
  };
  // a month's name in its row
  const rowName = (pr: EPeriod, p: EPlatform) => {
    const custom = p.custom;
    const base = pr.cardName
      ? pr.cardName
      : !custom && Number(pr.month) > 12
        ? (cardName(p, pr) ?? pr.month)
        : custom
        ? pr.month.trim() || t("Whole year")
      : pr.month.trim()
        ? (months[Number(pr.month) - 1] ?? pr.month)
        : t("Whole year");
    return Number(pr.span) > 1 ? `${base} ×${pr.span}` : base;
  };

  const title = initial ? t("Edit template") : t("Create template");
  const subtitle = unlocked
    ? t("Verified mode — marked periods get the blue check.")
    : t("Personal templates aren’t “verified”, but still track owned / released.");

  const body = (
    <>
      {/* header (the window's title bar in its own window) */}
      <div
        className={cn("flex shrink-0 items-center justify-between gap-3 border-b px-5 py-3", dlg.divider)}
        data-tauri-drag-region={windowed ? "" : undefined}
      >
        <div className="min-w-0" data-tauri-drag-region={windowed ? "" : undefined}>
          <h2 className="flex items-center gap-2 truncate text-base font-semibold text-zinc-100" data-tauri-drag-region={windowed ? "" : undefined}>
            {title}
            {dirty && (
              <span
                className={cn("inline-block h-2 w-2 shrink-0 rounded-full", dlg.accent)}
                title={t("Unsaved changes")}
                aria-label={t("Unsaved changes")}
              />
            )}
          </h2>
          <p className="truncate text-xs text-zinc-500" data-tauri-drag-region={windowed ? "" : undefined}>
            {subtitle}
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          {windowed && (
            <Button
              variant="ghost"
              size="icon"
              onClick={minimize}
              title={t("Minimize")}
              className="hover:bg-brand-500/15 hover:text-brand-200"
            >
              <Minus className="h-4 w-4" />
            </Button>
          )}
          <Button
            variant="ghost"
            size="icon"
            onClick={requestClose}
            title={t("Close")}
            className="hover:bg-rose-500/20 hover:text-rose-200"
          >
            <X className="h-4 w-4" />
          </Button>
        </div>
      </div>

      {/* body */}
      <div className="min-h-0 flex-1 space-y-5 overflow-y-auto px-5 py-4">
        {/* the creator */}
        <div className={cn("space-y-3 p-3", dlg.box)}>
          <div>
            <label className={label_}>{t("Start from")}</label>
            <ThemedSelect
              value={sourceId}
              onChange={(id) => (id !== sourceId && isDirty() ? setPendingSource(id || BLANK) : loadFrom(id))}
              options={sourceOptions}
              className={cn("h-9 w-full px-3 text-sm text-zinc-100", dlg.field)}
              minWidth={280}
            />
          </div>
          <div>
            <label className={label_}>{t("Creator name")}</label>
            <input value={name} onChange={(e) => setName(e.target.value)} placeholder={t("e.g. Bonnie")} className={inpLg} />
          </div>

          {/* label + signing status (verified only with the signing key) */}
          <div className={`grid gap-3 ${unlocked ? "grid-cols-2" : "grid-cols-1"}`}>
            <div>
              <label className={label_}>
                {t("Label")} <span className="normal-case text-zinc-600">{t("(optional)")}</span>
              </label>
              <input value={label} onChange={(e) => setLabel(e.target.value)} placeholder={t("e.g. Patreon 2025")} className={inpLg} />
            </div>
            {unlocked && (
              <div>
                <label className={label_}>{t("Signing")}</label>
                <div
                  className={cn("flex h-9 items-center gap-2 px-3 text-sm", dlg.controlOn)}
                  title={t(
                    "The private signing key on this machine matches this build — verified saves are wrapped in a signed envelope.",
                  )}
                >
                  <BadgeCheck className="h-4 w-4 shrink-0" />
                  {t("Signing key active")}
                </div>
              </div>
            )}
          </div>

          {unlocked && (
            <label className={cn("flex items-center gap-2 px-3 py-2 text-sm text-zinc-100", dlg.control)}>
              <input
                type="checkbox"
                checked={masterVerified}
                onChange={(e) => setMasterVerified(e.target.checked)}
                className="h-4 w-4 accent-brand-500"
              />
              {t("Verified template — mark every period below as verified")}
              <span className="ml-auto text-xs text-zinc-400">{t("or tick individual platforms / months")}</span>
            </label>
          )}

          <div>
            <label className={label_}>
              {t("Type")} <span className="normal-case text-zinc-600">{t("(choose one or more)")}</span>
            </label>
            <div className="flex flex-wrap gap-1.5">
              {CREATOR_TYPES.map(({ key, label, color, Icon }) => {
                const active = activeKindKeys.includes(key);
                return (
                  <button
                    key={key}
                    type="button"
                    onClick={() => toggleKind(key)}
                    className={cn(
                      "inline-flex items-center gap-1.5 px-2.5 py-1.5 text-xs",
                      toggle(active),
                    )}
                  >
                    <Icon className={cn("h-4 w-4", active ? color : "text-zinc-500")} />
                    {t(label)}
                  </button>
                );
              })}
            </div>
          </div>

          {/* links (the platforms' links too) */}
          <div>
            <div className="mb-1.5 flex items-center justify-between">
              <label className="text-xs font-medium uppercase tracking-wide text-zinc-500">{t("Links")}</label>
              <button type="button" onClick={() => setLinks((l) => [...l, { label: "", url: "" }])} className={linkBtn}>
                <Plus className="h-3.5 w-3.5" />
                {t("Add link")}
              </button>
            </div>
            {links.length === 0 ? (
              <p className="text-xs text-zinc-600">{t("No links yet.")}</p>
            ) : (
              <div className="space-y-1.5">
                {links.map((l, i) => (
                  <div key={i} className="flex items-center gap-1.5">
                    <input
                      value={l.label}
                      onChange={(e) => setLinks((ls) => ls.map((x, k) => (k === i ? { ...x, label: e.target.value } : x)))}
                      placeholder={t("Label")}
                      className={cn(inp, "w-28 shrink-0")}
                    />
                    <input
                      value={l.url}
                      onChange={(e) => setLinks((ls) => ls.map((x, k) => (k === i ? { ...x, url: e.target.value } : x)))}
                      placeholder={t("https://…")}
                      className={cn(inp, "min-w-0 flex-1")}
                    />
                    <button
                      type="button"
                      onClick={() => setLinks((ls) => ls.filter((_, k) => k !== i))}
                      className="text-zinc-500 hover:text-rose-300"
                      title={t("Remove link")}
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>

        {/* platforms */}
        <div className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-xs font-medium uppercase tracking-wide text-zinc-500">{t("Platforms & releases")}</span>
            <div className="flex items-center gap-3">
              {/* what a new month starts with */}
              <div className="flex items-center gap-1.5" title={t("What a new month starts with")}>
                <span className="text-[11px] text-zinc-500">{t("New months:")}</span>
                <div className="flex gap-1" role="radiogroup">
                  {[false, true].map((on) => (
                    <button
                      key={String(on)}
                      type="button"
                      role="radio"
                      aria-checked={namesDefault === on}
                      onClick={() => setNamesDefaultSaved(on)}
                      className={cn(
                        "inline-flex h-7 items-center gap-1 px-2 text-[11px] font-medium",
                        toggle(namesDefault === on),
                      )}
                    >
                      {on ? <TagIcon className="h-3 w-3" /> : <Hash className="h-3 w-3" />}
                      {on ? t("Names") : t("Count")}
                    </button>
                  ))}
                </div>
              </div>
              <button
                type="button"
                onClick={() => {
                  const pl = blankPlatform("", lastYear, namesDefault);
                  setOpenRows((s) => new Set(s).add(pl.periods[0].id));
                  setPlatforms((ps) => [...ps, pl]);
                }}
                className={linkBtn}
              >
                <Plus className="h-3.5 w-3.5" />
                {t("Add platform")}
              </button>
            </div>
          </div>

          {platforms.map((p) => (
            <div key={p.id} className={cn("p-3", dlg.box)}>
              {/* the platform: its name (to change it), own names, remove */}
              <div className="flex items-center gap-2">
                <input
                  list="micoll-platforms"
                  value={p.name}
                  onChange={(e) => patchPlatform(p.id, { name: e.target.value })}
                  placeholder={t("Platform")}
                  className={cn(inp, "h-9 w-48 text-sm font-semibold")}
                />
                <button
                  type="button"
                  onClick={() => setPlatformCustom(p, !p.custom)}
                  aria-pressed={p.custom}
                  title={t("Your own names for years and cards (Summer, Part 1 …)")}
                  className={cn("h-8 px-2.5 text-[11px] font-medium", toggle(p.custom))}
                >
                  {t("Custom")}
                </button>
                {unlocked && !masterVerified && (
                  <label className="flex shrink-0 items-center gap-1 text-[11px] text-zinc-300" title={t("Verify every period on this platform")}>
                    <input
                      type="checkbox"
                      checked={p.verified}
                      onChange={(e) => patchPlatform(p.id, { verified: e.target.checked })}
                      className="h-3.5 w-3.5 accent-brand-500"
                    />
                    {t("verify")}
                  </label>
                )}
                <button
                  type="button"
                  onClick={() => setPlatforms((ps) => ps.filter((x) => x.id !== p.id))}
                  className="ml-auto text-zinc-500 hover:text-rose-300"
                  title={t("Remove platform")}
                >
                  <Trash2 className="h-4 w-4" />
                </button>
              </div>

              {/* the platform's tiers: their order, and the one new months get */}
              <PlatformTiers
                tiers={p.tiers}
                tier={p.tier}
                suggestions={tierNames(p)}
                open={tiersOpen.has(p.id)}
                onToggle={() =>
                  setTiersOpen((prev) => {
                    const next = new Set(prev);
                    if (!next.delete(p.id)) next.add(p.id);
                    return next;
                  })
                }
                onChange={(tiers, tier) => patchPlatform(p.id, { tiers, tier })}
                inp={inp}
                row={row}
                toggle={toggle}
              />

              {/* the years, each with its months */}
              <div className="mt-3 space-y-3">
                {groupByYear(p.periods).map((g) => {
                  const gkey = `${p.id}:${g.year}`;
                  // not "open", that's the file dialog import
                  const expanded = !folded.has(gkey);
                  const yearLabel = g.year === "—" ? t("Undated") : g.year;
                  const rewardCount = g.periods.reduce((n, pr) => n + rowTotal(pr), 0);
                  return (
                    <div key={gkey} className="space-y-1.5">
                      {/* the year: stays at the top while its months scroll by */}
                      <div className={cn("sticky -top-4 z-10 flex items-center gap-2 px-2 py-1.5", yearBar)}>
                        <button
                          type="button"
                          onClick={() => toggleFold(gkey)}
                          title={expanded ? tf("Collapse {year}", { year: yearLabel }) : tf("Expand {year}", { year: yearLabel })}
                          className="flex min-w-0 flex-1 items-center gap-2 text-left"
                        >
                          {expanded ? (
                            <ChevronDown className={cn("h-4 w-4 shrink-0", dlg.accentText)} />
                          ) : (
                            <ChevronRight className={cn("h-4 w-4 shrink-0", dlg.accentText)} />
                          )}
                          <span className={cn("text-base font-bold tracking-tight", dlg.accentText)}>{yearLabel}</span>
                          {platforms.length > 1 && p.name.trim() && (
                            <span className="truncate text-xs font-medium text-zinc-400">{p.name}</span>
                          )}
                          <span className="ml-auto shrink-0 text-[11px] text-zinc-400">
                            {tp("{n} periods", g.periods.length)} · {tp("{n} rewards", rewardCount)}
                          </span>
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            const pr = newPeriod(p, g.year === "—" ? "" : g.year);
                            if (!pr) return;
                            if (!p.custom) {
                              patchPlatform(p.id, { periods: insertDated(p.periods, pr) });
                              return;
                            }
                            // custom: at the end of the year (in the order the names get made)
                            const at = p.periods.indexOf(g.periods[g.periods.length - 1]) + 1;
                            patchPlatform(p.id, { periods: [...p.periods.slice(0, at), pr, ...p.periods.slice(at)] });
                          }}
                          title={tf("Add a period to {year}", { year: yearLabel })}
                          className={cn("inline-flex h-8 w-8 shrink-0 items-center justify-center", dlg.control)}
                        >
                          <Plus className="h-3.5 w-3.5" />
                        </button>
                      </div>

                      {expanded &&
                        g.periods.map((pr) => {
                          const isOpen = openRows.has(pr.id);
                          const extras = pr.rewards.filter((r) => r.extra).length;
                          const coverKey = `${p.id}:${pr.id}`;
                          return (
                            <div
                              key={pr.id}
                              className={cn(
                                "ml-3 p-2",
                                row,
                                pr.skipped && "opacity-80",
                                doubled.has(pr.id) && "!border-rose-500/70 ring-1 ring-rose-500/50",
                              )}
                            >
                              {/* the month in one line */}
                              <div className="flex items-center gap-2">
                                <button
                                  type="button"
                                  onClick={() => toggleRow(pr.id)}
                                  aria-expanded={isOpen}
                                  title={isOpen ? t("Hide details") : t("Show details")}
                                  className="flex min-w-0 items-center gap-1.5 text-left"
                                >
                                  {isOpen ? (
                                    <ChevronDown className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
                                  ) : (
                                    <ChevronRight className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
                                  )}
                                  <span className="min-w-[3.5rem] truncate text-sm font-semibold text-zinc-100">
                                    {rowName(pr, p)}
                                  </span>
                                </button>
                                {pr.skipped ? (
                                  <span className="text-xs text-zinc-500">{t("Break")}</span>
                                ) : pr.named ? (
                                  <button type="button" onClick={() => toggleRow(pr.id)} className="truncate text-xs text-zinc-400">
                                    {tf("{n} named", { n: pr.rewards.filter((r) => !r.extra).length })}
                                    {extras > 0 && ` · ${tp("{n} extras", extras)}`}
                                  </button>
                                ) : (
                                  <label className="flex items-center gap-1 text-xs text-zinc-400">
                                    <input
                                      value={pr.count}
                                      onChange={(e) => patchPeriod(p.id, pr.id, { count: e.target.value.replace(/[^0-9]/g, "") })}
                                      className={cn(inp, "w-12 text-center")}
                                    />
                                    {t("rewards")}
                                  </label>
                                )}
                                {!pr.skipped && pr.tier.trim() && (
                                  <span className={cn("inline-flex max-w-[8rem] items-center gap-1 truncate px-1.5 py-0.5 text-[11px]", dlg.control)}>
                                    <Crown className="h-3 w-3 shrink-0" />
                                    <span className="truncate">{pr.tier}</span>
                                  </span>
                                )}
                                <div className="ml-auto flex shrink-0 items-center gap-1.5">
                                  {/* break: a switch with the cup */}
                                  <button
                                    type="button"
                                    onClick={() => patchPeriod(p.id, pr.id, { skipped: !pr.skipped })}
                                    aria-pressed={pr.skipped}
                                    title={t("The creator skipped this month (a break)")}
                                    className={iconBtn(pr.skipped)}
                                  >
                                    <Coffee className="h-4 w-4" />
                                  </button>
                                  {/* month cover (saved inline), a picture can be dropped on it */}
                                  {pr.cover ? (
                                    <span
                                      className={cn(
                                        "relative inline-flex h-8 w-8 shrink-0 overflow-hidden",
                                        dlg.controlOn,
                                        dropKey === coverKey && "ring-2 ring-white/70",
                                      )}
                                      data-drop-cover={coverKey}
                                      data-drop-cover-label={periodChip(pr, t, p.custom)}
                                      title={t("Drop an image here to replace this cover")}
                                    >
                                      <img src={pr.cover} alt="cover" className="h-full w-full object-cover" />
                                      <button
                                        type="button"
                                        onClick={() => patchPeriod(p.id, pr.id, { cover: "" })}
                                        className="absolute inset-0 flex items-center justify-center bg-black/55 opacity-0 transition-opacity hover:opacity-100"
                                        title={t("Remove cover")}
                                      >
                                        <X className="h-3.5 w-3.5 text-white" />
                                      </button>
                                    </span>
                                  ) : (
                                    <button
                                      type="button"
                                      onClick={() => void pickCover(p.id, pr.id)}
                                      data-drop-cover={coverKey}
                                      data-drop-cover-label={periodChip(pr, t, p.custom)}
                                      title={t("Set a cover image for this month — click to browse, or drop an image straight onto it")}
                                      className={cn(iconBtn(dropKey === coverKey))}
                                    >
                                      <ImageIcon className="h-4 w-4" />
                                    </button>
                                  )}
                                  <button
                                    type="button"
                                    onClick={() =>
                                      setPlatforms((ps) =>
                                        ps.map((x) => (x.id !== p.id ? x : { ...x, periods: x.periods.filter((q) => q.id !== pr.id) })),
                                      )
                                    }
                                    className="px-1 text-zinc-500 hover:text-rose-300"
                                    title={t("Remove period")}
                                  >
                                    <Trash2 className="h-3.5 w-3.5" />
                                  </button>
                                </div>
                              </div>

                              {doubled.has(pr.id) && (
                                <p className="mt-1.5 flex items-center gap-1.5 text-[11px] text-rose-300">
                                  <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                                  {t("This month is in here twice. Change or remove one of them.")}
                                </p>
                              )}
                              {/* details: when, tier, the rewards' names */}
                              {isOpen && (
                                <div className={cn("mt-2 space-y-2 border-t pt-2", dlg.divider)}>
                                  <div className="flex flex-wrap items-center gap-2">
                                    {p.custom ? (
                                      <>
                                        <NameCombo
                                          live
                                          typos
                                          value={pr.year}
                                          onCommit={(year) => patchPeriod(p.id, pr.id, { year })}
                                          suggestions={yearNames(p)}
                                          placeholder={t("Year name")}
                                          className={cn(inp, "w-28")}
                                        />
                                        <NameCombo
                                          live
                                          typos
                                          value={pr.month}
                                          onCommit={(month) => patchPeriod(p.id, pr.id, { month })}
                                          suggestions={monthNames(p, pr.year)}
                                          placeholder={t("Month name")}
                                          className={cn(inp, "w-28")}
                                        />
                                      </>
                                    ) : (
                                      <>
                                        <input
                                          value={pr.year}
                                          onChange={(e) => {
                                            const year = e.target.value.replace(/[^0-9]/g, "").slice(0, 4);
                                            patchPeriod(p.id, pr.id, { year });
                                            // only remember a full year (not a half typed "20")
                                            if (year.length === 4) setLastYear(year);
                                          }}
                                          placeholder={t("Year")}
                                          className={cn(inp, "w-16")}
                                        />
                                        {/* not a native <select>: Windows draws its list grey */}
                                        <ThemedSelect
                                          value={pr.month}
                                          onChange={(month) => patchPeriod(p.id, pr.id, { month })}
                                          options={
                                            Number(pr.month) > 12
                                              ? [...monthOptions, { value: pr.month, label: pr.cardName ?? cardName(p, pr) ?? pr.month }]
                                              : monthOptions
                                          }
                                          className={cn(inp, "w-24")}
                                          minWidth={110}
                                        />
                                      </>
                                    )}
                                    {/* span (several months) */}
                                    <label
                                      className="flex items-center gap-1 text-xs text-zinc-400"
                                      title={t("How many consecutive months this release covers")}
                                    >
                                      ×
                                      <input
                                        value={pr.span}
                                        onChange={(e) => patchPeriod(p.id, pr.id, { span: e.target.value.replace(/[^0-9]/g, "") })}
                                        className={cn(inp, "w-11 text-center")}
                                      />
                                      {t("mo")}
                                    </label>
                                    {!pr.skipped && (
                                      <label className="flex items-center gap-1.5 text-xs text-zinc-400" title={t("The month’s tier: its rewards without their own tier have it")}>
                                        <Crown className="h-3.5 w-3.5" />
                                        <NameCombo
                                          live
                                          value={pr.tier}
                                          onCommit={(tier) => patchPeriod(p.id, pr.id, { tier })}
                                          suggestions={tierNames(p)}
                                          placeholder={t("Tier")}
                                          maxLength={40}
                                          className={cn(inp, "w-28")}
                                        />
                                      </label>
                                    )}
                                    {unlocked && !masterVerified && !p.verified && (
                                      <label className="flex items-center gap-1 text-[11px] text-zinc-300" title={t("Verify just this month")}>
                                        <input
                                          type="checkbox"
                                          checked={pr.verified}
                                          onChange={(e) => patchPeriod(p.id, pr.id, { verified: e.target.checked })}
                                          className="h-3.5 w-3.5 accent-brand-500"
                                        />
                                        {t("verify")}
                                      </label>
                                    )}
                                  </div>

                                  {!pr.skipped && (
                                    <div className="space-y-1.5">
                                      <div className="flex items-center gap-1" role="radiogroup">
                                        {[false, true].map((on) => (
                                          <button
                                            key={String(on)}
                                            type="button"
                                            role="radio"
                                            aria-checked={pr.named === on}
                                            onClick={() => setNamed(p.id, pr, on)}
                                            className={cn(
                                              "inline-flex h-7 items-center gap-1 px-2 text-[11px] font-medium",
                                              toggle(pr.named === on),
                                            )}
                                          >
                                            {on ? <TagIcon className="h-3 w-3" /> : <Hash className="h-3 w-3" />}
                                            {on ? t("Names") : t("Count")}
                                          </button>
                                        ))}
                                      </div>
                                      {pr.named &&
                                        pr.rewards.map((r, ri) => (
                                          <div key={ri} className="flex items-center gap-1.5">
                                            <input
                                              value={r.title}
                                              onChange={(e) =>
                                                patchPeriod(p.id, pr.id, {
                                                  rewards: pr.rewards.map((x, k) => (k === ri ? { ...x, title: e.target.value } : x)),
                                                })
                                              }
                                              placeholder={tf("Reward {n} title", { n: ri + 1 })}
                                              className={cn(inp, "h-7 min-w-0 flex-1")}
                                            />
                                            <button
                                              type="button"
                                              onClick={() =>
                                                patchPeriod(p.id, pr.id, {
                                                  rewards: pr.rewards.map((x, k) => (k === ri ? { ...x, extra: !x.extra } : x)),
                                                })
                                              }
                                              aria-pressed={r.extra}
                                              title={t("An extra stays in its month but doesn’t stand in for it (not used for the month card)")}
                                              className={cn(
                                                "inline-flex h-7 shrink-0 items-center gap-1 px-2 text-[11px] font-medium",
                                                toggle(r.extra),
                                              )}
                                            >
                                              <Sparkles className="h-3 w-3" />
                                              {t("Extra")}
                                            </button>
                                            <button
                                              type="button"
                                              onClick={() => patchPeriod(p.id, pr.id, { rewards: pr.rewards.filter((_, k) => k !== ri) })}
                                              className="px-1 text-zinc-500 hover:text-rose-300"
                                              title={t("Remove reward")}
                                            >
                                              <Trash2 className="h-3.5 w-3.5" />
                                            </button>
                                          </div>
                                        ))}
                                      {pr.named && (
                                        <button
                                          type="button"
                                          onClick={() => patchPeriod(p.id, pr.id, { rewards: [...pr.rewards, blankReward()] })}
                                          className={cn(linkBtn, "text-[11px]")}
                                        >
                                          <Plus className="h-3 w-3" />
                                          {t("Add reward")}
                                        </button>
                                      )}
                                    </div>
                                  )}
                                </div>
                              )}
                            </div>
                          );
                        })}
                    </div>
                  );
                })}
                <div className="flex items-center gap-3">
                  <button
                    type="button"
                    onClick={() => {
                      const pr = newPeriod(p, p.custom ? (p.periods[p.periods.length - 1]?.year ?? "") : lastYear);
                      if (!pr) return;
                      // custom rows are in the order the names get made, so a new one is last
                      patchPlatform(p.id, { periods: p.custom ? [...p.periods, pr] : insertDated(p.periods, pr) });
                    }}
                    className={cn(linkBtn, "text-[11px]")}
                  >
                    <Plus className="h-3 w-3" />
                    {t("Add period")}
                  </button>
                  {!p.custom &&
                    (yearAdd?.pid === p.id ? (
                      <span className="inline-flex items-center gap-1.5">
                        <input
                          autoFocus
                          value={yearAdd.year}
                          onChange={(e) => setYearAdd({ pid: p.id, year: e.target.value.replace(/[^0-9]/g, "").slice(0, 4) })}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") addYear(p, yearAdd.year);
                          }}
                          placeholder={t("Year")}
                          className={cn(inp, "h-7 w-16")}
                        />
                        <button
                          type="button"
                          disabled={!/^\d{4}$/.test(yearAdd.year)}
                          onClick={() => addYear(p, yearAdd.year)}
                          title={t("Adds every month of this year that isn’t in here yet")}
                          className={cn("inline-flex h-7 items-center gap-1 px-2 text-[11px] font-medium disabled:opacity-40", dlg.control)}
                        >
                          <CalendarPlus className="h-3 w-3" />
                          {t("Add 12 months")}
                        </button>
                        <button
                          type="button"
                          onClick={() => setYearAdd(null)}
                          title={t("Cancel")}
                          className="px-0.5 text-zinc-500 hover:text-zinc-200"
                        >
                          <X className="h-3.5 w-3.5" />
                        </button>
                      </span>
                    ) : (
                      <button
                        type="button"
                        onClick={() => {
                          // the year after the newest one here (this year when there's none)
                          const years = p.periods.map((x) => Number(x.year)).filter((n) => n >= 1000 && n <= 9999);
                          const next = years.length ? Math.max(...years) + 1 : new Date().getFullYear();
                          setYearAdd({ pid: p.id, year: String(next) });
                        }}
                        className={cn(linkBtn, "text-[11px]")}
                        title={t("Adds every month of this year that isn’t in here yet")}
                      >
                        <CalendarPlus className="h-3 w-3" />
                        {t("Add year")}
                      </button>
                    ))}
                  {p.periods.length > 1 && !p.custom && (
                    <button
                      type="button"
                      onClick={() => sortPlatformPeriods(p.id)}
                      className="inline-flex items-center gap-1 text-[11px] text-zinc-400 hover:text-zinc-200"
                      title={t("Reorder these periods newest-first")}
                    >
                      <ArrowDownUp className="h-3 w-3" />
                      {t("Sort by date")}
                    </button>
                  )}
                </div>
              </div>
            </div>
          ))}
        </div>
      </div>

      {/* footer */}
      <div className={cn("flex shrink-0 items-center justify-between gap-3 border-t px-5 py-3", dlg.divider)}>
        {err ? (
          <span className="min-w-0 text-xs text-rose-300">{err}</span>
        ) : doubled.size > 0 ? (
          <span className="flex min-w-0 items-center gap-1.5 text-xs text-rose-300">
            <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
            {t("Some months are in here twice (marked red). The template can’t be applied like that.")}
          </span>
        ) : (
          <span className="min-w-0 text-xs text-zinc-500">
            {unlocked
              ? t("Saved signed — only signed files ever show the verified check.")
              : t("Saved to your Templates list as a personal log.")}
          </span>
        )}
        <div className="flex shrink-0 gap-2">
          <Button variant="ghost" onClick={requestClose} disabled={busy}>
            {t("Cancel")}
          </Button>
          <Button variant="primary" className={dlg.primary} onClick={() => void save()} disabled={busy}>
            <Save className="h-4 w-4" />
            {busy ? t("Saving…") : t("Save template")}
          </Button>
        </div>
      </div>

      <datalist id="micoll-platforms">
        {PLATFORMS.map((p) => (
          <option key={p} value={p} />
        ))}
      </datalist>

      {pendingSource && (
        <ConfirmDialog
          title={t("Replace what you entered?")}
          body={
            pendingSource === BLANK
              ? t("A blank template empties the name, links and all months you entered.")
              : tf("Starting from {name} replaces the name, links and all months you entered.", {
                  name: artists.find((a) => a.id === pendingSource)?.name ?? "",
                })
          }
          confirmLabel={t("Replace")}
          onCancel={() => setPendingSource(null)}
          onConfirm={() => {
            const id = pendingSource;
            setPendingSource(null);
            loadFrom(id === BLANK ? "" : id);
          }}
        />
      )}

      {problem && (
        <ConfirmDialog
          title={t("This template won’t work yet")}
          body={
            <>
              <p>{problem}</p>
              <p className="mt-2 text-xs text-zinc-500">
                {t("You can save it anyway and fix it later. Until then it can’t be applied.")}
              </p>
            </>
          }
          confirmLabel={t("Save anyway")}
          busy={busy}
          onCancel={() => setProblem(null)}
          onConfirm={() => {
            setProblem(null);
            void save(true);
          }}
        />
      )}

      {asking && (
        <UnsavedDialog
          busy={busy}
          onCancel={() => setAsking(false)}
          onDiscard={() => {
            setAsking(false);
            closeNow();
          }}
          onSave={() => {
            setAsking(false);
            void save();
          }}
        />
      )}
    </>
  );

  // its own window: the panel is the whole window
  if (windowed) {
    return (
      <div
        className={cn(
          "flex h-screen w-screen flex-col overflow-hidden",
          dlg.panel,
          "!rounded-none ![clip-path:none]",
        )}
      >
        {body}
      </div>
    );
  }

  return createPortal(
    // data-drop-block: no imports here, only the cover slots accept drops
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4 backdrop-blur-sm" data-drop-block="">
      <motion.div
        initial={{ opacity: 0, y: 16, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        className={cn("flex max-h-[90vh] w-[46rem] max-w-full flex-col overflow-hidden", dlg.panel)}
      >
        {body}
      </motion.div>
    </div>,
    document.body,
  );
}

/** One tier in a platform's list: grip to drag it, the crown makes it the new months' tier. */
function TierItem({
  name,
  isDefault,
  row,
  toggle,
  onDefault,
  onRemove,
}: {
  name: string;
  isDefault: boolean;
  row: string;
  toggle: (on: boolean) => string;
  onDefault: () => void;
  onRemove: () => void;
}) {
  const t = useT();
  // only the grip drags, so the buttons stay clickable
  const controls = useDragControls();
  return (
    <Reorder.Item
      value={name}
      dragListener={false}
      dragControls={controls}
      className={cn("flex items-center gap-1.5 py-1 pl-1 pr-1.5 text-xs text-zinc-100", row)}
    >
      <span
        onPointerDown={(e) => controls.start(e)}
        title={t("Drag to change the order")}
        className="cursor-grab touch-none rounded p-0.5 text-zinc-500 hover:text-zinc-200 active:cursor-grabbing"
      >
        <GripVertical className="h-3.5 w-3.5" />
      </span>
      <span className="min-w-0 flex-1 truncate">{name}</span>
      <button
        type="button"
        onClick={onDefault}
        aria-pressed={isDefault}
        title={t("New months get this tier")}
        className={cn("inline-flex h-6 w-6 shrink-0 items-center justify-center", toggle(isDefault))}
      >
        <Crown className="h-3 w-3" />
      </button>
      <button type="button" onClick={onRemove} title={t("Remove tier")} className="p-0.5 text-zinc-500 hover:text-rose-300">
        <X className="h-3.5 w-3.5" />
      </button>
    </Reorder.Item>
  );
}

/**
 * A platform's tiers: folded it reads "Tiers: 1 › 2 › 3 · new months: 2", unfolded the
 * list to drag into order, a crown for the tier new months get, a field to add one.
 */
function PlatformTiers({
  tiers,
  tier,
  suggestions,
  open,
  onToggle,
  onChange,
  inp,
  row,
  toggle,
}: {
  tiers: string[];
  tier: string;
  suggestions: string[];
  open: boolean;
  onToggle: () => void;
  onChange: (tiers: string[], tier: string) => void;
  inp: string;
  row: string;
  toggle: (on: boolean) => string;
}) {
  const t = useT();
  const tf = useTf();
  const dlg = useDialogTheme();
  // a new field after each add, so it starts empty
  const [addKey, setAddKey] = useState(0);
  const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();
  const add = (raw: string) => {
    const name = raw.trim().slice(0, 40);
    setAddKey((k) => k + 1);
    if (!name || tiers.some((x) => same(x, name))) return;
    // the first tier is what new months get, until another is picked
    onChange([...tiers, name], tier || (tiers.length === 0 ? name : tier));
  };
  const free = suggestions.filter((s) => !tiers.some((x) => same(x, s)));
  return (
    <div className="mt-2">
      <button type="button" onClick={onToggle} className="flex max-w-full items-center gap-1.5 text-left text-[11px] text-zinc-400 hover:text-zinc-200">
        {open ? <ChevronDown className="h-3.5 w-3.5 shrink-0" /> : <ChevronRight className="h-3.5 w-3.5 shrink-0" />}
        <Crown className={cn("h-3.5 w-3.5 shrink-0", dlg.accentText)} />
        <span className="shrink-0 font-medium text-zinc-300">{t("Tiers")}</span>
        <span className="min-w-0 truncate">
          {tiers.length ? tiers.join(" › ") : t("No tiers yet")}
          {tier.trim() && <> · {tf("new months: {tier}", { tier: tier.trim() })}</>}
        </span>
      </button>
      {open && (
        <div className="mt-2 space-y-1.5 pl-5">
          <p className="text-[11px] text-zinc-500">
            {t("Drag them into the creator’s order, lowest first. The crown is the tier new months get, you can still change it on each month.")}
          </p>
          {tiers.length > 0 && (
            <Reorder.Group axis="y" values={tiers} onReorder={(next) => onChange(next, tier)} className="max-w-xs space-y-1">
              {tiers.map((name) => (
                <TierItem
                  key={name}
                  name={name}
                  isDefault={same(name, tier)}
                  row={row}
                  toggle={toggle}
                  onDefault={() => onChange(tiers, same(name, tier) ? "" : name)}
                  onRemove={() =>
                    onChange(
                      tiers.filter((x) => x !== name),
                      same(name, tier) ? "" : tier,
                    )
                  }
                />
              ))}
            </Reorder.Group>
          )}
          <NameCombo
            key={addKey}
            value=""
            onCommit={add}
            suggestions={free}
            placeholder={t("Add a tier…")}
            maxLength={40}
            className={cn(inp, "w-full max-w-xs")}
          />
        </div>
      )}
    </div>
  );
}

/** "Close without saving?" Save is the safe choice: a saved template isn't applied yet. */
function UnsavedDialog({
  busy,
  onSave,
  onDiscard,
  onCancel,
}: {
  busy: boolean;
  onSave: () => void;
  onDiscard: () => void;
  onCancel: () => void;
}) {
  const t = useT();
  const dlg = useDialogTheme();
  return createPortal(
    <div
      className="fixed inset-0 z-[130] flex items-center justify-center bg-black/60 p-4 backdrop-blur-sm"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && !busy) onCancel();
      }}
    >
      <motion.div
        initial={{ opacity: 0, y: 10, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        role="alertdialog"
        aria-label={t("Save your changes?")}
        className={cn("w-[26rem] max-w-full p-5", dlg.panel)}
      >
        <div className="mb-4 flex items-start gap-3">
          <div className={cn("flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-white/5", dlg.accentText)}>
            <Save className="h-5 w-5" />
          </div>
          <div className="min-w-0">
            <h2 className="text-base font-semibold text-zinc-100">{t("Save your changes?")}</h2>
            <p className="mt-1 text-sm text-zinc-300">{t("If you close without saving, everything you changed is lost.")}</p>
            <p className="mt-1.5 text-xs text-zinc-500">
              {t("Saving is safe: the template isn’t applied yet, and you can still edit it later.")}
            </p>
          </div>
        </div>
        <div className="flex flex-wrap justify-end gap-2">
          <Button variant="ghost" size="sm" disabled={busy} onClick={onCancel}>
            {t("Cancel")}
          </Button>
          <Button variant="outline" size="sm" disabled={busy} onClick={onDiscard}>
            {t("Don’t save")}
          </Button>
          <Button variant="primary" size="sm" className={dlg.primary} disabled={busy} onClick={onSave} autoFocus>
            <Save className="h-4 w-4" />
            {t("Save")}
            <span className="ml-1 rounded bg-black/20 px-1.5 py-0.5 text-[10px] font-semibold uppercase tracking-wide">
              {t("Recommended")}
            </span>
          </Button>
        </div>
      </motion.div>
    </div>,
    document.body,
  );
}

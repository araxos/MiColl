import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { motion } from "framer-motion";
import { X, FolderInput, Folder, Check, Plus, ImagePlus } from "lucide-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useFileDrop } from "@/lib/fileDrop";
import { useData } from "@/store";
import { Button } from "@/components/ui/Button";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useAccent } from "@/lib/theme";
import { addPlatform, isMiscPlatform, usePlatformOptions } from "@/lib/platformRegistry";
import { cn } from "@/lib/utils";
import { useT, useTf, useTp } from "@/lib/i18n";
import { ownRewards, type Month } from "@/types";
import { NameCombo } from "@/components/NameCombo";
import { customMonthNames, customYearNames } from "@/lib/customOrder";
import { isNamedCard, NAMED_CARD_MAX, type MoveDest, type NewPeriod } from "@/lib/moveDest";

const MONTH_NAMES = [
  "january", "february", "march", "april", "may", "june",
  "july", "august", "september", "october", "november", "december",
];

/**
 * Read the month field: a number ("3", "03") or a name ("mar", "March").
 * Returns 1-12 or undefined. Empty is handled by the caller (= no month).
 */
function parseMonth(text: string): number | undefined {
  const t = text.trim().toLowerCase();
  if (!t) return undefined;
  if (/^\d{1,2}$/.test(t)) {
    const n = Number(t);
    return n >= 1 && n <= 12 ? n : undefined;
  }
  if (t.length < 3) return undefined;
  const hits = MONTH_NAMES.filter((m) => m.startsWith(t));
  return hits.length === 1 ? MONTH_NAMES.indexOf(hits[0]) + 1 : undefined;
}

/** The labels the year/month will get (same as the backend). */
function destLabel(year: number | null, month: number | null): string {
  if (year == null) return "Misc";
  return month == null ? String(year) : `${year}-${String(month).padStart(2, "0")}`;
}

/**
 * Small text behind a row in the Month column: "2026" and "Misc" should look like
 * destinations too, and a named card doesn't say where it is.
 */
function monthHint(m: Month): string {
  if (m.number != null) return "";
  if (isNamedCard(m)) return m.year == null ? "Misc" : String(m.year);
  if (m.year == null) return m.month == null ? "no date" : "";
  if (m.month == null) return "whole year";
  return "";
}

/**
 * One column of the picker and one row in it.
 * Declared at module level on purpose: inside the render they would be a new
 * component every time and autoFocus would steal the cursor while typing.
 */
function PickerCol({
  children,
  label,
  footer,
  wide = false,
}: {
  children: React.ReactNode;
  label: string;
  /** For the longer names in the Month column. */
  wide?: boolean;
  /** Stays below the list: what can be made new here (in sight with a long list too). */
  footer?: React.ReactNode;
}) {
  const dlg = useDialogTheme();
  return (
    <div className={cn("flex shrink-0 flex-col border-r last:grow last:border-r-0", wide ? "w-56" : "w-44", dlg.divider)}>
      <div
        className={cn(
          "border-b px-3 py-1.5 text-[11px] font-medium uppercase tracking-wide text-zinc-500",
          dlg.divider,
        )}
      >
        {label}
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-1">{children}</div>
      {footer && <div className={cn("shrink-0 border-t p-1", dlg.divider)}>{footer}</div>}
    </div>
  );
}

function PickerRow({
  active,
  disabled,
  onClick,
  children,
}: {
  active: boolean;
  disabled?: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  const dlg = useDialogTheme();
  const hard = useAccent() === "cyberpunk"; // square corners, like the rest of it
  // opened at the source: in a long list that row may be out of sight
  const ref = useRef<HTMLButtonElement>(null);
  const atOpen = useRef(active);
  useEffect(() => {
    if (atOpen.current) ref.current?.scrollIntoView({ block: "nearest" });
  }, []);
  return (
    <button
      ref={ref}
      disabled={disabled}
      onClick={onClick}
      className={cn(
        "flex w-full items-center gap-2 truncate px-2.5 py-1.5 text-left text-sm transition-colors",
        hard ? "rounded-none" : "rounded-lg",
        // rows use the menu hover fill, picked = the open-submenu fill
        active
          ? cn("text-zinc-50", dlg.menuRowOpen)
          : disabled
            ? "cursor-not-allowed text-zinc-600"
            : cn("text-zinc-200", dlg.menuRow),
      )}
    >
      {children}
    </button>
  );
}

/** "+ New …" at the end of a column. */
function NewRow({ label, hint, active = false, onClick }: { label: string; hint?: string; active?: boolean; onClick: () => void }) {
  const dlg = useDialogTheme();
  return (
    <PickerRow active={active} onClick={onClick}>
      <Plus className={cn("h-3.5 w-3.5 shrink-0", dlg.accentText)} />
      <span className={cn("truncate", dlg.accentText)}>{label}</span>
      {hint && <span className="shrink-0 text-[10px] text-zinc-500">{hint}</span>}
    </PickerRow>
  );
}

/** Head of an inline form: what it makes, and an X that closes it. */
function FormHead({ label, onClose }: { label: string; onClose: () => void }) {
  const t = useT();
  return (
    <div className="flex items-center justify-between gap-2 px-0.5">
      <span className="truncate text-xs font-medium text-zinc-300">{label}</span>
      <button
        onClick={onClose}
        title={t("Cancel")}
        aria-label={t("Cancel")}
        className="shrink-0 text-zinc-500 hover:text-zinc-300"
      >
        <X className="h-3.5 w-3.5" />
      </button>
    </div>
  );
}

/**
 * Pick a destination: Creator -> Platform -> Month (-> Reward when moving files).
 * What's missing on the way (platform, year/month, card, folder) can be typed right in
 * its column, it's made when the move starts.
 * Used by the right-click "Move to..." actions.
 */
export function MovePicker({
  mode,
  count,
  fromArtistId,
  excludeMonthId,
  excludeRewardId,
  excludeRewardIds,
  onPick,
  onClose,
}: {
  /**
   * "rewards" = target is a month (or a reward to merge into), "images" = target is a
   * reward.
   */
  mode: "rewards" | "images";
  /** How many items are moved (shown in the header). */
  count: number;
  /** Open the picker at the source location. */
  fromArtistId?: string;
  /** The source month (moving into it does nothing, but you can merge into its rewards). */
  excludeMonthId?: string;
  /** Hide this reward as target (moving files onto their own reward). */
  excludeRewardId?: string;
  /** Rewards being moved (can't merge a reward into itself). */
  excludeRewardIds?: string[];
  onPick: (dest: MoveDest) => void;
  onClose: () => void;
}) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const { artists } = useData();
  // styled per theme
  const dlg = useDialogTheme();
  const platformOptions = usePlatformOptions(artists);
  // open at the source location
  const initArtist = fromArtistId ?? (artists.length === 1 ? artists[0].id : null);
  const initPlatform =
    artists
      .find((a) => a.id === initArtist)
      ?.platforms.find((p) => p.months.some((m) => m.id === excludeMonthId))?.id ?? null;
  const [aId, setAId] = useState<string | null>(initArtist);
  const [pId, setPId] = useState<string | null>(initPlatform);
  const [mId, setMId] = useState<string | null>(initPlatform ? excludeMonthId ?? null : null);
  const [rId, setRId] = useState<string | null>(null);
  // the open form in the Month column. "misc" = the Misc folder that isn't there yet
  const [form, setForm] = useState<"period" | "card" | "misc" | null>(null);
  const [newYear, setNewYear] = useState(String(new Date().getFullYear()));
  const [newMonth, setNewMonth] = useState("");
  const [cardName, setCardName] = useState("");
  // the new folder's name (files mode), null = its field is closed
  const [folder, setFolder] = useState<string | null>(null);
  // a new platform for this creator. It only exists through its periods,
  // so picking it opens the year/month form and the move creates both
  const [newPlat, setNewPlat] = useState<string | null>(null);
  const [platDraft, setPlatDraft] = useState<string | null>(null);

  const artist = artists.find((a) => a.id === aId);
  const platform = artist?.platforms.find((p) => p.id === pId);
  const month = platform?.months.find((m) => m.id === mId);
  // years and months have names here, not numbers
  const custom = platform?.releaseStyle === "custom";
  // cards with their own name are for monthly platforms
  const style = platform?.releaseStyle ?? (platform?.noDates ? "none" : "monthly");
  const cardsHere = !!platform && style === "monthly";
  // collab-only months and borrowed rewards can't be targets (no DB row, other creator's
  // files)
  const months = (platform?.months ?? []).filter((m) => !m.collabOnly);
  const isExcludedReward = (id: string) =>
    id === excludeRewardId || (excludeRewardIds?.includes(id) ?? false);

  // the platform's "Misc" (no year, no month), if it has one
  const miscMonth = months.find((m) => m.year == null && m.month == null && m.number == null);
  // moving rewards, a platform picked but no month: they go into its Misc (made when
  // missing). Files need a reward, so there the Misc is picked like a month
  const toMisc =
    form === "misc" ||
    (mode === "rewards" && !mId && !rId && !form && (!!platform || !!newPlat));
  const miscIsSource = !!miscMonth && miscMonth.id === excludeMonthId;

  // the typed year/month. An empty year = the "Misc" bucket
  const yearBlank = !newYear.trim();
  const newYearNum = yearBlank || custom ? null : Number(newYear.trim());
  const parsedMonth = parseMonth(newMonth);
  const monthBlank = !newMonth.trim();
  const newMonthNum = monthBlank || custom ? null : parsedMonth ?? null;
  const yearOk =
    yearBlank ||
    custom ||
    (newYearNum !== null && Number.isInteger(newYearNum) && newYearNum >= 1900 && newYearNum <= 2999);
  // a month without a year isn't allowed (folders are <Year>/<MM>)
  const monthOk = monthBlank || ((custom || parsedMonth !== undefined) && !yearBlank);
  const periodError = !yearOk
    ? t("Year must be 1900–2999, or empty for Misc.")
    : !monthBlank && parsedMonth === undefined && !custom
      ? t("Month: 1–12 or a name like “Mar”.")
      : !monthOk
        ? t("A month needs a year — Misc holds no months.")
        : "";

  // the typed card: one that is there already is just used
  const cardTyped = cardName.trim();
  const sameCard = months.find(
    (m) => isNamedCard(m) && m.year === newYearNum && m.label.toLowerCase() === cardTyped.toLowerCase(),
  );
  const cardOk = !!cardTyped && yearOk;

  const newLabel =
    form === "card"
      ? cardTyped && `${newYearNum ?? t("Misc")} › ${cardTyped}`
      : form === "period"
        ? custom
          ? [newYear.trim(), newMonth.trim()].filter(Boolean).join(" › ") || t("Misc")
          : destLabel(newYearNum, newMonthNum)
        : t("Misc");

  // where it goes: a period that is there, or one that is made first
  const base = { artistId: aId ?? "", platform: platform?.name ?? newPlat ?? null };
  const periodId = mId ?? (form === "card" ? sameCard?.id : toMisc ? miscMonth?.id : undefined) ?? null;
  const newPeriod: NewPeriod | null =
    !aId || periodId
      ? null
      : form === "card"
        ? cardOk
          ? { ...base, year: newYearNum, month: null, card: cardTyped }
          : null
        : form === "period"
          ? yearOk && monthOk
            ? {
                ...base,
                year: newYearNum,
                month: newMonthNum,
                custom: custom ? { year: newYear.trim() || null, month: newMonth.trim() || null } : undefined,
              }
            : null
          : toMisc
            ? { ...base, year: null, month: null, custom: custom ? { year: null, month: null } : undefined }
            : null;

  // files: the new folder. A name that is there already is just that reward
  const periodNew = mode === "images" && !month && !!form;
  const destMonth = month ?? months.find((m) => m.id === periodId);
  const destRewards = destMonth ? ownRewards(destMonth) : [];
  const folderOpen = folder !== null || periodNew;
  const folderTyped = (folder ?? "").trim();
  const sameReward = folderTyped
    ? destRewards.find((r) => r.title.trim().toLowerCase() === folderTyped.toLowerCase())
    : undefined;
  const folderIsSource = !!sameReward && isExcludedReward(sameReward.id);

  // rewards mode: a reward -> merge, a month -> move next to it (not the source month),
  // only a platform -> its Misc. images mode: a reward or a new folder.
  const dest: MoveDest | null = rId
    ? { rewardId: rId }
    : mode === "images"
      ? !folderTyped || folderIsSource
        ? null
        : sameReward
          ? { rewardId: sameReward.id }
          : periodId
            ? { periodId, newFolder: folderTyped }
            : newPeriod
              ? { newPeriod, newFolder: folderTyped }
              : null
      : periodId
        ? periodId !== excludeMonthId && !(toMisc && miscIsSource)
          ? { periodId }
          : null
        : newPeriod
          ? { newPeriod }
          : null;
  const confirm = () => {
    if (!dest) return;
    // offer a new platform from now on
    if (dest.newPeriod && newPlat) addPlatform(newPlat);
    onPick(dest);
  };
  const onFormKey = (e: React.KeyboardEvent) => {
    if (e.key !== "Enter") return;
    e.preventDefault();
    confirm();
  };
  const openForm = (f: typeof form) => {
    setForm(f);
    setMId(null);
    setRId(null);
    if (custom) setNewYear("");
  };
  const closeForm = () => {
    setForm(null);
    setCardName("");
  };

  // Escape closes the open form, then the window (not the viewer or selection behind it)
  const escRef = useRef(() => {});
  escRef.current = () => {
    if (platDraft !== null) setPlatDraft(null);
    else if (folder !== null && !periodNew) setFolder(null);
    else if (form) closeForm();
    else onClose();
  };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      escRef.current();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  // take the typed platform, an existing one (any case) is just selected
  const platBlocked =
    isMiscPlatform(platDraft ?? "") && !artist?.platforms.some((pl) => isMiscPlatform(pl.name));
  const commitPlatform = () => {
    if (platBlocked) return;
    const name = (platDraft ?? "").trim();
    setPlatDraft(null);
    if (!name || !artist) return;
    const existing = artist.platforms.find((pl) => pl.name.toLowerCase() === name.toLowerCase());
    setMId(null);
    setRId(null);
    if (existing) {
      setNewPlat(null);
      setPId(existing.id);
      setForm(null);
    } else {
      setNewPlat(name);
      setPId(null);
      setForm("period");
    }
  };
  // suggestions: the platform list minus what the creator already has
  const platSuggestions = platformOptions.filter(
    (o) => !artist?.platforms.some((pl) => pl.name.toLowerCase() === o.toLowerCase()),
  );

  return createPortal(
    <div className="fixed inset-0 z-[60] flex items-center justify-center bg-black/60 p-4 backdrop-blur-sm">
      <motion.div
        initial={{ opacity: 0, y: 12, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        className={cn("flex max-h-[80vh] w-[48rem] max-w-full flex-col overflow-hidden", dlg.panel)}
      >
        <div className={cn("flex items-center justify-between border-b px-5 py-4", dlg.divider)}>
          <div>
            <h2 className="text-base font-semibold text-zinc-100">
              {tf("Move {what}", {
                what: mode === "images" ? tp("{n} files", count) : tp("{n} rewards", count),
              })}
            </h2>
            <p className="text-xs text-zinc-400">
              {mode === "images"
                ? t("Choose a reward — or type a new folder.")
                : t("Choose a destination month — or a reward to merge into.")}
            </p>
          </div>
          <button onClick={onClose} className="text-zinc-500 hover:text-zinc-300">
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex min-h-[16rem] flex-1 overflow-x-auto">
          <PickerCol label={t("Creator")}>
            {artists.map((a) => (
              <PickerRow
                key={a.id}
                active={a.id === aId}
                onClick={() => {
                  setAId(a.id);
                  setPId(null);
                  setMId(null);
                  setRId(null);
                  closeForm();
                  setFolder(null);
                  setNewPlat(null);
                  setPlatDraft(null);
                }}
              >
                <span className="truncate">{a.name}</span>
              </PickerRow>
            ))}
          </PickerCol>

          {artist && (
            <PickerCol
              label={t("Platform")}
              footer={
                platDraft === null ? (
                  <NewRow label={t("New platform…")} onClick={() => setPlatDraft("")} />
                ) : (
                  <div className="space-y-1.5 px-1.5 py-1.5">
                    <input
                      autoFocus
                      data-enter-local
                      list="micoll-move-platforms"
                      placeholder={t("New platform name")}
                      value={platDraft}
                      onChange={(e) => setPlatDraft(e.target.value)}
                      onKeyDown={(e) => {
                        // Enter here only adds the platform, it doesn't move yet
                        if (e.key === "Enter") {
                          e.preventDefault();
                          e.stopPropagation();
                          commitPlatform();
                        } else if (e.key === "Escape") {
                          e.stopPropagation();
                          setPlatDraft(null);
                        }
                      }}
                      className={cn(dlg.input, "h-8 px-2")}
                    />
                    <datalist id="micoll-move-platforms">
                      {platSuggestions.map((o) => (
                        <option key={o} value={o} />
                      ))}
                    </datalist>
                    {platBlocked && <p className="px-0.5 text-xs text-amber-300">{t("“Misc” can’t be a platform.")}</p>}
                    <div className="flex justify-end gap-1.5">
                      <Button variant="ghost" size="sm" onClick={() => setPlatDraft(null)}>
                        {t("Cancel")}
                      </Button>
                      <Button
                        variant="primary"
                        size="sm"
                        disabled={!platDraft.trim() || platBlocked}
                        onClick={commitPlatform}
                      >
                        <Check className="h-3.5 w-3.5" />
                        {t("Add")}
                      </Button>
                    </div>
                  </div>
                )
              }
            >
              {artist.platforms.map((p) => (
                <PickerRow
                  key={p.id}
                  active={p.id === pId}
                  onClick={() => {
                    setPId(p.id);
                    setMId(null);
                    setRId(null);
                    closeForm();
                    setFolder(null);
                    setNewPlat(null);
                  }}
                >
                  <span className="truncate">{p.name}</span>
                </PickerRow>
              ))}
              {/* the new platform, shown where it will appear */}
              {newPlat && (
                <PickerRow active onClick={() => setForm("period")}>
                  <span className="truncate">{newPlat}</span>
                  <span className="shrink-0 text-[10px] text-zinc-400">{t("new")}</span>
                </PickerRow>
              )}
            </PickerCol>
          )}

          {(platform || newPlat) && (
            <PickerCol
              wide
              label={t("Month")}
              footer={
                <>
                  {form !== "period" && (
                    <NewRow label={t("New year / month…")} onClick={() => openForm("period")} />
                  )}
                  {form === "period" && (
                    <div className="space-y-1.5 px-1.5 py-1.5" onKeyDown={custom ? undefined : onFormKey}>
                      <FormHead label={t("New year / month")} onClose={closeForm} />
                      {custom ? (
                        <>
                          <NameCombo
                            live
                            typos
                            autoFocus
                            value={newYear}
                            onCommit={setNewYear}
                            suggestions={customYearNames(months)}
                            placeholder={t("Year name — leave blank for Misc")}
                            onEnter={confirm}
                            className={cn(dlg.input, "h-8 px-2")}
                          />
                          <NameCombo
                            live
                            typos
                            value={newMonth}
                            onCommit={setNewMonth}
                            suggestions={customMonthNames(months, newYear)}
                            placeholder={t("Month name — optional")}
                            onEnter={confirm}
                            className={cn(dlg.input, "h-8 px-2")}
                          />
                        </>
                      ) : (
                        <>
                          <input
                            autoFocus
                            inputMode="numeric"
                            placeholder={t("Year — empty for Misc")}
                            value={newYear}
                            onChange={(e) => setNewYear(e.target.value)}
                            className={cn(dlg.input, "h-8 px-2")}
                          />
                          <input
                            placeholder={t("Month — 1–12 or “Mar”")}
                            value={newMonth}
                            onChange={(e) => setNewMonth(e.target.value)}
                            className={cn(dlg.input, "h-8 px-2")}
                          />
                        </>
                      )}
                      {/* what gets made (empty year -> Misc, empty month -> the year itself) */}
                      <p className={cn("text-[11px]", periodError ? "text-amber-300" : "truncate text-zinc-500")}>
                        {periodError ||
                          (newPlat
                            ? tf("Creates “{platform} › {period}”", { platform: newPlat, period: newLabel })
                            : tf("Creates “{period}”", { period: newLabel }))}
                      </p>
                    </div>
                  )}
                  {cardsHere && form !== "card" && (
                    <NewRow label={t("New card…")} onClick={() => openForm("card")} />
                  )}
                  {form === "card" && (
                    <div className="space-y-1.5 px-1.5 py-1.5" onKeyDown={onFormKey}>
                      <FormHead label={t("New card")} onClose={closeForm} />
                      <input
                        autoFocus
                        placeholder={t("Card name")}
                        value={cardName}
                        onChange={(e) => setCardName([...e.target.value].slice(0, NAMED_CARD_MAX).join(""))}
                        className={cn(dlg.input, "h-8 px-2")}
                      />
                      <input
                        inputMode="numeric"
                        placeholder={t("Year — empty for Misc")}
                        value={newYear}
                        onChange={(e) => setNewYear(e.target.value)}
                        className={cn(dlg.input, "h-8 px-2")}
                      />
                      {(!yearOk || cardTyped) && (
                        <p className={cn("text-[11px]", yearOk ? "truncate text-zinc-500" : "text-amber-300")}>
                          {!yearOk
                            ? periodError
                            : sameCard
                              ? tf("“{name}” is already there.", { name: sameCard.label })
                              : tf("Creates “{period}”", { period: newLabel })}
                        </p>
                      )}
                    </div>
                  )}
                  {/* no Misc yet: one click picks it, the move makes the folder */}
                  {!miscMonth && (
                    <NewRow
                      label={t("Misc folder")}
                      hint={t("no date")}
                      active={toMisc}
                      onClick={() => openForm("misc")}
                    />
                  )}
                </>
              }
            >
              {/* collab-only months can't be targets (no DB row) */}
              {months.map((m) => (
                <PickerRow
                  key={m.id}
                  active={m.id === mId}
                  onClick={() => {
                    setMId(m.id);
                    setRId(null);
                    closeForm();
                  }}
                >
                  <Folder className="h-3.5 w-3.5 shrink-0 text-zinc-500" />
                  <span className="truncate">
                    {m.yearName && m.month != null ? `${m.yearName} › ${m.label}` : m.label}
                  </span>
                  {monthHint(m) && (
                    <span className="shrink-0 text-[10px] text-zinc-500">{t(monthHint(m))}</span>
                  )}
                </PickerRow>
              ))}
            </PickerCol>
          )}

          {(month || periodNew) && (
            <PickerCol
              label={mode === "images" ? t("Reward") : t("Reward (merge)")}
              // files can go into a folder that isn't there yet
              footer={
                mode !== "images" ? undefined : !folderOpen ? (
                    <NewRow
                      label={t("New folder…")}
                      onClick={() => {
                        setFolder("");
                        setRId(null);
                      }}
                    />
                  ) : (
                    <div className="space-y-1.5 px-1.5 py-1.5" onKeyDown={onFormKey}>
                      {periodNew ? (
                        <p className="px-0.5 text-xs font-medium text-zinc-300">{t("New folder")}</p>
                      ) : (
                        <FormHead label={t("New folder")} onClose={() => setFolder(null)} />
                      )}
                      <input
                        // a typed year/card has the focus first, Misc has nothing to type
                        autoFocus={!periodNew || form === "misc"}
                        placeholder={t("Folder name")}
                        value={folder ?? ""}
                        onChange={(e) => {
                          setFolder(e.target.value);
                          setRId(null);
                        }}
                        className={cn(dlg.input, "h-8 px-2")}
                      />
                      {sameReward && (
                        <p className={cn("text-[11px]", folderIsSource ? "text-amber-300" : "text-zinc-500")}>
                          {folderIsSource
                            ? t("The files are already in there.")
                            : tf("“{name}” is already there — the files go into it.", { name: sameReward.title })}
                        </p>
                      )}
                    </div>
                  )
              }
            >
              {/* no borrowed collabs (would write into another creator's folder) */}
              {destRewards.length === 0
                ? !periodNew && <p className="px-2 py-2 text-xs text-zinc-500">{t("No rewards.")}</p>
                : destRewards.map((r) => (
                    <PickerRow
                      key={r.id}
                      active={r.id === rId}
                      disabled={isExcludedReward(r.id)}
                      onClick={() => {
                        setRId(r.id === rId ? null : r.id);
                        setFolder(null);
                      }}
                    >
                      <Folder className="h-3.5 w-3.5 shrink-0 text-zinc-500" />
                      <span className="truncate">{r.title}</span>
                    </PickerRow>
                  ))}
            </PickerCol>
          )}
        </div>

        <div className={cn("flex items-center justify-between gap-2 border-t px-5 py-3", dlg.divider)}>
          <span className="truncate text-xs text-zinc-500">
            {artist?.name}
            {platform ? ` › ${platform.name}` : newPlat ? ` › ${newPlat}` : ""}
            {month ? ` › ${month.label}` : form || toMisc ? newLabel && ` › ${newLabel}` : ""}
            {rId
              ? ` › ${destRewards.find((r) => r.id === rId)?.title ?? ""}`
              : folderTyped && ` › ${sameReward?.title ?? folderTyped}`}
          </span>
          <div className="flex gap-2">
            <Button variant="ghost" onClick={onClose}>
              {t("Cancel")}
            </Button>
            <Button variant="primary" disabled={!dest} onClick={confirm}>
              <FolderInput className="h-4 w-4" />
              {mode === "rewards" && rId ? t("Merge here") : t("Move here")}
            </Button>
          </div>
        </div>
      </motion.div>
    </div>,
    document.body,
  );
}

/**
 * Small dialog to name a new folder (or a missing-reward card). With years it also
 * shows a year picker (existing or new, created on disk).
 */
export function NewFolderDialog({
  onCreate,
  onClose,
  title = "New folder",
  initial = "New folder",
  hint,
  years,
  initialYear,
  yearWords = false,
  confirmLabel,
  coverPick = false,
  maxLength,
}: {
  onCreate: (name: string, year?: string, cover?: string) => void;
  onClose: () => void;
  /** Title of the dialog. */
  title?: string;
  /** Pre-filled value. */
  initial?: string;
  /** Optional help text under the input. */
  hint?: string;
  /** Existing years (newest first). Shows the year picker when set. */
  years?: (number | string)[];
  /** Pre-filled year (newest existing, else this year). */
  initialYear?: string;
  /** The custom style: a year is any word. */
  yearWords?: boolean;
  /** The button, "Create" by default. */
  confirmLabel?: string;
  /** Offer an optional cover picture (a missing reward's own preview). */
  coverPick?: boolean;
  /** The longest name allowed (a counter shows under the field). */
  maxLength?: number;
}) {
  const t = useT();
  const [name, setName] = useState(initial);
  const [cover, setCover] = useState<string | null>(null);
  const chooseCover = async () => {
    const picked = await openDialog({
      multiple: false,
      filters: [{ name: "Image", extensions: ["jpg", "jpeg", "png", "webp", "gif", "bmp"] }],
    });
    if (typeof picked === "string") setCover(picked);
  };
  // or drop a picture anywhere on the dialog
  const coverDrop = useFileDrop("image", t("Use as cover"), (p) => setCover(p[0]), { enabled: coverPick });
  const showYear = years !== undefined;
  // start empty so the datalist shows all years
  const [year, setYear] = useState(initialYear ?? "");
  // name is needed, year is optional (empty = Misc, otherwise 4 digits)
  const yearOk = !showYear || yearWords || year.trim() === "" || /^\d{4}$/.test(year.trim());
  const valid = !!name.trim() && yearOk;
  const submit = () => valid && onCreate(name.trim(), showYear ? year.trim() : undefined, cover ?? undefined);

  // premium themes get their own surface, standard ones the dark dialog
  const { panel: panelClass, input: inputClass, primary: createClass } = useDialogTheme();
  return createPortal(
    <div data-drop-block="" className="fixed inset-0 z-[60] flex items-center justify-center bg-black/60 p-4 backdrop-blur-sm">
      <motion.div
        initial={{ opacity: 0, y: 12, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        className={cn("w-[24rem] p-5", panelClass)}
        {...coverDrop}
      >
        <div className="mb-3 flex items-center justify-between">
          <h2 className="text-base font-semibold text-zinc-100">{title}</h2>
          <button onClick={onClose} className="text-zinc-500 hover:text-zinc-300">
            <X className="h-4 w-4" />
          </button>
        </div>
        <input
          autoFocus
          value={name}
          maxLength={maxLength}
          onChange={(e) => setName(maxLength ? [...e.target.value].slice(0, maxLength).join("") : e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && valid) submit();
            if (e.key === "Escape") onClose();
          }}
          onFocus={(e) => e.target.select()}
          className={inputClass}
        />
        {maxLength != null && (
          <p className="mt-1 text-right text-[11px] tabular-nums text-zinc-500">
            {[...name].length}/{maxLength}
          </p>
        )}
        {showYear && (
          <>
            {yearWords ? (
              <NameCombo
                live
                typos
                value={year}
                onCommit={setYear}
                suggestions={(years ?? []).map(String)}
                placeholder={t("Year name (optional) — pick, type a new one, or leave blank for Misc")}
                onEnter={() => valid && submit()}
                onEscape={onClose}
                className={cn(inputClass, "mt-2")}
              />
            ) : (
              <>
                <input
                  list="micoll-folder-years"
                  inputMode="numeric"
                  value={year}
                  onChange={(e) => setYear(e.target.value.replace(/[^0-9]/g, "").slice(0, 4))}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && valid) submit();
                    if (e.key === "Escape") onClose();
                  }}
                  placeholder={t("Year (optional) — pick, type a new one, or leave blank for Misc")}
                  className={cn(inputClass, "mt-2")}
                />
                <datalist id="micoll-folder-years">
                  {(years ?? []).map((y) => (
                    <option key={y} value={String(y)} />
                  ))}
                </datalist>
              </>
            )}
            {year.trim() === "" && (
              <p className="mt-1 text-xs text-zinc-500">{t("No year → filed under “Misc”.")}</p>
            )}
          </>
        )}
        {coverPick && (
          <div className="mt-3 flex items-center gap-2">
            <Button variant="outline" size="sm" onClick={() => void chooseCover()}>
              <ImagePlus className="h-4 w-4" />
              {cover ? t("Other cover…") : t("Choose a cover… (optional)")}
            </Button>
            {cover && (
              <>
                <span className="min-w-0 flex-1 truncate text-xs text-zinc-400" title={cover}>
                  {cover.split(/[\\/]/).pop()}
                </span>
                <button
                  onClick={() => setCover(null)}
                  title={t("No cover")}
                  className="shrink-0 text-zinc-500 hover:text-zinc-300"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </>
            )}
          </div>
        )}
        {hint && <p className="mt-2 text-xs text-zinc-500">{hint}</p>}
        <div className="mt-4 flex justify-end gap-2">
          <Button variant="ghost" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button variant="primary" disabled={!valid} onClick={submit} className={createClass}>
            <Check className="h-4 w-4" />
            {confirmLabel ?? t("Create")}
          </Button>
        </div>
      </motion.div>
    </div>,
    document.body,
  );
}

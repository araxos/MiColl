import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { motion } from "framer-motion";
import { Plus, Tags, X } from "lucide-react";
import { Button } from "@/components/ui/Button";
import { getRewardTags, TAG_MAX, TAGS_PER_REWARD } from "@/api/library";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useT, useTf, useTp } from "@/lib/i18n";
import { cn } from "@/lib/utils";

/** A tag as the backend keeps it (db::clean_tag): spaces squeezed, no commas. */
export function cleanTag(raw: string): string {
  return raw
    .split(/[\s,]+/)
    .filter(Boolean)
    .join(" ")
    .slice(0, TAG_MAX)
    .trimEnd();
}

const low = (s: string) => s.toLowerCase();

/** A tag in the dialog: on how many of the rewards it is now. */
interface Row {
  tag: string;
  /** on this many of the rewards (count = on all) */
  on: number;
}

/**
 * Tags for one reward or several at once. A tag every reward has is a plain chip, one
 * only some have shows "2/5" and a click puts it on all of them. X takes a tag off all of
 * them, the input adds one (Enter or comma), with the library's tags as suggestions.
 * Saving sends only what changed, so each reward keeps its other tags.
 */
export function TagDialog({
  rewardTags,
  busy = false,
  onSave,
  onCancel,
}: {
  /** the tags each reward has now (one entry per reward) */
  rewardTags: string[][];
  busy?: boolean;
  onSave: (add: string[], remove: string[]) => void;
  onCancel: () => void;
}) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const dlg = useDialogTheme();
  const count = rewardTags.length;

  // what the rewards have when the dialog opens
  const start = useMemo<Row[]>(() => {
    const rows: Row[] = [];
    for (const tags of rewardTags)
      for (const tag of tags) {
        const row = rows.find((r) => low(r.tag) === low(tag));
        if (row) row.on += 1;
        else rows.push({ tag, on: 1 });
      }
    return rows;
  }, [rewardTags]);

  const [rows, setRows] = useState<Row[]>(start);
  const [text, setText] = useState("");
  const [library, setLibrary] = useState<{ tag: string; count: number }[]>([]);
  // the suggestion arrows / Tab picked, null = the first one starting with what's typed
  const [pick, setPick] = useState<number | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    getRewardTags()
      .then(setLibrary)
      .catch(() => setLibrary([]));
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) {
        e.stopPropagation();
        onCancel();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [busy, onCancel]);

  const has = (tag: string) => rows.some((r) => low(r.tag) === low(tag));
  const full = rows.filter((r) => r.on >= count).length >= TAGS_PER_REWARD;

  /** Put a tag on all of the rewards (in the library's spelling when it's known). */
  const add = (raw: string) => {
    const tag = cleanTag(raw);
    if (!tag) return;
    const known = library.find((l) => low(l.tag) === low(tag))?.tag ?? tag;
    setRows((rs) =>
      rs.some((r) => low(r.tag) === low(known))
        ? rs.map((r) => (low(r.tag) === low(known) ? { ...r, on: count } : r))
        : full
          ? rs
          : [...rs, { tag: known, on: count }],
    );
    setText("");
    setPick(null);
  };
  const drop = (tag: string) => setRows((rs) => rs.filter((r) => low(r.tag) !== low(tag)));

  // the library's tags that fit what's typed: starting with it first, then containing it
  const query = low(cleanTag(text));
  const suggestions = useMemo(() => {
    const free = library.filter((l) => !has(l.tag));
    if (!query) return free.slice(0, 14);
    const starts = free.filter((l) => low(l.tag).startsWith(query));
    const inside = free.filter((l) => !low(l.tag).startsWith(query) && low(l.tag).includes(query));
    return [...starts, ...inside].slice(0, 8);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [library, query, rows]);
  const typedIsNew = !!query && !has(query) && !library.some((l) => low(l.tag) === query);
  const picked = pick ?? (query && suggestions[0] && low(suggestions[0].tag).startsWith(query) ? 0 : -1);

  /** What changed against the start: added to all, taken off all. */
  const changes = (extra: string[]) => {
    const now = [...rows];
    for (const e of extra) {
      const tag = cleanTag(e);
      if (tag && !now.some((r) => low(r.tag) === low(tag))) now.push({ tag, on: count });
    }
    const addTags = now
      .filter((r) => r.on >= count && (start.find((s) => low(s.tag) === low(r.tag))?.on ?? 0) < count)
      .map((r) => r.tag);
    const removeTags = start.filter((s) => !now.some((r) => low(r.tag) === low(s.tag))).map((s) => s.tag);
    return { addTags, removeTags };
  };
  const save = () => {
    // a tag still in the input counts too
    const { addTags, removeTags } = changes(text.trim() ? [text] : []);
    onSave(addTags, removeTags);
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (busy) return;
    const list = query ? suggestions : [];
    if (e.key === "ArrowDown" && list.length) {
      e.preventDefault();
      setPick((picked + 1) % list.length);
    } else if (e.key === "ArrowUp" && list.length) {
      e.preventDefault();
      setPick(picked <= 0 ? list.length - 1 : picked - 1);
    } else if (e.key === "Tab" && list.length) {
      e.preventDefault();
      add(list[Math.max(picked, 0)]?.tag ?? text);
    } else if (e.key === "Enter") {
      e.preventDefault();
      // Enter on an empty input saves, otherwise it adds the picked suggestion (a comma
      // adds exactly what's typed)
      if (!text.trim()) save();
      else add(list[picked]?.tag ?? text);
    } else if (e.key === "," || e.key === ";") {
      e.preventDefault();
      add(text);
    } else if (e.key === "Backspace" && !text && rows.length) {
      drop(rows[rows.length - 1].tag);
    }
  };

  return createPortal(
    <div
      className="fixed inset-0 z-[120] flex items-center justify-center bg-black/60 p-4 backdrop-blur-sm"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && !busy) onCancel();
      }}
    >
      <motion.div
        initial={{ opacity: 0, y: 12, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        role="dialog"
        aria-label={t("Tags")}
        className={cn("w-[30rem] max-w-full p-5", dlg.panel)}
      >
        <div className="flex items-start gap-3">
          <div className={cn("flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-white/5", dlg.accentText)}>
            <Tags className="h-5 w-5" />
          </div>
          <div className="min-w-0">
            <h2 className="text-base font-semibold text-zinc-100">
              {count > 1 ? tp("Tags for {n} rewards", count) : t("Tags")}
            </h2>
            <p className="mt-1 text-sm text-zinc-400">
              {t("Character, outfit, occasion … Tags find rewards across all your creators.")}
            </p>
          </div>
        </div>

        {/* the tags they have: X takes one off, a partial one is put on all by a click */}
        <div
          className={cn("mt-4 flex min-h-[2.5rem] flex-wrap items-center gap-1.5 p-1.5", dlg.field)}
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) {
              e.preventDefault();
              inputRef.current?.focus();
            }
          }}
        >
          {rows.map((r) => {
            const partial = r.on < count;
            return (
              <span
                key={low(r.tag)}
                className={cn(
                  "inline-flex max-w-full items-center gap-1 py-0.5 pl-2 pr-1 text-xs",
                  partial ? cn(dlg.control, "opacity-70") : dlg.controlOn,
                )}
              >
                {partial ? (
                  <button
                    type="button"
                    className="truncate"
                    title={tf("On {on} of {n} rewards. Click to put it on all of them.", { on: r.on, n: count })}
                    onClick={() => add(r.tag)}
                  >
                    {r.tag} <span className="text-zinc-400">{r.on}/{count}</span>
                  </button>
                ) : (
                  <span className="truncate">{r.tag}</span>
                )}
                <button
                  type="button"
                  aria-label={tf("Remove {tag}", { tag: r.tag })}
                  title={count > 1 ? t("Remove from all of them") : t("Remove")}
                  onClick={() => drop(r.tag)}
                  className="rounded p-0.5 text-zinc-400 hover:bg-white/10 hover:text-zinc-100"
                >
                  <X className="h-3 w-3" />
                </button>
              </span>
            );
          })}
          <input
            ref={inputRef}
            autoFocus
            value={text}
            maxLength={TAG_MAX + 10}
            onChange={(e) => {
              setText(e.target.value);
              setPick(null);
            }}
            onKeyDown={onKeyDown}
            disabled={full}
            placeholder={rows.length ? t("Add a tag…") : t("e.g. 2B, Bunny, Halloween")}
            className="h-7 min-w-[8rem] flex-1 bg-transparent px-1.5 text-sm text-zinc-100 outline-none placeholder:text-zinc-500 disabled:opacity-50"
          />
        </div>
        {full && (
          <p className="mt-1.5 text-xs text-zinc-500">{tf("At most {n} tags per reward.", { n: TAGS_PER_REWARD })}</p>
        )}

        {/* typed: the matching tags of the library (arrows + Tab pick one); empty: the most used */}
        {(suggestions.length > 0 || typedIsNew) && (
          <div className="mt-3">
            <p className="mb-1.5 text-[11px] font-semibold uppercase tracking-wide text-zinc-500">
              {query ? t("Matching tags") : t("Your tags")}
            </p>
            <div className="flex flex-wrap gap-1.5">
              {suggestions.map((s, i) => (
                <button
                  key={low(s.tag)}
                  type="button"
                  onClick={() => {
                    add(s.tag);
                    inputRef.current?.focus();
                  }}
                  className={cn(
                    "inline-flex items-center gap-1 px-2 py-1 text-xs",
                    query && i === picked ? dlg.controlOn : dlg.control,
                  )}
                >
                  {s.tag}
                  <span className="text-[10px] text-zinc-500">{s.count}</span>
                </button>
              ))}
              {typedIsNew && (
                <button
                  type="button"
                  onClick={() => add(text)}
                  className={cn("inline-flex items-center gap-1 px-2 py-1 text-xs", dlg.control)}
                >
                  <Plus className="h-3 w-3" />
                  {tf("New tag “{tag}”", { tag: cleanTag(text) })}
                </button>
              )}
            </div>
          </div>
        )}

        <div className="mt-5 flex items-center justify-end gap-2">
          {start.length > 0 && rows.length > 0 && (
            <Button variant="ghost" onClick={() => setRows([])} disabled={busy} className="mr-auto">
              {t("Remove all")}
            </Button>
          )}
          <Button variant="ghost" onClick={onCancel} disabled={busy}>
            {t("Cancel")}
          </Button>
          <Button variant="primary" onClick={save} disabled={busy} className={dlg.primary}>
            {busy ? t("Working…") : t("Save")}
          </Button>
        </div>
      </motion.div>
    </div>,
    document.body,
  );
}

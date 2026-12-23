import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { motion } from "framer-motion";
import { Merge, Pencil } from "lucide-react";
import { Button } from "@/components/ui/Button";
import { cleanTag } from "@/components/TagDialog";
import { TAG_MAX } from "@/api/library";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useT, useTf, useTp } from "@/lib/i18n";
import { cn } from "@/lib/utils";

const low = (s: string) => s.toLowerCase();

export interface TagInfo {
  tag: string;
  count: number;
}

/**
 * Rename a tag everywhere, or merge it into another one. Renaming to a name that's
 * already a tag is a merge too, the dialog says so and the button changes.
 */
export function TagEditDialog({
  mode,
  tag,
  count,
  library,
  offered,
  busy = false,
  onSave,
  onCancel,
}: {
  mode: "rename" | "merge";
  tag: string;
  /** rewards that carry it */
  count: number;
  /** every tag there is, to see when a new name is taken */
  library: TagInfo[];
  /** the tags to merge into (what the page shows) */
  offered: TagInfo[];
  busy?: boolean;
  onSave: (to: string) => void;
  onCancel: () => void;
}) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const dlg = useDialogTheme();
  const merging = mode === "merge";
  const [text, setText] = useState(merging ? "" : tag);
  const [target, setTarget] = useState<string | null>(null);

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

  const typed = cleanTag(text);
  const others = useMemo(() => offered.filter((o) => low(o.tag) !== low(tag)), [offered, tag]);
  const shown = others.filter((o) => !typed || low(o.tag).includes(low(typed)));
  // renaming to another tag that exists
  const taken = merging ? undefined : library.find((l) => low(l.tag) === low(typed) && low(l.tag) !== low(tag));
  const to = merging ? target : typed;
  const valid = !!to && to !== tag;
  const save = () => {
    if (valid && !busy) onSave(to);
  };
  const Icon = merging ? Merge : Pencil;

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
        aria-label={merging ? t("Merge tag") : t("Rename tag")}
        className={cn("w-[28rem] max-w-full p-5", dlg.panel)}
      >
        <div className="flex items-start gap-3">
          <div className={cn("flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-white/5", dlg.accentText)}>
            <Icon className="h-5 w-5" />
          </div>
          <div className="min-w-0 flex-1">
            <h2 className="text-base font-semibold text-zinc-100">{merging ? t("Merge tag") : t("Rename tag")}</h2>
            <p className="mt-1 break-words text-sm text-zinc-300">
              {merging
                ? tf("Pick the tag that stays. “{tag}” turns into it on every reward.", { tag })
                : t("The new name goes on every reward that has this tag.")}
            </p>
          </div>
          <span className="shrink-0 pt-1 text-xs text-zinc-300">{tp("{n} rewards", count)}</span>
        </div>

        <input
          autoFocus
          value={text}
          maxLength={TAG_MAX}
          aria-label={merging ? t("Find a tag…") : t("New name")}
          placeholder={merging ? t("Find a tag…") : t("New name")}
          onFocus={(e) => e.currentTarget.select()}
          onChange={(e) => {
            setText(e.target.value);
            setTarget(null);
          }}
          onKeyDown={(e) => {
            if (e.key !== "Enter") return;
            e.preventDefault();
            // merging: Enter picks the only match first, the next Enter merges
            if (merging && !target && shown.length === 1) setTarget(shown[0].tag);
            else save();
          }}
          className={cn("mt-4", dlg.input)}
        />

        {merging &&
          (shown.length ? (
            <div className="mt-3 flex max-h-48 flex-wrap gap-1.5 overflow-y-auto">
              {shown.map((o) => (
                <button
                  key={low(o.tag)}
                  type="button"
                  aria-pressed={target === o.tag}
                  onClick={() => setTarget(o.tag)}
                  className={cn(
                    "inline-flex items-center gap-1.5 px-2.5 py-1 text-sm",
                    target === o.tag ? dlg.controlOn : dlg.control,
                  )}
                >
                  {o.tag}
                  <span className="text-xs opacity-60">{o.count}</span>
                </button>
              ))}
            </div>
          ) : (
            <p className="mt-3 text-sm text-zinc-300">{t("No tag matches.")}</p>
          ))}
        {taken && (
          <p className={cn("mt-2 break-words text-sm", dlg.accentText)}>
            {tf("“{tag}” is already a tag, the two become one.", { tag: taken.tag })}
          </p>
        )}

        <div className="mt-5 flex justify-end gap-2">
          <Button variant="ghost" onClick={onCancel} disabled={busy}>
            {t("Cancel")}
          </Button>
          <Button variant="primary" onClick={save} disabled={busy || !valid} className={dlg.primary}>
            {busy ? t("Working…") : merging || taken ? t("Merge") : t("Rename")}
          </Button>
        </div>
      </motion.div>
    </div>,
    document.body,
  );
}

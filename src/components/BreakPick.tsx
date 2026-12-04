import { ThemedSelect } from "@/components/ThemedSelect";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useMonthsShort, useT } from "@/lib/i18n";
import { cn } from "@/lib/utils";

/** A break of one month or over a period, as the fields hold it (text while typing). */
export interface BreakPick {
  range: boolean;
  fromYear: string;
  fromMonth: string;
  toYear: string;
  toMonth: string;
}

/** A month as a running number (months since year 0), so ranges are easy to compare. */
export const monthIndex = (year: number, month: number) => year * 12 + month - 1;

/** A new pick: this month, one month. */
export function breakPickNow(): BreakPick {
  const d = new Date();
  const y = String(d.getFullYear());
  const m = String(d.getMonth() + 1);
  return { range: false, fromYear: y, fromMonth: m, toYear: y, toMonth: m };
}

/** The pick's first and last month, or null while it isn't a real range yet. */
export function breakPickBounds(
  p: BreakPick,
): { from: { year: number; month: number }; to: { year: number; month: number } } | null {
  const fy = Number(p.fromYear);
  const fm = Number(p.fromMonth);
  const ty = p.range ? Number(p.toYear) : fy;
  const tm = p.range ? Number(p.toMonth) : fm;
  const ok = (y: number, m: number) => y >= 1000 && y <= 9999 && m >= 1 && m <= 12;
  if (!ok(fy, fm) || !ok(ty, tm)) return null;
  if (monthIndex(ty, tm) < monthIndex(fy, fm)) return null;
  return { from: { year: fy, month: fm }, to: { year: ty, month: tm } };
}

/**
 * The fields of a break: "One month" or "Period" and the month(s), year typed, month
 * picked. Used by the Break button and by a break card's "Change break".
 */
export function BreakPickFields({ value, onChange }: { value: BreakPick; onChange: (p: BreakPick) => void }) {
  const t = useT();
  const months = useMonthsShort();
  const { field, control, controlOn } = useDialogTheme();
  const set = (part: Partial<BreakPick>) => onChange({ ...value, ...part });
  const options = months.map((mn, idx) => ({ value: String(idx + 1), label: mn }));
  const row = (year: string, month: string, onYear: (v: string) => void, onMonth: (v: string) => void) => (
    <div className="flex items-center gap-2">
      <input
        value={year}
        onChange={(e) => onYear(e.target.value.replace(/[^0-9]/g, "").slice(0, 4))}
        placeholder={t("Year")}
        className={cn(
          "h-8 w-16 px-2 text-xs text-zinc-100 outline-none placeholder:text-zinc-500",
          field,
        )}
      />
      {/* not a native <select>: Windows draws its list grey */}
      <ThemedSelect
        value={month}
        onChange={onMonth}
        options={options}
        className={cn("h-8 min-w-0 flex-1 px-2 text-xs text-zinc-100", field)}
        minWidth={120}
      />
    </div>
  );
  const bad = value.range && breakPickBounds(value) == null && value.toYear.length === 4;
  return (
    <div className="space-y-2">
      <div className="grid grid-cols-2 gap-1.5" role="radiogroup">
        {[false, true].map((range) => (
          <button
            key={String(range)}
            type="button"
            role="radio"
            aria-checked={value.range === range}
            onClick={() =>
              // a new period starts and ends in the picked month, the end is then moved
              set(range && !value.range ? { range, toYear: value.fromYear, toMonth: value.fromMonth } : { range })
            }
            className={cn("h-7 px-2 text-xs font-medium", value.range === range ? controlOn : control)}
          >
            {range ? t("Period") : t("One month")}
          </button>
        ))}
      </div>
      {value.range && <div className="text-[11px] font-medium uppercase tracking-wide text-zinc-500">{t("From")}</div>}
      {row(
        value.fromYear,
        value.fromMonth,
        (v) => set({ fromYear: v }),
        (v) => set({ fromMonth: v }),
      )}
      {value.range && (
        <>
          <div className="text-[11px] font-medium uppercase tracking-wide text-zinc-500">{t("To")}</div>
          {row(
            value.toYear,
            value.toMonth,
            (v) => set({ toYear: v }),
            (v) => set({ toMonth: v }),
          )}
          {bad && <p className="text-[11px] text-rose-300">{t("The end is before the start.")}</p>}
        </>
      )}
    </div>
  );
}

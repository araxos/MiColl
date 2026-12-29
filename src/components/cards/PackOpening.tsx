import { useCallback, useEffect, useLayoutEffect, useRef, useState, type PointerEvent } from "react";
import { createPortal } from "react-dom";
import { motion } from "framer-motion";
import { save } from "@tauri-apps/plugin-dialog";
import { Camera, Gem, Gift, X } from "lucide-react";
import { useActions } from "@/actions";
import { cardsOpenPacks, cardsRevealed, windowSnapshot, windowSnapshotSave, type CardsStatus, type HoloPack } from "@/api/library";
import { FlareLayer } from "@/components/cards/CardFlare";
import { HoloCard } from "@/components/cards/HoloCard";
import { PackArt } from "@/components/cards/PackArt";
import { newHand, PACK_OUT, PACK_OUT_MS, PackCut, usePackLight, type PackCutHandle } from "@/components/cards/PackCut";
import { ThemeBonus } from "@/components/cards/ThemeBonus";
import { WishMeter } from "@/components/cards/WishMeter";
import { Button } from "@/components/ui/Button";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useCardMenu } from "@/lib/cardMenu";
import { cardsStandStill } from "@/lib/holoCards";
import { FOIL_NAMES, foilOfTheme, foilSwatch } from "@/lib/holoLook";
import { HOLO_FOILS } from "@/lib/holoPicture";
import { useT, useTf, useTp } from "@/lib/i18n";
import { playCardTurn, playPackOpen, warmPackSound } from "@/lib/packSound";
import { useAccent } from "@/lib/theme";
import { cn } from "@/lib/utils";

/** Two rows of cards (px): a row's names, the room between them, the buttons and the wish bar
    under them. A card is as high as what's left (see `gridTemplateColumns`). */
const ROW_NAME = 28;
const ROW_GAP = 14;
const ROW_BUTTONS = 92;
const ROW_BAR = 44;

/** "1": it doesn't ask anymore when wishes are missing ("Don’t show this again"). */
const WARN_OFF = "micoll.wishWarnOff";

/** The mouse over an element as --px / --py (-1..1), the pack's foil moves with it. */
export function followPointer(e: PointerEvent<HTMLElement>) {
  const r = e.currentTarget.getBoundingClientRect();
  e.currentTarget.style.setProperty("--px", (((e.clientX - r.left) / r.width) * 2 - 1).toFixed(3));
  e.currentTarget.style.setProperty("--py", (((e.clientY - r.top) / r.height) * 2 - 1).toFixed(3));
}

/** The mouse left it: the pack turns back. */
export function letPointerGo(e: PointerEvent<HTMLElement>) {
  e.currentTarget.style.removeProperty("--px");
  e.currentTarget.style.removeProperty("--py");
}

/**
 * Opening packs over the whole window: cut it open, turn the cards over one by one (or all),
 * then the next one. Or two at once: one cut opens both, their cards lie in two rows. The
 * packs are drawn and stored by the backend once they're cut through; what wasn't turned
 * over completely comes back as `pending`.
 */
export function PackOpening({
  pending,
  count,
  turned,
  packs,
  sfw,
  status,
  onWish,
  onClose,
}: {
  pending: HoloPack[];
  /** How many are opened at once at first (1 or 2). */
  count: number;
  /** Back from a card's folder: these cards of `pending` lay open already. */
  turned?: string[];
  /** Packs left to open. */
  packs: number;
  sfw: boolean;
  status: CardsStatus;
  /** Rather choose wishes first. */
  onWish: () => void;
  onClose: () => void;
}) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const dlg = useDialogTheme();
  const theme = useAccent();
  const { showToast } = useActions();
  const still = cardsStandStill();
  // wishes that count right now, and how many it takes
  // nothing left to pull
  const dry = status.wishesNeeded === 0;
  const wishes = { have: status.wishes.length, need: status.wishesNeeded };
  // the opened ones, a row each
  const [opened, setOpened] = useState<HoloPack[]>(pending);
  const cards = opened.flatMap((p) => p.cards);
  const [two, setTwo] = useState(count > 1 || pending.length > 1);
  const [phase, setPhase] = useState<"sealed" | "torn" | "cards">(pending.length ? "cards" : "sealed");
  const [open, setOpen] = useState<Set<string>>(() => new Set(turned));
  const back = useRef(!!turned);
  const menu = useCardMenu();
  const busy = useRef(false);
  // too few wishes: asked before the pack is torn, once for every number of them
  const [warn, setWarn] = useState(false);
  const [never, setNever] = useState(false);
  const fine = useRef(-1);
  const done = cards.length > 0 && phase === "cards" && cards.every((c) => open.has(c.id));
  // every pack is a new one to cut (`packs` already counts down while it opens)
  const [round, setRound] = useState(0);
  const cutter = useRef<PackCutHandle>(null);
  const cutLight = usePackLight(still);
  const cutLight2 = usePackLight(still);
  const hand = useRef(newHand());

  /** Asks about the wishes first. */
  const mayOpen = () => {
    if (busy.current || phase !== "sealed" || warn) return false;
    if (wishes.have >= wishes.need || fine.current === wishes.have || localStorage.getItem(WARN_OFF) === "1") return true;
    setWarn(true);
    return false;
  };
  const tear = async () => {
    if (!mayOpen()) return;
    busy.current = true;
    try {
      setOpened(await cardsOpenPacks(two ? 2 : 1, sfw, theme));
      setOpen(new Set());
      setPhase("torn");
      // (else the cut itself is heard)
      if (still) playPackOpen();
      window.setTimeout(() => setPhase("cards"), still ? 0 : PACK_OUT_MS);
    } catch (e) {
      const why = `${e}`;
      showToast({
        tone: why.startsWith("no-") ? "warn" : "error",
        title:
          why === "no-cards"
            ? t("There’s no card left to pull right now")
            : why === "no-packs"
              ? t("There’s no pack left")
              : t("The pack couldn’t be opened"),
        detail:
          why !== "no-cards"
            ? undefined
            : status.onlyTypes.length
              ? t("Your pack stays. More creator types bring more cards.")
              : t("Your pack stays. New pictures bring new cards."),
        problem: why.startsWith("no-") ? undefined : why,
      });
      onClose();
    } finally {
      busy.current = false;
    }
  };

  const polish = opened.reduce((sum, p) => sum + p.polish, 0);
  // a gold card brings a pack along (cards.rs, FOR_GOLD)
  const gold = cards.filter((c) => c.foil === "gold").length;
  useEffect(warmPackSound, []);
  const lies = useRef({ open, cards });
  lies.current = { open, cards };
  const turn = useCallback((id: string) => {
    if (lies.current.open.has(id)) return;
    const { cards, open } = lies.current;
    playCardTurn(cards.find((c) => c.id === id)?.foil ?? "prism", open.size);
    setOpen((o) => new Set(o).add(id));
  }, []);
  const turnAll = () => {
    const left = cards.filter((c) => !open.has(c.id));
    left.forEach((c, i) => window.setTimeout(() => turn(c.id), still ? 0 : i * (left.length > 5 ? 130 : 220)));
  };
  // they shine from the moment the last one lies open
  useEffect(() => {
    if (done) void cardsRevealed(opened.map((p) => p.id)).catch(() => {});
  }, [done, opened]);

  // the pulled cards as a picture, without the buttons (cards.css)
  const cardsRef = useRef<HTMLDivElement>(null);
  const [shooting, setShooting] = useState(false);
  const saveShot = async () => {
    const d = new Date();
    const two = (n: number) => `${n}`.padStart(2, "0");
    try {
      const dest = await save({
        defaultPath: `MiColl ${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}${two(d.getMinutes())}.png`,
        filters: [{ name: "PNG", extensions: ["png"] }],
        title: t("Save the screenshot"),
      });
      if (!dest) return;
      await windowSnapshotSave(dest);
      showToast({ tone: "success", title: t("Screenshot saved"), detail: dest });
    } catch (e) {
      showToast({ tone: "error", title: t("The screenshot couldn’t be saved"), problem: `${e}` });
    }
  };
  const shoot = async () => {
    const row = cardsRef.current;
    if (!row || shooting) return;
    setShooting(true);
    try {
      // (drawn without the buttons first)
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const all = [...row.children].map((c) => c.getBoundingClientRect());
      const left = Math.max(0, Math.min(...all.map((r) => r.left)) - 56);
      const right = Math.min(window.innerWidth, Math.max(...all.map((r) => r.right)) + 56);
      const top = Math.max(0, Math.min(...all.map((r) => r.top)) - 48);
      const bottom = Math.min(window.innerHeight, Math.max(...all.map((r) => r.bottom)) + 32);
      await windowSnapshot({ x: left, y: top, width: right - left, height: bottom - top });
      showToast({
        tone: "success",
        title: t("Screenshot copied"),
        detail: t("Paste it anywhere with Ctrl+V."),
        action: { label: t("Save as a file…"), onClick: () => void saveShot() },
      });
    } catch (e) {
      showToast({ tone: "error", title: t("The screenshot didn’t work"), problem: `${e}` });
    } finally {
      setShooting(false);
    }
  };

  // where the wish bar comes up to: into the free room under the buttons
  const meterRef = useRef<HTMLDivElement>(null);
  const controlsRef = useRef<HTMLDivElement>(null);
  const [rise, setRise] = useState({ by: 0, scale: 1 });
  useLayoutEffect(() => {
    if (!done) return;
    const place = () => {
      const bar = meterRef.current;
      const above = controlsRef.current?.getBoundingClientRect().bottom;
      if (!bar || above === undefined) return;
      const room = window.innerHeight - above;
      const scale = Math.min(1.35, Math.max(1, (room - 24) / bar.offsetHeight), (window.innerWidth - 32) / bar.offsetWidth);
      const middle = above + Math.max((bar.offsetHeight * scale) / 2 + 8, room * 0.4);
      setRise({ by: Math.max(0, bar.offsetTop + bar.offsetHeight / 2 - middle), scale });
    };
    place();
    window.addEventListener("resize", place);
    return () => window.removeEventListener("resize", place);
  }, [done]);

  const next = (both: boolean) => {
    back.current = false;
    setTwo(both);
    setOpened([]);
    hand.current = newHand();
    setPhase("sealed");
    setRound((r) => r + 1);
  };
  // Space / Enter go on: open it, turn the next card, the next pack
  const goOn = () => {
    if (phase === "sealed") still ? void tear() : cutter.current?.auto();
    else if (phase === "cards" && !done) turn(cards.find((c) => !open.has(c.id))!.id);
    else if (done && packs > 0 && !dry) next(two && packs > 1);
  };
  const answered = () => {
    if (never) localStorage.setItem(WARN_OFF, "1");
  };
  const anyway = () => {
    answered();
    fine.current = wishes.have;
    setWarn(false);
  };
  // (its own effect: the state has to be off before the pack tears)
  const tearNext = useRef(false);
  useEffect(() => {
    if (warn || !tearNext.current) return;
    tearNext.current = false;
    void tear();
  });
  const stageRef = useRef<HTMLDivElement>(null);
  const latest = useRef({ goOn, onClose, warn });
  latest.current = { goOn, onClose, warn };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" && e.key !== " " && e.key !== "Enter") return;
      // a card's menu, or what was opened from it, is on top: the key is for that
      const above = [...document.querySelectorAll("[data-menu-open],[role=dialog]")];
      if (above.some((el) => el !== stageRef.current && !stageRef.current?.contains(el))) return;
      // the question: its buttons take Space and Enter themselves
      if (latest.current.warn && e.key !== "Escape") return;
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.repeat) return;
      if (latest.current.warn) return setWarn(false);
      if (e.key === "Escape") latest.current.onClose();
      else latest.current.goOn();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  const n = Math.max(0, ...opened.map((p) => p.cards.length));
  const rows = opened.length > 1;
  // every row starts where its cards came out of the pack
  const from = (() => {
    const w = Math.min(272, window.innerHeight * 0.38);
    const gap = Math.min(30, Math.max(12, window.innerWidth * 0.02));
    const most = rows ? ((window.innerHeight * 0.5 - 143) * 5) / 7 : window.innerHeight * 0.42;
    const card = Math.min(240, most, (window.innerWidth - 64 - (n - 1) * gap) / Math.max(n, 1));
    const up = PACK_OUT.up * w * (340 / 230);
    const one = { scale: (w * PACK_OUT.width) / card, step: card + gap };
    const beside = (w + Math.min(96, window.innerWidth * 0.08)) / 2;
    // (under the row: its names and the buttons. There were only cards for one of two: the left)
    if (!rows) return [{ ...one, x: two ? -beside : 0, y: 82 - up }];
    const row = (card * 7) / 5 + ROW_NAME + ROW_GAP;
    // (the names, and what's under the rows: the buttons and the bar)
    // (they grow and shrink around the middle of card and name)
    const low = (ROW_NAME + ROW_BUTTONS + ROW_BAR) / 2 + ((one.scale - 1) * ROW_NAME) / 2;
    return [
      { ...one, x: -beside, y: low + row / 2 - up },
      { ...one, x: beside, y: low - row / 2 - up },
    ];
  })();
  return createPortal(
    <motion.div
      ref={stageRef}
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={{ duration: 0.2 }}
      role="dialog"
      aria-modal
      aria-label={t("Holo cards")}
      data-shooting={shooting ? "" : undefined}
      className="packs-stage fixed inset-0 z-[90] flex flex-col items-center justify-center overflow-hidden [--pair-gap:min(6rem,8vw)]"
    >
      {/* the title bar lies under it: the window can still be moved here */}
      <div data-tauri-drag-region className="absolute inset-x-0 top-0 z-10 h-14" />
      <Button variant="ghost" size="icon" aria-label={t("Close")} title={t("Close")} onClick={onClose} className="absolute right-2 top-2 z-10">
        <X className="h-5 w-5" />
      </Button>
      <ThemeBonus />
      {done && (
        <Button
          data-no-shot=""
          variant="ghost"
          size="icon"
          aria-label={t("Screenshot")}
          title={t("Screenshot")}
          onClick={() => void shoot()}
          disabled={shooting}
          // (next to the star, if the theme has one)
          className={cn("absolute top-2 z-10", foilOfTheme(theme) ? "right-[5.5rem]" : "right-12")}
        >
          <Camera className="h-5 w-5" />
        </Button>
      )}

      {!still && <FlareLayer />}

      {phase !== "cards" &&
        (still ? (
          <button
            key={round}
            type="button"
            aria-label={t("Open the pack")}
            onClick={() => void tear()}
            className="relative flex gap-[var(--pair-gap)] outline-none"
          >
            {(two ? [0, 1] : [0]).map((i) => (
              <span key={i} className="block w-[min(17rem,38vh)]">
                <PackArt />
              </span>
            ))}
            <span className="absolute inset-x-0 top-full mt-6 flex justify-center whitespace-nowrap text-center text-sm text-zinc-300">
              {t("Click the pack to tear it open")}
            </span>
          </button>
        ) : (
          <div key={round} className="flex gap-[var(--pair-gap)]">
            <PackCut
              handle={cutter}
              hand={hand}
              pair={two ? "left" : undefined}
              out={phase === "torn"}
              may={mayOpen}
              onCut={() => void tear()}
              light={cutLight}
            />
            {two && (
              <PackCut hand={hand} pair="right" out={phase === "torn" && rows} may={mayOpen} onCut={() => {}} light={cutLight2} />
            )}
          </div>
        ))}
      {[cutLight, cutLight2].map((l, i) => (
        <div key={i} ref={l.host} aria-hidden data-no-shot="" className="pointer-events-none absolute inset-0 z-[5]" />
      ))}

      {/* only a bar at the bottom until every card lies open: then it comes up and to the front, and counts */}
      <motion.div
        ref={meterRef}
        data-no-shot=""
        initial={false}
        animate={{ y: done ? -rise.by : 0, scale: done ? rise.scale : 1, opacity: done ? 1 : 0.55 }}
        transition={still ? { duration: 0 } : { type: "spring", stiffness: 70, damping: 15, mass: 1.1 }}
        className="pointer-events-none absolute inset-x-0 bottom-5 z-[6] mx-auto w-[min(27rem,72vw)]"
      >
        <WishMeter status={status} small mute={!done} wait={1100} />
      </motion.div>

      {warn && (
        <div className="absolute inset-0 z-20 flex items-center justify-center bg-black/60 p-4">
          <motion.div
            initial={{ opacity: 0, y: 12, scale: 0.98 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            className={cn("w-[27rem] p-5", dlg.panel)}
          >
            <h2 className="text-base font-semibold text-zinc-100">{t("Your wishes don’t count yet")}</h2>
            <p className="mt-1.5 text-sm text-zinc-300">
              {tf("{n} of {m} wish cards are chosen. Only with all of them can a wish be in the pack, and until then the counter rests.", {
                n: wishes.have,
                m: wishes.need,
              })}
            </p>
            <label className="mt-4 flex w-fit cursor-pointer items-center gap-2 text-sm text-zinc-300">
              <input
                type="checkbox"
                checked={never}
                onChange={(e) => setNever(e.target.checked)}
                className="h-4 w-4 accent-brand-500"
              />
              {t("Don’t show this again")}
            </label>
            <div className="mt-5 flex justify-end gap-2">
              <Button
                variant="outline"
                onClick={() => {
                  // (without animations the click that asked opens it, else it's cut now)
                  tearNext.current = still;
                  anyway();
                }}
              >
                {t("Open anyway")}
              </Button>
              <Button variant="primary" className={dlg.primary} onClick={() => (answered(), onWish())} autoFocus>
                {t("Choose wishes")}
              </Button>
            </div>
          </motion.div>
        </div>
      )}

      {phase === "cards" && opened.length > 0 && (
        <>
          <div
            ref={cardsRef}
            className="grid w-full justify-center gap-x-[clamp(12px,2vw,30px)] px-8"
            // as big as fits next to each other, never higher than the window
            style={{
              gridTemplateColumns: `repeat(${n}, minmax(0, min(15rem, ${rows ? "(50vh - 143px) * 5 / 7" : "42vh"})))`,
              rowGap: ROW_GAP,
            }}
          >
            {opened.flatMap((p, r) =>
              p.cards.map((c, i) => {
                const side = i - (n - 1) / 2;
                const start = from[r];
                return (
                  <motion.div
                    key={c.id}
                    initial={still || back.current ? false : { x: start.x - side * start.step, y: start.y, scale: start.scale }}
                    animate={{ x: 0, y: 0, scale: 1 }}
                    transition={{ type: "spring", stiffness: 170, damping: 21, delay: i * 0.05 }}
                    className="relative"
                    style={{ zIndex: open.has(c.id) ? 1 : 2, gridColumnStart: i + 1, gridRowStart: r + 1 }}
                  >
                    <HoloCard
                      card={c}
                      open={open.has(c.id)}
                      still={still}
                      onTurn={() => turn(c.id)}
                      onContextMenu={(e) =>
                        open.has(c.id)
                          ? menu(e, c.path, { packs: opened, count: two ? 2 : 1, open: [...open] })
                          : e.preventDefault()
                      }
                    />
                    <div
                      className={cn(
                        "relative text-center transition-opacity duration-300",
                        rows ? "mt-2 h-5" : "mt-3",
                        open.has(c.id) ? "opacity-100 delay-300" : "opacity-0",
                      )}
                    >
                      <p
                        title={rows && c.again ? tf("Duplicate, foil {n} of {m}", { n: c.foils.length, m: HOLO_FOILS.length }) : undefined}
                        className={cn("flex items-center justify-center font-medium text-zinc-100", rows ? "gap-1.5 text-xs" : "gap-2 text-sm")}
                      >
                        <span className="h-3.5 w-3.5 shrink-0 rounded-full ring-1 ring-white/30" style={{ background: foilSwatch(c.foil) }} />
                        <span className="truncate">{t(FOIL_NAMES[c.foil])}</span>
                        {rows && c.again && (
                          <span className="shrink-0 font-normal tabular-nums text-zinc-300">
                            {c.foils.length}/{HOLO_FOILS.length}
                          </span>
                        )}
                      </p>
                      {c.again && !rows && (
                        <p className="mt-0.5 truncate text-xs text-zinc-300">
                          {tf("Duplicate, foil {n} of {m}", { n: c.foils.length, m: HOLO_FOILS.length })}
                        </p>
                      )}
                    </div>
                  </motion.div>
                );
              }),
            )}
          </div>
          <div
            ref={controlsRef}
            data-no-shot=""
            style={rows ? { height: ROW_BUTTONS, marginBottom: ROW_BAR } : undefined}
            className={cn("relative flex flex-col items-center", rows ? "gap-2 pt-5" : "mt-8 h-24 gap-4")}
          >
            {!done ? (
              <Button variant="outline" onClick={turnAll}>
                {t("Turn all over")}
              </Button>
            ) : (
              <>
                <div className="flex gap-3">
                  <Button variant="outline" onClick={onClose}>
                    {t("Done")}
                  </Button>
                  {packs > 0 && !dry && (
                    <Button variant={two && packs > 1 ? "outline" : "primary"} onClick={() => next(false)}>
                      {tp("Next pack ({n} left)", packs)}
                    </Button>
                  )}
                  {packs > 1 && !dry && (
                    <Button
                      variant={two ? "primary" : "outline"}
                      className="px-3 tabular-nums"
                      title={t("Open 2 packs at once")}
                      aria-label={t("Open 2 packs at once")}
                      onClick={() => next(true)}
                    >
                      ×2
                    </Button>
                  )}
                </div>
                {dry && (
                  <p className="text-sm text-zinc-200">
                    {status.onlyTypes.length
                      ? t("You have every card of these creator types in every foil.")
                      : t("You have every card in every foil.")}
                  </p>
                )}
                {(polish > 0 || gold > 0) && (
                  <div className="flex flex-wrap justify-center gap-x-6 gap-y-1 text-sm font-medium text-zinc-100">
                    {gold > 0 && (
                      <p className="flex items-center gap-2">
                        <Gift className="h-4 w-4 text-[#f6c453]" />
                        {tf("Gold brings another pack (+{n})", { n: gold })}
                      </p>
                    )}
                    {polish > 0 && (
                      <p className="flex items-center gap-2">
                        <Gem className="h-4 w-4" />
                        {tf("The pack also held a foil polish (+{n})", { n: polish })}
                      </p>
                    )}
                  </div>
                )}
              </>
            )}
          </div>
        </>
      )}
    </motion.div>,
    document.body,
  );
}

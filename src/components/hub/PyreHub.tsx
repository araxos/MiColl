import { motion } from "framer-motion";
import { Loader2, Play, Plus, SlidersHorizontal, Wallpaper } from "lucide-react";
import type { WallSet } from "@/api/library";
import { Button } from "@/components/ui/Button";
import { BurningPhoto, Fire, Sparks, type Spot } from "@/components/hub/PyreFire";
import {
  FIT_LABEL,
  HubTargetSwitch,
  StageButtons,
  RunsOn,
  stageOf,
  useHubMenu,
  useHubTimes,
  useHubWords,
  type HubOverviewProps,
} from "@/components/hub/shared";
import { useT, useTp } from "@/lib/i18n";
import { cn } from "@/lib/utils";

/** The photos' places on the stage, by how many there are (the first picture first). */
const STAGE: Spot[][] = [
  [{ x: 27, y: 8, w: 46, h: 81, tilt: -2 }],
  [
    { x: 12, y: 10, w: 40, h: 70, tilt: -4 },
    { x: 50, y: 22, w: 38, h: 66, tilt: 4 },
  ],
  [
    { x: 31, y: 7, w: 36, h: 63, tilt: 2 },
    { x: 66, y: 20, w: 32, h: 56, tilt: 6 },
    { x: 1, y: 24, w: 32, h: 56, tilt: -6 },
  ],
  [
    { x: 22, y: 7, w: 30, h: 53, tilt: 3 },
    { x: 70, y: 9, w: 28, h: 49, tilt: 7 },
    { x: 47, y: 31, w: 28, h: 49, tilt: -4 },
    { x: 1, y: 30, w: 28, h: 49, tilt: -7 },
  ],
];
/** On a card: one photo, or two with the first in front. */
const CARD: Spot[][] = [
  [{ x: 18, y: 7, w: 64, h: 82, tilt: -2 }],
  [
    { x: 5, y: 7, w: 61, h: 81, tilt: -3 },
    { x: 46, y: 13, w: 48, h: 65, tilt: 6 },
  ],
];

/**
 * The overview on Pyre: one slideshow on top, its pictures as loose photos with burning
 * edges over a wall of fire; the others two photos each over a small one. Drawn in
 * PyreFire, looks in index.css (.ruby-hub-*, .ruby-pyre). The design before this one is in
 * design-archive/.
 */
export function PyreOverview({ sets, busyId, onOpen, onRun, onNew, extra }: HubOverviewProps) {
  const t = useT();
  const w = useHubWords();
  const stage = stageOf(sets);
  return (
    <>
      <div className="ruby-bar mb-4 flex flex-wrap items-center justify-between gap-3 px-4 py-2.5">
        <h1 className="ruby-page-title text-3xl leading-none text-white">
          {t("Slideshows")}
          {!!sets?.length && <span className="text-xl"> ({sets.length})</span>}
        </h1>
        <div className="flex flex-wrap items-center gap-3">
          <HubTargetSwitch />
          <Button variant="primary" onClick={onNew}>
            <Plus className="h-4 w-4" />
            {t("New slideshow")}
          </Button>
        </div>
      </div>
      {extra}

      {sets === null ? (
        <div className="flex justify-center py-16">
          <Loader2 className="h-6 w-6 animate-spin text-[#ff7aa8]" />
        </div>
      ) : sets.length === 0 ? (
        <div className="ruby-hub-plate flex flex-col items-center gap-3 px-6 py-20 text-center">
          <Wallpaper className="h-10 w-10 text-[#ff7aa8]" />
          <p className="text-base font-semibold text-white">{t("No slideshows yet.")}</p>
          <p className="max-w-sm text-sm text-[#ecc9d6]">
            {w.empty}
          </p>
        </div>
      ) : (
        <>
          {stage && (
            <Stage
              key={stage.id}
              set={stage}
              busy={busyId === stage.id}
              onOpen={() => onOpen(stage.id)}
              onRun={(what) => onRun(stage.id, what)}
            />
          )}
          <div className="mb-3 mt-5 flex items-center gap-3">
            <h2 className="ruby-page-title text-xl text-white">{t("All slideshows")}</h2>
            <span aria-hidden className="ruby-hub-line" />
          </div>
          <div className="grid grid-cols-[repeat(auto-fill,minmax(250px,1fr))] gap-4">
            {sets
              .filter((s) => s.id !== stage?.id)
              .map((s) => (
                <SetPlate
                  key={s.id}
                  set={s}
                  busy={busyId === s.id}
                  onOpen={() => onOpen(s.id)}
                  onStart={() => onRun(s.id, "start")}
                />
              ))}
            <button onClick={onNew} className="ruby-hub-plate ruby-hub-new group">
              <Plus className="h-9 w-9 transition-transform group-hover:scale-110" />
              <span className="text-sm font-semibold">{t("New slideshow")}</span>
            </button>
          </div>
        </>
      )}
    </>
  );
}

/** The big slideshow: what it is and its buttons, its pictures over the fire. */
function Stage({
  set: s,
  busy,
  onOpen,
  onRun,
}: {
  set: WallSet;
  busy: boolean;
  onOpen: () => void;
  onRun: (what: "start" | "next" | "stop") => void;
}) {
  const t = useT();
  const w = useHubWords();
  const tp = useTp();
  const times = useHubTimes();
  const menu = useHubMenu(s);
  const chips = [
    tp("{n} pictures", s.count),
    ...times(s.minutes),
    t(FIT_LABEL[s.fit]),
    ...(s.shuffle ? [t("Shuffle")] : []),
  ];
  const photos = s.preview.slice(0, STAGE.length);
  return (
    <motion.div
      {...menu}
      // another one comes up from the plates below
      initial={{ opacity: 0, y: 24 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.35, ease: [0.2, 0.8, 0.2, 1] }}
      className="ruby-hub-plate group flex min-h-[320px] overflow-hidden"
    >
      <div className="relative z-[1] flex w-[24rem] max-w-full shrink-0 flex-col justify-center gap-3 py-6 pl-7 pr-4">
        {s.active && <span className="ruby-hub-live">{w.now}</span>}
        <button onClick={onOpen} className="ruby-hub-name">
          {s.name}
        </button>
        <div className="flex flex-wrap gap-1.5">
          {chips.map((c) => (
            <span key={c} className="ruby-hub-tag">
              {c}
            </span>
          ))}
          <RunsOn set={s} others named />
        </div>
        <StageButtons set={s} busy={busy} onRun={onRun} onOpen={onOpen} />
      </div>
      <button onClick={onOpen} title={t("Open")} aria-label={t("Open")} className="ruby-pyre">
        <Fire />
        <Sparks />
        <span className="ruby-pyre-row">
          {/* the first one on top of the others */}
          {photos
            .map((path, i) => (
              <BurningPhoto key={path} path={path} spot={STAGE[photos.length - 1][i]} edge={i} />
            ))
            .reverse()}
        </span>
        <Fire className="ruby-fire--front" />
      </button>
    </motion.div>
  );
}

/** The other slideshows: two burning photos, the name, Start. An empty one is burnt out. */
function SetPlate({
  set: s,
  busy,
  onOpen,
  onStart,
}: {
  set: WallSet;
  busy: boolean;
  onOpen: () => void;
  onStart: () => void;
}) {
  const t = useT();
  const w = useHubWords();
  const tp = useTp();
  const times = useHubTimes();
  const menu = useHubMenu(s);
  const photos = s.preview.slice(0, CARD.length);
  return (
    <div className="ruby-hub-plate group flex min-w-0 flex-col overflow-hidden" {...menu}>
      <RunsOn set={s} className="absolute right-2.5 top-2.5 z-10" />
      <button
        onClick={onOpen}
        title={t("Open")}
        aria-label={t("Open")}
        className={cn("ruby-pyre-small", photos.length === 0 && "ruby-pyre-small--cold")}
      >
        {photos.length === 0 ? (
          <BurningPhoto spot={CARD[0][0]} edge={0} small />
        ) : (
          <>
            {photos
              .map((path, i) => (
                <BurningPhoto key={path} path={path} spot={CARD[photos.length - 1][i]} edge={i} small />
              ))
              .reverse()}
            <Fire small />
          </>
        )}
      </button>
      <div className="flex flex-col gap-1.5 p-3.5 pt-2">
        <button onClick={onOpen} className="truncate text-left text-base font-semibold text-white">
          {s.name}
        </button>
        <div className="flex justify-between gap-2 text-xs text-[#ecc9d6]">
          <span className="truncate">{tp("{n} pictures", s.count)}</span>
          <span className="shrink-0">{times(s.minutes).slice(-1)[0]}</span>
        </div>
        <div className="mt-1.5 flex gap-1.5">
          <Button
            variant="outline"
            size="sm"
            className="flex-1 justify-center"
            disabled={busy || s.count === 0}
            onClick={onStart}
            title={w.start}
          >
            {busy ? <Loader2 className="h-4 w-4 animate-spin" /> : <Play className="h-4 w-4" />}
            {t("Start")}
          </Button>
          <Button variant="ghost" size="sm" className="px-2" onClick={onOpen} title={t("Open")} aria-label={t("Open")}>
            <SlidersHorizontal className="h-4 w-4" />
          </Button>
        </div>
      </div>
    </div>
  );
}

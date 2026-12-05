import { useEffect } from "react";
import { achievementsWatched } from "@/api/library";
import { isTauri } from "@/lib/tauri";

/** Send the time watched about once a minute (and when the video goes away). */
const SEND_EVERY_S = 60;

/**
 * Count how long a video plays, for the Cinema coin: real time while it runs and the
 * window is visible (not while it's paused, waiting for data, or minimized).
 */
export function useWatchTime(video: HTMLVideoElement | null): void {
  useEffect(() => {
    if (!video || !isTauri()) return;
    let seconds = 0;
    let last = performance.now();
    const send = () => {
      const whole = Math.floor(seconds);
      if (whole < 1) return;
      seconds -= whole;
      void achievementsWatched(whole).catch(() => {});
    };
    const id = window.setInterval(() => {
      const now = performance.now();
      // a long gap (the PC slept) doesn't count
      const step = Math.min(now - last, 2000) / 1000;
      last = now;
      const playing = !video.paused && !video.ended && video.readyState >= 3 && !document.hidden;
      if (playing) seconds += step;
      if (seconds >= SEND_EVERY_S) send();
    }, 1000);
    return () => {
      window.clearInterval(id);
      send();
    };
  }, [video]);
}

//! The pack press: once started it makes a booster pack in six hours, also while MiColl is
//! closed. A finished pack waits in it and the press stands still until it's collected, then
//! it starts over.
//!
//! While MiColl runs, a clock nobody can set counts (GetTickCount64). For the time it was
//! closed there's only the clock of the PC, so that can be put ahead. When it's put back
//! again, what it brought is taken off, at most one pack's time: no pack comes twice and the
//! press never stands still for long.

use rusqlite::{params, Connection, OptionalExtension};
use std::sync::Mutex;

/// The time one pack takes (ms).
pub const NEED: i64 = 6 * 60 * 60 * 1000;
/// A clock that is off by less is only corrected, not put ahead or back.
const DRIFT: i64 = 2000;

pub fn ensure_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "-- the press, one row once it was started. Everything in ms
        CREATE TABLE IF NOT EXISTS holo_press (
            id    INTEGER PRIMARY KEY CHECK (id = 1),
            -- a finished pack waits in it
            ready INTEGER NOT NULL DEFAULT 0,
            -- how far the pack is (below 0: time that is taken off again)
            done  INTEGER NOT NULL DEFAULT 0,
            -- of that, what the clock of the PC brought while MiColl was closed
            gain  INTEGER NOT NULL DEFAULT 0,
            -- when that was counted last, and how much the clock was put ahead since
            at    INTEGER NOT NULL,
            skew  INTEGER NOT NULL DEFAULT 0
        );",
    )
}

#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Press {
    pub active: bool,
    pub ready: bool,
    /// ms, of `need`
    pub done: i64,
    pub need: i64,
}

#[derive(Clone, Debug)]
struct State {
    ready: bool,
    done: i64,
    gain: i64,
    at: i64,
    skew: i64,
}

impl State {
    /// The clock went back by `by`. First it takes back what it was put ahead while MiColl
    /// ran (that never counted), then what it brought. The rest is only a wrong clock.
    fn back(&mut self, by: i64) {
        let undo = by.min(self.skew.max(0));
        let take = (by - undo).min(self.gain);
        self.skew -= by - take;
        self.gain -= take;
        self.done = (self.done - take).max(-NEED);
    }

    /// Time went by: the clock says `wall` now. `ran` = what really went by, None when MiColl
    /// was closed. Doesn't count when the press is `off`.
    fn pass(&mut self, wall: i64, ran: Option<i64>, off: bool) {
        let step = wall - self.skew - self.at;
        let went = match ran {
            Some(ran) => {
                let jump = step - ran;
                if jump > DRIFT {
                    self.skew += jump;
                } else if jump < -DRIFT {
                    self.back(-jump);
                }
                ran
            }
            None if step < 0 => {
                self.back(-step);
                0
            }
            None => step,
        };
        self.at = wall - self.skew;
        if self.ready || off {
            return;
        }
        let went = went.clamp(0, NEED - self.done);
        self.done += went;
        if ran.is_none() {
            self.gain = (self.gain + went).min(NEED);
        }
        self.ready = self.done >= NEED;
    }
}

fn load(conn: &Connection) -> rusqlite::Result<Option<State>> {
    conn.query_row("SELECT ready, done, gain, at, skew FROM holo_press", [], |r| {
        Ok(State { ready: r.get(0)?, done: r.get(1)?, gain: r.get(2)?, at: r.get(3)?, skew: r.get(4)? })
    })
    .optional()
}

fn save(conn: &Connection, s: &State) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO holo_press(id, ready, done, gain, at, skew) VALUES(1, ?1, ?2, ?3, ?4, ?5)",
        params![s.ready, s.done, s.gain, s.at, s.skew],
    )?;
    Ok(())
}

fn shown(s: Option<&State>) -> Press {
    Press {
        active: s.is_some(),
        ready: s.is_some_and(|s| s.ready),
        done: s.map_or(0, |s| if s.ready { NEED } else { s.done }),
        need: NEED,
    }
}

/// The two clocks: the PC's, and one that only runs (both ms).
#[derive(Clone, Copy)]
struct Now {
    wall: i64,
    tick: i64,
}

fn now() -> Now {
    let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    Now { wall, tick: ticks() }
}

/// (goes on while the PC sleeps, an Instant may not)
#[cfg(windows)]
fn ticks() -> i64 {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
    }
    unsafe { GetTickCount64() as i64 }
}

#[cfg(not(windows))]
fn ticks() -> i64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as i64
}

/// When this run counted last (its ticks), None before the first time.
type Last = Option<i64>;
static LAST: Mutex<Last> = Mutex::new(None);

/// Count up to now.
fn tick(conn: &Connection, now: Now, last: &mut Last) -> rusqlite::Result<Option<State>> {
    let ran = last.map(|t| (now.tick - t).max(0));
    let Some(mut s) = load(conn)? else {
        *last = Some(now.tick);
        return Ok(None);
    };
    s.pass(now.wall, ran, !crate::luck::cards_on(conn)?);
    save(conn, &s)?;
    // (only once it's stored, else the time would be lost)
    *last = Some(now.tick);
    Ok(Some(s))
}

fn start_at(conn: &Connection, now: Now, last: &mut Last) -> rusqlite::Result<()> {
    if tick(conn, now, last)?.is_none() {
        save(conn, &State { ready: false, done: 0, gain: 0, at: now.wall, skew: 0 })?;
    }
    Ok(())
}

fn collect_at(conn: &Connection, now: Now, last: &mut Last) -> rusqlite::Result<bool> {
    let tx = conn.unchecked_transaction()?;
    let mut counted = *last;
    let got = match tick(&tx, now, &mut counted)? {
        Some(mut s) if s.ready => {
            s.ready = false;
            s.done = (s.done - NEED).min(0);
            save(&tx, &s)?;
            crate::cards::give_packs(&tx, 1)?;
            true
        }
        _ => false,
    };
    tx.commit()?;
    *last = counted;
    Ok(got)
}

fn last() -> std::sync::MutexGuard<'static, Last> {
    LAST.lock().unwrap_or_else(|e| e.into_inner())
}

/// How far it is now.
pub fn status(conn: &Connection) -> rusqlite::Result<Press> {
    Ok(shown(tick(conn, now(), &mut last())?.as_ref()))
}

/// Start it, that's needed only once.
pub fn start(conn: &Connection) -> rusqlite::Result<()> {
    start_at(conn, now(), &mut last())
}

/// Take the finished pack out, it starts over at once. False = there is none.
pub fn collect(conn: &Connection) -> rusqlite::Result<bool> {
    collect_at(conn, now(), &mut last())
}

/// Counts while MiColl runs and tells the window when a pack is finished.
pub fn watch(app: tauri::AppHandle) {
    use crate::db::DbLock;
    use tauri::{Emitter, Manager};
    std::thread::spawn(move || {
        let mut was = true;
        loop {
            let press = status(&app.state::<crate::db::Db>().conn());
            let mut wait = 60_000;
            match press {
                Ok(p) => {
                    if p.ready && !was {
                        let _ = app.emit(crate::cards::EVENT, ());
                    }
                    was = p.ready;
                    if p.active && !p.ready {
                        wait = (p.need - p.done + 50).clamp(50, 60_000);
                    }
                }
                Err(e) => crate::elog!("micoll: the pack press didn't count: {e}"),
            }
            std::thread::sleep(std::time::Duration::from_millis(wait as u64));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 60 * 60 * 1000;

    /// A PC with a clock that can be set, and MiColl on it.
    struct Pc {
        conn: Connection,
        now: Now,
        last: Last,
    }

    impl Pc {
        fn new() -> Pc {
            let conn = Connection::open_in_memory().unwrap();
            crate::db::migrate(&conn).unwrap();
            let mut pc = Pc { conn, now: Now { wall: 1_800_000_000_000, tick: 5 * H }, last: None };
            pc.press();
            pc
        }
        /// Started, `ms` after MiColl.
        fn started() -> Pc {
            let mut pc = Pc::new();
            start_at(&pc.conn, pc.now, &mut pc.last).unwrap();
            pc
        }
        /// MiColl runs so long, and looks at it every minute.
        fn run(&mut self, ms: i64) -> Press {
            let mut left = ms;
            while left > 0 {
                let some = left.min(60_000);
                self.now.wall += some;
                self.now.tick += some;
                left -= some;
                self.press();
            }
            self.press()
        }
        /// Closed so long, then opened again. (the PC was off: its ticks start over)
        fn closed(&mut self, ms: i64) -> Press {
            self.now = Now { wall: self.now.wall + ms, tick: 1000 };
            self.last = None;
            self.press()
        }
        fn set_clock(&mut self, by: i64) {
            self.now.wall += by;
        }
        fn press(&mut self) -> Press {
            shown(tick(&self.conn, self.now, &mut self.last).unwrap().as_ref())
        }
        fn collect(&mut self) -> bool {
            collect_at(&self.conn, self.now, &mut self.last).unwrap()
        }
        fn packs(&self) -> i64 {
            self.conn.query_row("SELECT extra FROM holo_state", [], |r| r.get(0)).unwrap()
        }
        fn set_on(&self, on: bool) {
            let prefs = format!(r#"{{"micoll.holoCards":"{on}"}}"#);
            self.conn.execute("INSERT OR REPLACE INTO settings(key, value) VALUES('ui_prefs', ?1)", [prefs]).unwrap();
        }
    }

    #[test]
    fn a_pack_takes_six_hours() {
        let mut pc = Pc::new();
        assert!(!pc.run(9 * H).active, "not before it was started");
        start_at(&pc.conn, pc.now, &mut pc.last).unwrap();
        assert_eq!(pc.press(), Press { active: true, ready: false, done: 0, need: 6 * H });
        assert_eq!(pc.run(6 * H - 1).done, 6 * H - 1);
        let before = pc.packs();
        assert!(!pc.collect());
        assert_eq!(pc.packs(), before);
        assert!(pc.run(1).ready);
        // starting it again changes nothing
        start_at(&pc.conn, pc.now, &mut pc.last).unwrap();
        assert!(pc.press().ready);
    }

    #[test]
    fn a_pack_is_collected_once() {
        let mut pc = Pc::started();
        let before = pc.packs();
        // it stands still with its pack, there's never a second one
        assert!(pc.run(30 * H).ready);
        assert!(pc.collect());
        assert!(!pc.collect());
        assert_eq!(pc.packs(), before + 1);
        assert_eq!(pc.press().done, 0);
        assert!(!pc.run(6 * H - 1).ready);
        assert!(pc.run(1).ready);
        assert!(pc.collect());
        assert_eq!(pc.packs(), before + 2);
    }

    #[test]
    fn it_goes_on_while_micoll_is_closed() {
        let mut pc = Pc::started();
        pc.run(2 * H);
        assert_eq!(pc.closed(3 * H).done, 5 * H);
        assert!(!pc.run(H - 1).ready);
        assert!(pc.closed(1).ready);
        // a finished one is still there after a restart, and nothing was made meanwhile
        assert!(pc.closed(50 * H).ready);
        assert!(pc.collect());
        assert_eq!(pc.press().done, 0);
        assert!(!pc.collect());
    }

    #[test]
    fn setting_the_clock_while_micoll_runs_changes_nothing() {
        let mut pc = Pc::started();
        pc.run(H);
        for by in [20 * H, -20 * H, -7 * H, 7 * H, -48 * H] {
            pc.set_clock(by);
            assert_eq!(pc.press().done, H, "{by}");
        }
        // it goes on normally, also closed
        assert_eq!(pc.run(H).done, 2 * H);
        assert_eq!(pc.closed(H).done, 3 * H);
        assert!(pc.run(3 * H).ready);
        // put ahead while it runs, then back while it's closed (or the other way round)
        let mut pc = Pc::started();
        pc.run(H);
        pc.set_clock(5 * H);
        pc.run(H);
        pc.set_clock(-5 * H);
        assert_eq!(pc.closed(0).done, 2 * H);
        pc.set_clock(-5 * H);
        pc.run(H);
        pc.set_clock(5 * H);
        assert_eq!(pc.closed(0).done, 6 * H, "back first: that looks like a night, but");
        pc.set_clock(-5 * H);
        assert!(pc.press().ready);
        assert!(pc.collect());
        assert_eq!(pc.press().done, -3 * H, "it's taken off when the clock is right again");
    }

    #[test]
    fn a_clock_put_ahead_brings_no_second_pack() {
        for back_while_closed in [true, false] {
            let mut pc = Pc::started();
            let before = pc.packs();
            pc.set_clock(6 * H);
            assert!(pc.closed(0).ready);
            assert!(pc.collect());
            pc.set_clock(-6 * H);
            let p = if back_while_closed { pc.closed(0) } else { pc.press() };
            assert_eq!(p.done, -6 * H, "the time is taken off");
            // the next one comes when both would have been made
            assert!(!pc.run(12 * H - 1).ready);
            assert!(pc.run(1).ready);
            assert!(pc.collect());
            assert_eq!(pc.packs(), before + 2);
        }
    }

    #[test]
    fn it_never_hangs() {
        // a clock that was years ahead or behind, from an empty battery
        for by in [20_000 * H, -20_000 * H] {
            let mut pc = Pc::started();
            pc.run(H);
            pc.set_clock(by);
            pc.closed(0);
            pc.collect();
            pc.set_clock(-by);
            pc.closed(0);
            pc.collect();
            assert!(pc.run(12 * H).ready, "{by}");
        }
        // a finished pack stays when the clock is put right
        let mut pc = Pc::started();
        assert!(pc.closed(8 * H).ready);
        pc.set_clock(-H);
        assert!(pc.press().ready);
        assert!(pc.collect());
        assert_eq!(pc.press().done, -H);
    }

    #[test]
    fn it_pauses_with_the_cards_off() {
        let mut pc = Pc::started();
        pc.run(H);
        pc.set_on(false);
        pc.run(3 * H);
        assert_eq!(pc.closed(9 * H).done, H);
        pc.set_on(true);
        assert_eq!(pc.run(H).done, 2 * H);
        assert_eq!(pc.closed(H).done, 3 * H);
    }
}

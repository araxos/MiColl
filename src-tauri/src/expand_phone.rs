//! The phone's expand jobs (bridge.rs, /api/expand/...): the phone sends a picture already
//! at its size on the canvas, the PC fills the border with LaMa (and Stable Diffusion for
//! HQ) like the editor's Expand, and the phone fetches the result as a PNG and makes its
//! own version of it. Nothing is saved here, no window opens. One expand at a time over
//! the editor's and the phone's (crate::claim_expand).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::ai;

/// A job nobody asked about (or fetched) for this long is forgotten.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// The most a picture from the phone may weigh.
pub const MAX_BODY: u64 = 60 * 1024 * 1024;

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the phone asks for (the query of POST /api/expand/job).
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub width: u32,
    pub height: u32,
    pub x: u32,
    pub y: u32,
    /// "ai" or "hq"
    pub mode: String,
    pub people: bool,
    pub seed: u64,
}

impl Ask {
    /// From the query's values (param gives one by name). Err = what's wrong.
    pub fn parse(param: &dyn Fn(&str) -> Option<String>) -> Result<Ask, String> {
        let num = |k: &str| -> Result<u32, String> {
            param(k).and_then(|v| v.trim().parse().ok()).ok_or_else(|| format!("{k} is missing or not a number"))
        };
        let mode = param("mode").unwrap_or_default();
        if !matches!(mode.as_str(), "ai" | "hq") {
            return Err("mode is ai or hq".into());
        }
        let people = matches!(param("people").as_deref(), Some("1" | "true"));
        let seed = param("seed").and_then(|v| v.trim().parse().ok()).unwrap_or(7);
        Ok(Ask { width: num("w")?, height: num("h")?, x: num("x")?, y: num("y")?, people: people && mode == "hq", mode, seed })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Run {
    Running,
    Done,
    Failed,
    Stopped,
}

struct State {
    run: Run,
    phase: Option<&'static str>,
    done: u32,
    total: u32,
    progress: f64,
    error: Option<String>,
    /// the result, until it's closed or forgotten
    png: Option<Arc<Vec<u8>>>,
    /// last asked about
    last: Instant,
}

pub struct Job {
    pub id: String,
    stop: AtomicBool,
    state: Mutex<State>,
}

impl Job {
    fn note(&self, phase: &str, done: u32, total: u32) {
        let mut s = locked(&self.state);
        let part = if total > 0 { f64::from(done.min(total)) / f64::from(total) } else { 0.0 };
        // like the editor's bar: HQ's layout is the first half, its detail the second
        let (name, progress) = match phase {
            "layout" => (Some("layout"), part / 2.0),
            "loading" => (Some("loading"), 0.5),
            "detail" => (Some("detail"), 0.5 + part / 2.0),
            _ => (None, part),
        };
        (s.phase, s.done, s.total) = (name, done, total);
        s.progress = s.progress.max(progress).min(1.0);
    }

    /// Nobody asked for too long (the phone is gone).
    fn idle_for(&self, idle: Duration) -> bool {
        locked(&self.state).last.elapsed() >= idle
    }

    /// The answer of GET /api/expand/job.
    pub fn report(&self) -> serde_json::Value {
        let s = locked(&self.state);
        let state = match s.run {
            Run::Running => "running",
            Run::Done => "done",
            Run::Failed => "failed",
            Run::Stopped => "stopped",
        };
        serde_json::json!({
            "state": state,
            "phase": s.phase,
            "done": s.done,
            "total": s.total,
            "progress": if s.run == Run::Done { 1.0 } else { s.progress },
            "error": s.error,
        })
    }

    /// The result, None while it isn't done.
    pub fn png(&self) -> Option<Arc<Vec<u8>>> {
        let s = locked(&self.state);
        if s.run == Run::Done {
            s.png.clone()
        } else {
            None
        }
    }

    fn running(&self) -> bool {
        locked(&self.state).run == Run::Running
    }
}

/// All the phone's expand jobs of one running bridge.
pub struct Jobs {
    list: Mutex<HashMap<String, Arc<Job>>>,
    /// the bridge is off: nothing new
    off: AtomicBool,
    idle: Duration,
}

impl Default for Jobs {
    fn default() -> Self {
        Jobs::with_idle(IDLE)
    }
}

impl Jobs {
    pub fn with_idle(idle: Duration) -> Self {
        Jobs { list: Mutex::default(), off: AtomicBool::new(false), idle }
    }

    /// The job, and it counts as asked about.
    pub fn get(&self, id: &str) -> Option<Arc<Job>> {
        let job = locked(&self.list).get(id).cloned()?;
        locked(&job.state).last = Instant::now();
        Some(job)
    }

    /// Stops it if it still runs, forgets it and its result.
    pub fn close(&self, id: &str) {
        let job = locked(&self.list).remove(id);
        if let Some(j) = job {
            Self::end(&j);
        }
    }

    fn end(job: &Job) {
        job.stop.store(true, Ordering::SeqCst);
        if job.running() {
            // (it's the one expand that runs: it holds the claim)
            ai::STOP.store(true, Ordering::SeqCst);
        }
        locked(&job.state).png = None;
    }

    pub fn close_all(&self) {
        for (_, j) in locked(&self.list).drain() {
            Self::end(&j);
        }
    }

    /// The bridge goes off.
    pub fn shut(&self) {
        self.off.store(true, Ordering::Relaxed);
        self.close_all();
    }

    /// A new job that runs `work` on its own thread, with the expand's place held (claim).
    /// None when the bridge is off. `work` gets where it says how far it is (phase, done,
    /// total) and gives the PNG's bytes.
    pub fn start(
        self: &Arc<Self>,
        claim: crate::ExpandClaim,
        work: impl FnOnce(&dyn Fn(&str, u32, u32)) -> Result<Vec<u8>, String> + Send + 'static,
    ) -> Option<String> {
        let mut raw = [0u8; 16];
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut raw);
        let job = Arc::new(Job {
            id: raw.iter().map(|b| format!("{b:02x}")).collect(),
            stop: AtomicBool::new(false),
            state: Mutex::new(State {
                run: Run::Running,
                phase: None,
                done: 0,
                total: 0,
                progress: 0.0,
                error: None,
                png: None,
                last: Instant::now(),
            }),
        });
        {
            let mut list = locked(&self.list);
            if self.off.load(Ordering::Relaxed) {
                return None;
            }
            // what nobody asked about for long is forgotten
            let idle = self.idle;
            list.retain(|_, j| !j.idle_for(idle) || j.running());
            list.insert(job.id.clone(), job.clone());
        }
        let id = job.id.clone();
        let jobs = self.clone();
        let run = move || {
            let idle = jobs.idle;
            let got = {
                let _claim = claim;
                let _awake = crate::awake::hold("expanding a picture for the phone");
                let report = |phase: &str, done: u32, total: u32| {
                    job.note(phase, done, total);
                    // the phone stopped asking: it's gone
                    if job.idle_for(idle) {
                        job.stop.store(true, Ordering::SeqCst);
                        ai::STOP.store(true, Ordering::SeqCst);
                    }
                };
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&report)))
                // (the claim goes here: the next expand may start)
            };
            {
                let mut s = locked(&job.state);
                match got {
                    Ok(Ok(png)) if !job.stop.load(Ordering::SeqCst) => {
                        (s.run, s.png, s.progress) = (Run::Done, Some(Arc::new(png)), 1.0);
                    }
                    Ok(Ok(_)) => s.run = Run::Stopped,
                    Ok(Err(e)) if e == ai::STOPPED || job.stop.load(Ordering::SeqCst) => s.run = Run::Stopped,
                    Ok(Err(e)) => (s.run, s.error) = (Run::Failed, Some(e)),
                    Err(_) => (s.run, s.error) = (Run::Failed, Some("the picture couldn't be expanded".into())),
                }
                // a result nobody fetches waits its time from now
                s.last = Instant::now();
            }
            // until it's closed, or nobody asks any more
            loop {
                let there = locked(&jobs.list).get(&job.id).is_some_and(|j| Arc::ptr_eq(j, &job));
                if !there {
                    break;
                }
                if job.idle_for(idle) {
                    jobs.close(&job.id);
                    break;
                }
                std::thread::sleep(Duration::from_millis(250).min(idle));
            }
        };
        if std::thread::Builder::new().name("micoll-phone-expand".into()).spawn(run).is_err() {
            self.close(&id);
            return None;
        }
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    }

    #[test]
    fn what_the_phone_asks_is_read_and_checked() {
        let a = Ask::parse(&q(&[("w", "1200"), ("h", "800"), ("x", "100"), ("y", "0"), ("mode", "hq"), ("people", "1"), ("seed", "42")])).unwrap();
        assert_eq!(a, Ask { width: 1200, height: 800, x: 100, y: 0, mode: "hq".into(), people: true, seed: 42 });
        // people only for HQ, the seed has a default
        let a = Ask::parse(&q(&[("w", "10"), ("h", "10"), ("x", "0"), ("y", "0"), ("mode", "ai"), ("people", "1")])).unwrap();
        assert!(!a.people);
        assert_eq!(a.seed, 7);
        assert!(Ask::parse(&q(&[("w", "10"), ("h", "10"), ("x", "0"), ("y", "0"), ("mode", "blur")])).is_err());
        assert!(Ask::parse(&q(&[("w", "10"), ("h", "-1"), ("x", "0"), ("y", "0"), ("mode", "ai")])).is_err());
        assert!(Ask::parse(&q(&[("h", "10"), ("x", "0"), ("y", "0"), ("mode", "ai")])).is_err());
    }

    /// The size checks are the editor's (crate::expand_fits).
    #[test]
    fn the_canvas_and_the_picture_must_fit() {
        assert!(crate::expand_fits(16_000, 9_000, 4000, 3000, 12_000, 6_000).is_ok());
        assert!(crate::expand_fits(16_001, 9_000, 10, 10, 0, 0).is_err());
        assert!(crate::expand_fits(100, 0, 10, 10, 0, 0).is_err());
        // off the canvas, on the right or the bottom
        assert!(crate::expand_fits(1000, 1000, 600, 400, 401, 0).is_err());
        assert!(crate::expand_fits(1000, 1000, 600, 400, 400, 600).is_ok());
        assert!(crate::expand_fits(1000, 1000, 600, 400, 0, 601).is_err());
        // no overflow trick
        assert!(crate::expand_fits(1000, 1000, 600, 400, u32::MAX, 0).is_err());
        assert!(crate::expand_fits(1000, 1000, 0, 400, 0, 0).is_err());
    }

    #[test]
    fn the_bar_goes_like_the_editors() {
        let jobs = Arc::new(Jobs::with_idle(Duration::from_secs(60)));
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let _one = crate::EXPAND_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let claim = crate::claim_expand().unwrap();
        let id = jobs
            .start(claim, move |report| {
                report("layout", 3, 6);
                rx.recv().ok();
                Ok(vec![1, 2, 3])
            })
            .unwrap();
        let job = jobs.get(&id).unwrap();
        let t = Instant::now();
        while job.report()["done"] != 3 {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        let r = job.report();
        assert_eq!((r["state"].as_str(), r["phase"].as_str(), r["progress"].as_f64()), (Some("running"), Some("layout"), Some(0.25)));
        job.note("detail", 1, 2);
        assert_eq!(job.report()["progress"].as_f64(), Some(0.75));
        assert!(job.png().is_none());
        tx.send(()).unwrap();
        while job.report()["state"] == "running" {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(job.report()["progress"].as_f64(), Some(1.0));
        assert_eq!(job.png().as_deref(), Some(&vec![1, 2, 3]));
        jobs.close(&id);
        assert!(jobs.get(&id).is_none());
    }
}

//! The panic key: one key combo that works anywhere in Windows (Ctrl+Alt+L unless changed
//! in Settings › Shortcuts), even with MiColl in the background. It hides every MiColl
//! window at once, stops what plays and locks MiColl (with a password set). MiColl comes
//! back from the tray or by starting it again (single_instance.rs), locked.
//!
//! How: RegisterHotKey on a thread of its own, its message loop gets WM_HOTKEY. A new
//! combo is handed to that thread (only the thread that registered can unregister).

use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// The setting (a combo like "ctrl+alt+l", empty = off).
pub const SETTING: &str = "panic_hotkey";
pub const DEFAULT: &str = "ctrl+alt+l";

const MOD_ALT: u32 = 0x1;
const MOD_CONTROL: u32 = 0x2;
const MOD_SHIFT: u32 = 0x4;
const MOD_WIN: u32 = 0x8;
/// Held down, it fires once.
const MOD_NOREPEAT: u32 = 0x4000;

/// A combo as Settings stores it ("ctrl+alt+l", see eventToCombo) as Windows takes it:
/// (modifiers, virtual key). It needs Ctrl, Alt or Win: a plain key (or Shift + key)
/// would be taken from every other program.
pub fn parse(combo: &str) -> Result<(u32, u32), String> {
    let parts: Vec<&str> = combo.trim().split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
    let (&key, mods) = parts.split_last().ok_or("No key combo.")?;
    let mut m = MOD_NOREPEAT;
    for p in mods {
        m |= match *p {
            "ctrl" => MOD_CONTROL,
            "alt" => MOD_ALT,
            "shift" => MOD_SHIFT,
            "meta" | "win" => MOD_WIN,
            other => return Err(format!("“{other}” isn't a modifier.")),
        };
    }
    if m & (MOD_CONTROL | MOD_ALT | MOD_WIN) == 0 {
        return Err("Use Ctrl, Alt or Win with it, else it takes that key from every other program.".into());
    }
    let vk = match key {
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() => u32::from(k.as_bytes()[0].to_ascii_uppercase()),
        k if k.len() >= 2 && k.starts_with('f') => match k[1..].parse::<u32>() {
            Ok(n @ 1..=24) => 0x70 + n - 1,
            _ => return Err("That key can't be a global shortcut.".into()),
        },
        "space" => 0x20,
        "pause" => 0x13,
        "escape" => 0x1B,
        "home" => 0x24,
        "end" => 0x23,
        "insert" => 0x2D,
        "delete" => 0x2E,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "arrowleft" => 0x25,
        "arrowup" => 0x26,
        "arrowright" => 0x27,
        "arrowdown" => 0x28,
        _ => return Err("That key can't be a global shortcut.".into()),
    };
    Ok((m, vk))
}

/// The combo handed to the hotkey thread, and its answer.
type Change = (String, mpsc::Sender<Result<(), String>>);

struct Keeper {
    thread: u32,
    changes: Mutex<Vec<Change>>,
    /// registered right now ("" = off), and why the last try failed
    state: Mutex<(String, Option<String>)>,
}

static KEEPER: OnceLock<Keeper> = OnceLock::new();

/// Tells the hotkey thread that a change waits.
const WM_APP_CHANGE: u32 = 0x8000 + 0x31;
const HOTKEY_ID: i32 = 0x4d50;

/// The combo now and the reason it isn't on (taken by another program), for Settings.
pub fn status() -> (String, Option<String>) {
    KEEPER.get().map(|k| k.state.lock().map(|s| s.clone()).unwrap_or_default()).unwrap_or_default()
}

/// Starts the hotkey thread with this combo ("" = off). on_press runs on that thread.
#[cfg(windows)]
pub fn start(combo: String, on_press: impl Fn() + Send + 'static) {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
    use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, PeekMessageW, MSG, PM_NOREMOVE, WM_HOTKEY};

    if KEEPER.get().is_some() {
        return;
    }
    let (ready_tx, ready_rx) = mpsc::channel::<u32>();
    let spawned = std::thread::Builder::new().name("micoll-panic-key".into()).spawn(move || {
        // the thread's message queue exists from its first message call
        let mut msg = MSG::default();
        unsafe {
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        }
        let _ = ready_tx.send(unsafe { GetCurrentThreadId() });
        let register = |combo: &str| -> Result<(), String> {
            unsafe {
                let _ = UnregisterHotKey(None, HOTKEY_ID);
            }
            if combo.is_empty() {
                return Ok(());
            }
            let (mods, vk) = parse(combo)?;
            unsafe { RegisterHotKey(None, HOTKEY_ID, HOT_KEY_MODIFIERS(mods), vk) }
                .map_err(|_| "Another program already uses that combo.".to_string())
        };
        let keeper = loop {
            if let Some(k) = KEEPER.get() {
                break k;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let set = |combo: &str| {
            let got = register(combo);
            if let Ok(mut s) = keeper.state.lock() {
                *s = (combo.to_string(), got.as_ref().err().cloned());
            }
            got
        };
        let _ = set(&combo);
        loop {
            let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if got.0 <= 0 {
                break;
            }
            if msg.message == WM_HOTKEY && msg.wParam.0 == HOTKEY_ID as usize {
                on_press();
            } else if msg.message == WM_APP_CHANGE {
                let changes: Vec<Change> = keeper.changes.lock().map(|mut c| c.drain(..).collect()).unwrap_or_default();
                for (combo, answer) in changes {
                    let _ = answer.send(set(&combo));
                }
            }
        }
    });
    if spawned.is_err() {
        return;
    }
    if let Ok(thread) = ready_rx.recv_timeout(Duration::from_secs(5)) {
        let _ = KEEPER.set(Keeper { thread, changes: Mutex::new(Vec::new()), state: Mutex::new((String::new(), None)) });
    }
}

/// Another combo ("" = off). Err when Windows won't take it (another program has it);
/// then no panic key is on.
#[cfg(windows)]
pub fn change(combo: &str) -> Result<(), String> {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;

    if !combo.is_empty() {
        parse(combo)?;
    }
    let keeper = KEEPER.get().ok_or("The panic key isn't running.")?;
    let (tx, rx) = mpsc::channel();
    keeper.changes.lock().map_err(|e| e.to_string())?.push((combo.to_string(), tx));
    unsafe { PostThreadMessageW(keeper.thread, WM_APP_CHANGE, WPARAM(0), LPARAM(0)) }.map_err(|e| e.to_string())?;
    rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "The panic key didn't answer.".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combos_become_windows_keys() {
        assert_eq!(parse("ctrl+alt+l"), Ok((MOD_NOREPEAT | MOD_CONTROL | MOD_ALT, 0x4C)));
        assert_eq!(parse("ctrl+shift+9"), Ok((MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT, 0x39)));
        assert_eq!(parse("meta+f12"), Ok((MOD_NOREPEAT | MOD_WIN, 0x7B)));
        assert_eq!(parse("alt+space"), Ok((MOD_NOREPEAT | MOD_ALT, 0x20)));
        assert_eq!(parse("ctrl+f24"), Ok((MOD_NOREPEAT | MOD_CONTROL, 0x87)));
        // nothing that takes a key from every other program
        assert!(parse("l").is_err());
        assert!(parse("shift+l").is_err());
        assert!(parse("f9").is_err());
        // keys Windows can't be given as they are
        assert!(parse("ctrl+@").is_err());
        assert!(parse("ctrl+f25").is_err());
        assert!(parse("ctrl+").is_err());
        assert!(parse("").is_err());
        assert!(parse("hyper+l").is_err());
    }
}

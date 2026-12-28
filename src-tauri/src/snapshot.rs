//! A picture of a part of the window as it's on screen, WebGL and all. WebView2 takes it
//! itself, so nothing lying over MiColl gets on it.

use base64::{engine::general_purpose::STANDARD, Engine as _};

/// The PNG of the area at `x`, `y` (CSS pixels of the page).
#[cfg(windows)]
pub fn take(window: &tauri::WebviewWindow, x: f64, y: f64, width: f64, height: f64) -> Result<Vec<u8>, String> {
    use webview2_com::{CallDevToolsProtocolMethodCompletedHandler, CoTaskMemPWSTR};
    let args = serde_json::json!({
        "format": "png",
        "clip": { "x": x, "y": y, "width": width, "height": height, "scale": 1 },
    })
    .to_string();
    let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
    let failed = tx.clone();
    window
        .with_webview(move |view| {
            let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |res, json| {
                let _ = tx.send(res.map(|_| json).map_err(|e| e.to_string()));
                Ok(())
            }));
            let (method, args) = (CoTaskMemPWSTR::from("Page.captureScreenshot"), CoTaskMemPWSTR::from(args.as_str()));
            let asked = unsafe {
                view.controller().CoreWebView2().and_then(|w| {
                    w.CallDevToolsProtocolMethod(*method.as_ref().as_pcwstr(), *args.as_ref().as_pcwstr(), &done)
                })
            };
            if let Err(e) = asked {
                let _ = failed.send(Err(e.to_string()));
            }
        })
        .map_err(|e| e.to_string())?;
    // (a minimized window never answers)
    let json = rx.recv_timeout(std::time::Duration::from_secs(10)).map_err(|_| "The window didn’t answer.")??;
    let answer: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    let data = answer["data"].as_str().ok_or("The window gave no picture.")?;
    STANDARD.decode(data).map_err(|e| e.to_string())
}

#[cfg(not(windows))]
pub fn take(_: &tauri::WebviewWindow, _: f64, _: f64, _: f64, _: f64) -> Result<Vec<u8>, String> {
    let _ = STANDARD.decode("");
    Err("Only on Windows.".into())
}

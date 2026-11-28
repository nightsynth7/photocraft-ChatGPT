//! Experimental Windows host. The private pipe carries geometry only.
use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
use photocraft_ui_egui::Services;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::time::Duration;

type Bounds = Option<[i32; 4]>;

/// Even a direct launch of the editor executable uses the PoC settings and recovery directory.
pub fn isolated_launch() -> std::io::Result<bool> {
    let local =
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|p| p.is_absolute()).ok_or_else(|| std::io::Error::other("LOCALAPPDATA is unavailable"))?;
    let dir = local.join("PhotoCraft-WebView2-PoC").join("Editor");
    if std::env::var_os("PHOTOCRAFT_CONFIG_DIR").as_deref() == Some(dir.as_os_str()) {
        return Ok(false);
    }
    Command::new(std::env::current_exe()?).args(std::env::args_os().skip(1)).env("PHOTOCRAFT_CONFIG_DIR", dir).spawn()?;
    Ok(true)
}

struct Host {
    child: Child,
    send: SyncSender<Bounds>,
}

fn start(parent: isize) -> std::io::Result<Host> {
    let path = std::env::current_exe()?.with_file_name("BrowserHost.exe");
    let mut child = Command::new(path).arg(parent.to_string()).stdin(Stdio::piped()).spawn()?;
    let mut input = child.stdin.take().ok_or_else(|| std::io::Error::other("browser pipe is unavailable"))?;
    let (send, receive) = sync_channel::<Bounds>(1);
    std::thread::spawn(move || {
        while let Ok(bounds) = receive.recv() {
            let written = match bounds {
                Some([x, y, w, h]) => writeln!(input, "{x} {y} {w} {h}"),
                None => writeln!(input, "hide"),
            };
            if written.is_err() || input.flush().is_err() {
                break;
            }
        }
        // EOF closes the child even if the editor exits unexpectedly.
    });
    Ok(Host { child, send })
}

pub fn install(cc: &eframe::CreationContext<'_>, services: &mut Services) {
    let Some(RawWindowHandle::Win32(window)) = cc.window_handle().ok().map(|h| h.as_raw()) else { return };
    let parent = window.hwnd.get();
    let ctx = cc.egui_ctx.clone();
    let mut host: Option<Host> = None;
    let mut sent: Bounds = None;
    let mut failed = false;
    services.browser_poc = Some(Box::new(move |bounds| {
        if bounds.is_none() {
            failed = false;
        }
        if failed {
            return Ok(());
        }
        if let Some(active) = &mut host
            && active.child.try_wait().map_err(|e| e.to_string())?.is_some()
        {
            host = None;
            sent = None;
            failed = bounds.is_some();
            return Err("Browser host closed. Hide and reopen ChatGPT Browser to retry.".into());
        }
        if sent == bounds {
            return Ok(());
        }
        if host.is_none() {
            host = Some(start(parent).map_err(|e| {
                failed = true;
                format!("Could not start BrowserHost.exe: {e}")
            })?);
        }
        if let Some(active) = &host {
            match active.send.try_send(bounds) {
                Ok(()) => sent = bounds,
                Err(TrySendError::Full(_)) => ctx.request_repaint_after(Duration::from_millis(16)),
                Err(TrySendError::Disconnected(_)) => {
                    host = None;
                    sent = None;
                    failed = true;
                    return Err("Browser host disconnected. Hide and reopen the panel to retry.".into());
                }
            }
        }
        Ok(())
    }));
}

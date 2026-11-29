//! Experimental Windows host. Private pipes carry panel commands and clipboard sequence numbers.
use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
use photocraft_ui_egui::Services;
use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};
use winsafe::HWND;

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
    send: Sender<String>,
}

fn start(parent: isize, ctx: egui::Context, clipboard: std::sync::mpsc::Sender<(u64, u32)>) -> std::io::Result<Host> {
    let path = std::env::current_exe()?.with_file_name("BrowserHost.exe");
    let mut child = Command::new(path).arg(parent.to_string()).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let mut input = child.stdin.take().ok_or_else(|| std::io::Error::other("browser pipe is unavailable"))?;
    let output = child.stdout.take().ok_or_else(|| std::io::Error::other("browser event pipe is unavailable"))?;
    let (send, receive) = channel::<String>();
    std::thread::spawn(move || {
        while let Ok(command) = receive.recv() {
            if writeln!(input, "{command}").and_then(|_| input.flush()).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if let Some((doc, sequence)) = line.strip_prefix("image ").and_then(|n| n.split_once(' '))
                && let (Ok(doc), Ok(sequence)) = (doc.parse(), sequence.parse())
            {
                if clipboard.send((doc, sequence)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        }
    });
    Ok(Host { child, send })
}

pub fn install(cc: &eframe::CreationContext<'_>, services: &mut Services) {
    let Some(RawWindowHandle::Win32(window)) = cc.window_handle().ok().map(|h| h.as_raw()) else { return };
    let parent = window.hwnd.get();
    services.browser_editor_focus = Some(Box::new(move || {
        if let Some(window) = HWND::GetForegroundWindow()
            && window.ptr() as isize == parent
            && HWND::GetFocus().as_ref() != Some(&window)
        {
            window.SetFocus();
            return true;
        }
        false
    }));
    services.browser_storage = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).map(|p| p.join("PhotoCraft-WebView2-PoC").join("UnsavedGenerations"));
    services.browser_open_folder = Some(Box::new(|path| open::that(path).map_err(|e| e.to_string())));
    let (clipboard, events) = channel();
    let self_copy = Rc::new(Cell::new(None));
    let written = Rc::clone(&self_copy);
    if let Some(mut set) = services.clipboard_set_image.take() {
        services.clipboard_set_image = Some(Box::new(move |w, h, bytes| {
            set(w, h, bytes)?;
            written.set(Some(HWND::GetDesktopWindow().OpenClipboard().map(|guard| guard.GetClipboardSequenceNumber()).unwrap_or_default()));
            Ok(())
        }));
    }
    services.browser_image = Some(Box::new(move || {
        let Some((doc, sequence)) = events.try_iter().last() else { return Ok(None) };
        let current = || HWND::GetDesktopWindow().OpenClipboard().map(|guard| guard.GetClipboardSequenceNumber());
        // Read only the image format. A replacement in the middle of the read is discarded.
        if self_copy.get() == Some(sequence) || current().ok() != Some(sequence) {
            return Ok(None);
        }
        let mut board = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        let pixels = match board.get_image() {
            Ok(image) => image,
            Err(arboard::Error::ContentNotAvailable) => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        if current().ok() != Some(sequence) {
            return Ok(None);
        }
        Ok(Some((doc, pixels.width as u32, pixels.height as u32, pixels.bytes.into_owned())))
    }));
    let ctx = cc.egui_ctx.clone();
    let state = Rc::new(RefCell::new(None::<Host>));
    let actions = Rc::clone(&state);
    services.browser_action = Some(Box::new(move |action| {
        let active = actions.borrow();
        let sender = &active.as_ref().ok_or("Open the ChatGPT pane first")?.send;
        sender.send(action.to_owned()).map_err(|_| "The browser is unavailable".to_owned())
    }));
    let mut sent: Bounds = None;
    let mut failed = false;
    services.browser_poc = Some(Box::new(move |bounds| {
        let mut host = state.borrow_mut();
        if bounds.is_none() {
            failed = false;
        }
        if failed {
            return Ok(());
        }
        if let Some(active) = &mut *host
            && active.child.try_wait().map_err(|e| e.to_string())?.is_some()
        {
            *host = None;
            sent = None;
            failed = bounds.is_some();
            return Err("Browser host closed. Hide and reopen ChatGPT to retry.".into());
        }
        if sent == bounds {
            return Ok(());
        }
        if host.is_none() {
            *host = Some(start(parent, ctx.clone(), clipboard.clone()).map_err(|e| {
                failed = true;
                format!("Could not start BrowserHost.exe: {e}")
            })?);
        }
        if let Some(active) = &*host {
            let command = match bounds {
                Some([x, y, w, h]) => format!("{x} {y} {w} {h}"),
                None => "hide".to_owned(),
            };
            active.send.send(command).map_err(|_| "Browser host disconnected".to_owned())?;
            sent = bounds;
        }
        Ok(())
    }));
}

//! The placeholder is a normal dock widget, including on a cached/replayed dock pass.
use crate::PhotocraftApp;
use craft::behavior::IconId;
use craft::ui::buttons::{Button, IconButton};
use craft::ui::contract::{Props as _, Show as _};
use egui::{Context, Id, Rect, Sense, Ui, ViewportId};

fn widget() -> Id {
    Id::unique("photocraft-webview2-client")
}

mod gallery;
pub(crate) use gallery::Gallery;

fn status(app: &mut PhotocraftApp, result: Result<(), String>) {
    if let Err(message) = result {
        app.ui.status_error = true;
        app.ui.status = message;
    }
}

fn action(app: &mut PhotocraftApp, command: &str) -> Result<(), String> {
    app.services.browser_action.as_mut().ok_or("ChatGPT is unavailable")?(command)
}

fn copy(app: &mut PhotocraftApp, source: &str) -> Result<(), String> {
    let clip = photocraft_engine::edit_cmds::browser_pixels(&app.session, source).map_err(|e| e.to_string())?;
    let b = clip.bounds;
    if b.is_empty() {
        return Err("У выбранного источника нет пикселей".into());
    }
    let mut pixels = vec![[0; 4]; b.size().area() as usize];
    clip.surface.read_rgba8_into(b, &mut pixels);
    let bytes: Vec<_> = pixels.into_iter().flatten().collect();
    app.services.clipboard_set_image.as_mut().ok_or("Системный буфер недоступен")?(b.width(), b.height(), &bytes)?;
    app.ui.status_error = false;
    app.ui.status = "Изображение в буфере. Выбери поле ввода ChatGPT и вставь через Ctrl+V.".into();
    Ok(())
}

pub(crate) fn native_input(app: &mut PhotocraftApp, raw: &mut egui::RawInput) {
    if raw.viewport_id != ViewportId::ROOT {
        return;
    }
    if let Some(modifiers) = raw.events.iter().find_map(|event| match event {
        egui::Event::PointerButton { pressed: true, modifiers, .. } => Some(*modifiers),
        _ => None,
    }) && let Some(focus) = app.services.browser_editor_focus.as_mut()
        && focus()
    {
        raw.events.insert(0, egui::Event::ModifiersChanged(modifiers));
    }
    if app.services.browser_image.is_none() {
        return;
    }
    let result = app.browser_gallery.show_project(app.session.active(), app.services.browser_storage.as_deref());
    status(app, result);
    if let Some(read) = app.services.browser_image.as_mut() {
        let result = match read() {
            Ok(Some((doc, w, h, bytes))) if app.session.active().is_some_and(|d| d.doc.id.0 == doc) => app.browser_gallery.capture((w, h, bytes)),
            Ok(_) => Ok(()),
            Err(e) => Err(e),
        };
        status(app, result);
    }
}

pub(crate) fn body(app: &mut PhotocraftApp, ui: &mut Ui) {
    if app.services.browser_poc.is_none() {
        ui.label(tl!("This experiment requires the Windows browser host.").to_string());
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for (caption, icon, explanation, command, enabled) in [
            ("Слой", "photo", "Копировать пиксели активного слоя", "layer", app.session.active().is_some()),
            (
                "Выделение",
                "selection",
                "Копировать видимую композицию внутри выделения",
                "selection",
                app.session.active().is_some_and(|d| d.doc.selection.is_some()),
            ),
            ("Всё", "layers", "Копировать весь видимый холст", "canvas", app.session.active().is_some()),
            ("Ctrl+V", "clipboard_paste", "Вставить системный буфер в поле ввода ChatGPT", "paste", true),
            ("Обновить", "refresh", "Перезагрузить текущую страницу", "reload", true),
        ] {
            if Button::new(caption).icon(IconId::new(icon)).tooltip(explanation).enabled(enabled).show(ui).clicked() {
                let result = match command {
                    "paste" | "reload" => action(app, command),
                    _ => copy(app, command),
                };
                status(app, result);
            }
        }
        let settings = IconButton::new(IconId::new("settings")).label("Настройки ChatGPT").tooltip("Настройки ChatGPT").show(ui);
        egui::Popup::menu(&settings).show(|ui| {
            for (label, command) in [
                ("Открыть ChatGPT", "home"),
                ("Назад", "back"),
                ("Закрыть дополнительную вкладку", "close-tab"),
                ("Child HWND", "mode-a"),
                ("Composition Controller", "mode-b"),
            ] {
                if ui.button(label).clicked() {
                    let result = action(app, command);
                    status(app, result);
                    ui.close();
                }
            }
            ui.hyperlink_to("Microsoft Edge WebView2 Runtime", "https://developer.microsoft.com/microsoft-edge/webview2/");
            if ui.add_enabled(app.services.browser_storage.is_some(), egui::Button::new("Папка несохранённых проектов")).clicked()
                && let (Some(folder), Some(open)) = (&app.services.browser_storage, app.services.browser_open_folder.as_mut())
            {
                let result = std::fs::create_dir_all(folder).map_err(|e| e.to_string()).and_then(|()| open(folder));
                status(app, result);
                ui.close();
            }
        });
    });
    let available = ui.available_height();
    let collapsed = app.browser_gallery.collapsed || available < 208.0;
    let gallery_height = if collapsed { 33.0 } else { app.browser_gallery.height.min(available - 90.0) };
    let browser_height = (available - gallery_height - 10.0).max(0.0);
    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), browser_height));
    ui.interact(rect.intersect(ui.clip_rect()), widget(), Sense::hover());

    let (grip, drag) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), Sense::drag());
    ui.painter().rect_filled(egui::Rect::from_center_size(grip.center(), egui::vec2(32.0, 3.0)), 2, ui.visuals().widgets.noninteractive.fg_stroke.color);
    if drag.on_hover_cursor(egui::CursorIcon::ResizeVertical).dragged() && !collapsed {
        let max = (available - 100.0).max(144.0);
        app.browser_gallery.height = (app.browser_gallery.height - ui.input(|i| i.pointer.delta().y)).clamp(144.0, max);
    }

    ui.horizontal(|ui| {
        ui.strong(format!("Галерея ({})", app.browser_gallery.items_count()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let arrow = if app.browser_gallery.collapsed { "chevron_up" } else { "chevron_down" };
            if IconButton::new(IconId::new(arrow)).label("Свернуть или раскрыть галерею").show(ui).clicked() {
                app.browser_gallery.collapsed = !app.browser_gallery.collapsed;
            }
            if IconButton::new(IconId::new("trash"))
                .label("Удалить выбранные PNG")
                .tooltip("Удалить выбранные PNG")
                .enabled(app.browser_gallery.selected_count() > 0)
                .show(ui)
                .clicked()
            {
                app.browser_gallery.confirm_delete();
            }
            if IconButton::new(IconId::new("folder"))
                .label("Открыть папку галереи")
                .tooltip("Открыть папку галереи")
                .enabled(app.browser_gallery.folder().is_some())
                .show(ui)
                .clicked()
                && let (Some(folder), Some(open)) = (app.browser_gallery.folder(), app.services.browser_open_folder.as_mut())
            {
                let result = std::fs::create_dir_all(folder).map_err(|e| e.to_string()).and_then(|()| open(folder));
                status(app, result);
            }
        });
    });
    if !collapsed {
        let height = (ui.available_height() - 38.0).max(0.0);
        let gallery_top = ui.next_widget_position().y;
        if app.browser_gallery.items_count() == 0 {
            ui.label("Галерея пока пуста");
        } else {
            app.browser_gallery.draw(ui, height);
        }
        ui.add_space((gallery_top + height - ui.next_widget_position().y).max(0.0));
        let n = app.browser_gallery.selected_count();
        let insert = if n <= 1 { "Добавить новым слоем".to_owned() } else { format!("Добавить новыми слоями ({n})") };
        if ui.add_enabled(n > 0 && app.session.active().is_some(), egui::Button::new(insert).min_size(egui::vec2(ui.available_width(), 32.0))).clicked() {
            let result = app.browser_gallery.insert(&mut app.session);
            status(app, result);
        }
    }
    let result = app.browser_gallery.dialogs(ui.ctx());
    status(app, result);
}

fn bounds(ctx: &Context) -> Option<[i32; 4]> {
    let response = ctx.read_response(widget())?;
    let rect = response.interact_rect;
    let rect = ctx.layer_transform_to_global(response.layer_id).map_or(rect, |t| t * rect);
    // A child HWND sits above the swap chain. Yield the whole area while another egui
    // window, popup or modal overlaps it. Never cover a dialog with web content.
    let above = ctx.memory(|m| {
        m.layer_ids()
            .skip_while(|layer| *layer != response.layer_id)
            .skip(1)
            .filter(|layer| m.areas().is_visible(layer))
            .filter_map(|layer| m.area_rect(layer.id).map(|r| (layer, r)))
            .collect::<Vec<_>>()
    });
    if egui::Popup::is_any_open(ctx)
        || ctx.memory(|m| m.top_modal_layer().is_some())
        || above.iter().any(|(layer, r)| ctx.layer_transform_to_global(*layer).map_or(*r, |t| t * *r).intersects(rect))
    {
        return None;
    }
    let Rect { min, max } = rect;
    let pixels = ctx.pixels_per_point();
    let x = (min.x * pixels).ceil() as i32;
    let y = (min.y * pixels).ceil() as i32;
    let w = (max.x * pixels).floor() as i32 - x;
    let h = (max.y * pixels).floor() as i32 - y;
    (rect.is_finite() && w > 0 && h > 0).then_some([x, y, w, h])
}

pub(crate) fn sync(app: &mut PhotocraftApp, ctx: &Context) {
    if ctx.viewport_id() != ViewportId::ROOT || app.services.browser_poc.is_none() {
        return;
    }
    let dock_visible = ctx.data(|d| d.get_temp::<u64>(Id::unique("webview-dock-pass"))) == Some(ctx.cumulative_pass_nr());
    let visible = dock_visible && super::panel_docking::is_front(app, "chatgptBrowser");
    let rect = visible.then(|| bounds(ctx)).flatten();
    if let Some(service) = app.services.browser_poc.as_mut() {
        let result = service(rect);
        status(app, result);
    }
    let active = app.session.active().map(|d| d.doc.id);
    if rect.is_some() && active != app.browser_gallery.doc_sent && app.services.browser_action.is_some() {
        let result = action(app, &format!("document {}", active.map_or(0, |id| id.0)));
        if result.is_ok() {
            app.browser_gallery.doc_sent = active;
        }
        status(app, result);
    } else if rect.is_none() {
        app.browser_gallery.doc_sent = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use std::sync::{Arc, Mutex};

    #[test]
    fn dock_tracks_cached_frames_tab_visibility_and_display_scale() {
        let mut sizes = Vec::new();
        for scale in [1.0, 1.25, 1.5] {
            let last = Arc::new(Mutex::new(None));
            let observed = Arc::clone(&last);
            let mut harness = Harness::builder().with_size(egui::vec2(1440.0, 960.0)).with_pixels_per_point(scale).build_eframe(move |cc| {
                PhotocraftApp::setup_context(&cc.egui_ctx, Default::default());
                let services = crate::Services {
                    browser_poc: Some(Box::new(move |rect| {
                        *observed.lock().unwrap() = rect;
                        Ok(())
                    })),
                    ..Default::default()
                };
                let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), services);
                app.run("file.new", serde_json::json!({"width": 64, "height": 64})).unwrap();
                super::super::panel_docking::show_panel(&mut app, "chatgptBrowser", Some(true)).unwrap();
                app
            });
            harness.run_steps(8);
            let [x, y, w, h] = last.lock().unwrap().expect("a selected browser tab has bounds");
            assert!(x >= 0 && y >= 0 && w > 0 && h > 0);
            assert!(x + w <= (1440.0 * scale) as i32 + 1 && y + h <= (960.0 * scale) as i32 + 1);
            sizes.push([w, h]);
            super::super::panel_docking::show_panel(harness.state_mut(), "chatgptBrowser", Some(false)).unwrap();
            harness.run_steps(3);
            assert_eq!(*last.lock().unwrap(), None);
        }
        for pair in sizes.windows(2) {
            assert!(pair[1][0] > pair[0][0] && pair[1][1] > pair[0][1], "physical Dock body sizes {sizes:?}");
        }
    }
}

//! The placeholder is a normal dock widget, including on a cached/replayed dock pass.
use crate::PhotocraftApp;
use egui::{Context, Id, Rect, Sense, Ui, ViewportId};

fn widget() -> Id {
    Id::unique("photocraft-webview2-client")
}

pub(crate) fn body(app: &mut PhotocraftApp, ui: &mut Ui) {
    if app.services.browser_poc.is_none() {
        ui.label(tl!("This experiment requires the Windows browser host.").to_string());
        return;
    }
    let (_, rect) = ui.allocate_space(ui.available_size());
    ui.interact(rect.intersect(ui.clip_rect()), widget(), Sense::hover());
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
    if let Some(service) = app.services.browser_poc.as_mut()
        && let Err(message) = service(rect)
    {
        app.ui.status_error = true;
        app.ui.status = message;
    }
}

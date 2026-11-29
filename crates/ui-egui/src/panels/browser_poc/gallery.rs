use egui::{Color32, ColorImage, Context, TextureHandle};
use image::{ImageFormat, RgbaImage};
use photocraft_doc::DocId;
use std::collections::{BTreeSet, HashMap};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

pub(super) type Bitmap = (u32, u32, Vec<u8>);
type Thumbnail = (PathBuf, Result<(ColorImage, [u32; 2]), String>);
const OWNER: &str = "PhotoCraft ChatGPT Gallery";

pub(crate) struct Gallery {
    temporary: HashMap<DocId, PathBuf>,
    folder: Option<PathBuf>,
    pending: HashMap<DocId, PathBuf>,
    items: Vec<PathBuf>,
    chosen: BTreeSet<PathBuf>,
    confirming: bool,
    preview_path: Option<PathBuf>,
    preview: Option<(TextureHandle, [u32; 2])>,
    thumbs: HashMap<PathBuf, (TextureHandle, [u32; 2])>,
    unavailable: BTreeSet<PathBuf>,
    loading: BTreeSet<PathBuf>,
    tx: Sender<Thumbnail>,
    rx: Receiver<Thumbnail>,
    pub(super) height: f32,
    pub(super) collapsed: bool,
    pub(super) doc_sent: Option<DocId>,
}

impl Default for Gallery {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            temporary: HashMap::new(),
            folder: None,
            pending: HashMap::new(),
            items: Vec::new(),
            chosen: BTreeSet::new(),
            confirming: false,
            preview_path: None,
            preview: None,
            thumbs: HashMap::new(),
            unavailable: BTreeSet::new(),
            loading: BTreeSet::new(),
            tx,
            rx,
            height: 150.0,
            collapsed: false,
            doc_sent: None,
        }
    }
}

fn document_folder(path: &Path) -> Option<PathBuf> {
    let mut name = path.file_stem()?.to_os_string();
    name.push("_Generations");
    Some(path.with_file_name(name))
}

fn pngs(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let files = match std::fs::read_dir(folder) {
        Ok(files) => files,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut list = Vec::new();
    for entry in files {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_file() && number(&path).is_some() {
            list.push(path);
        }
    }
    list.sort_by_key(|path| number(path));
    Ok(list)
}

fn number(path: &Path) -> Option<u64> {
    if path.extension()?.to_str()? != "png" {
        return None;
    }
    let digits = path.file_stem()?.to_str()?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn owned(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else { return false };
    let Ok(png) = png::Decoder::new(BufReader::new(file)).read_info() else { return false };
    png.info().uncompressed_latin1_text.iter().any(|tag| tag.keyword == "Software" && tag.text == OWNER)
}

fn encode(image: Bitmap) -> Result<Vec<u8>, String> {
    let (w, h, pixels) = image;
    if w == 0 || h == 0 {
        return Err("The clipboard image is empty".into());
    }
    let mut bytes = Vec::new();
    let mut enc = png::Encoder::new(&mut bytes, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.add_text_chunk("Software".into(), OWNER.into()).map_err(|e| e.to_string())?;
    enc.write_header().and_then(|mut out| out.write_image_data(&pixels)).map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn decode(path: &Path) -> Result<RgbaImage, String> {
    let image = image::ImageReader::with_format(BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?), ImageFormat::Png)
        .decode()
        .map_err(|e| e.to_string())?;
    Ok(image.into_rgba8())
}

fn publish(folder: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let existing = pngs(folder).map_err(|e| e.to_string())?;
    // The same RGBA buffer produces the same PNG. Compare bytes only for files of the same size.
    for path in &existing {
        if path.metadata().is_ok_and(|m| m.len() == bytes.len() as u64) && std::fs::read(path).is_ok_and(|old| old == bytes) {
            return Ok(path.clone());
        }
    }
    let mut n = existing.last().and_then(|p| number(p)).unwrap_or_default();
    loop {
        n = n.checked_add(1).ok_or("No more numbered filenames are available")?;
        let path = folder.join(format!("{n:03}.png"));
        match photocraft_format::write_noreplace(&path, bytes) {
            Ok(()) => return Ok(path),
            Err(e) if e.published => return Ok(path),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}

impl Gallery {
    fn path_for(&mut self, id: DocId, saved: Option<&str>, temp_root: Option<&Path>) -> Option<PathBuf> {
        if let Some(folder) = self.pending.get(&id) {
            return Some(folder.clone());
        }
        if let Some(folder) = saved.and_then(|p| document_folder(Path::new(p))) {
            return Some(folder);
        }
        let root = temp_root?;
        let path = self.temporary.entry(id).or_insert_with(|| {
            let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
            root.join(format!("{}-{time}-{}", std::process::id(), id.0))
        });
        Some(path.clone())
    }

    pub(super) fn show_project(&mut self, doc: Option<&photocraft_engine::DocState>, temp: Option<&Path>) -> Result<(), String> {
        let folder = doc.and_then(|d| self.path_for(d.doc.id, d.path.as_deref(), temp));
        if self.folder != folder {
            self.folder = folder;
            self.chosen.clear();
            self.thumbs.clear();
            self.loading.clear();
            self.unavailable.clear();
            self.confirming = false;
            self.preview_path = None;
            self.preview = None;
            self.refresh()?;
        }
        Ok(())
    }

    fn refresh(&mut self) -> Result<(), String> {
        self.items.clear();
        if let Some(folder) = &self.folder {
            self.items = pngs(folder).map_err(|e| e.to_string())?.into_iter().filter(|p| owned(p)).collect();
        }
        self.chosen.retain(|path| self.items.contains(path));
        Ok(())
    }

    pub(super) fn capture(&mut self, image: Bitmap) -> Result<(), String> {
        let folder = self.folder.as_ref().ok_or("No active project for the copied image")?;
        let path = publish(folder, &encode(image)?)?;
        self.refresh()?;
        if self.chosen.len() < 2 {
            self.chosen = BTreeSet::from([path]);
        }
        Ok(())
    }

    pub(crate) fn saved(&mut self, doc: DocId, old: Option<&str>, new: &str) -> Result<(), String> {
        let Some(dst) = document_folder(Path::new(new)) else {
            return Ok(());
        };
        let source = self.pending.get(&doc).cloned().or_else(|| old.and_then(|p| document_folder(Path::new(p)))).or_else(|| self.temporary.get(&doc).cloned());
        let Some(source) = source.filter(|p| p != &dst) else {
            return Ok(());
        };
        let result = (|| {
            let files: Vec<_> = pngs(&source).map_err(|e| e.to_string())?.into_iter().filter(|p| owned(p)).collect();
            for path in &files {
                let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                publish(&dst, &bytes)?;
            }
            if self.temporary.get(&doc) == Some(&source) {
                for path in files {
                    std::fs::remove_file(path).map_err(|e| e.to_string())?;
                }
                let _ = std::fs::remove_dir(&source);
                self.temporary.remove(&doc);
            }
            Ok(())
        })();
        if result.is_err() {
            self.pending.insert(doc, source);
        } else {
            self.pending.remove(&doc);
        }
        result
    }

    pub(super) fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }
    pub(super) fn selected_count(&self) -> usize {
        self.chosen.len()
    }
    pub(super) fn items_count(&self) -> usize {
        self.items.len()
    }
    pub(super) fn confirm_delete(&mut self) {
        self.confirming = true;
    }

    pub(super) fn insert(&self, session: &mut photocraft_engine::Session) -> Result<(), String> {
        if self.chosen.is_empty() || session.active().is_none() {
            return Ok(());
        }
        photocraft_engine::edit_cmds::paste_browser_images(
            session,
            self.items.iter().filter(|p| self.chosen.contains(*p)).map(|p| {
                let img = decode(p)?;
                let (w, h) = img.dimensions();
                let rect = photocraft_geom::Rect::new(0, 0, w as i32, h as i32);
                let surface = photocraft_raster::Surface::from_interleaved(photocraft_color::PixelFormat::RGBA8, rect, img.as_raw());
                let n = number(p).unwrap_or_default();
                Ok((format!("ChatGPT — {n:03}"), surface, rect))
            }),
        )
        .map_err(|e| e.to_string())
    }

    fn queue(&mut self, ctx: &Context, path: PathBuf, size: u32, sender: Sender<Thumbnail>) {
        let ctx = ctx.clone();
        rayon::spawn(move || {
            let pic = decode(&path).map(|full| {
                let dimensions = [full.width(), full.height()];
                let small = image::DynamicImage::ImageRgba8(full).thumbnail(size, size).into_rgba8();
                (ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw()), dimensions)
            });
            let _ = sender.send((path, pic));
            ctx.request_repaint();
        });
    }

    pub(super) fn draw(&mut self, ui: &mut egui::Ui, height: f32) {
        while let Ok((path, data)) = self.rx.try_recv() {
            self.loading.remove(&path);
            if !self.items.contains(&path) {
                continue;
            }
            if let Ok((img, size)) = data {
                if self.preview_path.as_ref() == Some(&path) && img.size.iter().copied().max().unwrap_or(0) > 144 {
                    self.preview = Some((ui.ctx().load_texture("ChatGPT preview", img, Default::default()), size));
                } else {
                    self.thumbs.insert(path, (ui.ctx().load_texture("ChatGPT thumbnail", img, Default::default()), size));
                }
            } else {
                self.unavailable.insert(path);
            }
        }
        let ctx = ui.ctx().clone();
        if height < 18.0 {
            return;
        }
        let tile = height.min(92.0);
        let rows = (height / tile).floor().max(1.0) as usize;
        let mut seen = BTreeSet::new();
        egui::ScrollArea::horizontal().id_salt("chatgpt-gallery").max_height(height).show_viewport(ui, |ui, viewport| {
            let columns = self.items.len().div_ceil(rows);
            let start = (viewport.left() / tile).floor().max(0.0) as usize;
            let end = (viewport.right() / tile).ceil().max(0.0) as usize + 1;
            let (area, _) = ui.allocate_exact_size(egui::vec2(columns as f32 * tile, rows as f32 * tile), egui::Sense::hover());
            for col in start..end.min(columns) {
                for row in 0..rows {
                    let Some(path) = self.items.get(col * rows + row).cloned() else { break };
                    let min = area.min + egui::vec2(col as f32 * tile, row as f32 * tile);
                    let rect = egui::Rect::from_min_size(min + egui::vec2(3.0, 3.0), egui::Vec2::splat(tile - 6.0));
                    let response = ui.interact(rect, ui.scope_id().with(&path), egui::Sense::click());
                    let painter = ui.painter();
                    for y in 0..8 {
                        for x in 0..8 {
                            let step = rect.width() / 8.0;
                            let cell = egui::Rect::from_min_size(rect.min + egui::vec2(x as f32 * step, y as f32 * step), egui::Vec2::splat(step));
                            painter.rect_filled(cell, 0, Color32::from_gray(if (x + y) % 2 == 0 { 69 } else { 87 }));
                        }
                    }
                    seen.insert(path.clone());
                    if let Some((texture, dim)) = self.thumbs.get(&path) {
                        let base = texture.size_vec2();
                        let size = base * (rect.width() / base.x).min(rect.height() / base.y);
                        painter.image(
                            texture.id(),
                            egui::Rect::from_center_size(rect.center(), size),
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        response.clone().on_hover_text(format!("{} · {} × {}", path.file_name().unwrap_or_default().to_string_lossy(), dim[0], dim[1]));
                    } else if !self.unavailable.contains(&path) && self.loading.len() < 6 && self.loading.insert(path.clone()) {
                        self.queue(&ctx, path.clone(), 144, self.tx.clone());
                    }
                    if self.chosen.contains(&path) {
                        painter.rect_stroke(rect, 3, ui.visuals().selection.stroke, egui::StrokeKind::Inside);
                        let tick = rect.right_top() + egui::vec2(-20.0, 10.0);
                        let stroke = egui::Stroke::new(2.0, ui.visuals().selection.stroke.color);
                        painter.line_segment([tick, tick + egui::vec2(4.0, 4.0)], stroke);
                        painter.line_segment([tick + egui::vec2(4.0, 4.0), tick + egui::vec2(12.0, -4.0)], stroke);
                    }
                    if response.clicked() {
                        if ui.input(|i| i.modifiers.command || i.modifiers.shift) {
                            if !self.chosen.remove(&path) {
                                self.chosen.insert(path.clone());
                            }
                        } else {
                            self.chosen = BTreeSet::from([path.clone()]);
                        }
                    }
                    if response.double_clicked() {
                        self.preview_path = Some(path.clone());
                        self.preview = self.thumbs.get(&path).cloned();
                        self.queue(&ctx, path, 1080, self.tx.clone());
                    }
                }
            }
        });
        self.thumbs.retain(|path, _| seen.contains(path));
    }

    pub(super) fn dialogs(&mut self, ctx: &Context) -> Result<(), String> {
        if let Some(path) = &self.preview_path {
            let mut open = true;
            egui::Window::new(path.file_name().unwrap_or_default().to_string_lossy()).open(&mut open).show(ctx, |ui| {
                if let Some((tex, _)) = &self.preview {
                    let limit = ctx.content_rect().size() * 0.75;
                    let size = tex.size_vec2();
                    ui.image((tex.id(), size * (limit.x / size.x).min(limit.y / size.y).min(1.0)));
                } else {
                    ui.spinner();
                }
            });
            if !open {
                self.preview_path = None;
                self.preview = None;
            }
        }

        let mut deleted = false;
        if self.confirming {
            egui::Modal::new(egui::Id::unique("chatgpt-delete")).show(ctx, |ui| {
                ui.label("Удалить выбранные PNG с диска?");
                ui.horizontal(|ui| {
                    if ui.button("Отмена").clicked() {
                        self.confirming = false;
                    }
                    if ui.button("Удалить PNG").clicked() {
                        self.confirming = false;
                        deleted = true;
                    }
                });
            });
        }
        if deleted {
            let paths = self.chosen.clone();
            if paths.iter().any(|path| !owned(path)) {
                return Err("Среди выбранных файлов есть PNG, созданный вне галереи PhotoCraft".into());
            }
            for path in paths {
                std::fs::remove_file(&path).map_err(|e| e.to_string())?;
                self.refresh()?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_keeps_pixels_deduplicates_and_migrates_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("scratch");
        let psd = dir.path().join("Character.psd");
        let dst = document_folder(&psd).unwrap();
        let mut gallery = Gallery::default();
        let doc = DocId(1);
        gallery.temporary.insert(doc, src.clone());
        gallery.folder = Some(src.clone());
        let pixel = (1, 1, vec![8, 24, 56, 96]);
        gallery.capture(pixel.clone()).unwrap();
        gallery.capture(pixel).unwrap();
        assert_eq!(gallery.items_count(), 1);
        assert_eq!(gallery.selected_count(), 1);
        let png = src.join("001.png");
        assert_eq!(decode(&png).unwrap().as_raw(), &[8, 24, 56, 96]);
        assert!(owned(&png));

        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(dst.join("001.png"), b"foreign file").unwrap();
        gallery.saved(doc, None, psd.to_str().unwrap()).unwrap();
        assert!(!png.exists());
        assert_eq!(std::fs::read(dst.join("001.png")).unwrap(), b"foreign file");
        assert_eq!(decode(&dst.join("002.png")).unwrap().as_raw(), &[8, 24, 56, 96]);

        let mut session = photocraft_engine::Session::new();
        session.execute("file.new", serde_json::json!({"width": 32, "height": 24})).unwrap();
        let id = session.active().unwrap().doc.id;
        session.saved_to(psd.to_str().unwrap().to_owned());
        gallery.show_project(session.active(), None).unwrap();
        gallery.chosen = BTreeSet::from([dst.join("002.png")]);
        let before = session.active().unwrap().doc.layers.len();
        gallery.insert(&mut session).unwrap();
        assert_eq!(session.active().unwrap().doc.layers.len(), before + 1);
        assert!(session.undo());
        assert_eq!(session.active().unwrap().doc.layers.len(), before);
        assert!(session.redo());
        assert!(dst.join("002.png").exists());

        let copy = dir.path().join("Character copy.psd");
        gallery.saved(id, psd.to_str(), copy.to_str().unwrap()).unwrap();
        assert!(dst.join("002.png").exists());
        assert!(document_folder(&copy).unwrap().join("001.png").exists());
    }
}

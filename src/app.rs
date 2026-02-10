use crate::search::{self, IndexEvent, SearchEntry, SearchHit};
use eframe::egui;
use image::ImageReader;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const WINDOW_WIDTH: f32 = 760.0;
const WINDOW_HEIGHT_COMPACT: f32 = 130.0;
const WINDOW_HEIGHT_EXPANDED: f32 = 360.0;

pub struct AuralApp {
    query: String,
    last_query: String,
    focus_query: bool,
    centered: bool,
    expanded: bool,
    startup_grace_until: Instant,
    entries: Vec<SearchEntry>,
    results: Vec<SearchHit>,
    selected_result: usize,
    index_rx: Receiver<IndexEvent>,
    index_status: String,
    search_status: String,
    icon_textures: HashMap<String, egui::TextureHandle>,
    icon_path_cache: HashMap<String, Option<PathBuf>>,
}

impl AuralApp {
    pub fn new() -> Self {
        let (index_tx, index_rx) = mpsc::channel();
        search::spawn_indexer(index_tx);

        Self {
            query: String::new(),
            last_query: String::new(),
            focus_query: true,
            centered: false,
            expanded: false,
            startup_grace_until: Instant::now() + Duration::from_millis(500),
            entries: Vec::new(),
            results: Vec::new(),
            selected_result: 0,
            index_rx,
            index_status: "Indexing...".to_owned(),
            search_status: String::new(),
            icon_textures: HashMap::new(),
            icon_path_cache: HashMap::new(),
        }
    }

    fn close(ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn should_close(&self, ctx: &egui::Context) -> bool {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return true;
        }

        Instant::now() >= self.startup_grace_until && !ctx.input(|i| i.focused)
    }

    fn current_window_height(&self) -> f32 {
        if self.expanded {
            WINDOW_HEIGHT_EXPANDED
        } else {
            WINDOW_HEIGHT_COMPACT
        }
    }

    fn center_window(&mut self, ctx: &egui::Context, height: f32) {
        if let Some(monitor_size) = ctx.input(|i| i.viewport().monitor_size) {
            let x = ((monitor_size.x - WINDOW_WIDTH) * 0.5).max(0.0);
            let y = ((monitor_size.y - height) * 0.5).max(0.0);
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(x, y)));
            self.centered = true;
            return;
        }

        if let Some(cmd) = egui::ViewportCommand::center_on_screen(ctx) {
            ctx.send_viewport_cmd(cmd);
            self.centered = true;
        }
    }

    fn center_on_first_frame(&mut self, ctx: &egui::Context) {
        if self.centered {
            return;
        }
        self.center_window(ctx, self.current_window_height());
    }

    fn sync_window_mode(&mut self, ctx: &egui::Context) {
        let should_expand = !self.query.trim().is_empty();
        if self.expanded == should_expand {
            return;
        }

        self.expanded = should_expand;
        let new_height = self.current_window_height();
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
            WINDOW_WIDTH,
            new_height,
        )));
        self.center_window(ctx, new_height);
    }

    fn consume_index_events(&mut self) {
        let mut changed = false;

        while let Ok(event) = self.index_rx.try_recv() {
            match event {
                IndexEvent::Batch {
                    source,
                    mut entries,
                } => {
                    self.entries.append(&mut entries);
                    self.index_status = format!("{source}: {} indexed", self.entries.len());
                    changed = true;
                }
                IndexEvent::Finished { total, elapsed } => {
                    self.index_status =
                        format!("Indexed {total} items in {} ms", elapsed.as_millis());
                }
            }
        }

        if changed && !self.query.trim().is_empty() {
            self.run_search();
        }
    }

    fn run_search(&mut self) {
        if self.query.trim().is_empty() {
            self.results.clear();
            self.selected_result = 0;
            self.search_status.clear();
            return;
        }

        let started = Instant::now();
        self.results = search::search_top_k(&self.query, &self.entries, 8);
        self.selected_result = self
            .selected_result
            .min(self.results.len().saturating_sub(1));
        self.search_status = format!(
            "{} results in {:.2} ms",
            self.results.len(),
            started.elapsed().as_secs_f64() * 1000.0
        );
    }

    fn activate_selected(&mut self, ctx: &egui::Context) {
        let Some(hit) = self.results.get(self.selected_result) else {
            return;
        };
        let Some(entry) = self.entries.get(hit.entry_idx) else {
            return;
        };

        match search::activate_entry(entry) {
            Ok(()) => Self::close(ctx),
            Err(err) => {
                self.search_status = format!("Activation failed: {err}");
            }
        }
    }

    fn handle_result_keys(&mut self, ctx: &egui::Context) {
        if self.results.is_empty() {
            return;
        }

        if ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
            self.selected_result = (self.selected_result + 1).min(self.results.len() - 1);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
            self.selected_result = self.selected_result.saturating_sub(1);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            self.activate_selected(ctx);
        }
    }

    fn render_input(&mut self, ui: &mut egui::Ui, width: f32) {
        let mut frame = egui::Frame::none()
            .fill(egui::Color32::from_rgba_unmultiplied(20, 22, 26, 236))
            .rounding(egui::Rounding::same(16.0))
            .inner_margin(egui::Margin::symmetric(16.0, 10.0))
            .shadow(egui::Shadow {
                offset: egui::vec2(0.0, 5.0),
                blur: 16.0,
                spread: 0.0,
                color: egui::Color32::from_rgba_unmultiplied(0, 0, 0, 48),
            })
            .stroke(egui::Stroke::new(
                1.0,
                egui::Color32::from_rgba_unmultiplied(132, 142, 156, 48),
            ))
            .begin(ui);

        let text_edit = egui::TextEdit::singleline(&mut self.query)
            .hint_text("Search apps and files")
            .font(egui::FontId::new(21.0, egui::FontFamily::Proportional))
            .frame(false)
            .desired_width(f32::INFINITY)
            .vertical_align(egui::Align::Center);

        let response = frame.content_ui.add_sized([width - 32.0, 40.0], text_edit);
        if self.focus_query {
            response.request_focus();
            self.focus_query = false;
        }

        frame.end(ui);
    }

    fn icon_texture_id(
        &mut self,
        ctx: &egui::Context,
        kind: search::EntryKind,
        app_icon_name: Option<&str>,
    ) -> Option<egui::TextureId> {
        let key = Self::icon_cache_key(kind, app_icon_name);
        if !self.icon_textures.contains_key(&key) {
            let path = self.resolve_icon_path(kind, app_icon_name)?;
            let texture = Self::load_icon_texture(ctx, &key, &path)?;
            self.icon_textures.insert(key.clone(), texture);
        }
        self.icon_textures.get(&key).map(|texture| texture.id())
    }

    fn icon_cache_key(kind: search::EntryKind, app_icon_name: Option<&str>) -> String {
        match kind {
            search::EntryKind::Application => {
                format!(
                    "app:{}",
                    app_icon_name.unwrap_or("application-x-executable")
                )
            }
            search::EntryKind::Folder => "folder".to_owned(),
            search::EntryKind::File => "file".to_owned(),
        }
    }

    fn icon_candidates(kind: search::EntryKind, app_icon_name: Option<&str>) -> Vec<String> {
        match kind {
            search::EntryKind::Application => {
                let mut candidates = Vec::with_capacity(4);
                if let Some(name) = app_icon_name {
                    candidates.push(name.to_owned());
                }
                candidates.push("application-x-executable".to_owned());
                candidates.push("application-default-icon".to_owned());
                candidates
            }
            search::EntryKind::Folder => vec![
                "org.gnome.Nautilus".to_owned(),
                "system-file-manager".to_owned(),
                "folder".to_owned(),
            ],
            search::EntryKind::File => vec![
                "org.gnome.TextEditor".to_owned(),
                "accessories-text-editor".to_owned(),
                "text-x-generic".to_owned(),
            ],
        }
    }

    fn resolve_icon_path(
        &mut self,
        kind: search::EntryKind,
        app_icon_name: Option<&str>,
    ) -> Option<PathBuf> {
        for candidate in Self::icon_candidates(kind, app_icon_name) {
            if let Some(path) = self.resolve_icon_candidate_path(&candidate) {
                return Some(path);
            }
        }
        None
    }

    fn resolve_icon_candidate_path(&mut self, icon_name: &str) -> Option<PathBuf> {
        if let Some(cached) = self.icon_path_cache.get(icon_name) {
            return cached.clone();
        }

        let resolved = Self::find_icon_path(icon_name);
        self.icon_path_cache
            .insert(icon_name.to_owned(), resolved.clone());
        resolved
    }

    fn find_icon_path(icon_name: &str) -> Option<PathBuf> {
        let icon_path = PathBuf::from(icon_name);
        if icon_path.is_absolute() && icon_path.is_file() {
            return Some(icon_path);
        }

        if icon_path.is_file() {
            return Some(icon_path);
        }

        let mut icon_files = Vec::new();
        if Path::new(icon_name).extension().is_some() {
            icon_files.push(icon_name.to_owned());
        } else {
            icon_files.push(format!("{icon_name}.png"));
            icon_files.push(format!("{icon_name}.jpg"));
            icon_files.push(format!("{icon_name}.jpeg"));
        }

        const THEMES: [&str; 3] = ["Yaru", "Adwaita", "hicolor"];
        const SIZES: [&str; 6] = ["24x24", "32x32", "48x48", "16x16", "64x64", "128x128"];
        const DIRS: [&str; 6] = [
            "apps",
            "places",
            "mimetypes",
            "categories",
            "actions",
            "status",
        ];

        for base in Self::icon_base_dirs() {
            for theme in THEMES {
                for size in SIZES {
                    for dir in DIRS {
                        for icon_file in &icon_files {
                            let path = base.join(theme).join(size).join(dir).join(icon_file);
                            if path.is_file() {
                                return Some(path);
                            }
                        }
                    }
                }
                for dir in DIRS {
                    for icon_file in &icon_files {
                        let path = base.join(theme).join("scalable").join(dir).join(icon_file);
                        if path.is_file() {
                            return Some(path);
                        }
                    }
                }
            }
        }

        for icon_file in &icon_files {
            let path = PathBuf::from("/usr/share/pixmaps").join(icon_file);
            if path.is_file() {
                return Some(path);
            }
        }

        None
    }

    fn icon_base_dirs() -> Vec<PathBuf> {
        let mut dirs = vec![PathBuf::from("/usr/share/icons")];
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            dirs.push(home.join(".local/share/icons"));
            dirs.push(home.join(".icons"));
        }
        dirs
    }

    fn load_icon_texture(
        ctx: &egui::Context,
        cache_key: &str,
        icon_path: &Path,
    ) -> Option<egui::TextureHandle> {
        let bytes = fs::read(icon_path).ok()?;
        let image = ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .ok()?
            .decode()
            .ok()?;

        let rgba = image.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());

        Some(ctx.load_texture(
            format!("result-icon-{cache_key}"),
            color_image,
            egui::TextureOptions::LINEAR,
        ))
    }

    fn render_results(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, width: f32) {
        if !self.expanded {
            return;
        }

        ui.add_space(10.0);
        let panel = egui::Frame::none()
            .fill(egui::Color32::from_rgba_unmultiplied(15, 17, 21, 226))
            .rounding(egui::Rounding::same(12.0))
            .inner_margin(egui::Margin::same(10.0))
            .stroke(egui::Stroke::new(
                1.0,
                egui::Color32::from_rgba_unmultiplied(120, 130, 146, 44),
            ));

        panel.show(ui, |ui| {
            let max_rows = self.results.len().min(6);
            for row_idx in 0..max_rows {
                let hit = &self.results[row_idx];
                let Some(entry) = self.entries.get(hit.entry_idx) else {
                    continue;
                };
                let title = entry.title.clone();
                let subtitle = entry.subtitle.clone();
                let kind = entry.kind;
                let app_icon_name = entry.icon_name.clone();
                let icon_texture_id = self.icon_texture_id(ctx, kind, app_icon_name.as_deref());

                let selected = row_idx == self.selected_result;
                let bg = if selected {
                    egui::Color32::from_rgba_unmultiplied(72, 92, 130, 110)
                } else {
                    egui::Color32::from_rgba_unmultiplied(0, 0, 0, 0)
                };

                let row_frame = egui::Frame::none()
                    .fill(bg)
                    .rounding(egui::Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(8.0, 6.0));

                let response = row_frame
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if let Some(icon_id) = icon_texture_id {
                                ui.image((icon_id, egui::vec2(20.0, 20.0)));
                            } else {
                                ui.add_space(20.0);
                            }
                            ui.add_space(8.0);

                            ui.label(
                                egui::RichText::new(&title)
                                    .size(15.0)
                                    .color(egui::Color32::from_rgb(226, 230, 238)),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new(kind.as_label())
                                    .size(11.0)
                                    .color(egui::Color32::from_rgb(145, 154, 170)),
                            );
                        });
                        ui.label(
                            egui::RichText::new(&subtitle)
                                .size(12.0)
                                .color(egui::Color32::from_rgb(150, 158, 172)),
                        );
                    })
                    .response
                    .interact(egui::Sense::click());

                if response.clicked() {
                    self.selected_result = row_idx;
                    self.activate_selected(ctx);
                }

                ui.add_space(4.0);
            }

            if self.results.is_empty() {
                ui.label(
                    egui::RichText::new("No results yet")
                        .size(13.0)
                        .color(egui::Color32::from_rgb(150, 158, 172)),
                );
            }
        });

        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(format!(
                "{}   |   {}",
                self.search_status, self.index_status
            ))
            .size(11.0)
            .color(egui::Color32::from_rgb(140, 148, 161)),
        );

        let _ = width;
    }
}

impl eframe::App for AuralApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.center_on_first_frame(ctx);

        if self.should_close(ctx) {
            Self::close(ctx);
            return;
        }

        self.consume_index_events();

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(egui::Color32::TRANSPARENT))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    let top_padding = if self.expanded {
                        16.0
                    } else {
                        (ui.available_height() * 0.26).clamp(8.0, 80.0)
                    };
                    ui.add_space(top_padding);

                    let input_width = ui.available_width().clamp(280.0, 700.0);
                    self.render_input(ui, input_width);
                    self.render_results(ctx, ui, input_width);
                });
            });

        if self.query != self.last_query {
            self.last_query = self.query.clone();
            self.selected_result = 0;
            self.run_search();
            self.sync_window_mode(ctx);
        }

        self.handle_result_keys(ctx);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, 0).to_normalized_gamma_f32()
    }
}

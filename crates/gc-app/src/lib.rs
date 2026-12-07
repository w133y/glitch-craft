//! Застосунок Glitch Craft: Photoshop-подібна оболонка над gc-core / gc-algos / gc-gpu.
pub mod canvas;
pub mod i18n;
pub mod mask_paint;
pub mod presets;
pub mod preview;
pub mod selection;
pub mod state;
pub mod theme;
pub mod thumbs;
pub mod ui;
pub mod worker;

use eframe::egui::{self, TextureHandle, TextureOptions};
use fluent_bundle::FluentValue;
use gc_core::{Image, LayerId};
use i18n::{I18n, Lang};
use state::DocTab;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use worker::{PREVIEW_PX, RenderWorker};

/// Налаштування wgpu: найпотужніший адаптер з його максимальними лімітами (великі буфери для 4K+).
pub fn wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.power_preference = wgpu::PowerPreference::HighPerformance;
    setup.device_descriptor = Arc::new(|adapter: &wgpu::Adapter| wgpu::DeviceDescriptor {
        label: Some("glitch-craft"),
        required_limits: adapter.limits(),
        ..Default::default()
    });
    eframe::egui_wgpu::WgpuConfiguration {
        wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(setup),
        ..Default::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Move,
    Hand,
    Zoom,
    RectSelect,
    EllipseSelect,
    Lasso,
    Brush,
    Eraser,
}

/// Що показано на полотні для вкладки.
#[derive(Default)]
pub struct TabRender {
    /// Рівень 0 — повна роздільність результату, далі ½, ¼, …
    pub textures: Vec<TextureHandle>,
    pub shown_generation: u64,
    pub preview: bool,
    pub elapsed: Duration,
    pub errors: Vec<(LayerId, String)>,
    /// `false`, якщо повна роздільність не вмістилася в ліміт текстури GPU.
    pub full_res_shown: bool,
    requested: Option<(u64, bool)>,
}

pub struct Message {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

/// Усе, крім розкладки панелей (щоб `TabViewer` міг позичати це окремо від `DockState`).
pub struct Shell {
    pub i18n: I18n,
    pub tabs: Vec<DocTab>,
    pub active: usize,
    pub tool: Tool,
    pub gpu_name: Option<String>,
    pub use_gpu: bool,
    pub renders: HashMap<u64, TabRender>,
    pub message: Option<Message>,
    pub effects_filter: String,
    pub space_down: bool,
    pub show_about: bool,
    pub reset_layout: bool,
    accel: Option<Arc<dyn gc_algos::Accel>>,
    worker: RenderWorker,
    /// (квиток, uid вкладки, покоління, preview) недавніх запитів.
    tickets: VecDeque<(u64, u64, u64, bool)>,
    next_ticket: u64,
    checker: Option<TextureHandle>,
    thumbs: thumbs::ThumbWorker,
    thumb_tex: HashMap<String, TextureHandle>,
    thumb_src: HashMap<(u64, [u32; 2]), Arc<Image>>,
    /// Панель «Ефекти»: сітка мініатюр (true) або список.
    pub effects_grid: bool,
    /// Кисть маски (спільна для кисті й гумки).
    pub brush: mask_paint::Brush,
    /// Розтушовування нового виділення, пікселі документа.
    pub feather: f32,
    /// Точки виділення, яке зараз тягнуть (координати документа).
    pub sel_drag: Option<Vec<[f32; 2]>>,
    mask_tex: Option<((u64, LayerId, u64), TextureHandle)>,
}

impl Shell {
    pub fn new(gpu: Option<Arc<gc_gpu::Gpu>>, repaint: Option<egui::Context>) -> Self {
        let gpu_name = gpu.as_ref().map(|g| g.adapter_name().to_string());
        let accel: Option<Arc<dyn gc_algos::Accel>> =
            gpu.map(|g| Arc::new(gc_gpu::accel::GpuAccel::new(g)) as Arc<dyn gc_algos::Accel>);
        Self {
            i18n: I18n::new(Lang::Uk),
            tabs: Vec::new(),
            active: 0,
            tool: Tool::Move,
            gpu_name,
            use_gpu: accel.is_some(),
            renders: HashMap::new(),
            message: None,
            effects_filter: String::new(),
            space_down: false,
            show_about: false,
            reset_layout: false,
            thumbs: thumbs::ThumbWorker::new(repaint.clone()),
            thumb_tex: HashMap::new(),
            thumb_src: HashMap::new(),
            effects_grid: true,
            brush: mask_paint::Brush::default(),
            feather: 0.0,
            sel_drag: None,
            mask_tex: None,
            worker: RenderWorker::new(accel.clone(), repaint),
            accel,
            tickets: VecDeque::new(),
            next_ticket: 0,
            checker: None,
        }
    }

    pub fn tr(&self, key: &str) -> String {
        self.i18n.tr(key)
    }

    pub fn tr1(&self, key: &str, name: &str, v: impl Into<FluentValue<'static>>) -> String {
        self.i18n.tr_args(key, &[(name, v.into())])
    }

    pub fn set_lang(&mut self, lang: Lang) {
        if self.i18n.lang() != lang {
            self.i18n = I18n::new(lang);
        }
    }

    pub fn has_gpu(&self) -> bool {
        self.accel.is_some()
    }

    pub fn set_use_gpu(&mut self, on: bool, ctx: &egui::Context) {
        if on == self.use_gpu || (on && self.accel.is_none()) {
            return;
        }
        self.use_gpu = on;
        let accel = if on { self.accel.clone() } else { None };
        self.worker = RenderWorker::new(accel, Some(ctx.clone()));
        for r in self.renders.values_mut() {
            r.requested = None;
        }
    }

    pub fn tab(&self) -> Option<&DocTab> {
        self.tabs.get(self.active)
    }

    pub fn tab_mut(&mut self) -> Option<&mut DocTab> {
        self.tabs.get_mut(self.active)
    }

    pub fn notify(&mut self, text: String, error: bool) {
        self.message = Some(Message {
            text,
            error,
            at: Instant::now(),
        });
    }

    pub fn add_tab(&mut self, tab: DocTab) {
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
    }

    pub fn close_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            let t = self.tabs.remove(i);
            self.renders.remove(&t.uid);
            self.thumb_src.retain(|k, _| k.0 != t.uid);
            if self.active >= self.tabs.len() {
                self.active = self.tabs.len().saturating_sub(1);
            }
        }
    }

    pub fn open(&mut self, path: PathBuf) {
        let file = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().to_string());
        match state::open_path(&path) {
            Ok((tab, warnings)) => {
                self.add_tab(tab);
                if !warnings.is_empty() {
                    let text = self.tr1("msg-warnings", "n", warnings.len());
                    self.notify(format!("{text}: {}", warnings.join("; ")), true);
                }
            }
            Err(e) => {
                let text = self.i18n.tr_args(
                    "msg-open-failed",
                    &[("file", file.into()), ("err", e.0.into())],
                );
                self.notify(text, true);
            }
        }
    }

    pub fn open_dialog(&mut self) {
        let picked = rfd::FileDialog::new()
            .add_filter(
                self.tr("dlg-supported"),
                &[
                    "png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff", "gcraft",
                ],
            )
            .add_filter(self.tr("dlg-project"), &["gcraft"])
            .pick_file();
        if let Some(p) = picked {
            self.open(p);
        }
    }

    pub fn save(&mut self, save_as: bool) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let path = match (&tab.path, save_as) {
            (Some(p), false) => Some(p.clone()),
            _ => {
                let stem = std::path::Path::new(&tab.title)
                    .file_stem()
                    .map_or_else(|| "untitled".into(), |s| s.to_string_lossy().to_string());
                rfd::FileDialog::new()
                    .add_filter(self.tr("dlg-project"), &["gcraft"])
                    .set_file_name(format!("{stem}.gcraft"))
                    .save_file()
            }
        };
        let Some(path) = path else { return };
        let file = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().to_string());
        let tab = &mut self.tabs[self.active];
        match state::save_project(tab, &path) {
            Ok(()) => {
                let t = self.tr1("msg-saved", "file", file);
                self.notify(t, false);
            }
            Err(e) => {
                let t = self.i18n.tr_args(
                    "msg-save-failed",
                    &[("file", file.into()), ("err", e.into())],
                );
                self.notify(t, true);
            }
        }
    }

    pub fn checker(&mut self, ctx: &egui::Context) -> TextureHandle {
        self.checker
            .get_or_insert_with(|| canvas::checker_texture(ctx))
            .clone()
    }

    /// Запросити рендер активної вкладки, якщо документ змінився.
    fn schedule(&mut self, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let dragging = tab.edit.is_open() && ctx.input(|i| i.pointer.any_down());
        let big = tab.doc.width as u64 * tab.doc.height as u64 > PREVIEW_PX;
        let want = (tab.generation, dragging && big);
        let r = self.renders.entry(tab.uid).or_default();
        if r.requested == Some(want) || r.requested == Some((tab.generation, false)) {
            return;
        }
        // Під час перетягування не перебиваємо preview, що вже рахується: інакше багатошаровий
        // стек ніколи не встигне завершитися. Повний рендер перебиваємо завжди.
        let in_flight_preview = self.worker.busy() && self.tickets.back().is_some_and(|t| t.3);
        if want.1 && in_flight_preview {
            return;
        }
        r.requested = Some(want);
        self.next_ticket += 1;
        self.worker
            .request(Arc::new(tab.doc.clone()), self.next_ticket, want.1);
        self.tickets
            .push_back((self.next_ticket, tab.uid, want.0, want.1));
        while self.tickets.len() > 32 {
            self.tickets.pop_front();
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        let Some(res) = self.worker.poll() else {
            return;
        };
        let Some(&(_, uid, generation, preview)) =
            self.tickets.iter().find(|t| t.0 == res.generation)
        else {
            return;
        };
        let r = self.renders.entry(uid).or_default();
        // Рівень 0 при збільшенні — чіткі пікселі; зменшені рівні показуються при масштабі < 100 %
        // і трохи розтягуються, тож для них — лінійна фільтрація.
        let opts = |level: usize| TextureOptions {
            magnification: if level == 0 {
                egui::TextureFilter::Nearest
            } else {
                egui::TextureFilter::Linear
            },
            minification: egui::TextureFilter::Linear,
            wrap_mode: egui::TextureWrapMode::ClampToEdge,
            mipmap_mode: None,
        };
        // Рівні, більші за ліміт текстури GPU, пропускаються: тоді найдетальнішим показаним
        // стає перший рівень, що вміщується (при великому збільшенні — менш чітко).
        let max = ctx.input(|i| i.max_texture_side) as u32;
        let levels: Vec<&Image> = std::iter::once(res.image.as_ref())
            .chain(res.mips.iter())
            .skip_while(|im| im.width() > max || im.height() > max)
            .collect();
        r.textures.truncate(levels.len());
        r.full_res_shown = levels.len() == res.mips.len() + 1;
        for (i, img) in levels.into_iter().enumerate() {
            let ci = color_image(img);
            match r.textures.get_mut(i) {
                Some(t) => t.set(ci, opts(i)),
                None => r
                    .textures
                    .push(ctx.load_texture(format!("doc-{uid}-{i}"), ci, opts(i))),
            }
        }
        r.shown_generation = generation;
        r.preview = preview;
        r.elapsed = res.elapsed;
        r.errors = res.errors;
    }

    /// Мініатюра за ключем; якщо її ще немає — запит у фоновий потік (повертає `None`).
    /// `size_px` — розмір у фізичних пікселях; джерело — активний документ.
    pub fn thumb(
        &mut self,
        key: &str,
        size_px: [u32; 2],
        layers: impl FnOnce() -> Vec<gc_core::Layer>,
    ) -> Option<TextureHandle> {
        if let Some(t) = self.thumb_tex.get(key) {
            return Some(t.clone());
        }
        if self.thumbs.is_pending(key) {
            return None;
        }
        let tab = self.tabs.get(self.active)?;
        let src = self
            .thumb_src
            .entry((tab.uid, size_px))
            .or_insert_with(|| {
                Arc::new(thumbs::thumb_source(
                    &tab.doc.source,
                    size_px[0],
                    size_px[1],
                ))
            })
            .clone();
        self.thumbs.request(key, src, layers());
        None
    }

    fn receive_thumbs(&mut self, ctx: &egui::Context) {
        let done = self.thumbs.poll();
        if done.is_empty() {
            return;
        }
        if self.thumb_tex.len() > 1000 {
            self.thumb_tex.clear();
        }
        for (k, img) in done {
            let t = ctx.load_texture(&k, color_image(&img), TextureOptions::NEAREST);
            self.thumb_tex.insert(k, t);
        }
    }

    /// Напівпрозоре червоне накладення там, де маска вибраного шару ховає ефект
    /// (зменшене до ≤ 1024 px по більшій стороні; оновлюється при зміні документа).
    pub fn mask_overlay(&mut self, ctx: &egui::Context) -> Option<TextureHandle> {
        let t = self.tabs.get(self.active)?;
        let id = t.selected?;
        let m = t.doc.find(id)?.mask.as_ref()?;
        let key = (t.uid, id, t.generation);
        if let Some((k, tex)) = &self.mask_tex
            && *k == key
        {
            return Some(tex.clone());
        }
        let sc = (1024.0 / m.width.max(m.height) as f32).min(1.0);
        let (ow, oh) = (
            ((m.width as f32 * sc) as usize).max(1),
            ((m.height as f32 * sc) as usize).max(1),
        );
        let mut px = Vec::with_capacity(ow * oh);
        for y in 0..oh {
            let sy = ((y as f32 + 0.5) / sc) as u32;
            for x in 0..ow {
                let v = m.get(((x as f32 + 0.5) / sc) as u32, sy);
                let a = ((255 - v) as u32 * 120 / 255) as u8;
                px.push(egui::Color32::from_rgba_unmultiplied(255, 40, 40, a));
            }
        }
        let img = egui::ColorImage::new([ow, oh], px);
        let tex = match self.mask_tex.take() {
            Some((_, mut tex)) => {
                tex.set(img, TextureOptions::LINEAR);
                tex
            }
            None => ctx.load_texture("mask-overlay", img, TextureOptions::LINEAR),
        };
        self.mask_tex = Some((key, tex.clone()));
        Some(tex)
    }

    /// Чи чекають мініатюри в черзі (для тестів).
    pub fn thumbs_busy(&self) -> bool {
        self.thumbs.busy()
    }

    pub fn rendering(&self) -> bool {
        self.worker.busy()
    }

    /// Дочекатися завершення рендеру (для тестів).
    pub fn wait_render(&mut self, ctx: &egui::Context, timeout: Duration) {
        let t0 = Instant::now();
        self.schedule(ctx);
        while self.worker.busy() && t0.elapsed() < timeout {
            std::thread::sleep(Duration::from_millis(5));
            self.receive(ctx);
        }
    }

    fn hotkeys(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let sc = |m, k| KeyboardShortcut::new(m, k);
        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let typing = ctx.egui_wants_keyboard_input();
        let pressed = |s: KeyboardShortcut| ctx.input_mut(|i| i.consume_shortcut(&s));
        if pressed(sc(cmd, Key::O)) {
            self.open_dialog();
        }
        if pressed(sc(cmd_shift, Key::S)) {
            self.save(true);
        }
        if pressed(sc(cmd, Key::S)) {
            self.save(false);
        }
        if pressed(sc(cmd, Key::W)) {
            self.close_tab(self.active);
        }
        if !typing {
            if pressed(sc(cmd_shift, Key::Z)) || pressed(sc(cmd, Key::Y)) {
                self.with_tab(DocTab::redo);
            }
            if pressed(sc(cmd, Key::Z)) {
                self.with_tab(DocTab::undo);
            }
            if pressed(sc(cmd, Key::J)) {
                let suffix = self.tr("layer-name-copy");
                self.with_tab(|t| t.duplicate_selected(&suffix));
            }
            if pressed(sc(Modifiers::NONE, Key::Delete)) {
                self.with_tab(DocTab::delete_selected);
            }
        }
        let canvas_rect = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")));
        if let (Some(rect), Some(tab)) = (canvas_rect, self.tabs.get_mut(self.active)) {
            let img = egui::vec2(tab.doc.width as f32, tab.doc.height as f32);
            if pressed(sc(cmd, Key::Num0)) {
                tab.view.fit(rect, img);
            }
            if pressed(sc(cmd, Key::Num1)) {
                tab.view.actual_pixels();
            }
            if pressed(sc(cmd, Key::Plus)) || pressed(sc(cmd, Key::Equals)) {
                tab.view.zoom_at(tab.view.step(true), rect.center(), rect);
            }
            if pressed(sc(cmd, Key::Minus)) {
                tab.view.zoom_at(tab.view.step(false), rect.center(), rect);
            }
        }
        if !typing {
            if pressed(sc(cmd, Key::D)) {
                self.with_tab(|t| t.selection = None);
            }
            if pressed(sc(cmd_shift, Key::I)) {
                self.with_tab(|t| {
                    if let Some(s) = &mut t.selection {
                        s.inverted = !s.inverted;
                    }
                });
            }
            let (tool, size) = ctx.input(|i| {
                let mut tool = None;
                let mut size = 1.0f32;
                if i.modifiers.is_none() {
                    for (k, t) in [
                        (Key::V, Tool::Move),
                        (Key::H, Tool::Hand),
                        (Key::Z, Tool::Zoom),
                        (Key::L, Tool::Lasso),
                        (Key::B, Tool::Brush),
                        (Key::E, Tool::Eraser),
                    ] {
                        if i.key_pressed(k) {
                            tool = Some(t);
                        }
                    }
                    if i.key_pressed(Key::M) {
                        // Повторне M перемикає прямокутник ↔ еліпс.
                        tool = Some(if self.tool == Tool::RectSelect {
                            Tool::EllipseSelect
                        } else {
                            Tool::RectSelect
                        });
                    }
                    if i.key_pressed(Key::OpenBracket) {
                        size = 1.0 / 1.25;
                    }
                    if i.key_pressed(Key::CloseBracket) {
                        size = 1.25;
                    }
                    if i.key_pressed(Key::Escape) {
                        size = 0.0;
                    }
                }
                (tool, size)
            });
            if let Some(t) = tool {
                self.tool = t;
            }
            if size == 0.0 {
                self.sel_drag = None;
                self.with_tab(|t| t.selection = None);
            } else if size != 1.0 {
                self.brush.radius = (self.brush.radius * size).clamp(1.0, 1000.0);
            }
        }
        self.space_down = !typing && ctx.input(|i| i.key_down(Key::Space));
    }

    pub fn with_tab(&mut self, f: impl FnOnce(&mut DocTab)) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            f(t);
        }
    }

    /// Кінець кадру: закрити серію змін, коли користувач відпустив повзунок / покинув поле.
    fn finish_edits(&mut self, ctx: &egui::Context) {
        let idle = !ctx.input(|i| i.pointer.any_down()) && !ctx.egui_wants_keyboard_input();
        if idle {
            for t in &mut self.tabs {
                if t.edit.is_open() {
                    t.commit_edit();
                }
            }
        }
        if !ctx.input(|i| i.pointer.primary_down()) {
            for t in &mut self.tabs {
                t.end_stroke();
            }
        }
    }

    fn dropped_files(&mut self, ctx: &egui::Context) {
        let files: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        for p in files {
            self.open(p);
        }
    }

    /// Логіка кадру до малювання: файли, клавіші, результати рендеру.
    pub fn update(&mut self, ctx: &egui::Context) {
        self.dropped_files(ctx);
        self.hotkeys(ctx);
        self.receive(ctx);
        self.receive_thumbs(ctx);
    }

    /// Логіка кадру після малювання: закриття серій змін, запит рендеру.
    pub fn after_ui(&mut self, ctx: &egui::Context) {
        self.finish_edits(ctx);
        self.schedule(ctx);
        if self
            .message
            .as_ref()
            .is_some_and(|m| m.at.elapsed() > Duration::from_secs(8))
        {
            self.message = None;
        }
    }
}

fn color_image(img: &Image) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    )
}

pub struct GlitchApp {
    pub shell: Shell,
    pub dock: egui_dock::DockState<ui::Panel>,
}

impl GlitchApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let gpu = cc.wgpu_render_state.as_ref().map(|rs| {
            let info = rs.adapter.get_info();
            Arc::new(gc_gpu::Gpu::from_device(
                rs.device.clone(),
                rs.queue.clone(),
                &format!("{} ({:?})", info.name, info.backend),
            ))
        });
        Self::with_gpu(gpu, Some(cc.egui_ctx.clone()))
    }

    /// Без вікна (тести): опційний GPU, контекст для пробудження.
    pub fn with_gpu(gpu: Option<Arc<gc_gpu::Gpu>>, ctx: Option<egui::Context>) -> Self {
        Self {
            shell: Shell::new(gpu, ctx),
            dock: ui::default_dock(),
        }
    }

    /// Один кадр інтерфейсу (спільний для eframe і тестів).
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.shell.update(&ctx);
        ui::show(ui, &mut self.shell, &mut self.dock);
        if std::mem::take(&mut self.shell.reset_layout) {
            self.dock = ui::default_dock();
        }
        self.shell.after_ui(&ctx);
    }
}

impl eframe::App for GlitchApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }
}

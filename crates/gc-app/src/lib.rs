//! The Glitch Craft app: a Photoshop-like shell over gc-core / gc-algos / gc-gpu.
/// The app's id on Linux desktops (window class, `.desktop` and AppStream file names).
pub const APP_ID: &str = "io.github.w133y.GlitchCraft";

pub mod ai;
pub mod anim;
pub mod around;
pub mod autosave;
pub mod canvas;
mod clipboard;
pub mod dirs;
pub mod display;
pub mod edit_ops;
pub mod export;
pub mod export_preview;
pub mod fill;
pub mod i18n;
pub mod image_export;
pub mod layer_ops;
mod layer_thumbs;
pub mod links;
pub mod mask_paint;
pub mod memory;
pub mod moving;
pub mod ora_export;
pub mod paint;
pub mod palettes;
pub mod presets;
pub mod preview;
pub mod print;
pub mod random;
pub mod recent;
pub mod recent_docs;
pub mod recent_thumbs;
pub mod resources;
pub mod retouch;
pub mod samples;
pub mod selection;
pub mod settings;
pub mod state;
pub mod styles;
pub mod theme;
pub mod thumbs;
pub mod toolbar;
pub mod ui;
pub mod video;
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
use worker::{Mode, RenderWorker};

/// wgpu settings: the most powerful adapter with its maximum limits (large buffers for 4K+).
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tool {
    Move,
    Hand,
    Zoom,
    RectSelect,
    EllipseSelect,
    Lasso,
    /// The mask brush (reveals the selected layer where it paints).
    Brush,
    /// The brush that paints in colour (see `paint`).
    Paint,
    Pencil,
    Eraser,
    Text,
    Pen,
    MagicWand,
    Crop,
    Shape,
    Bucket,
    Eyedropper,
    /// Lightens where it paints, on the picture's own pixels (see `retouch`).
    Dodge,
    /// Darkens.
    Burn,
    /// Pushes, twirls, shrinks and blows out the picture.
    Liquify,
}

impl Tool {
    pub const ALL: [Tool; 20] = [
        Tool::Move,
        Tool::Hand,
        Tool::Zoom,
        Tool::RectSelect,
        Tool::EllipseSelect,
        Tool::Lasso,
        Tool::Brush,
        Tool::Paint,
        Tool::Pencil,
        Tool::Eraser,
        Tool::Text,
        Tool::Pen,
        Tool::MagicWand,
        Tool::Crop,
        Tool::Shape,
        Tool::Bucket,
        Tool::Eyedropper,
        Tool::Dodge,
        Tool::Burn,
        Tool::Liquify,
    ];
}

/// A video frame in the cache: (effect stack key, frame number).
type FrameSlot = (gc_video::FxKey, u64);

/// What is shown on the canvas for a tab.
#[derive(Default)]
pub struct TabRender {
    /// Level 0 — the full result resolution, then ½, ¼, …
    pub textures: Vec<TextureHandle>,
    pub shown_generation: u64,
    pub preview: bool,
    pub elapsed: Duration,
    pub errors: Vec<(LayerId, String)>,
    /// `false` if the full resolution did not fit the GPU texture limit.
    pub full_res_shown: bool,
    /// The last request: (generation, final — not during dragging / playback).
    requested: Option<(u64, bool)>,
    /// Results with smaller tickets come from cancelled requests; we do not show them.
    min_ticket: u64,
    /// The shown image (for the eyedropper).
    pub image: Option<Arc<Image>>,
    /// A copy at the exact on-screen size at zoom < 100 % (see `display`).
    pub display: Option<(display::Key, TextureHandle)>,
}

impl TabRender {
    /// What is shown is not final yet (a different generation or a reduced preview).
    pub fn pending(&self, generation: u64) -> bool {
        self.shown_generation != generation || self.preview
    }
}

/// Try-on: the canvas shows the document with an addition; the document and history do not change.
pub struct TryOn {
    /// The tab and edit generation (`DocTab::edits`) the try-on was made for: an edit
    /// of the document cancels it, playback frames do not.
    pub uid: u64,
    pub edits: u64,
    /// The tile key (for highlighting) and the name for the strip above the canvas.
    pub key: String,
    pub label: String,
    pub addition: state::Addition,
}

/// Image extensions that can be placed as a layer.
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"];

fn is_image_path(p: &std::path::Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

pub struct Message {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

/// Everything except the panel layout (so `TabViewer` can borrow it separately from `DockState`).
pub struct Shell {
    pub i18n: I18n,
    pub tabs: Vec<DocTab>,
    pub active: usize,
    pub tool: Tool,
    pub gpu_name: Option<String>,
    pub use_gpu: bool,
    pub renders: HashMap<u64, TabRender>,
    pub message: Option<Message>,
    /// Effect search and category in the "Library".
    pub effects_filter: String,
    pub effects_cat: Option<gc_algos::Category>,
    /// The "Library" drawer above the canvas and its tab.
    pub library_open: bool,
    pub library_tab: ui::library::LibTab,
    /// The command palette is open (Ctrl+K).
    pub command: Option<ui::command::CommandPalette>,
    /// Search and category in the preset gallery.
    pub presets_filter: String,
    pub presets_cat: Option<presets::PresetCat>,
    /// The "Mine" category of the effects list is picked.
    pub effects_mine: bool,
    /// The "Mine" category of the presets is picked.
    pub presets_mine: bool,
    /// The window had the focus on the last frame.
    pub window_focused: bool,
    /// Own presets, effects and shapes from the `resources` folder.
    pub resources: resources::Resources,
    pub space_down: bool,
    pub show_about: bool,
    /// The "Memory and cache" window.
    pub show_memory: bool,
    /// Writes unsaved documents for recovery.
    pub autosave: autosave::Autosave,
    /// The picked particle of a layer taken apart into objects: (layer, particle).
    pub obj_pick: Option<(LayerId, u32)>,
    pub obj_drag: Option<ui::objects::ObjDrag>,
    pub obj_hits: Option<(ui::objects::HitsKey, Arc<Vec<gc_algos::ObjHit>>)>,
    /// The "Recover unsaved projects" window.
    pub show_recovery: bool,
    pub recovery_thumbs: HashMap<String, Option<TextureHandle>>,
    /// The "Settings" window.
    pub show_settings: bool,
    /// The "Unsaved changes" question on quitting is open.
    pub quit_confirm: bool,
    /// The user agreed to quit: the next close request goes through.
    pub quit_ok: bool,
    /// Where to save the app settings (`None` — nowhere, as in tests).
    pub settings_file: Option<PathBuf>,
    /// The settings kept in `settings_file` (all of them are written together).
    pub prefs: settings::Settings,
    /// The tools panel: its groups and order.
    pub toolbar: toolbar::Layout,
    /// A tool being dragged on the tools panel.
    pub tool_drag: Option<Tool>,
    /// The group whose tools are shown beside its button: (a tool of it, where).
    pub tool_flyout: Option<(Tool, egui::Pos2)>,
    /// Cache limits (saved in `memory.json`).
    pub memory: memory::MemoryPrefs,
    /// Where to save `memory` (`None` — nowhere, as in tests).
    pub memory_file: Option<PathBuf>,
    /// The disk frame cache folder (`None` — without it, as in tests).
    pub frame_disk_dir: Option<PathBuf>,
    /// The first-run tour step (`None` — the tour is closed).
    pub tour: Option<usize>,
    /// The "tour completed" marker (`None` — nowhere, as in tests).
    pub tour_file: Option<PathBuf>,
    /// Where the tour step targets are on screen (updated every frame).
    pub tour_rects: [Option<egui::Rect>; ui::tour::STEPS],
    /// The tip offset in the status bar (click — the next one).
    pub tip_offset: usize,
    /// The "Keyboard shortcuts" window (F1).
    pub show_shortcuts: bool,
    /// Recent files (start screen).
    pub recent: recent::Recent,
    /// Documents made lately ("Recent" in the "New document" window).
    pub recent_docs: recent_docs::RecentDocs,
    /// Recent file thumbnails (a background thread).
    pub recent_thumbs: recent_thumbs::RecentThumbs,
    /// Sample thumbnails for the start screen (lazily).
    sample_tex: Vec<TextureHandle>,
    /// The source histogram for the curves editor: (tab uid, source generation).
    histogram: Option<((u64, u64), Arc<ui::curves::Histogram>)>,
    /// "Compare": the curtain position (the fraction of the width with the original), `None` — off.
    pub compare: Option<f32>,
    /// The original texture for "Compare": (tab uid, source generation).
    source_tex: Option<((u64, u64), TextureHandle)>,
    /// The "Image size" window is open.
    pub resize_dialog: Option<ui::image_menu::ResizeDialog>,
    /// The "Canvas size", "Rotate by angle", "New document" windows.
    pub canvas_dialog: Option<ui::image_menu::CanvasDialog>,
    pub rotate_dialog: Option<ui::image_menu::RotateDialog>,
    pub new_dialog: Option<ui::new_doc::NewDialog>,
    /// The "Print" window.
    pub print: Option<ui::print::PrintDialog>,
    /// How many "Untitled" documents have been created (for the next one's name).
    pub untitled: u32,
    /// Crop: the current tab's frame and the tool settings.
    pub crop: Option<ui::crop::Crop>,
    pub crop_prefs: ui::crop::CropPrefs,
    /// Composition guides and rulers.
    pub guides: ui::guides::Guides,
    /// A free transform in progress (Ctrl+T).
    pub xform: Option<ui::xform::Session>,
    /// Apply a workspace (panel layout) at the end of the frame.
    pub workspace: Option<ui::Workspace>,
    accel: Option<Arc<dyn gc_algos::Accel>>,
    worker: RenderWorker,
    /// Sharp downscaling for display at zoom < 100 %.
    display: display::DisplayWorker,
    /// (ticket, tab uid, generation, interactive, video frame for the cache) of recent requests.
    tickets: VecDeque<(u64, u64, u64, bool, Option<FrameSlot>)>,
    /// Ready video frames (compressed), shared by display, preparation and export.
    pub frame_cache: Arc<gc_video::FrameCache>,
    next_ticket: u64,
    checker: Option<TextureHandle>,
    thumbs: thumbs::ThumbWorker,
    thumb_tex: HashMap<String, TextureHandle>,
    thumb_src: HashMap<(u64, [u32; 2]), Arc<Image>>,
    /// What the library thumbnails are drawn over: the document as it looks (all its
    /// layers), per tab and thumbnail size.
    thumb_base: HashMap<(u64, [u32; 2]), thumbs::Base>,
    /// The last texture of each library tile, shown while its new version renders.
    thumb_last: HashMap<String, TextureHandle>,
    /// The mask brush (shared by the brush and the eraser).
    pub brush: mask_paint::Brush,
    /// The colour brush and the pencil.
    pub paint_brush: paint::PaintOpts,
    pub pencil: paint::PaintOpts,
    /// Dodge and Burn (one brush for both), Liquify.
    pub tone: retouch::ToneOpts,
    pub warp: retouch::WarpOpts,
    /// The brush being changed with the mouse; the last digit typed for its strength.
    pub brush_resize: Option<ui::brushes::Resize>,
    pub digit: Option<(f64, u32)>,
    /// Shift keeps the stroke to one axis.
    pub stroke_axis: ui::brushes::Axis,
    /// A retouching stroke was refused at this press; whose pixels were last retouched.
    pub retouch_refused: bool,
    pub retouch_said: Option<(u64, retouch::Pixels)>,
    /// The tool a held key stands in for the picked one with (Ctrl — Move, Alt — eyedropper).
    pub borrowed: Option<Tool>,
    /// The pencil follows the big pixels of a dithered picture.
    pub pencil_grid: bool,
    /// The grid of big pixels under the pointer last seen with the pencil.
    /// The grid the pencil follows now and the layer it is from (see
    /// [`Shell::pencil_grid_now`]).
    pub pencil_hover: Option<(paint::Grid, String)>,
    /// The grid last seen in a picture's pixels (by the picture's address and size).
    pencil_cache: Option<paint::SeenGrid>,
    /// The textures of the stroke overlay's tiles (see [`paint::PaintOverlay`]) and the tab
    /// they are of.
    overlay_tex: (u64, HashMap<(i64, i64), TextureHandle>),
    /// Feathering of a new selection, document pixels.
    pub feather: f32,
    /// The area being selected; the outline of the selection being moved.
    pub sel_drag: Option<ui::tools::SelDrag>,
    pub sel_move: Option<ui::tools::SelMove>,
    /// How to combine the selection being dragged with the existing one (Shift / Alt at the start).
    pub sel_op: selection::SelOp,
    /// The selection mode chosen in the options bar (new / add / subtract / intersect).
    pub sel_mode: selection::SelOp,
    /// Select → Modify: by how many pixels.
    pub sel_modify_px: f32,
    /// Magic wand: tolerance 0–255 and contiguous area only.
    pub wand_tolerance: f32,
    pub wand_contiguous: bool,
    /// The current colour (see `fill`), the second one (X swaps them), and the one before the
    /// eyedropper went down.
    pub color: gc_palette::Rgb,
    pub color_back: gc_palette::Rgb,
    pub picked_over: Option<gc_palette::Rgb>,
    pub shape: ui::shapes::ShapeOpts,
    /// The shape being dragged: from, to (document pixels).
    pub shape_drag: Option<([f32; 2], [f32; 2])>,
    pub bucket_tolerance: f32,
    pub bucket_contiguous: bool,
    /// The wand takes the colour from the result (as seen on the canvas), not from the original photo.
    pub wand_result: bool,
    /// What is being dragged with the pen (the path it draws is the tab's `pen`), and where
    /// its right-click menu was opened.
    pub pen_drag: Option<ui::pen::PenDrag>,
    pub pen_menu: Option<(ui::pen::PenTarget, usize)>,
    /// Where on the picture the right-click menu was opened.
    pub menu_at: Option<[f32; 2]>,
    /// Pen corner rounding, 0–100 %.
    pub pen_round: f32,
    /// Dragging layers with the Move tool.
    pub move_drag: Option<ui::tools::MoveDrag>,
    /// Dragging a blend handle on the canvas.
    pub falloff_drag: Option<ui::falloff::HandleDrag>,
    /// The text box handles being dragged.
    pub text_drag: Option<ui::text_tool::TextDrag>,
    /// A text editing session on the canvas (the "T" tool).
    pub text_session: Option<ui::text_tool::TextSession>,
    /// The "Layer style" window is open.
    pub style_dialog: Option<ui::style::StyleDialog>,
    mask_tex: Option<((u64, LayerId, u64), TextureHandle)>,
    /// The last ready layer thumbnails (tab uid, layer).
    layer_thumbs: HashMap<(u64, LayerId), TextureHandle>,
    /// A reduced source for layer thumbnails: (uid, source generation, scale, image).
    layer_src: Option<(u64, u64, u64, Arc<Image>)>,
    mask_thumbs: HashMap<(u64, LayerId), (u64, TextureHandle)>,
    /// What picture layers have beyond the canvas, faintly around it.
    beyond: ui::beyond::Cache,
    /// Renaming a layer in place (the "Layers" panel, F2).
    pub layer_rename: Option<ui::layers::Rename>,
    repaint: Option<egui::Context>,
    /// FFmpeg: `None` — not searched yet; `Some(None)` — not found.
    video_tools: Option<Option<Arc<gc_video::Tools>>>,
    /// Space pressed without moving the mouse (a short press — playback).
    space_tap: bool,
    pub export: export::ExportState,
    pub try_on: Option<TryOn>,
    /// The panel to make active after the frame (e.g. the "Post-processing →" link).
    pub focus_panel: Option<ui::Panel>,
    /// The panels currently in the layout (for the "Window" menu), and a request to show / hide.
    pub open_panels: Vec<ui::Panel>,
    pub toggle_panel: Option<ui::Panel>,
    /// The panels in windows over the canvas; where every panel is (this frame).
    pub floating: Vec<ui::Panel>,
    pub panel_rects: Vec<(ui::Panel, egui::Rect)>,
    /// Pin a panel over the canvas or put it back in the dock at the end of the frame.
    pub pin_panel: Option<ui::Panel>,
    /// The right-click menu of a panel, open at this place.
    pub panel_menu: Option<(ui::panels::What, egui::Pos2)>,
    pub bar_drag: Option<ui::panels::BarDrag>,
    pub tab_drag: Option<ui::panels::TabDrag>,
    /// One panel in all the room (Tab).
    pub solo: Option<ui::panels::Solo>,
    pub palettes: palettes::Library,
    pub palette_editor: palettes::Editor,
    /// AI control (MCP): bridge, settings, dialog.
    pub ai: ai::live::AiState,
    /// Copied layers (Ctrl+C / Ctrl+X) and the marker the system clipboard got:
    /// Ctrl+V pastes layers only while this marker is in the clipboard.
    pub layer_clip: Option<(String, Vec<gc_core::Layer>)>,
}

/// A folder `name` in `dir` that does not hold files yet (`name-2`, `name-3`… otherwise): frames
/// of a new export never mix with those of an earlier one.
fn fresh_folder(dir: &std::path::Path, name: &str) -> PathBuf {
    (1..)
        .map(|n| match n {
            1 => dir.join(name),
            n => dir.join(format!("{name}-{n}")),
        })
        .find(|p| std::fs::read_dir(p).map_or(true, |mut d| d.next().is_none()))
        .expect("a free name")
}

impl Shell {
    pub fn new(gpu: Option<Arc<gc_gpu::Gpu>>, repaint: Option<egui::Context>) -> Self {
        let gpu_name = gpu.as_ref().map(|g| g.adapter_name().to_string());
        let accel: Option<Arc<dyn gc_algos::Accel>> =
            gpu.map(|g| Arc::new(gc_gpu::accel::GpuAccel::new(g)) as Arc<dyn gc_algos::Accel>);
        Self {
            i18n: I18n::new(Lang::default()),
            tabs: Vec::new(),
            active: 0,
            tool: Tool::Move,
            gpu_name,
            use_gpu: accel.is_some(),
            renders: HashMap::new(),
            message: None,
            effects_filter: String::new(),
            effects_cat: None,
            library_open: false,
            library_tab: ui::library::LibTab::default(),
            command: None,
            presets_filter: String::new(),
            presets_cat: None,
            effects_mine: false,
            presets_mine: false,
            window_focused: true,
            resources: resources::Resources::default(),
            space_down: false,
            show_about: false,
            show_memory: false,
            autosave: autosave::Autosave::disabled(),
            obj_pick: None,
            obj_drag: None,
            obj_hits: None,
            show_recovery: false,
            recovery_thumbs: HashMap::new(),
            show_settings: false,
            quit_confirm: false,
            quit_ok: false,
            settings_file: None,
            prefs: settings::Settings::default(),
            toolbar: toolbar::Layout::default(),
            tool_drag: None,
            tool_flyout: None,
            memory: memory::MemoryPrefs::default(),
            memory_file: None,
            frame_disk_dir: None,
            tour: None,
            tour_file: None,
            tour_rects: [None; ui::tour::STEPS],
            tip_offset: 0,
            show_shortcuts: false,
            recent: recent::Recent::in_memory(),
            recent_docs: recent_docs::RecentDocs::in_memory(),
            recent_thumbs: recent_thumbs::RecentThumbs::new(repaint.clone()),
            sample_tex: Vec::new(),
            histogram: None,
            resize_dialog: None,
            canvas_dialog: None,
            rotate_dialog: None,
            new_dialog: None,
            print: None,
            untitled: 0,
            crop: None,
            crop_prefs: Default::default(),
            guides: Default::default(),
            xform: None,
            compare: None,
            source_tex: None,
            workspace: None,
            thumbs: thumbs::ThumbWorker::new(repaint.clone()),
            thumb_tex: HashMap::new(),
            thumb_src: HashMap::new(),
            thumb_base: HashMap::new(),
            thumb_last: HashMap::new(),
            brush: mask_paint::Brush::default(),
            paint_brush: paint::PaintOpts::BRUSH,
            pencil: paint::PaintOpts::PENCIL,
            tone: Default::default(),
            warp: Default::default(),
            brush_resize: None,
            digit: None,
            stroke_axis: Default::default(),
            retouch_refused: false,
            retouch_said: None,
            borrowed: None,
            pencil_grid: true,
            pencil_hover: None,
            pencil_cache: None,
            overlay_tex: (0, HashMap::new()),
            feather: 0.0,
            sel_drag: None,
            sel_move: None,
            sel_op: selection::SelOp::Replace,
            sel_mode: selection::SelOp::Replace,
            sel_modify_px: 5.0,
            wand_tolerance: 32.0,
            wand_contiguous: true,
            color: gc_palette::Rgb(255, 255, 255),
            color_back: gc_palette::Rgb(0, 0, 0),
            picked_over: None,
            shape: Default::default(),
            shape_drag: None,
            bucket_tolerance: 32.0,
            bucket_contiguous: true,
            wand_result: true,
            pen_drag: None,
            pen_menu: None,
            menu_at: None,
            pen_round: 0.0,
            move_drag: None,
            falloff_drag: None,
            text_drag: None,
            text_session: None,
            style_dialog: None,
            mask_tex: None,
            layer_thumbs: HashMap::new(),
            layer_src: None,
            mask_thumbs: HashMap::new(),
            beyond: HashMap::new(),
            layer_rename: None,
            worker: RenderWorker::new(accel.clone(), repaint.clone()),
            display: display::DisplayWorker::new(repaint.clone()),
            repaint,
            video_tools: None,
            space_tap: false,
            export: export::ExportState::default(),
            try_on: None,
            focus_panel: None,
            open_panels: Vec::new(),
            toggle_panel: None,
            floating: Vec::new(),
            panel_rects: Vec::new(),
            pin_panel: None,
            panel_menu: None,
            bar_drag: None,
            tab_drag: None,
            solo: None,
            palettes: palettes::Library::load(palettes::Library::default_dir()),
            palette_editor: palettes::Editor::default(),
            ai: Default::default(),
            layer_clip: None,
            accel,
            tickets: VecDeque::new(),
            frame_cache: Arc::new(gc_video::FrameCache::new(memory::auto_frame_cache_bytes())),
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

    /// Change the language and remember it in the settings.
    pub fn choose_lang(&mut self, lang: Lang) {
        self.set_lang(lang);
        self.prefs.lang = lang.code().into();
        self.save_prefs();
    }

    /// Write the settings (nowhere in tests).
    pub fn save_prefs(&mut self) {
        self.prefs.toolbar =
            (self.toolbar != toolbar::Layout::default()).then(|| self.toolbar.clone());
        self.prefs.save(self.settings_file.as_deref());
    }

    /// Put the settings in force (after loading them and after every change in the window).
    pub fn apply_prefs(&mut self, ctx: &egui::Context) {
        let p = &self.prefs;
        if (ctx.zoom_factor() - p.ui_scale).abs() > 1e-3 {
            ctx.set_zoom_factor(p.ui_scale);
        }
        let (steps, gpu) = (p.undo_steps, p.gpu);
        for t in &mut self.tabs {
            t.history.set_limit(steps);
        }
        self.autosave.paused = !p.autosave;
        self.autosave.interval = Duration::from_secs(p.autosave_secs.into());
        let px = (p.preview_mpx as f64 * 1e6) as u64;
        self.set_use_gpu(gpu, ctx);
        if px != self.worker.preview_px {
            self.worker.preview_px = px;
            for r in self.renders.values_mut() {
                r.requested = None;
            }
        }
        self.checker = None;
    }

    /// How many pixels the quick preview has.
    pub fn preview_px(&self) -> u64 {
        self.worker.preview_px
    }

    /// A file dialog that opens in the folder from the settings.
    pub fn file_dialog(&self) -> rfd::FileDialog {
        let d = rfd::FileDialog::new();
        match &self.prefs.folder {
            Some(dir) => d.set_directory(dir),
            None => d,
        }
    }

    /// Where an export dialog opens: the last export folder, or the one from the settings.
    fn export_dir(&self) -> Option<&std::path::Path> {
        self.export
            .last_dir
            .as_deref()
            .or(self.prefs.folder.as_deref())
    }

    pub fn has_gpu(&self) -> bool {
        self.accel.is_some()
    }

    /// Apply the cache limits from `self.memory` (the disk cache is opened when needed).
    pub fn apply_memory(&mut self) {
        let m = &self.memory;
        memory::set_layer_limit(if m.layer_mb == 0 { 0 } else { m.layer_bytes() });
        self.frame_cache.set_limit(m.frame_bytes());
        let disk = m.disk_bytes();
        match (self.frame_cache.disk(), disk) {
            (_, 0) => self.frame_cache.set_disk(None),
            (Some(d), n) => d.set_limit(n),
            (None, n) => {
                if let Some(dir) = self.frame_disk_dir.clone() {
                    let d = Arc::new(gc_video::DiskCache::open(dir, n));
                    self.frame_cache.set_disk(Some(d));
                }
            }
        }
    }

    pub fn set_use_gpu(&mut self, on: bool, ctx: &egui::Context) {
        if on == self.use_gpu || (on && self.accel.is_none()) {
            return;
        }
        self.use_gpu = on;
        let accel = if on { self.accel.clone() } else { None };
        let px = self.worker.preview_px;
        self.worker = RenderWorker::new(accel, Some(ctx.clone()));
        self.worker.preview_px = px;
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

    pub fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        let on = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!on));
    }

    pub fn notify(&mut self, text: String, error: bool) {
        self.message = Some(Message {
            text,
            error,
            at: Instant::now(),
        });
    }

    pub fn add_tab(&mut self, mut tab: DocTab) {
        tab.history.set_limit(self.prefs.undo_steps);
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
    }

    /// Titles of the documents with unsaved changes.
    pub fn unsaved(&self) -> Vec<String> {
        self.tabs
            .iter()
            .filter(|t| t.dirty)
            .map(|t| t.title.clone())
            .collect()
    }

    /// A request to close the window: `true` — it may close now; otherwise (unsaved
    /// documents, an export in progress) the "Unsaved changes" question opens first.
    pub fn allow_quit(&mut self) -> bool {
        if self.quit_ok || (self.unsaved().is_empty() && self.export.progress().is_none()) {
            return true;
        }
        self.quit_confirm = true;
        false
    }

    pub fn close_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            // Unsaved changes stay recoverable (also with autosave off: closing does not ask).
            let thumb = self
                .renders
                .get(&self.tabs[i].uid)
                .and_then(|r| r.image.clone());
            self.autosave.flush(&self.tabs[i], thumb);
            let t = self.tabs.remove(i);
            self.renders.remove(&t.uid);
            self.thumb_src.retain(|k, _| k.0 != t.uid);
            self.thumb_base.retain(|k, _| k.0 != t.uid);
            self.layer_thumbs.retain(|k, _| k.0 != t.uid);
            self.mask_thumbs.retain(|k, _| k.0 != t.uid);
            if self.active >= self.tabs.len() {
                self.active = self.tabs.len().saturating_sub(1);
            }
        }
    }

    /// "Video needs FFmpeg" and how to install it on this system.
    pub fn no_ffmpeg_text(&self) -> String {
        format!(
            "{} {}",
            self.tr("msg-no-ffmpeg"),
            self.tr(links::ffmpeg_how_key())
        )
    }

    /// FFmpeg (searched once).
    pub fn video_tools(&mut self) -> Option<Arc<gc_video::Tools>> {
        self.video_tools
            .get_or_insert_with(|| gc_video::Tools::locate().map(Arc::new))
            .clone()
    }

    pub fn open(&mut self, path: PathBuf) {
        let file = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().to_string());
        let is_gif = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("gif"));
        if gc_video::is_video_path(&path) {
            match self.video_tools() {
                Some(tools) => {
                    match video::open_video(tools, &path, self.repaint.clone()) {
                        Ok(tab) => {
                            self.add_tab(tab);
                            self.recent.push(&path);
                            self.focus_panel = Some(ui::Panel::Timeline);
                        }
                        Err(e) => {
                            let text = self.i18n.tr_args(
                                "msg-open-failed",
                                &[("file", file.into()), ("err", e.into())],
                            );
                            self.notify(text, true);
                        }
                    }
                    return;
                }
                // GIF without FFmpeg — as a regular image (the first frame).
                None if is_gif => {}
                None => {
                    let text = self.no_ffmpeg_text();
                    self.notify(text, true);
                    return;
                }
            }
        }
        match state::open_path(&path) {
            Ok((tab, warnings)) => {
                self.add_tab(tab);
                self.recent.push(&path);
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

    /// Open a recent file; a missing one is removed from the list with a message.
    pub fn open_recent(&mut self, path: PathBuf) {
        if path.exists() {
            self.open(path);
        } else {
            self.recent.remove(&path);
            let file = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().to_string());
            let t = self.tr1("msg-recent-missing", "file", file);
            self.notify(t, true);
        }
    }

    /// Open the "Library" on a tab: the drawer or the docked panel.
    pub fn open_library(&mut self, tab: ui::library::LibTab) {
        self.library_tab = tab;
        if self.open_panels.contains(&ui::Panel::Library) {
            self.focus_panel = Some(ui::Panel::Library);
        } else {
            self.library_open = true;
        }
    }

    /// A new document from a sample; we show "Presets" right away so there is something to try on.
    pub fn open_sample(&mut self, sample: samples::Sample) {
        let img = sample.image(1200, 800);
        let title = format!("{}.png", self.tr(sample.key()));
        self.add_tab(DocTab::new(gc_core::Document::new(img), &title));
        self.open_library(ui::library::LibTab::Presets);
    }

    /// A sample thumbnail for the start screen.
    pub fn sample_texture(&mut self, ctx: &egui::Context, i: usize) -> Option<TextureHandle> {
        if self.sample_tex.is_empty() {
            self.sample_tex = samples::Sample::ALL
                .iter()
                .map(|s| {
                    let img = color_image(&s.image(240, 160));
                    ctx.load_texture(format!("sample/{s:?}"), img, egui::TextureOptions::LINEAR)
                })
                .collect();
        }
        self.sample_tex.get(i).cloned()
    }

    pub fn open_dialog(&mut self) {
        let picked = self
            .file_dialog()
            .add_filter(
                self.tr("dlg-supported"),
                &[
                    "png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff", "gcraft", "psd",
                    "psb", "ora", "mp4", "mov", "m4v", "webm", "mkv", "avi",
                ],
            )
            .add_filter(self.tr("dlg-project"), &["gcraft"])
            .add_filter(self.tr("dlg-photoshop"), &["psd", "psb"])
            .add_filter(self.tr("dlg-openraster"), &["ora"])
            .add_filter(self.tr("dlg-video"), gc_video::VIDEO_EXTENSIONS)
            .pick_file();
        if let Some(p) = picked {
            self.open(p);
        }
    }

    pub fn save(&mut self, save_as: bool) {
        self.save_tab(self.active, save_as);
    }

    /// Save every document with unsaved changes (asking where for new ones, or for all with
    /// `save_as`). `false` — one was not saved: its dialog was cancelled or writing failed.
    pub fn save_unsaved(&mut self, save_as: bool) -> bool {
        let dirty: Vec<usize> = (0..self.tabs.len())
            .filter(|&i| self.tabs[i].dirty)
            .collect();
        dirty.into_iter().all(|i| self.save_tab(i, save_as))
    }

    /// Save document `i` as a project; `true` — saved.
    pub fn save_tab(&mut self, i: usize, save_as: bool) -> bool {
        let Some(tab) = self.tabs.get(i) else {
            return false;
        };
        let path = match (&tab.path, save_as) {
            (Some(p), false) => Some(p.clone()),
            _ => {
                let stem = std::path::Path::new(&tab.title)
                    .file_stem()
                    .map_or_else(|| "untitled".into(), |s| s.to_string_lossy().to_string());
                self.file_dialog()
                    .add_filter(self.tr("dlg-project"), &["gcraft"])
                    .set_file_name(format!("{stem}.gcraft"))
                    .save_file()
            }
        };
        let Some(path) = path else { return false };
        let file = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().to_string());
        let tab = &mut self.tabs[i];
        match state::save_project(tab, &path) {
            Ok(()) => {
                self.recent.push(&path);
                let t = self.tr1("msg-saved", "file", file);
                self.notify(t, false);
                true
            }
            Err(e) => {
                let t = self.i18n.tr_args(
                    "msg-save-failed",
                    &[("file", file.into()), ("err", e.into())],
                );
                self.notify(t, true);
                false
            }
        }
    }

    /// Start / change a try-on on the active tab.
    pub fn set_try_on(&mut self, key: &str, label: String, addition: state::Addition) {
        if self.try_on.as_ref().is_some_and(|t| t.key == key) {
            return;
        }
        self.cancel_try_on();
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        // A new generation without the "modified" mark: the canvas re-renders with the try-on.
        t.generation += 1;
        self.try_on = Some(TryOn {
            uid: t.uid,
            edits: t.edits(),
            key: key.into(),
            label,
            addition,
        });
    }

    /// Add what is being tried on to the document.
    pub fn apply_try_on(&mut self) {
        let Some(tr) = self.try_on.take() else { return };
        if let Some(t) = self.tabs.iter_mut().find(|t| t.uid == tr.uid) {
            t.apply_addition(&tr.addition);
        }
    }

    pub fn cancel_try_on(&mut self) {
        let Some(tr) = self.try_on.take() else { return };
        if let Some(t) = self.tabs.iter_mut().find(|t| t.uid == tr.uid)
            && t.edits() == tr.edits
        {
            t.generation += 1;
        }
    }

    /// The document changed or the tab was switched — the try-on no longer matches what is shown.
    fn drop_stale_try_on(&mut self) {
        let stale = self.try_on.as_ref().is_some_and(|tr| {
            self.tabs
                .get(self.active)
                .is_none_or(|t| t.uid != tr.uid || t.edits() != tr.edits)
        });
        if stale {
            self.cancel_try_on();
        }
    }

    /// The document to render for the active tab (with the try-on, if any).
    /// Render the document now (for rasterising): our own renderer, GPU if enabled.
    fn render_now(&self, doc: &gc_core::Document) -> Image {
        (*self.render_full(doc).image).clone()
    }

    /// A full render of the document (with GPU, if enabled), with layer errors.
    pub fn render_full(&self, doc: &gc_core::Document) -> gc_algos::Rendered {
        let mut r = gc_algos::Renderer::new(512 << 20);
        r.set_accel(self.accel_if_on());
        r.render(doc)
    }

    pub fn accel_if_on(&self) -> Option<Arc<dyn gc_algos::Accel>> {
        if self.use_gpu {
            self.accel.clone()
        } else {
            None
        }
    }

    /// Rasterise the selected layer (Ctrl+Shift+R / menu).
    pub fn rasterize_selected(&mut self) {
        let Some(t) = self.tab() else { return };
        let Some(id) = t.selected else { return };
        let is_text = t
            .doc
            .find(id)
            .is_some_and(|l| matches!(l.kind, gc_core::LayerKind::Text(_)));
        let raster = match t.doc.upto(id) {
            Some(doc) if t.can_rasterize(id) && !is_text => self.render_now(&doc),
            _ => Image::default(),
        };
        self.with_tab(|t| {
            t.rasterize(id, raster);
        });
    }

    /// Merge the selected layer with the one below (Ctrl+E).
    pub fn merge_down_selected(&mut self) {
        let Some(t) = self.tab() else { return };
        let Some(id) = t.selected else { return };
        let raster = match t.doc.upto(id) {
            Some(doc) if t.can_rasterize(id) && t.merge_target(id).is_some() => {
                self.render_now(&doc)
            }
            _ => Image::default(),
        };
        self.with_tab(|t| {
            t.merge_down(id, raster);
        });
    }

    /// Flatten all layers into one (Ctrl+Shift+E).
    pub fn flatten_active(&mut self) {
        let Some(t) = self.tab() else { return };
        if t.doc.layers.is_empty() {
            return;
        }
        let raster = self.render_now(&t.doc);
        let name = self.tr("layer-flattened");
        self.with_tab(|t| {
            t.flatten(raster, &name);
        });
    }

    fn render_doc(&self, tab: &DocTab) -> gc_core::Document {
        let mut d = match &self.try_on {
            Some(tr) if tr.uid == tab.uid && tr.edits == tab.edits() => {
                tab.preview_addition(&tr.addition)
            }
            _ => tab.doc.clone(),
        };
        // A playback proxy frame: the document is already at preview size.
        if let Some(p) = &tab.proxy
            && p.dimensions() == preview::scaled_dims(d.width, d.height, self.worker.preview_px)
        {
            let s = preview::preview_scale(d.width, d.height, self.worker.preview_px);
            d = preview::scale_document_by(&d, s, Some(p));
        }
        // An animated photo is shown at the current frame (also during a try-on).
        if tab.video.is_none() && gc_algos::anim::is_animated(&d) {
            gc_algos::anim::apply_frame(&mut d.layers, d.anim, tab.anim.frame);
        }
        d
    }

    /// The colour of the shown result at a document point (eyedropper).
    pub fn color_at(&self, doc_pos: [f32; 2]) -> Option<gc_palette::Rgb> {
        let t = self.tab()?;
        let img = self.renders.get(&t.uid)?.image.as_ref()?;
        let (x, y) = (
            doc_pos[0] / t.doc.width as f32 * img.width() as f32,
            doc_pos[1] / t.doc.height as f32 * img.height() as f32,
        );
        if x < 0.0 || y < 0.0 || x >= img.width() as f32 || y >= img.height() as f32 {
            return None;
        }
        let p = img.get_pixel(x as u32, y as u32).0;
        Some(gc_palette::Rgb(p[0], p[1], p[2]))
    }

    /// The image for the magic wand of the active tab, at document size: the shown
    /// result with all layers (if `wand_result`) or the original photo.
    pub fn wand_image(&self) -> Option<Arc<Image>> {
        let t = self.tab()?;
        if !self.wand_result {
            return Some(t.doc.source.arc());
        }
        self.result_image()
    }

    /// The shown result of the active tab with all layers, at document size.
    pub fn result_image(&self) -> Option<Arc<Image>> {
        let t = self.tab()?;
        let size = (t.doc.width, t.doc.height);
        // The shown result — if it is final and of exactly this document state.
        if let Some(r) = self.renders.get(&t.uid)
            && !r.preview
            && r.shown_generation == t.generation
            && let Some(img) = &r.image
            && img.dimensions() == size
        {
            return Some(img.clone());
        }
        // Not finished yet (or a reduced one is shown) — compute it now.
        let img = self.render_now(&self.render_doc(t));
        Some(if img.dimensions() == size {
            Arc::new(img)
        } else {
            t.doc.source.arc()
        })
    }

    /// Add a colour to the open custom palette (eyedropper), turn the eyedropper off.
    pub fn eyedrop(&mut self, doc_pos: [f32; 2]) {
        self.palette_editor.eyedropper = false;
        let (Some(c), palettes::Sel::Custom(i)) = (self.color_at(doc_pos), self.palette_editor.sel)
        else {
            return;
        };
        if let Some(p) = self.palettes.custom.get_mut(i) {
            p.palette.colors.push(c);
            self.palette_editor.color = p.palette.colors.len() - 1;
            self.palette_editor.unsaved = true;
        }
    }

    /// Write the changed custom palette when the mouse button is released.
    fn save_palettes(&mut self, ctx: &egui::Context) {
        if !self.palette_editor.unsaved || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        self.palette_editor.unsaved = false;
        if let palettes::Sel::Custom(i) = self.palette_editor.sel
            && let Err(e) = self.palettes.save(i)
        {
            let t = self.tr1("msg-palette-failed", "err", e);
            self.notify(t, true);
        }
    }

    /// The "Export video" window (only for a video tab).
    /// The export window: for a video — video, for a photo — a picture.
    /// The "Print" window for the active document.
    pub fn open_print(&mut self) {
        if self.tab().is_some() {
            self.print = Some(ui::print::PrintDialog::new());
        }
    }

    pub fn open_export(&mut self) {
        if let Some(k) = self.shown_frame() {
            // The picture frame — the one shown now.
            (self.export.frame, self.export.frame_shown) = (k, k);
            self.export.open = true;
        }
    }

    /// The shown frame of the active tab (video or animation; photo — 0).
    pub fn shown_frame(&self) -> Option<u64> {
        let t = self.tab()?;
        Some(match &t.video {
            Some(v) => v.frame,
            None => t.anim.frame as u64,
        })
    }

    /// While the export window is open, the picture frame follows the shown one (the timeline was scrubbed).
    pub fn follow_shown_frame(&mut self) {
        if let Some(k) = self.shown_frame()
            && k != self.export.frame_shown
        {
            (self.export.frame, self.export.frame_shown) = (k, k);
        }
    }

    /// How many frames can be exported as a picture (1 — a photo without animation).
    pub fn still_frames(&self) -> u64 {
        self.tab().map_or(1, |t| match &t.video {
            Some(v) => v.info.frames.max(1),
            None if t.is_animated() => t.doc.anim.frames() as u64,
            None => 1,
        })
    }

    /// The active tab's document at frame `frame` (video — the file frame, animation — the phase).
    fn still_doc(&self, frame: u64) -> Option<gc_core::Document> {
        let t = self.tab()?;
        let mut d = t.doc.clone();
        if let Some(v) = &t.video {
            // The shown frame is already the source (unless it is a reduced playback copy).
            if frame != v.frame || t.proxy.is_some() {
                let img = gc_video::reader::read_frame(&v.tools, &v.path, &v.info, frame)?;
                if img.dimensions() != (d.width, d.height) {
                    return None;
                }
                d.source = img.into();
            }
        } else if t.is_animated() {
            gc_algos::anim::apply_frame(&mut d.layers, d.anim, frame as u32);
        }
        Some(d)
    }

    /// The picture save dialog (the folder — the last used one).
    pub fn image_export_dialog(&self) -> Option<PathBuf> {
        let t = self.tab()?;
        let ext = self.export.image.format.extension();
        let stem = std::path::Path::new(&t.title)
            .file_stem()
            .map_or_else(|| "image".into(), |s| s.to_string_lossy().to_string());
        let mut d = rfd::FileDialog::new()
            .add_filter(self.export.image.format.label(), &[ext])
            .set_file_name(format!("{stem}-glitch.{ext}"));
        if let Some(dir) = self.export_dir() {
            d = d.set_directory(dir);
        }
        d.save_file()
    }

    /// Save a full render of the active document as a picture.
    pub fn export_image(&mut self, out: &std::path::Path) -> bool {
        let Some(t) = self.tabs.get_mut(self.active) else {
            return false;
        };
        t.commit_edit();
        let frame = self.export.frame.min(self.still_frames() - 1);
        let Some(doc) = self.still_doc(frame) else {
            let text = self.tr1("msg-export-failed", "err", self.tr("exp-frame-failed"));
            self.notify(text, true);
            return false;
        };
        let img = image_export::render(&doc, &self.export.image, self.accel_if_on()).image;
        let file = out
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().to_string());
        self.export.last_dir = out.parent().map(|p| p.to_path_buf());
        match image_export::encode(&img, out, &self.export.image) {
            Ok(()) => {
                let text = self.tr1("msg-exported", "file", file);
                self.notify(text, false);
                true
            }
            Err(e) => {
                let text = self.tr1("msg-export-failed", "err", e);
                self.notify(text, true);
                false
            }
        }
    }

    /// Export every open document with the current image settings, each its own file: into a
    /// folder or one ZIP archive (asks where). `true` — done.
    /// Pick presets, effects or SVG shapes and copy them into the resources folder.
    pub fn import_resources(&mut self) {
        if self.resources.dir.is_none() {
            let m = self.tr("res-no-folder");
            self.notify(m, true);
            return;
        }
        let Some(files) = self
            .file_dialog()
            .add_filter(self.tr("dlg-resources"), &["gcpreset", "gceffect", "svg"])
            .pick_files()
        else {
            return;
        };
        self.import_resource_files(&files);
    }

    /// Copy `files` into the resources folder and read it again; tells what came in.
    pub fn import_resource_files(&mut self, files: &[PathBuf]) -> usize {
        let Some(dir) = self.resources.dir.clone() else {
            return 0;
        };
        let mut done = 0;
        let mut failed = Vec::new();
        for f in files {
            match resources::import(&dir, f) {
                Ok(_) => done += 1,
                Err(e) => failed.push(format!(
                    "{}: {e}",
                    f.file_name().unwrap_or_default().to_string_lossy()
                )),
            }
        }
        self.resources = resources::Resources::load(Some(dir));
        if failed.is_empty() {
            let m = self.tr1("msg-imported", "n", done);
            self.notify(m, false);
        } else {
            let m = self.tr1("msg-imported", "n", done);
            self.notify(format!("{m} {}", failed.join("; ")), true);
        }
        done
    }

    /// Read the resources folder again (after the user changed it by hand).
    pub fn reload_resources(&mut self) {
        self.resources = resources::Resources::load(self.resources.dir.clone());
    }

    pub fn export_all(&mut self, to: image_export::Batch) -> bool {
        let mut d = rfd::FileDialog::new();
        if let Some(dir) = self.export_dir() {
            d = d.set_directory(dir);
        }
        let dest = match to {
            image_export::Batch::Folder => d.pick_folder(),
            image_export::Batch::Zip => d
                .add_filter(self.tr("dlg-zip"), &["zip"])
                .set_file_name("glitch-craft.zip")
                .save_file(),
        };
        let Some(dest) = dest else { return false };
        self.export_all_to(&dest, to)
    }

    /// [`Self::export_all`] into a chosen place.
    pub fn export_all_to(&mut self, dest: &std::path::Path, to: image_export::Batch) -> bool {
        let opts = self.export.image.clone();
        let accel = self.accel_if_on();
        let mut titles = Vec::new();
        let mut files = Vec::new();
        for t in &mut self.tabs {
            t.commit_edit();
            let img = image_export::render(&t.doc, &opts, accel.clone()).image;
            match image_export::encoded(&img, &opts) {
                Ok(b) => {
                    titles.push(t.title.clone());
                    files.push(b);
                }
                Err(e) => {
                    let text = self.i18n.tr_args("msg-export-failed", &[("err", e.into())]);
                    self.notify(text, true);
                    return false;
                }
            }
        }
        self.export.last_dir = match to {
            image_export::Batch::Folder => Some(dest.to_path_buf()),
            image_export::Batch::Zip => dest.parent().map(|p| p.to_path_buf()),
        };
        let place = dest
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().to_string());
        match image_export::write_batch(&titles, &files, opts.format.extension(), dest, to) {
            Ok(names) => {
                let text = self.i18n.tr_args(
                    "msg-exported-all",
                    &[("n", names.len().into()), ("place", place.into())],
                );
                self.notify(text, false);
                true
            }
            Err(e) => {
                let text = self.tr1("msg-export-failed", "err", e);
                self.notify(text, true);
                false
            }
        }
    }

    /// The selected layer of the active tab, if it is ASCII.
    pub fn ascii_layer(&self) -> Option<gc_core::LayerId> {
        let t = self.tab()?;
        let id = t.selected?;
        match &t.doc.find(id)?.kind {
            gc_core::LayerKind::Effect(e) if e.algo_id == "ascii" => Some(id),
            _ => None,
        }
    }

    /// "Export ASCII…": the characters of the selected ASCII layer to `.txt` or coloured `.html`.
    pub fn export_ascii(&mut self) {
        let Some(id) = self.ascii_layer() else { return };
        let stem = self.tab().map_or_else(String::new, |t| {
            std::path::Path::new(&t.title)
                .file_stem()
                .map_or_else(String::new, |s| s.to_string_lossy().to_string())
        });
        let mut d = rfd::FileDialog::new()
            .add_filter("HTML", &["html"])
            .add_filter(self.tr("dlg-text"), &["txt"])
            .set_file_name(format!("{stem}-ascii.html"));
        if let Some(dir) = self.export_dir() {
            d = d.set_directory(dir);
        }
        let Some(out) = d.save_file() else { return };
        self.write_ascii(id, &out);
    }

    /// Write the ASCII of layer `id` to a file (format by extension: `.txt`, otherwise HTML).
    pub fn write_ascii(&mut self, id: gc_core::LayerId, out: &std::path::Path) -> bool {
        let Some(t) = self.tabs.get_mut(self.active) else {
            return false;
        };
        t.commit_edit();
        let doc = &self.tabs[self.active].doc;
        let Some(grid) = gc_algos::text::layer_grid(doc, id, |d| self.render_now(d)) else {
            return false;
        };
        let file = out
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().to_string());
        let txt = out
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("txt"));
        let body = if txt {
            gc_algos::text::to_txt(&grid)
        } else {
            gc_algos::text::to_html(&grid, &file)
        };
        self.export.last_dir = out.parent().map(|p| p.to_path_buf());
        match std::fs::write(out, body) {
            Ok(()) => {
                let text = self.tr1("msg-exported", "file", file);
                self.notify(text, false);
                true
            }
            Err(e) => {
                let text = self.tr1("msg-export-failed", "err", e.to_string());
                self.notify(text, true);
                false
            }
        }
    }

    /// Save the document's layers as an OpenRaster file (for Krita, GIMP, PhotoCraft…).
    pub fn export_ora(&mut self) {
        let Some(t) = self.tab() else { return };
        let stem = std::path::Path::new(&t.title)
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().to_string());
        let mut d = rfd::FileDialog::new()
            .add_filter(self.tr("dlg-openraster"), &["ora"])
            .set_file_name(format!("{stem}.ora"));
        if let Some(dir) = self.export_dir() {
            d = d.set_directory(dir);
        }
        let Some(out) = d.save_file() else { return };
        self.write_ora(&out);
    }

    /// Write the active document (its current animation frame) as OpenRaster layers.
    pub fn write_ora(&mut self, out: &std::path::Path) -> bool {
        let Some(t) = self.tabs.get_mut(self.active) else {
            return false;
        };
        t.commit_edit();
        let doc = self.tabs[self.active].doc_now();
        let mut r = gc_algos::Renderer::new(512 << 20);
        r.set_accel(self.accel_if_on());
        let mut render = |d: &gc_core::Document| (*r.render(d).image).clone();
        self.export.last_dir = out.parent().map(|p| p.to_path_buf());
        match ora_export::write(&doc, out, &mut render) {
            Ok(baked) => {
                let file = out
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().to_string());
                let mut text = self.tr1("msg-exported", "file", file);
                if baked > 0 {
                    text = format!("{text}. {}", self.tr1("msg-ora-baked", "n", baked));
                }
                self.notify(text, false);
                true
            }
            Err(e) => {
                let text = self.tr1("msg-export-failed", "err", e);
                self.notify(text, true);
                false
            }
        }
    }

    /// A save dialog with the chosen format's extension.
    pub fn export_dialog(&self) -> Option<PathBuf> {
        let t = self.tab()?;
        // PNG frames: a new folder named after the document, in the chosen one.
        if self.export.png_frames && self.export.anim && t.video.is_none() {
            let stem = std::path::Path::new(&t.title)
                .file_stem()
                .map_or_else(|| "frames".into(), |s| s.to_string_lossy().to_string());
            return self
                .file_dialog()
                .pick_folder()
                .map(|d| fresh_folder(&d, &format!("{stem}-frames")));
        }
        let ext = self.export.opts.format.extension();
        let stem = std::path::Path::new(&t.title)
            .file_stem()
            .map_or_else(|| "video".into(), |s| s.to_string_lossy().to_string());
        self.file_dialog()
            .add_filter(ext.to_uppercase(), &[ext])
            .set_file_name(format!("{stem}-glitch.{ext}"))
            .save_file()
    }

    /// Start or stop preparing the active video's trim frames into the cache.
    pub fn toggle_precache(&mut self) {
        let fx = self.video_fx(self.active);
        let accel = if self.use_gpu {
            self.accel.clone()
        } else {
            None
        };
        let (cache, repaint) = (self.frame_cache.clone(), self.repaint.clone());
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        let layers = t.doc.layers.clone();
        let (Some(v), Some(fx)) = (t.video.as_mut(), fx) else {
            return;
        };
        if v.precache.as_ref().is_some_and(|p| !p.finished()) {
            v.precache = None;
        } else {
            v.start_precache(layers, fx, cache, accel, repaint);
        }
    }

    /// Start exporting the active video tab to file `out`.
    pub fn start_export(&mut self, out: PathBuf) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.commit_edit();
        }
        let fx = self.video_fx(self.active);
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        t.commit_edit();
        let Some(v) = t.video.as_ref() else { return };
        // FFmpeg would be reading the file it overwrites itself.
        let same = |a: &std::path::Path, b: &std::path::Path| {
            a == b
                || std::fs::canonicalize(a)
                    .ok()
                    .zip(std::fs::canonicalize(b).ok())
                    .is_some_and(|(a, b)| a == b)
        };
        if same(&out, &v.path) {
            let text = self.tr1("msg-export-failed", "err", self.tr("msg-export-same-file"));
            self.notify(text, true);
            return;
        }
        let req = export::Request {
            tools: v.tools.clone(),
            source: v.path.clone(),
            info: v.info.clone(),
            range: (v.in_point, v.out_point + 1),
            layers: t.doc.layers.clone(),
            accel: if self.use_gpu {
                self.accel.clone()
            } else {
                None
            },
            out,
            cache: fx.map(|k| (self.frame_cache.clone(), k)),
        };
        self.export.start(req, self.repaint.clone());
    }

    fn receive_export(&mut self) {
        let Some(o) = self.export.poll() else { return };
        let (text, error) = match o {
            export::Outcome::Saved {
                file,
                frames_with_errors: 0,
            } => (self.tr1("msg-exported", "file", file), false),
            export::Outcome::Saved {
                file,
                frames_with_errors: n,
            } => (
                self.i18n.tr_args(
                    "msg-export-errors",
                    &[("file", file.into()), ("n", n.into())],
                ),
                true,
            ),
            export::Outcome::Cancelled => (self.tr("msg-cancelled"), false),
            export::Outcome::Failed(e) => (self.tr1("msg-export-failed", "err", e), true),
        };
        if !error {
            self.export.open = false;
        }
        self.notify(text, error);
    }

    /// The source texture of the active document (for "Compare"); cached by source generation.
    pub fn source_texture(&mut self, ctx: &egui::Context) -> Option<TextureHandle> {
        let t = self.tabs.get(self.active)?;
        let key = (t.uid, t.source_gen);
        if let Some((k, tex)) = &self.source_tex
            && *k == key
        {
            return Some(tex.clone());
        }
        let max = ctx.input(|i| i.max_texture_side) as u64;
        let (w, h) = (t.doc.width as u64, t.doc.height as u64);
        let s = (max as f64 / w.max(h) as f64).min(1.0);
        let img = preview::scale_image(&t.doc.source, s);
        let tex = ctx.load_texture("compare-source", color_image(&img), TextureOptions::LINEAR);
        self.source_tex = Some((key, tex.clone()));
        Some(tex)
    }

    pub fn checker(&mut self, ctx: &egui::Context) -> TextureHandle {
        let p = &self.prefs;
        let bg = egui::Color32::from_rgb(p.canvas_bg[0], p.canvas_bg[1], p.canvas_bg[2]);
        self.checker
            .get_or_insert_with(|| canvas::checker_texture(ctx, p.checker, bg))
            .clone()
    }

    /// Request a render of the active tab if the document changed.
    ///
    /// During dragging / playback ("interactive") the render in progress is not
    /// interrupted — otherwise a heavy stack would never finish; large documents — preview.
    /// A final request interrupts everything, and results of cancelled requests are dropped, so after
    /// releasing a slider a stale value does not appear. If a preview is shown — first
    /// a quick preview of the final value, then the full resolution.
    fn schedule(&mut self, ctx: &egui::Context) {
        if self.show_cached_frame(ctx) {
            return;
        }
        let cache_key = self.video_fx(self.active).and_then(|fx| {
            let v = self.tabs.get(self.active)?.video.as_ref()?;
            Some((fx, v.frame))
        });
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        // Whatever changes the document while a button is down: a slider, a layer being moved
        // or transformed, a stroke. The brush in colour shows its stroke by itself.
        let dragging = tab.paint.is_none() && ctx.input(|i| i.pointer.any_down());
        let playing = tab.video.as_ref().is_some_and(|v| v.playing()) || tab.anim.playing();
        let interactive = dragging || playing;
        // A reduced preview — only for video playback: dithering depends on resolution,
        // so a reduced copy of a photo would have a different pattern, and after release the picture
        // would "jump". Dragging on a photo computes the full resolution (the last value).
        // Downscaling only makes sense if the gain is noticeable (1080p is rendered fully).
        let big = playing
            && tab.doc.width as u64 * tab.doc.height as u64 > self.worker.preview_px * 3 / 2;
        let r = self.renders.entry(tab.uid).or_default();
        if let Some((g, fin)) = r.requested
            && g == tab.generation
            && (fin || interactive)
        {
            return;
        }
        // Shown already, in full: only the button was released.
        if !interactive
            && r.requested == Some((tab.generation, false))
            && r.shown_generation == tab.generation
            && !r.preview
            && !self.worker.busy()
        {
            r.requested = Some((tab.generation, true));
            return;
        }
        let in_flight_interactive = self.worker.busy() && self.tickets.back().is_some_and(|t| t.3);
        // A full render of exactly this generation is already in progress — just make it final.
        if !interactive
            && !big
            && self.worker.busy()
            && let Some(t) = self.tickets.back_mut()
            && t.1 == tab.uid
            && t.2 == tab.generation
        {
            t.3 = false;
            r.requested = Some((tab.generation, true));
            r.min_ticket = t.0;
            return;
        }
        let mode = if interactive {
            if in_flight_interactive {
                return;
            }
            if big { Mode::Preview } else { Mode::Full }
        } else {
            Mode::Full
        };
        self.next_ticket += 1;
        r.requested = Some((tab.generation, !interactive));
        if !interactive {
            r.min_ticket = self.next_ticket;
        }
        let doc = self.render_doc(tab);
        let transient = interactive && tab.video.as_ref().is_some_and(|v| v.playing());
        self.worker
            .request_with(Arc::new(doc), self.next_ticket, mode, transient);
        self.tickets.push_back((
            self.next_ticket,
            tab.uid,
            tab.generation,
            interactive,
            cache_key,
        ));
        while self.tickets.len() > 32 {
            self.tickets.pop_front();
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        let Some(res) = self.worker.poll() else {
            return;
        };
        let Some(&(_, uid, generation, _, cache_key)) =
            self.tickets.iter().find(|t| t.0 == res.ticket)
        else {
            return;
        };
        let preview = res.preview;
        // A ready video frame goes to the cache (compressed in the background), even if we will not show it.
        if let Some((fx, k)) = cache_key
            && res.errors.is_empty()
        {
            let (c, img) = (self.frame_cache.clone(), res.image.clone());
            rayon::spawn(move || c.insert(fx, k, &img, !preview));
        }
        // Outside dragging / playback we show only the current generation: an intermediate
        // value that finished right at the moment of release would be a "jump back".
        let interactive = ctx.input(|i| i.pointer.any_down());
        let outdated = self.tabs.iter().find(|t| t.uid == uid).is_some_and(|t| {
            let live = (t.paint.is_none() && interactive)
                || t.video.as_ref().is_some_and(|v| v.playing())
                || t.anim.playing();
            generation != t.generation && !live
        });
        let r = self.renders.entry(uid).or_default();
        // A cancelled request or older than the shown one — do not show (see `schedule`).
        if outdated
            || res.ticket < r.min_ticket
            || generation < r.shown_generation
            || (generation == r.shown_generation && preview && !r.preview)
        {
            return;
        }
        self.install(ctx, uid, generation, res);
    }

    /// The effect stack key of video tab `i` for the frame cache (`None` — not a video, or a try-on).
    pub fn video_fx(&mut self, i: usize) -> Option<gc_video::FxKey> {
        let gpu = self.use_gpu && self.accel.is_some();
        let try_on = self.try_on.as_ref().map(|t| t.uid);
        let t = self.tabs.get_mut(i)?;
        if try_on == Some(t.uid) {
            return None;
        }
        let edits = t.generation - t.source_gen;
        let (doc, video) = (&t.doc, &mut t.video);
        Some(video.as_mut()?.fx_key(doc, edits, gpu))
    }

    /// The current video frame is already cached — show it without rendering.
    fn show_cached_frame(&mut self, ctx: &egui::Context) -> bool {
        let Some(t) = self.tabs.get(self.active) else {
            return false;
        };
        let Some(v) = t.video.as_ref() else {
            return false;
        };
        let (uid, generation, frame, playing) = (t.uid, t.generation, v.frame, v.playing());
        if self
            .renders
            .get(&uid)
            .and_then(|r| r.requested)
            .is_some_and(|(g, _)| g == generation)
        {
            return false;
        }
        let Some(fx) = self.video_fx(self.active) else {
            return false;
        };
        let Some((img, full)) = self.frame_cache.get(&fx, frame, !playing) else {
            return false;
        };
        let image = Arc::new(img);
        let res = worker::RenderResult {
            ticket: 0,
            last: true,
            mips: worker::mip_chain(&image, worker::MIP_MIN_SIDE),
            image,
            errors: Vec::new(),
            elapsed: Duration::ZERO,
            preview: !full,
        };
        self.install(ctx, uid, generation, res);
        let r = self.renders.entry(uid).or_default();
        // A reduced frame on pause will still be finished at full size (see `schedule`).
        r.requested = Some((generation, full));
        r.min_ticket = self.next_ticket + 1;
        true
    }

    /// Show the render result of tab `uid` (textures of all levels).
    fn install(
        &mut self,
        ctx: &egui::Context,
        uid: u64,
        generation: u64,
        res: worker::RenderResult,
    ) {
        let preview = res.preview;
        let r = self.renders.entry(uid).or_default();
        // Level 0 when zoomed in — crisp pixels; reduced levels are shown at zoom < 100 %
        // and are stretched a little, so they use linear filtering.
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
        // Levels larger than the GPU texture limit are skipped: then the most detailed shown
        // level is the first one that fits (less sharp at high zoom).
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
        r.image = Some(res.image.clone());
        r.preview = preview;
        r.elapsed = res.elapsed;
        r.errors = res.errors;
    }

    /// A thumbnail by key; if it is not there yet — a request to the background thread (returns
    /// the tile's previous texture, if any, meanwhile). `size_px` — size in physical pixels.
    /// `layers` are drawn over the active document as it looks (`over_doc`) or over its photo alone.
    pub fn thumb(
        &mut self,
        key: &str,
        size_px: [u32; 2],
        over_doc: bool,
        layers: impl FnOnce() -> Vec<gc_core::Layer>,
    ) -> Option<TextureHandle> {
        let (serial, src) = self.thumb_backdrop(size_px, over_doc)?;
        let full = format!("{key}#{serial}");
        if let Some(t) = self.thumb_tex.get(&full) {
            let t = t.clone();
            if self.thumb_last.len() > 2000 {
                self.thumb_last.clear();
            }
            self.thumb_last.insert(key.to_string(), t.clone());
            return Some(t);
        }
        if !self.thumbs.is_pending(&full) {
            self.thumbs.request(&full, src, layers());
        }
        self.thumb_last.get(key).cloned()
    }

    /// What library thumbnails of the active document are drawn over, with its version: the
    /// reduced photo, or (`over_doc`, when the document has visible layers) the document as it
    /// looks — rendered in the background again after edits (one at a time, so a slider drag
    /// does not queue up renders; not during a brush stroke).
    /// `None` — not ready yet.
    fn thumb_backdrop(&mut self, size_px: [u32; 2], over_doc: bool) -> Option<(u64, Arc<Image>)> {
        let tab = self.tabs.get(self.active)?;
        let uid = tab.uid;
        let src = self
            .thumb_src
            .entry((uid, size_px))
            .or_insert_with(|| {
                Arc::new(thumbs::thumb_source(
                    &tab.doc.source,
                    size_px[0],
                    size_px[1],
                ))
            })
            .clone();
        if !over_doc || !tab.doc.layers.iter().any(|l| l.visible) {
            return Some((0, src));
        }
        let (edits, busy) = (tab.edits(), tab.stroking());
        let base = self.thumb_base.entry((uid, size_px)).or_default();
        if base.edits != Some(edits) && base.asked.is_none() && !busy {
            let scale = src.width() as f64 / tab.doc.width.max(1) as f64;
            let key = thumbs::Base::key(uid, size_px, edits);
            self.thumbs
                .request_scaled(&key, src, tab.doc.layers.clone(), scale);
            base.asked = Some(edits);
        }
        base.image.clone().map(|i| (base.serial, i))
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
            if let Some((uid, size, edits)) = thumbs::Base::parse(&k) {
                let base = self.thumb_base.entry((uid, size)).or_default();
                base.asked = None;
                base.edits = Some(edits);
                base.serial += 1;
                base.image = Some(Arc::new(img));
                continue;
            }
            let t = ctx.load_texture(&k, color_image(&img), TextureOptions::NEAREST);
            self.thumb_tex.insert(k, t);
        }
    }

    /// A semi-transparent red overlay where the selected layer's mask hides the effect
    /// (reduced to ≤ 1024 px on the longer side; updated when the document changes).
    pub fn mask_overlay(&mut self, ctx: &egui::Context) -> Option<TextureHandle> {
        let t = self.tabs.get(self.active)?;
        let id = t.selected?;
        let m = t.doc.find(id)?.mask.as_ref()?;
        // The mask does not depend on the playback frame — the key is by edits.
        let key = (t.uid, id, t.edits());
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

    /// Whether thumbnails are waiting in the queue (for tests).
    pub fn thumbs_busy(&self) -> bool {
        self.thumbs.busy()
    }

    pub fn rendering(&self) -> bool {
        self.worker.busy()
    }

    /// Wait for the render to finish (for tests).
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
        if pressed(sc(cmd, Key::Comma)) {
            self.show_settings = true;
        }
        {
            use ui::image_menu::{ImgAct, run};
            let cmd_alt = Modifiers::COMMAND | Modifiers::ALT;
            // Before Ctrl+N: a shortcut with Shift would also match it.
            if pressed(sc(cmd_shift, Key::N)) {
                if ui::layers::enabled(self, ui::layers::Act::NewEmpty) {
                    ui::layers::run(self, ui::layers::Act::NewEmpty);
                }
            } else if pressed(sc(cmd, Key::N)) {
                run(self, ImgAct::New);
            }
            if !typing {
                for (m, k, a) in [
                    (cmd_alt, Key::I, ImgAct::ImageSize),
                    (cmd_alt, Key::C, ImgAct::CanvasSize),
                    (cmd, Key::T, ImgAct::FreeTransform),
                ] {
                    if pressed(sc(m, k)) {
                        run(self, a);
                    }
                }
            }
        }
        if pressed(sc(cmd, Key::K)) {
            self.command = match self.command {
                Some(_) => None,
                None => Some(Default::default()),
            };
        }
        if pressed(sc(Modifiers::NONE, Key::F1)) {
            self.show_shortcuts = !self.show_shortcuts;
        }
        if pressed(sc(Modifiers::NONE, Key::F11))
            || (!typing && pressed(sc(Modifiers::NONE, Key::F)))
        {
            self.toggle_fullscreen(ctx);
        }
        // Tab hides the panels, unless it goes between the controls (one of them has the focus,
        // or a window is open).
        if !typing
            && ctx.memory(|m| m.focused().is_none())
            && !ctx.input(|i| i.modifiers.command)
            && !egui::Popup::is_any_open(ctx)
        {
            let around = pressed(sc(Modifiers::SHIFT, Key::Tab));
            if around || pressed(sc(Modifiers::NONE, Key::Tab)) {
                ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                ui::panels::toggle_solo(self, ui::Panel::Canvas, around);
            }
            if pressed(sc(Modifiers::NONE, Key::Backtick))
                && (self.solo.is_some() || ui::panels::under_pointer(self, ctx).is_some())
            {
                let p = ui::panels::under_pointer(self, ctx).unwrap_or(ui::Panel::Canvas);
                ui::panels::toggle_solo(self, p, true);
            }
        }
        if pressed(sc(Modifiers::COMMAND | Modifiers::ALT, Key::E)) {
            self.open_export();
        }
        if pressed(sc(cmd, Key::P)) {
            self.open_print();
        }
        if pressed(sc(cmd_shift, Key::S)) {
            self.save(true);
        }
        if pressed(sc(cmd, Key::S)) {
            self.save(false);
        }
        // Like "Export as…" in photo editors; before Ctrl+W.
        if pressed(sc(cmd_shift | Modifiers::ALT, Key::W)) {
            self.open_export();
        }
        if pressed(sc(cmd, Key::W)) {
            self.close_tab(self.active);
        }
        // Next / previous document.
        if !self.tabs.is_empty() {
            let n = self.tabs.len();
            if pressed(sc(cmd_shift, Key::Tab)) {
                self.active = (self.active + n - 1) % n;
            } else if pressed(sc(cmd, Key::Tab)) {
                self.active = (self.active + 1) % n;
            }
        }
        if !typing {
            // Free transform and crop intercept Enter / Esc (and Ctrl+Z — cancel).
            if self.xform.is_some() {
                if pressed(sc(Modifiers::NONE, Key::Enter)) {
                    ui::xform::commit(self);
                } else if pressed(sc(Modifiers::NONE, Key::Escape)) || pressed(sc(cmd, Key::Z)) {
                    ui::xform::cancel(self);
                }
            } else if self.tool == Tool::Crop && self.try_on.is_none() && self.tab().is_some() {
                if pressed(sc(Modifiers::NONE, Key::Enter)) {
                    ui::crop::apply(self);
                } else if pressed(sc(Modifiers::NONE, Key::Escape)) {
                    ui::crop::reset(self);
                }
            }
            if pressed(sc(cmd_shift, Key::Z)) || pressed(sc(cmd, Key::Y)) {
                self.redo();
            }
            if pressed(sc(cmd, Key::Z)) {
                self.undo();
            }
            self.photo_keys(ctx);
            if pressed(sc(cmd, Key::R)) {
                self.guides.rulers = !self.guides.rulers;
            }
            if pressed(sc(cmd_shift, Key::Semicolon)) {
                self.guides.snap = !self.guides.snap;
            }
            if pressed(sc(cmd, Key::Quote)) {
                self.guides.toggle();
            }
            // O — rotate the golden spiral (in video O is the trim end).
            let spiral = self.guides.overlay == ui::guides::Overlay::Spiral
                || (self.tool == Tool::Crop && self.guides.crop == ui::guides::Overlay::Spiral);
            let video = self.tab().is_some_and(|t| t.video.is_some());
            if spiral && !video && pressed(sc(Modifiers::NONE, Key::O)) {
                self.guides.turn = (self.guides.turn + 1) % 4;
            } else if !video && pressed(sc(Modifiers::NONE, Key::O)) {
                // Pressing O again toggles dodge ↔ burn.
                self.tool = if self.tool == Tool::Dodge {
                    Tool::Burn
                } else {
                    Tool::Dodge
                };
            }
            if pressed(sc(Modifiers::NONE, Key::X)) {
                std::mem::swap(&mut self.color, &mut self.color_back);
            }
            if pressed(sc(Modifiers::NONE, Key::D)) {
                self.color = gc_palette::Rgb(0, 0, 0);
                self.color_back = gc_palette::Rgb(255, 255, 255);
            }
            if pressed(sc(cmd_shift, Key::C)) {
                self.copy_result();
            }
            self.clipboard_events(ctx);
            // The pen draft intercepts Enter / Esc / Backspace / Delete.
            let drawing = self.tool == Tool::Pen && self.tab().is_some_and(|t| t.pen.is_some());
            if drawing {
                if pressed(sc(Modifiers::NONE, Key::Enter)) {
                    ui::pen::finish(self, false);
                } else if pressed(sc(Modifiers::NONE, Key::Escape)) {
                    ui::pen::cancel(self);
                } else if pressed(sc(Modifiers::NONE, Key::Backspace))
                    || pressed(sc(Modifiers::NONE, Key::Delete))
                {
                    ui::pen::undo_node(self);
                }
            }
            // A picked particle hides instead of the layer being deleted.
            let del = Modifiers::NONE;
            if self.obj_pick.is_some()
                && ui::objects::active_pick(self)
                && (pressed(sc(del, Key::Delete)) || pressed(sc(del, Key::Backspace)))
            {
                ui::objects::hide_picked(self);
            }
            // With a selection, as in Photoshop: Delete / Backspace clear the selected area,
            // Ctrl+J / Ctrl+Shift+J make a layer of it (copied / cut out).
            if self.tab().is_some_and(|t| t.selection.is_some()) && !drawing {
                if pressed(sc(del, Key::Delete)) || pressed(sc(del, Key::Backspace)) {
                    ui::select_menu::clear(self);
                }
                if pressed(sc(cmd_shift, Key::J)) {
                    self.layer_via(true);
                } else if pressed(sc(cmd, Key::J)) {
                    self.layer_via(false);
                }
            }
            if pressed(sc(Modifiers::SHIFT, Key::F5)) {
                self.fill_selection();
            }
            use ui::layers::{Act, run};
            // Longer combinations first: consume_shortcut does not check for extra Shift / Alt.
            let cmd_alt = Modifiers::COMMAND | Modifiers::ALT;
            for (m, k, a) in [
                (cmd_alt, Key::G, Act::Clip),
                (cmd_shift, Key::G, Act::Ungroup),
                (cmd, Key::G, Act::Group),
                (cmd, Key::J, Act::Duplicate),
                (cmd_shift, Key::E, Act::Flatten),
                (cmd, Key::E, Act::MergeDown),
                (cmd, Key::CloseBracket, Act::Up),
                (cmd, Key::OpenBracket, Act::Down),
                (cmd, Key::Slash, Act::Lock),
                (Modifiers::NONE, Key::F2, Act::Rename),
                (Modifiers::NONE, Key::Delete, Act::Delete),
            ] {
                if pressed(sc(m, k)) && ui::layers::enabled(self, a) {
                    run(self, a);
                }
            }
        }
        if !typing && self.library_open && pressed(sc(Modifiers::NONE, Key::Escape)) {
            self.cancel_try_on();
            self.library_open = false;
        }
        if !typing && !self.tabs.is_empty() && pressed(sc(Modifiers::NONE, Key::A)) {
            if self.library_open {
                self.library_open = false;
            } else {
                self.open_library(self.library_tab);
            }
        }
        if !typing && self.try_on.is_some() {
            if pressed(sc(Modifiers::NONE, Key::Enter)) {
                self.apply_try_on();
                self.library_open = false;
            } else if pressed(sc(Modifiers::NONE, Key::Escape)) {
                self.cancel_try_on();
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
            if pressed(sc(cmd_shift, Key::D)) {
                self.reselect();
            }
            if pressed(sc(cmd, Key::D)) {
                self.deselect();
            }
            if pressed(sc(cmd, Key::A)) {
                ui::select_menu::select_all(self);
            }
            // [ ] — the size of the brush, with Shift — its hardness.
            let (down, up, harder) = ctx.input(|i| {
                let m = i.modifiers;
                let on = m.is_none() || m.shift_only();
                (
                    on && (i.key_pressed(Key::OpenBracket) || i.key_pressed(Key::OpenCurlyBracket)),
                    on && (i.key_pressed(Key::CloseBracket)
                        || i.key_pressed(Key::CloseCurlyBracket)),
                    m.shift,
                )
            });
            if down || up {
                ui::brushes::step(self, up, harder);
            }
            let (tool, drop) = ctx.input(|i| {
                let mut tool = None;
                let mut drop = false;
                if i.modifiers.is_none() {
                    for (k, t) in [
                        (Key::V, Tool::Move),
                        (Key::H, Tool::Hand),
                        (Key::Z, Tool::Zoom),
                        (Key::L, Tool::Lasso),
                        (Key::N, Tool::Pencil),
                        (Key::E, Tool::Eraser),
                        (Key::T, Tool::Text),
                        (Key::P, Tool::Pen),
                        (Key::W, Tool::MagicWand),
                        (Key::C, Tool::Crop),
                        (Key::U, Tool::Shape),
                        (Key::G, Tool::Bucket),
                        (Key::R, Tool::Liquify),
                    ] {
                        if i.key_pressed(k) {
                            tool = Some(t);
                        }
                    }
                    // In a video I marks the in point.
                    if i.key_pressed(Key::I) && self.tab().is_some_and(|t| t.video.is_none()) {
                        tool = Some(Tool::Eyedropper);
                    }
                    if i.key_pressed(Key::B) {
                        // Pressing B again toggles the colour brush ↔ the mask brush.
                        tool = Some(if self.tool == Tool::Paint {
                            Tool::Brush
                        } else {
                            Tool::Paint
                        });
                    }
                    if i.key_pressed(Key::M) {
                        // Pressing M again toggles rectangle ↔ ellipse.
                        tool = Some(if self.tool == Tool::RectSelect {
                            Tool::EllipseSelect
                        } else {
                            Tool::RectSelect
                        });
                    }
                    if i.key_pressed(Key::Escape) && self.try_on.is_none() {
                        drop = true;
                    }
                }
                (tool, drop)
            });
            if let Some(t) = tool {
                self.tool = t;
            }
            if drop {
                // A drag in progress is given up first.
                let dragging = self.sel_drag.take().is_some() || self.sel_move.take().is_some();
                if !dragging {
                    self.deselect();
                }
            }
        }
        self.space_down = !typing && ctx.input(|i| i.key_down(Key::Space));
        if !typing {
            if self.xform.is_some() {
                self.xform_nudge(ctx);
            } else {
                self.nudge_keys(ctx);
            }
            self.video_keys(ctx);
            // J / K — the previous / next keyframe of the selected layer (as in video editors).
            let (j, k) = ctx.input(|i| {
                let plain = i.modifiers.is_none();
                (
                    plain && i.key_pressed(Key::J),
                    plain && i.key_pressed(Key::K),
                )
            });
            if (j || k)
                && let Some(t) = self.tab_mut()
            {
                let keys = ui::keys::key_frames(t);
                if let Some(f) = ui::keys::jump(&keys, t.anim.frame, t.doc.anim.frames(), k) {
                    t.seek_anim(f);
                }
            }
        }
        // Returning to crop starts with a new frame.
        if self.tool != Tool::Crop {
            self.crop = None;
        }
        if self.tool != Tool::Pen {
            self.pen_drag = None;
        }
    }

    /// Remove the selection, remembering it for Ctrl+Shift+D.
    pub fn deselect(&mut self) {
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        if let Some(sel) = t.selection.take() {
            t.last_selection = Some(sel);
        }
    }

    /// Whether there is a removed selection of this document to bring back.
    pub fn can_reselect(&self) -> bool {
        self.tab().is_some_and(|t| t.last_selection.is_some())
    }

    /// Bring back the last removed selection (if it is from this document).
    pub fn reselect(&mut self) {
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        if let Some(sel) = &t.last_selection {
            t.selection = Some(sel.clone());
        }
    }

    /// Arrows during a free transform move the frame (Shift — by 10 px).
    fn xform_nudge(&mut self, ctx: &egui::Context) {
        use egui::Key;
        let n = if ctx.input(|i| i.modifiers.shift) {
            10.0
        } else {
            1.0
        };
        for (k, dx, dy) in [
            (Key::ArrowLeft, -n, 0.0),
            (Key::ArrowRight, n, 0.0),
            (Key::ArrowUp, 0.0, -n),
            (Key::ArrowDown, 0.0, n),
        ] {
            if ctx.input(|i| i.key_pressed(k)) {
                ui::xform::nudge(self, dx, dy);
            }
        }
    }

    /// Photo editor keys: adjustment layers (Ctrl+L / M / U / B, Ctrl+I — invert,
    /// Ctrl+Shift+U — desaturate), Alt+[ / ] — layer below / above, digits — layer opacity.
    fn photo_keys(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        if self.tab().is_none() {
            return;
        }
        let pressed = |m, k| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
        let (cmd, shift) = (Modifiers::COMMAND, Modifiers::COMMAND | Modifiers::SHIFT);
        let adjust = |s: &mut Self, f: fn(&mut gc_core::Adjustments)| {
            let name = s.tr("layer-name-adjust");
            s.with_tab(|t| {
                let mut a = gc_core::Adjustments::default();
                f(&mut a);
                t.add_layer(gc_core::LayerKind::Adjustment(a), &name);
            });
            s.focus_panel = Some(ui::Panel::Inspector);
        };
        // Longer combinations first: consume_shortcut does not check for an extra Shift.
        if pressed(shift, Key::I) {
            ui::select_menu::invert(self);
        }
        if pressed(shift, Key::U) {
            adjust(self, |a| a.grayscale = true);
        } else if pressed(cmd, Key::I) {
            adjust(self, |a| a.invert = true);
        } else if pressed(cmd, Key::L)
            || pressed(cmd, Key::M)
            || pressed(cmd, Key::U)
            || pressed(cmd, Key::B)
        {
            adjust(self, |_| {});
        }
        if pressed(Modifiers::ALT, Key::OpenBracket) {
            self.select_neighbour(-1);
        } else if pressed(Modifiers::ALT, Key::CloseBracket) {
            self.select_neighbour(1);
        }
        // 1 … 9 — 10 … 90 %, 0 — 100 % (without modifiers): the strength of the brush in hand,
        // with other tools the layer's opacity (outside video and animation).
        let playing = self
            .tab()
            .is_some_and(|t| t.video.is_some() || t.is_animated());
        if playing && !ui::brushes::is_brush(self.tool) {
            return;
        }
        let now = ctx.input(|i| i.time);
        let digits = [
            Key::Num0,
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        for (i, k) in digits.into_iter().enumerate() {
            if pressed(Modifiers::NONE, k) {
                if ui::brushes::digit(self, i as u32, now) {
                    continue;
                }
                let v = if i == 0 { 1.0 } else { i as f32 / 10.0 };
                self.with_tab(|t| {
                    let Some(id) = t.selected else { return };
                    if t.check_locked(id) {
                        return;
                    }
                    t.begin_edit_as(id, "Opacity");
                    if let Some(l) = t.doc.find_mut(id) {
                        l.opacity = v;
                    }
                    t.commit_edit();
                });
            }
        }
    }

    /// Select the neighbouring layer in "Layers" panel order (`dir` > 0 — above).
    fn select_neighbour(&mut self, dir: i32) {
        self.with_tab(|t| {
            let mut ids = Vec::new();
            t.doc.walk(&mut |l| ids.push(l.id));
            if ids.is_empty() {
                return;
            }
            let at = t.selected.and_then(|id| ids.iter().position(|&x| x == id));
            let next = match at {
                Some(i) => (i as i32 + dir).clamp(0, ids.len() as i32 - 1) as usize,
                None if dir > 0 => ids.len() - 1,
                None => 0,
            };
            t.selected = Some(ids[next]);
            t.extra.clear();
        });
    }

    /// Video keys: a short Space — play/pause (holding — hand), ← → frame
    /// (Shift — 10 frames), I / O — trim start / end, Home / End.
    fn video_keys(&mut self, ctx: &egui::Context) {
        use egui::Key;
        let (pressed, released, moved) = ctx.input(|i| {
            (
                i.key_pressed(Key::Space),
                i.key_released(Key::Space),
                i.pointer.any_down() || i.pointer.delta() != egui::Vec2::ZERO,
            )
        });
        if pressed {
            self.space_tap = true;
        } else if moved && self.space_down {
            self.space_tap = false;
        }
        let tap = released && std::mem::take(&mut self.space_tap);
        if let Some(t) = self.tabs.get_mut(self.active)
            && t.is_animated()
        {
            if tap {
                t.anim.toggle();
            }
            let step = ctx.input(|i| {
                let n = if i.modifiers.shift { 10 } else { 1 };
                if !(i.modifiers.is_none() || i.modifiers.shift_only()) {
                    0
                } else if i.key_pressed(Key::ArrowLeft) {
                    -n
                } else if i.key_pressed(Key::ArrowRight) {
                    n
                } else {
                    0
                }
            });
            if step != 0 {
                let a = t.doc.anim;
                let k = (t.anim.frame as i64 + step).rem_euclid(a.frames() as i64) as u32;
                t.seek_anim(k);
            }
            return;
        }
        let Some(v) = self
            .tabs
            .get_mut(self.active)
            .and_then(|t| t.video.as_mut())
        else {
            return;
        };
        if tap {
            v.toggle();
        }
        ctx.input(|i| {
            let m = i.modifiers;
            if !(m.is_none() || m.shift_only()) {
                return;
            }
            let n = if m.shift { 10 } else { 1 };
            if i.key_pressed(Key::ArrowLeft) {
                v.step(-n);
            }
            if i.key_pressed(Key::ArrowRight) {
                v.step(n);
            }
            if i.key_pressed(Key::I) {
                v.set_in(v.frame);
            }
            if i.key_pressed(Key::O) {
                v.set_out(v.frame);
            }
            if i.key_pressed(Key::Home) {
                v.seek(v.in_point);
            }
            if i.key_pressed(Key::End) {
                v.seek(v.out_point);
            }
        });
    }

    /// New video frames: the active tab shows them, the others are paused.
    fn receive_video(&mut self, ctx: &egui::Context) {
        // Preparation for a changed effect stack is no longer needed; while it runs — update the scale.
        let fx = self.video_fx(self.active);
        if let Some(v) = self
            .tabs
            .get_mut(self.active)
            .and_then(|t| t.video.as_mut())
            && let Some(p) = &v.precache
        {
            if Some(p.fx) != fx {
                v.precache = None;
            } else if !p.finished() {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
        let active = self.active;
        for (i, t) in self.tabs.iter_mut().enumerate() {
            let Some(v) = t.video.as_mut() else { continue };
            if i != active {
                v.pause();
                continue;
            }
            let (img, next) = v.poll();
            if let Some(img) = img {
                if img.dimensions() == (t.doc.width, t.doc.height) {
                    t.set_video_frame(img);
                } else {
                    t.set_proxy(img);
                }
            }
            if let Some(d) = next {
                ctx.request_repaint_after(d);
            }
        }
    }

    /// Photo animation playback: the next frame once the previous one has been computed
    /// (a slow stack skips frames rather than falling behind).
    fn tick_anim(&mut self, ctx: &egui::Context) {
        let (active, busy) = (self.active, self.worker.busy());
        // The first moving effect: show the timeline and start the loop right away.
        if let Some(t) = self.tabs.get_mut(active)
            && !t.anim.introduced
            && t.is_animated()
        {
            t.anim.introduced = true;
            // Keyframes are placed frame by frame: playback would move the playhead away.
            let mut keyed = false;
            t.doc.walk(&mut |l| {
                keyed |= !l.tracks.is_empty();
                if let gc_core::LayerKind::Effect(e) = &l.kind {
                    keyed |= !e.motion.tracks.is_empty();
                }
            });
            if !keyed {
                t.anim.play();
            }
            self.focus_panel = Some(ui::Panel::Timeline);
        }
        for (i, t) in self.tabs.iter_mut().enumerate() {
            if !t.anim.playing() {
                continue;
            }
            if i != active || !t.is_animated() {
                t.anim.pause();
                continue;
            }
            let a = t.doc.anim;
            let due = t.anim.due(&a);
            if !busy {
                t.advance_anim(due);
            }
            ctx.request_repaint_after(t.anim.frame_interval(&a));
        }
    }

    /// Start exporting the active photo's animation to file `out`.
    pub fn start_anim_export(&mut self, out: PathBuf) {
        let tools = self.video_tools();
        if tools.is_none() && !self.export.png_frames {
            let text = self.no_ffmpeg_text();
            self.notify(text, true);
            return;
        }
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        t.commit_edit();
        let doc = &self.tabs[self.active].doc;
        let s = self.export.opts.scale.clamp(0.05, 1.0) as f64;
        let doc = preview::scale_document_by(doc, s, None);
        let mut opts = self.export.opts.clone();
        opts.scale = 1.0;
        let req = export::AnimRequest {
            tools,
            doc,
            accel: if self.use_gpu {
                self.accel.clone()
            } else {
                None
            },
            out,
        };
        let keep = std::mem::replace(&mut self.export.opts, opts);
        self.export.start_anim(req, self.repaint.clone());
        self.export.opts = keep;
    }

    /// A new text layer (centre — `at` or the middle of the document).
    pub fn add_text_layer(&mut self, at: Option<[f32; 2]>) {
        let name = self.tr("text-default");
        self.with_tab(|t| {
            let at = at.unwrap_or([t.doc.width as f32 / 2.0, t.doc.height as f32 / 2.0]);
            t.add_text(&name, &name, at);
        });
    }

    /// Undo: first the effect being tried on (it is not in the history yet, so the undo would
    /// otherwise take back an older change and leave it on the canvas), then the history.
    pub fn undo(&mut self) {
        if self.try_on.is_some() {
            self.cancel_try_on();
        } else {
            self.travel(DocTab::undo);
        }
    }

    pub fn redo(&mut self) {
        self.travel(DocTab::redo);
    }

    /// Go to the state after `n` history steps.
    pub fn jump(&mut self, n: usize) {
        self.travel(|t| t.jump(n));
    }

    /// Move through the history. A pen point that comes back or goes away takes the pen, so it
    /// is seen; a drag in progress is dropped.
    fn travel(&mut self, f: impl FnOnce(&mut DocTab)) {
        self.pen_drag = None;
        self.sel_drag = None;
        self.sel_move = None;
        self.move_drag = None;
        let mut path = false;
        self.with_tab(|t| {
            let before = t.pen.clone();
            f(t);
            path = t.pen.is_some() && t.pen != before;
        });
        if path {
            self.tool = Tool::Pen;
        }
    }

    /// Something to undo: an effect being tried on, or the history.
    pub fn can_undo(&self) -> bool {
        self.try_on.is_some() || self.tab().is_some_and(|t| t.history.can_undo())
    }

    /// A new empty (transparent) layer over the whole picture, above the selected one, to
    /// paint on: named "Layer 1", "Layer 2"…, and the brush is taken if no painting tool is.
    pub fn add_empty_layer(&mut self) {
        let Some(t) = self.tab() else { return };
        let mut taken = std::collections::HashSet::new();
        t.doc.walk(&mut |l| {
            taken.insert(l.name.clone());
        });
        let name = (1..)
            .map(|n| self.tr1("layer-name-empty", "n", n))
            .find(|n| !taken.contains(n))
            .unwrap_or_default();
        self.with_tab(|t| {
            let (w, h) = (t.doc.width, t.doc.height);
            t.add_layer(
                gc_core::LayerKind::Image(gc_core::ImageLayer {
                    image: Image::new(w, h).into(),
                    x: 0,
                    y: 0,
                    frame: None,
                    round: 0.0,
                }),
                &name,
            );
            if let Some(id) = t.selected {
                t.paint_made.insert(id);
            }
        });
        if !matches!(
            self.tool,
            Tool::Paint | Tool::Pencil | Tool::Eraser | Tool::Bucket | Tool::Shape
        ) {
            self.tool = Tool::Paint;
        }
    }

    pub fn with_tab(&mut self, f: impl FnOnce(&mut DocTab)) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            f(t);
        }
    }

    /// End of frame: close the series of changes when the user released the slider / left the field.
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
                t.end_move();
                t.observe();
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
        // An image dropped on an open document goes into it as a new layer; with Alt (or without
        // a document) — as a separate tab. Projects and videos always open separately.
        let alt = ctx.input(|i| i.modifiers.alt);
        // Own presets, effects and SVG shapes go into the resources folder.
        let (res, files): (Vec<PathBuf>, Vec<PathBuf>) = files.into_iter().partition(|p| {
            self.resources.dir.is_some()
                && p.extension().is_some_and(|e| {
                    ["svg", "gceffect", "gcpreset"]
                        .iter()
                        .any(|x| e.eq_ignore_ascii_case(x))
                })
        });
        if !res.is_empty() {
            self.import_resource_files(&res);
        }
        for p in files {
            if !alt && self.tab().is_some() && is_image_path(&p) {
                self.place_image_path(&p);
            } else {
                self.open(p);
            }
        }
    }

    /// Copy the result (a full render) to the clipboard.
    pub fn copy_result(&mut self) {
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        t.commit_edit();
        let img = self.render_now(&self.tabs[self.active].doc);
        match clipboard::copy_image(&img) {
            Ok(()) => {
                let text = self.tr("msg-copied");
                self.notify(text, false);
            }
            Err(e) => {
                let text = self.tr1("msg-clipboard-failed", "err", e);
                self.notify(text, true);
            }
        }
    }

    /// Ctrl+C / Ctrl+X / Ctrl+V. egui-winit turns these keys into Copy / Cut /
    /// Paste events (not Key), so `consume_shortcut` never sees them.
    fn clipboard_events(&mut self, ctx: &egui::Context) {
        let events: Vec<_> = ctx.input(|i| {
            i.events
                .iter()
                .filter(|e| {
                    matches!(
                        e,
                        egui::Event::Copy
                            | egui::Event::Cut
                            | egui::Event::Paste(_)
                            | egui::Event::PasteImage(_)
                    )
                })
                .cloned()
                .collect()
        });
        for e in events {
            match e {
                egui::Event::Copy => self.copy(ctx, false),
                egui::Event::Cut => self.copy(ctx, true),
                egui::Event::Paste(text) => self.paste_text(&text),
                _ => self.paste(),
            }
        }
    }

    /// Ctrl+C: the selected layers (without a selection — the result); `cut` — also delete them.
    pub fn copy(&mut self, ctx: &egui::Context, cut: bool) {
        let layers = self.tab().map(|t| t.copy_targets()).unwrap_or_default();
        if layers.is_empty() {
            if !cut {
                self.copy_result();
            }
            return;
        }
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mark = format!(
            "Glitch Craft layers #{}-{n} ({})",
            std::process::id(),
            layers.len()
        );
        ctx.copy_text(mark.clone());
        let count = layers.len();
        self.layer_clip = Some((mark, layers));
        if cut {
            self.with_tab(DocTab::delete_targets);
        }
        let text = self.tr1(
            if cut {
                "msg-layers-cut"
            } else {
                "msg-layers-copied"
            },
            "n",
            count as i64,
        );
        self.notify(text, false);
    }

    /// Ctrl+V with text in the clipboard: our marker — copied layers, otherwise — an image.
    pub fn paste_text(&mut self, text: &str) {
        let layers = match &self.layer_clip {
            Some((mark, layers)) if mark.as_str() == text.trim() => layers.clone(),
            _ => return self.paste(),
        };
        if self.tab().is_none() {
            let text = self.tr("image-no-doc");
            self.notify(text, true);
            return;
        }
        self.with_tab(|t| {
            t.paste_layers(&layers);
        });
    }

    /// Paste an image from the clipboard: as a layer in the open document or as a new document.
    pub fn paste(&mut self) {
        match clipboard::paste_image() {
            Ok(Some((img, name))) => self.paste_image(img, name),
            Ok(None) => {
                let text = self.tr("msg-clipboard-empty");
                self.notify(text, false);
            }
            Err(e) => {
                let text = self.tr1("msg-clipboard-failed", "err", e);
                self.notify(text, true);
            }
        }
    }

    /// A pasted image: as a layer in the open document, without a document — a new document.
    pub fn paste_image(&mut self, img: Image, name: Option<String>) {
        let name = name.unwrap_or_else(|| self.tr("layer-pasted"));
        if self.tab().is_some() {
            self.with_tab(|t| {
                t.place_image(img, &name);
            });
        } else {
            self.add_tab(DocTab::new(
                gc_core::Document::new(img),
                &format!("{name}.png"),
            ));
        }
    }

    /// "Layer → Place image…": one or several files, each a layer of its own.
    pub fn place_image_dialog(&mut self) {
        if self.tab().is_none() {
            return;
        }
        let picked = self
            .file_dialog()
            .add_filter(self.tr("dlg-images"), IMAGE_EXTENSIONS)
            .pick_files();
        for p in picked.unwrap_or_default() {
            self.place_image_path(&p);
        }
    }

    /// Add an image from a file as a layer above the selected one (centred in the document).
    pub fn place_image_path(&mut self, path: &std::path::Path) {
        match image::open(path) {
            Ok(img) => {
                let name = path
                    .file_stem()
                    .map_or_else(|| "image".into(), |n| n.to_string_lossy().to_string());
                let img = img.to_rgba8();
                self.with_tab(|t| {
                    t.place_image(img, &name);
                });
            }
            Err(e) => {
                let file = path.display().to_string();
                let text = self.i18n.tr_args(
                    "msg-open-failed",
                    &[("file", file.into()), ("err", e.to_string().into())],
                );
                self.notify(text, true);
            }
        }
    }

    /// The arrows (Shift — by 10 px) move the selected picture, text or shape with the Move
    /// tool, and the outline of the selection with a selection tool.
    fn nudge_keys(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        use gc_core::LayerKind::{Image, Path, Text};
        let movable = self.tool == Tool::Move
            && self.tab().is_some_and(|t| {
                t.selected
                    .and_then(|id| t.doc.find(id))
                    .is_some_and(|l| match l.kind {
                        Image(_) => true,
                        // The arrows step through the frames of an animation.
                        Text(_) | Path(_) => !t.is_animated() && t.video.is_none(),
                        _ => false,
                    })
            });
        let outline = matches!(
            self.tool,
            Tool::RectSelect | Tool::EllipseSelect | Tool::Lasso | Tool::MagicWand
        ) && self
            .tab()
            .is_some_and(|t| t.selection.is_some() && !t.is_animated() && t.video.is_none());
        if !movable && !outline {
            return;
        }
        let n = if ctx.input(|i| i.modifiers.shift) {
            10
        } else {
            1
        };
        for (k, dx, dy) in [
            (Key::ArrowLeft, -n, 0),
            (Key::ArrowRight, n, 0),
            (Key::ArrowUp, 0, -n),
            (Key::ArrowDown, 0, n),
        ] {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k)) {
                self.with_tab(|t| {
                    if outline {
                        t.move_selection([dx as f32, dy as f32]);
                    } else {
                        t.nudge(dx, dy);
                    }
                });
            }
        }
    }

    /// Frame logic before drawing: files, keys, render results.
    pub fn update(&mut self, ctx: &egui::Context) {
        // Back in the window: files may have been added to the resources folder by hand.
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        if focused && !self.window_focused && self.resources.dir.is_some() {
            self.reload_resources();
        }
        self.window_focused = focused;
        self.dropped_files(ctx);
        self.drop_stale_try_on();
        if let Some(t) = self.tab_mut() {
            t.note_pencil_source();
        }
        self.hotkeys(ctx);
        self.receive_video(ctx);
        self.tick_anim(ctx);
        self.receive_export();
        self.serve_ai();
        self.receive(ctx);
        self.receive_display(ctx);
        self.receive_thumbs(ctx);
        self.update_histogram(ctx);
        let renders = &self.renders;
        self.autosave.tick(&self.tabs, &|uid| {
            renders.get(&uid).and_then(|r| r.image.clone())
        });
    }

    /// Write every unsaved document for recovery and end the autosave session (the app closes).
    pub fn finish_autosave(&mut self) {
        for t in &self.tabs {
            let thumb = self.renders.get(&t.uid).and_then(|r| r.image.clone());
            self.autosave.flush(t, thumb);
        }
        self.autosave.shutdown();
    }

    /// Open an autosaved document as a new tab with unsaved changes; the entry moves to it.
    pub fn open_recovered(&mut self, e: &autosave::Entry) {
        let Some(file) = self.autosave.project_file(e) else {
            return;
        };
        match state::open_path(&file) {
            Ok((mut tab, _)) => {
                // A video document opens on its video again when the file is still there;
                // otherwise the saved frame stays as a still picture with the layers.
                if let Some(vm) = &e.meta.video
                    && vm.path.exists()
                    && let Some(tools) = self.video_tools()
                    && let Ok(mut vt) = video::open_video(tools, &vm.path, self.repaint.clone())
                {
                    vt.doc.layers = std::mem::take(&mut tab.doc.layers);
                    vt.doc.next_id = tab.doc.next_id;
                    vt.doc.anim = tab.doc.anim;
                    if let Some(v) = vt.video.as_mut() {
                        let last = v.info.frames.saturating_sub(1);
                        v.in_point = vm.in_point.min(last);
                        v.out_point = vm.out_point.clamp(v.in_point, last);
                        v.seek(vm.frame.min(last));
                    }
                    tab = vt;
                }
                tab.title = e.meta.title.clone();
                tab.path = e.meta.path.clone();
                tab.dirty = true;
                self.add_tab(tab);
                self.autosave.flush(&self.tabs[self.active], None);
                self.autosave.remove(e);
                self.recovery_thumbs.remove(&e.stem);
            }
            Err(err) => {
                let t = self.tr1("msg-recover-failed", "err", err.0);
                self.notify(t, true);
            }
        }
    }

    /// A ready display copy goes into the tab texture (pixels without smoothing: 1:1).
    fn receive_display(&mut self, ctx: &egui::Context) {
        let Some((key, img)) = self.display.poll() else {
            return;
        };
        let Some(r) = self.renders.get_mut(&key.0) else {
            return;
        };
        if r.shown_generation != key.1 {
            return;
        }
        let opts = TextureOptions {
            magnification: egui::TextureFilter::Nearest,
            minification: egui::TextureFilter::Nearest,
            wrap_mode: egui::TextureWrapMode::ClampToEdge,
            mipmap_mode: None,
        };
        let ci = color_image(&img);
        match &mut r.display {
            Some((k, t)) => {
                t.set(ci, opts);
                *k = key;
            }
            None => {
                let t = ctx.load_texture(format!("display-{}", key.0), ci, opts);
                r.display = Some((key, t));
            }
        }
    }

    /// The display copy size of the active tab in physical pixels (`None` — zoom
    /// ≥ 100 % or the display is not final yet) and a request for it.
    pub fn want_display(&mut self, ppp: f32) -> Option<display::Key> {
        let t = self.tabs.get(self.active)?;
        let k = t.view.zoom * ppp;
        let playing = t.video.as_ref().is_some_and(|v| v.playing()) || t.anim.playing();
        if k >= 1.0 || playing {
            return None;
        }
        let r = self.renders.get(&t.uid)?;
        if r.preview {
            return None;
        }
        let img = r.image.clone()?;
        let w = (img.width() as f32 * k).round().max(1.0) as u32;
        let h = (img.height() as f32 * k).round().max(1.0) as u32;
        let key = (t.uid, r.shown_generation, w, h);
        self.display.request(key, img);
        Some(key)
    }

    /// The source histogram of the active tab (recomputed when the source changed).
    fn update_histogram(&mut self, ctx: &egui::Context) {
        let key = self.tab().map(|t| (t.uid, t.source_gen));
        if self.histogram.as_ref().map(|h| h.0) != key {
            self.histogram = self
                .tab()
                .zip(key)
                .map(|(t, k)| (k, Arc::new(ui::curves::Histogram::of(&t.doc.source))));
        }
        ui::curves::set_histogram(ctx, self.histogram.as_ref().map(|h| h.1.clone()));
    }

    /// Frame logic after drawing: closing series of changes, the render request.
    pub fn after_ui(&mut self, ctx: &egui::Context) {
        self.finish_edits(ctx);
        if let Some(key) = self.tab_mut().and_then(|t| t.notice.take()) {
            let text = self.i18n.tr(key);
            self.notify(text, false);
        }
        self.save_palettes(ctx);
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

pub(crate) fn color_image(img: &Image) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    )
}

pub struct GlitchApp {
    pub shell: Shell,
    pub dock: egui_dock::DockState<ui::Panel>,
    /// The layout file (only in a real window; tests use the default one).
    layout_file: Option<PathBuf>,
    layout_saved: String,
    layout_checked: Instant,
    /// The windows over the canvas (this frame).
    windows: Vec<(egui_dock::SurfaceIndex, egui::Rect)>,
    /// Where the windows of hidden panels were.
    left_at: Vec<(ui::Panel, egui::Rect)>,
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
        let mut app = Self::with_gpu(gpu, Some(cc.egui_ctx.clone()));
        app.shell.settings_file = settings::Settings::default_file();
        let prefs = settings::Settings::load(app.shell.settings_file.as_deref());
        app.shell.toolbar = prefs.toolbar.clone().unwrap_or_default().normalized();
        app.shell.prefs = prefs.clone();
        app.shell.export.image.format = prefs.export_format;
        app.shell.export.image.scale = prefs.export_scale;
        app.shell
            .set_lang(Lang::from_code(&prefs.lang).unwrap_or_default());
        app.shell.recent = recent::Recent::load(recent::Recent::default_file());
        app.shell.recent_docs =
            recent_docs::RecentDocs::load(recent_docs::RecentDocs::default_file());
        app.shell.memory_file = memory::MemoryPrefs::default_file();
        app.shell.frame_disk_dir = memory::disk_cache_dir();
        app.shell.memory = memory::MemoryPrefs::load(app.shell.memory_file.as_deref());
        app.shell.apply_memory();
        app.shell.autosave = autosave::Autosave::open(autosave::Autosave::default_dir());
        app.shell.show_recovery = !app.shell.autosave.crashed.is_empty();
        app.shell.apply_prefs(&cc.egui_ctx);
        let res = resources::create(
            resources::beside_program(),
            palettes::config_dir().map(|d| d.join("resources")),
        );
        app.shell.resources = resources::Resources::load(res);
        app.shell.tour_file = palettes::config_dir().map(|d| d.join("tour-done"));
        if app.shell.tour_file.as_ref().is_some_and(|f| !f.exists()) {
            ui::tour::start(&mut app.shell);
        }
        app.shell.ai = ai::live::AiState::load(palettes::config_dir(), Some(cc.egui_ctx.clone()));
        app.layout_file = palettes::config_dir().map(|d| d.join("layout-v2.json"));
        if let Some(d) = app
            .layout_file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|j| ui::layout_from_json(&j))
        {
            app.layout_saved = ui::layout_to_json(&d);
            app.dock = d;
        }
        app
    }

    /// Write the layout if it changed (at most once every 2 s, not while dragging).
    fn save_layout(&mut self, ctx: &egui::Context, force: bool) {
        let Some(file) = &self.layout_file else {
            return;
        };
        if !force
            && (self.layout_checked.elapsed() < Duration::from_secs(2)
                || ctx.input(|i| i.pointer.any_down()))
        {
            return;
        }
        self.layout_checked = Instant::now();
        let json = ui::layout_with_windows(&self.dock, &self.windows);
        if json != self.layout_saved {
            if let Some(d) = file.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            if std::fs::write(file, &json).is_ok() {
                self.layout_saved = json;
            }
        }
    }

    /// Without a window (tests): an optional GPU, a context for waking.
    pub fn with_gpu(gpu: Option<Arc<gc_gpu::Gpu>>, ctx: Option<egui::Context>) -> Self {
        Self {
            shell: Shell::new(gpu, ctx),
            dock: ui::default_dock(),
            layout_file: None,
            layout_saved: String::new(),
            layout_checked: Instant::now(),
            windows: Vec::new(),
            left_at: Vec::new(),
        }
    }

    /// One UI frame (shared by eframe and tests).
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && !self.shell.allow_quit() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        self.shell.update(&ctx);
        ui::show(ui, &mut self.shell, &mut self.dock);
        if let Some(w) = self.shell.workspace.take() {
            self.dock = w.dock();
            self.shell.solo = None;
            self.shell.prefs.bars = Default::default();
            self.shell.save_prefs();
        }
        if let Some(p) = self.shell.focus_panel.take() {
            ui::ensure_panel(&mut self.dock, p);
            ui::focus_panel(&mut self.dock, p);
        }
        self.windows = ui::panels::windows(&self.dock, &ctx);
        let canvas = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("canvas-rect")));
        let canvas = canvas.unwrap_or_else(|| ctx.content_rect());
        if let Some(p) = self.shell.toggle_panel.take() {
            if let Some(t) = self.dock.find_tab(&p) {
                // A window comes back where it was.
                self.left_at.retain(|x| x.0 != p);
                let w = self.windows.iter().find(|x| x.0 == t.surface);
                self.left_at.extend(w.map(|x| (p, x.1)));
                ui::close_panel(&mut self.dock, p);
            } else if let Some(&(_, r)) = self.left_at.iter().find(|x| x.0 == p) {
                ui::panels::pin(&mut self.dock, p, canvas, Some(r));
            } else {
                ui::ensure_panel(&mut self.dock, p);
            }
        }
        if let Some(p) = self.shell.pin_panel.take() {
            self.left_at.retain(|x| x.0 != p);
            if ui::panels::is_floating(&self.dock, p) {
                ui::panels::unpin(&mut self.dock, p);
            } else {
                ui::panels::pin(&mut self.dock, p, canvas, None);
            }
        }
        let (pointer, down) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        ui::panels::tidy(&mut self.dock, canvas, pointer);
        if let Some(d) = &mut self.shell.tab_drag {
            if d.window.is_none() && down {
                d.begin(&self.dock, &self.windows);
            } else if !down {
                if let Some(p) = pointer {
                    d.end(&mut self.dock, p);
                }
                self.shell.tab_drag = None;
            }
        }
        self.save_layout(&ctx, false);
        self.shell.after_ui(&ctx);
    }
}

impl eframe::App for GlitchApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }

    fn on_exit(&mut self) {
        let ctx = egui::Context::default();
        self.save_layout(&ctx, true);
        self.shell.finish_autosave();
    }
}

#[cfg(test)]
mod undo_tests {
    use super::*;

    #[test]
    fn frames_go_to_a_folder_without_files() {
        let d = std::env::temp_dir().join(format!("gc-frames-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(fresh_folder(&d, "a-frames"), d.join("a-frames"));
        std::fs::create_dir_all(d.join("a-frames")).unwrap();
        assert_eq!(
            fresh_folder(&d, "a-frames"),
            d.join("a-frames"),
            "empty is fine"
        );
        std::fs::write(d.join("a-frames").join("frame_0001.png"), b"x").unwrap();
        assert_eq!(fresh_folder(&d, "a-frames"), d.join("a-frames-2"));
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn undo_takes_back_the_effect_being_tried_on_first() {
        let mut s = Shell::new(None, None);
        let img = gc_core::Image::from_pixel(16, 12, image::Rgba([90, 120, 150, 255]));
        let mut tab = DocTab::new(gc_core::Document::new(img), "x.png");
        tab.add_effect("atkinson");
        s.add_tab(tab);
        let n = |s: &Shell| s.tab().unwrap().doc.layers.len();
        let fx = || state::Addition::Effect("halftone".into());
        s.set_try_on("fx/halftone", "Halftone".into(), fx());
        assert!(s.can_undo());
        s.undo();
        assert!(s.try_on.is_none());
        assert_eq!(n(&s), 1, "the older change stays");
        s.set_try_on("fx/halftone", "Halftone".into(), fx());
        s.apply_try_on();
        assert_eq!(n(&s), 2);
        s.undo();
        assert_eq!(n(&s), 1, "an applied effect is undone like any change");
        s.undo();
        assert_eq!(n(&s), 0);
        assert!(!s.can_undo());
    }
}

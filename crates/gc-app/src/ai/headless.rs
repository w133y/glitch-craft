//! Фоновий режим: документи в пам'яті, рендер на CPU, без вікна.
use super::engine::{Host, VideoJob};
use crate::i18n::{I18n, Lang};
use crate::state::DocTab;
use gc_algos::{Accel, Rendered, Renderer};
use gc_core::Document;
use gc_palette::Palette;
use std::sync::Arc;

pub struct HeadlessHost {
    pub tabs: Vec<DocTab>,
    pub active: usize,
    renderer: Renderer,
    i18n: I18n,
    custom: Vec<Palette>,
    videos: Vec<VideoJob>,
}

impl HeadlessHost {
    /// `palette_dir` — тека власних палітр користувача (`None` — лише вбудовані).
    pub fn new(palette_dir: Option<std::path::PathBuf>) -> Self {
        let lib = crate::palettes::Library::load(palette_dir);
        Self {
            tabs: Vec::new(),
            active: 0,
            renderer: Renderer::new(512 << 20),
            i18n: I18n::new(Lang::En),
            custom: lib.custom.into_iter().map(|c| c.palette).collect(),
            videos: Vec::new(),
        }
    }
}

impl Host for HeadlessHost {
    fn tabs(&mut self) -> &mut Vec<DocTab> {
        &mut self.tabs
    }
    fn active(&mut self) -> &mut usize {
        &mut self.active
    }
    fn mode(&self) -> &'static str {
        "headless"
    }
    fn render(&mut self, doc: &Document) -> Rendered {
        self.renderer.render(doc)
    }
    fn accel(&self) -> Option<Arc<dyn Accel>> {
        None
    }
    fn palettes(&self) -> Vec<Palette> {
        gc_palette::builtin()
            .iter()
            .cloned()
            .chain(self.custom.iter().cloned())
            .collect()
    }
    fn i18n(&self) -> &I18n {
        &self.i18n
    }
    fn videos(&mut self) -> &mut Vec<VideoJob> {
        &mut self.videos
    }
}

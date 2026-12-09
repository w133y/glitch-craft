//! Стан застосунку без UI: документи, вибір, дії над шарами через історію, відкриття/збереження.
use crate::canvas::View;
use crate::mask_paint::{Brush, Stroke};
use crate::selection::Selection;
use gc_core::history::{AddLayer, Command, History, MaskPatch, MoveLayer, ReplaceLayer};
use gc_core::{
    Adjustments, Document, EffectInstance, Layer, LayerId, LayerKind, doc::reassign_ids, project,
};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const HISTORY_LIMIT: usize = 100;

/// Ключ перекладу для мітки кроку історії ("Add layer" → "hist-add-layer").
pub fn history_key(label: &str) -> String {
    format!("hist-{}", label.to_lowercase().replace(' ', "-"))
}

/// Серія змін одного шару (напр. перетягування повзунка) як один крок історії.
#[derive(Default)]
pub struct EditSession {
    snapshot: Option<Layer>,
    label: &'static str,
}

impl EditSession {
    pub fn is_open(&self) -> bool {
        self.snapshot.is_some()
    }
}

pub struct DocTab {
    /// Унікальний у межах процесу ідентифікатор вкладки.
    pub uid: u64,
    pub doc: Document,
    pub history: History,
    /// Файл проєкту `.gcraft`, якщо збережено/відкрито.
    pub path: Option<PathBuf>,
    pub title: String,
    pub dirty: bool,
    /// Основний вибраний шар (його властивості показуються).
    pub selected: Option<LayerId>,
    /// Додатково вибрані шари (Ctrl / Shift); без `selected`.
    pub extra: BTreeSet<LayerId>,
    /// Згорнуті групи в панелі шарів.
    pub collapsed: HashSet<LayerId>,
    /// Ключ перекладу пояснення для рядка стану (напр. «шар заблоковано»).
    pub notice: Option<&'static str>,
    pub view: View,
    /// Збільшується при кожній зміні документа (для фонового рендеру).
    pub generation: u64,
    /// Збільшується при зміні джерела (кадр відео).
    pub source_gen: u64,
    /// Скільки разів `generation` росло лише від кадру відтворення (анімація, відео), а не
    /// від правки: різниця — «покоління правок» (див. `edits`).
    frames: u64,
    pub edit: EditSession,
    /// Активне виділення (область для наступного ефекту / маски).
    pub selection: Option<Selection>,
    /// Штрих кисті маски, що триває: (шар, штрих, маска створена цим штрихом — знімок шару без неї).
    stroke: Option<(LayerId, Stroke, Option<Layer>)>,
    /// Відео-джерело: `doc.source` — поточний кадр.
    pub video: Option<crate::video::VideoTab>,
    /// Зменшений кадр відтворення (проксі), що замінює `doc.source` у рендері.
    pub proxy: Option<std::sync::Arc<gc_core::Image>>,
    /// Відтворення анімації фото.
    pub anim: crate::anim::AnimPlayer,
}

impl DocTab {
    pub fn new(doc: Document, title: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            uid: NEXT.fetch_add(1, Ordering::Relaxed),
            doc,
            history: History::new(HISTORY_LIMIT),
            path: None,
            title: title.into(),
            dirty: false,
            selected: None,
            extra: BTreeSet::new(),
            collapsed: HashSet::new(),
            notice: None,
            view: View::default(),
            generation: 1,
            source_gen: 1,
            frames: 0,
            edit: EditSession::default(),
            selection: None,
            stroke: None,
            video: None,
            proxy: None,
            anim: Default::default(),
        }
    }

    /// Позначити документ зміненим.
    pub fn changed(&mut self) {
        self.dirty = true;
        self.generation += 1;
    }

    /// Покоління без змін кадру відтворення: росте лише від правок документа. Примірка
    /// прив'язана до нього, тож відтворення її не скасовує.
    pub fn edits(&self) -> u64 {
        self.generation - self.frames
    }

    /// Показано інший кадр (анімації чи відео): перерендерити, але це не правка.
    fn new_frame(&mut self) {
        self.generation += 1;
        self.frames += 1;
    }

    /// Наступний кадр відтворення анімації фото.
    pub fn advance_anim(&mut self, k: u32) {
        if self.anim.frame != k {
            self.anim.frame = k;
            self.new_frame();
        }
    }

    /// Новий кадр відео як джерело документа.
    pub fn set_video_frame(&mut self, img: impl Into<gc_core::Shared<gc_core::Image>>) {
        self.set_source(img);
        self.frames += 1;
    }

    /// Змінилося джерело (кадр відео): перерендерити без позначки «не збережено».
    /// Фото з анімованими шарами (у відео анімація не застосовується).
    pub fn is_animated(&self) -> bool {
        self.video.is_none() && gc_algos::anim::is_animated(&self.doc)
    }

    /// Документ на поточному кадрі анімації (без анімації — сам документ).
    pub fn doc_now(&self) -> Document {
        let mut d = self.doc.clone();
        if self.is_animated() {
            gc_algos::anim::apply_frame(&mut d.layers, d.anim, self.anim.frame);
        }
        d
    }

    /// Показати кадр анімації `k`.
    pub fn seek_anim(&mut self, k: u32) {
        let a = self.doc.anim;
        let before = self.anim.frame;
        self.anim.seek(&a, k);
        if self.anim.frame != before {
            self.new_frame();
        }
    }

    /// Змінити тривалість / частоту кадрів (крок історії).
    pub fn set_animation(&mut self, a: gc_core::Animation) -> bool {
        if a == self.doc.anim {
            return false;
        }
        let ok = self.push(Box::new(gc_core::history::SetAnimation(a)));
        let k = self.anim.frame % self.doc.anim.frames();
        self.seek_anim(k);
        ok
    }

    pub fn set_source(&mut self, img: impl Into<gc_core::Shared<gc_core::Image>>) {
        self.doc.source = img.into();
        self.proxy = None;
        self.generation += 1;
        self.source_gen += 1;
    }

    /// Показати зменшений кадр відтворення (джерело документа лишається попереднім).
    pub fn set_proxy(&mut self, img: std::sync::Arc<gc_core::Image>) {
        self.proxy = Some(img);
        self.new_frame();
        self.source_gen += 1;
    }

    pub(crate) fn fix_selection(&mut self) {
        // Вибраного шару немає (видалено / ще не було) — вибрати верхній.
        if self.selected.is_none_or(|id| self.doc.find(id).is_none()) {
            self.selected = self.doc.layers.last().map(|l| l.id);
        }
        let (doc, sel) = (&self.doc, self.selected);
        self.extra
            .retain(|&id| Some(id) != sel && doc.find(id).is_some());
    }

    /// Виконати команду з записом в історію.
    pub fn push(&mut self, cmd: Box<dyn Command>) -> bool {
        self.commit_edit();
        let ok = self.history.push(cmd, &mut self.doc).is_ok();
        if ok {
            self.changed();
            self.fix_selection();
        }
        ok
    }

    pub fn undo(&mut self) {
        self.commit_edit();
        let dims = (self.doc.width, self.doc.height);
        let src = self.doc.source.clone();
        if self.history.undo(&mut self.doc).unwrap_or(false) {
            self.changed();
            self.fix_selection();
            self.refit_if_resized(dims);
            self.source_swapped(&src);
        }
    }

    pub fn redo(&mut self) {
        self.commit_edit();
        let dims = (self.doc.width, self.doc.height);
        let src = self.doc.source.clone();
        if self.history.redo(&mut self.doc).unwrap_or(false) {
            self.changed();
            self.fix_selection();
            self.refit_if_resized(dims);
            self.source_swapped(&src);
        }
    }

    pub fn jump(&mut self, n: usize) {
        self.commit_edit();
        let dims = (self.doc.width, self.doc.height);
        let src = self.doc.source.clone();
        if self.history.jump(n, &mut self.doc).is_ok() {
            self.changed();
            self.fix_selection();
            self.refit_if_resized(dims);
            self.source_swapped(&src);
        }
    }

    /// Розмір документа змінився (трансформація / її скасування) — вписати заново.
    fn refit_if_resized(&mut self, before: (u32, u32)) {
        if before != (self.doc.width, self.doc.height) {
            self.view.fit_pending = true;
            self.selection = None;
        }
    }

    /// Фото замінив крок історії (трансформація, її скасування) — оновити кеші, що від
    /// нього залежать (оригінал для порівняння, гістограма, мініатюри шарів).
    fn source_swapped(&mut self, before: &gc_core::Shared<gc_core::Image>) {
        if !gc_core::Shared::ptr_eq(before, &self.doc.source) {
            self.source_gen += 1;
        }
    }

    /// Повернути, віддзеркалити, обрізати чи змінити розмір документа (один крок історії).
    /// Для відео недоступно: кадри приходять у вихідному розмірі.
    pub fn transform(&mut self, t: gc_core::transform::Transform, label: &str) -> bool {
        self.transform_chain(&[t], label)
    }

    /// Кілька трансформацій поспіль одним кроком історії (кадрування з нахилом).
    pub fn transform_chain(&mut self, ts: &[gc_core::transform::Transform], label: &str) -> bool {
        if self.video.is_some() || ts.is_empty() {
            return false;
        }
        self.commit_edit();
        let dims = (self.doc.width, self.doc.height);
        let src = self.doc.source.clone();
        let mut doc = self.doc.transformed(ts[0]);
        for &t in &ts[1..] {
            doc = doc.transformed(t);
        }
        let ok = self.push(Box::new(gc_core::transform::ReplaceDocument {
            doc,
            label: label.into(),
        }));
        if ok {
            self.refit_if_resized(dims);
            self.source_swapped(&src);
            self.view.fit_pending = true;
        }
        ok
    }

    /// Нове виділення: замінити наявне, додати до нього чи відняти.
    pub fn set_selection(&mut self, sel: Selection, op: crate::selection::SelOp) {
        let (w, h) = (self.doc.width, self.doc.height);
        self.selection = Selection::combine(self.selection.as_ref(), op, sel, w, h);
    }

    /// Межі виділення (x, y, ширина, висота) у пікселях документа.
    pub fn selection_bounds(&self) -> Option<(u32, u32, u32, u32)> {
        let m = self
            .selection
            .as_ref()?
            .mask(self.doc.width, self.doc.height);
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..m.height {
            for x in 0..m.width {
                if m.get(x, y) > 127 {
                    (x0, y0) = (x0.min(x), y0.min(y));
                    (x1, y1) = (x1.max(x), y1.max(y));
                }
            }
        }
        (x0 <= x1).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
    }

    /// Викликати перед живою зміною шару `id` з UI: перший виклик серії запам'ятовує стан
    /// шару до змін (один знімок на серію, без клонування на кожному кадрі).
    pub fn begin_edit(&mut self, id: LayerId) {
        self.begin_edit_as(id, "Edit");
    }

    /// Як `begin_edit`, з власною міткою кроку історії.
    pub fn begin_edit_as(&mut self, id: LayerId, label: &'static str) {
        if self
            .edit
            .snapshot
            .as_ref()
            .is_some_and(|s| s.id != id || self.edit.label != label)
        {
            self.commit_edit();
        }
        if self.edit.snapshot.is_none() {
            self.edit.snapshot = self.doc.find(id).cloned();
            self.edit.label = label;
        }
        self.changed();
    }

    /// Завершити серію змін: один крок історії (якщо шар справді змінився).
    pub fn commit_edit(&mut self) {
        let Some(before) = self.edit.snapshot.take() else {
            return;
        };
        if self.doc.find(before.id).is_some_and(|now| *now != before) {
            self.history
                .record(Box::new(ReplaceLayer::new(before, self.edit.label)));
        }
    }

    /// Батьківська група й позиція для вставки нового шару: над вибраним або нагорі.
    pub(crate) fn insert_point(&self) -> (Option<LayerId>, usize) {
        match self.selected.and_then(|id| self.doc.locate(id)) {
            Some((parent, i)) => (parent, i + 1),
            None => (None, self.doc.layers.len()),
        }
    }

    pub fn add_layer(&mut self, kind: LayerKind, name: &str) -> LayerId {
        self.add_layer_masked(kind, name, None)
    }

    /// Новий шар над вибраним (маска входить у команду історії).
    pub fn add_layer_masked(
        &mut self,
        kind: LayerKind,
        name: &str,
        mask: Option<gc_core::Mask>,
    ) -> LayerId {
        let id = self.doc.alloc_id();
        let (parent, index) = self.insert_point();
        let mut layer = Layer::new(id, name, kind);
        layer.mask = mask;
        self.push(Box::new(AddLayer::new(parent, index, layer)));
        self.selected = Some(id);
        id
    }

    pub fn add_effect(&mut self, algo_id: &str) -> LayerId {
        self.add_effect_masked(algo_id, None)
    }

    fn add_effect_masked(&mut self, algo_id: &str, mask: Option<gc_core::Mask>) -> LayerId {
        let name = gc_algos::get(algo_id).map_or(algo_id, |e| e.meta().name);
        let mut inst = EffectInstance::new(algo_id);
        inst.params = default_params(algo_id);
        self.add_layer_masked(LayerKind::Effect(Box::new(inst)), name, mask)
    }

    /// Додати ефект новим шаром над вибраним (з виділенням — лише в цій області).
    /// Наявні шари ніколи не замінюються; алгоритм міняється лише явно (`replace_algorithm`).
    pub fn apply_effect(&mut self, algo_id: &str) -> LayerId {
        self.apply_addition(&Addition::Effect(algo_id.into()))
    }

    /// Додати готові шари (пресет) групою над вибраним; з виділенням — група отримує маску.
    pub fn add_group(&mut self, name: &str, layers: Vec<Layer>) -> LayerId {
        self.apply_addition(&Addition::Group {
            name: name.into(),
            layers,
        })
    }

    /// Застосувати добавку: один крок історії; виділення стає маскою й знімається.
    pub fn apply_addition(&mut self, a: &Addition) -> LayerId {
        if let Addition::Style(st) = a {
            let id = self.selected.unwrap_or_default();
            self.set_style(id, Some((**st).clone()));
            return id;
        }
        let layer = make_addition(a, self.selection.as_ref(), &mut self.doc);
        let id = layer.id;
        let (parent, index) = self.insert_point();
        self.push(Box::new(AddLayer::new(parent, index, layer)));
        self.selected = Some(id);
        self.selection = None;
        id
    }

    /// Копія документа з добавкою — для примірки (історія й документ не змінюються).
    pub fn preview_addition(&self, a: &Addition) -> Document {
        let mut doc = self.doc.clone();
        if let Addition::Style(st) = a {
            if let Some(l) = self.selected.and_then(|id| doc.find_mut(id)) {
                l.style = Some(st.clone());
            }
            return doc;
        }
        let layer = make_addition(a, self.selection.as_ref(), &mut doc);
        let (parent, index) = self.insert_point();
        let _ = AddLayer::new(parent, index, layer).apply(&mut doc);
        doc
    }

    fn replace_selected(&mut self, label: &str, f: impl FnOnce(&mut Layer, &Document)) -> bool {
        let Some(id) = self.selected else {
            return false;
        };
        if self.check_locked(id) {
            return false;
        }
        let Some(mut layer) = self.doc.find(id).cloned() else {
            return false;
        };
        f(&mut layer, &self.doc);
        self.push(Box::new(ReplaceLayer::new(layer, label)))
    }

    /// Палітра вибраного шару-ефекту (один крок історії).
    pub fn set_effect_palette(&mut self, p: &gc_palette::Palette) -> bool {
        let is_effect = self
            .selected
            .and_then(|id| self.doc.find(id))
            .is_some_and(|l| matches!(l.kind, LayerKind::Effect(_)));
        is_effect
            && self.replace_selected("Palette", |l, _| {
                if let LayerKind::Effect(e) = &mut l.kind {
                    e.palette = p.clone();
                }
            })
    }

    /// Маска вибраного шару з поточного виділення.
    pub fn mask_from_selection(&mut self) {
        let Some(sel) = self.selection.clone() else {
            return;
        };
        if self.replace_selected("Mask", |l, d| l.mask = Some(sel.mask(d.width, d.height))) {
            self.selection = None;
        }
    }

    pub fn invert_mask(&mut self) {
        let has = self
            .selected
            .and_then(|id| self.doc.find(id))
            .is_some_and(|l| l.mask.is_some());
        if has {
            self.replace_selected("Invert mask", |l, _| {
                if let Some(m) = &mut l.mask {
                    m.data.iter_mut().for_each(|v| *v = 255 - *v);
                }
            });
        }
    }

    pub fn remove_mask(&mut self) {
        let has = self
            .selected
            .and_then(|id| self.doc.find(id))
            .is_some_and(|l| l.mask.is_some());
        if has {
            self.replace_selected("Delete mask", |l, _| l.mask = None);
        }
    }

    /// Почати штрих по масці вибраного шару: `reveal` — кисть (показати ефект), інакше гумка.
    /// Шар без маски отримує нову: для кисті — порожню (ефект лише там, де малюють), для гумки — повну.
    pub fn begin_stroke(&mut self, reveal: bool, brush: Brush) -> bool {
        self.commit_edit();
        self.end_stroke();
        let Some(id) = self.selected else {
            return false;
        };
        if self.check_locked(id) {
            return false;
        }
        let (w, h) = (self.doc.width, self.doc.height);
        let Some(layer) = self.doc.find_mut(id) else {
            return false;
        };
        let created = if layer.mask.is_none() {
            let snapshot = layer.clone();
            layer.mask = Some(gc_core::Mask::filled(w, h, if reveal { 0 } else { 255 }));
            Some(snapshot)
        } else {
            None
        };
        let mask = layer.mask.as_ref().expect("mask");
        let clip = self.selection.as_ref().map(|s| s.mask(w, h));
        let stroke = Stroke::new(mask, if reveal { 255 } else { 0 }, brush).with_clip(clip);
        self.stroke = Some((id, stroke, created));
        self.changed();
        true
    }

    pub fn stroke_to(&mut self, p: [f32; 2]) {
        let Some((id, stroke, _)) = &mut self.stroke else {
            return;
        };
        if let Some(m) = self.doc.find_mut(*id).and_then(|l| l.mask.as_mut()) {
            stroke.to(m, p);
            self.changed();
        }
    }

    pub fn stroking(&self) -> bool {
        self.stroke.is_some()
    }

    /// Завершити штрих: один крок історії.
    pub fn end_stroke(&mut self) {
        let Some((id, stroke, created)) = self.stroke.take() else {
            return;
        };
        if let Some(before_layer) = created {
            self.history
                .record(Box::new(ReplaceLayer::new(before_layer, "Paint mask")));
        } else if let Some(after) = self.doc.find(id).and_then(|l| l.mask.as_ref()) {
            let patch = MaskPatch::diff(id, &stroke.before, after);
            if !patch.tiles.is_empty() {
                self.history.record(Box::new(patch));
            }
        }
    }

    pub fn add_adjustment(&mut self, name: &str) -> LayerId {
        self.add_layer(LayerKind::Adjustment(Adjustments::default()), name)
    }

    /// Інструмент лінзи: шар корекції з готовим розподілом (один крок історії).
    pub fn add_lens_tool(&mut self, tool: crate::ui::falloff::LensTool, name: &str) -> LayerId {
        let (adj, falloff) = tool.layer();
        let id = self.doc.alloc_id();
        let (parent, index) = self.insert_point();
        let mut layer = Layer::new(id, name, LayerKind::Adjustment(adj));
        layer.falloff = Some(falloff);
        self.push(Box::new(AddLayer::new(parent, index, layer)));
        self.selected = Some(id);
        id
    }

    /// Підняти (`up = true`) або опустити вибраний шар серед сусідів.
    pub fn move_selected(&mut self, up: bool) {
        let Some(id) = self.selected else { return };
        if self.check_locked(id) {
            return;
        }
        let Some((parent, index)) = self.doc.locate(id) else {
            return;
        };
        let len = match parent {
            None => self.doc.layers.len(),
            Some(p) => self
                .doc
                .find(p)
                .and_then(|l| l.children())
                .map_or(0, |c| c.len()),
        };
        let to = if up { index + 1 } else { index.wrapping_sub(1) };
        if to < len {
            self.push(Box::new(MoveLayer::new(id, parent, to)));
        }
    }

    /// Замінити алгоритм вибраного шару-ефекту (параметри — за замовчуванням нового алгоритму).
    pub fn replace_algorithm(&mut self, algo_id: &str) {
        let Some(id) = self.selected else { return };
        if self.check_locked(id) {
            return;
        }
        let Some(mut layer) = self.doc.find(id).cloned() else {
            return;
        };
        let LayerKind::Effect(e) = &mut layer.kind else {
            return;
        };
        let old_name = gc_algos::get(&e.algo_id).map(|x| x.meta().name);
        let new_name = gc_algos::get(algo_id).map_or(algo_id, |x| x.meta().name);
        if old_name == Some(layer.name.as_str()) {
            layer.name = new_name.into();
        }
        e.algo_id = algo_id.into();
        e.params = default_params(algo_id);
        self.push(Box::new(ReplaceLayer::new(layer, "Replace algo")));
    }
}

/// Повний набір параметрів ефекту зі значеннями за замовчуванням.
pub fn default_params(algo_id: &str) -> gc_core::params::ParamMap {
    gc_algos::get(algo_id).map_or_else(Default::default, |e| {
        gc_core::params::sanitize(e.meta().controls, &Default::default())
    })
}

#[derive(Debug)]
pub struct OpenError(pub String);

/// Відкрити зображення або проєкт `.gcraft`. Повертає вкладку й попередження.
/// Що додає галерея ефектів / пресетів.
#[derive(Clone, Debug, PartialEq)]
pub enum Addition {
    Effect(String),
    Group {
        name: String,
        layers: Vec<Layer>,
    },
    /// Стиль для вибраного шару (не новий шар).
    Style(Box<gc_core::LayerStyle>),
}

/// Шар добавки з новими id у `doc` і маскою з виділення.
fn make_addition(a: &Addition, selection: Option<&Selection>, doc: &mut Document) -> Layer {
    let mut layer = match a {
        Addition::Effect(algo) => {
            let id = doc.alloc_id();
            let name = gc_algos::get(algo).map_or(algo.as_str(), |e| e.meta().name);
            let mut inst = EffectInstance::new(algo);
            inst.params = default_params(algo);
            Layer::new(id, name, LayerKind::Effect(Box::new(inst)))
        }
        Addition::Group { name, layers } => {
            let mut layers = layers.clone();
            let mut next = doc.next_id;
            reassign_ids(&mut layers, &mut || {
                next += 1;
                next - 1
            });
            doc.next_id = next;
            let id = doc.alloc_id();
            Layer::new(id, name, LayerKind::Group { children: layers })
        }
        Addition::Style(_) => unreachable!("a style is applied to the selected layer"),
    };
    layer.mask = selection.map(|s| s.mask(doc.width, doc.height));
    layer
}

pub fn open_path(path: &Path) -> Result<(DocTab, Vec<String>), OpenError> {
    let title = path
        .file_name()
        .map_or_else(|| "untitled".into(), |n| n.to_string_lossy().to_string());
    let is_project = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gcraft"));
    if is_project {
        let f = std::fs::File::open(path).map_err(|e| OpenError(e.to_string()))?;
        let (mut doc, mut warnings) =
            project::load(std::io::BufReader::new(f)).map_err(|e| OpenError(e.to_string()))?;
        warnings.extend(gc_algos::sanitize_layers(&mut doc.layers));
        let mut tab = DocTab::new(doc, &title);
        tab.path = Some(path.to_path_buf());
        tab.selected = tab.doc.layers.last().map(|l| l.id);
        Ok((tab, warnings))
    } else {
        let img = image::open(path)
            .map_err(|e| OpenError(e.to_string()))?
            .to_rgba8();
        Ok((DocTab::new(Document::new(img), &title), Vec::new()))
    }
}

pub fn save_project(tab: &mut DocTab, path: &Path) -> Result<(), String> {
    tab.commit_edit();
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    project::save(&tab.doc, std::io::BufWriter::new(f)).map_err(|e| e.to_string())?;
    tab.path = Some(path.to_path_buf());
    tab.title = path
        .file_name()
        .map_or_else(|| tab.title.clone(), |n| n.to_string_lossy().to_string());
    tab.dirty = false;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gc_core::Image;

    fn tab() -> DocTab {
        DocTab::new(Document::new(Image::new(8, 8)), "t")
    }

    #[test]
    fn layer_actions_and_undo() {
        let mut t = tab();
        let a = t.add_effect("atkinson");
        let b = t.add_adjustment("adj");
        assert_eq!(
            t.doc.layers.iter().map(|l| l.id).collect::<Vec<_>>(),
            [a, b]
        );
        assert_eq!(t.doc.layers[0].name, "Atkinson");
        t.selected = Some(a);
        t.move_selected(true);
        assert_eq!(t.doc.layers[1].id, a);
        t.duplicate_targets("copy");
        assert_eq!(t.doc.layers.len(), 3);
        assert_eq!(t.doc.layers[2].name, "Atkinson copy");
        let dup = t.selected.unwrap();
        assert!(dup != a && dup != b);
        t.group_targets("G");
        assert_eq!(t.doc.layers[2].children().unwrap()[0].id, dup);
        t.delete_targets();
        assert_eq!(t.doc.layers.len(), 2);
        assert!(t.selected.is_some());
        let labels = t.history.labels();
        assert_eq!(labels.len(), 6, "{labels:?}");
        for _ in 0..6 {
            t.undo();
        }
        assert!(t.doc.layers.is_empty());
        for _ in 0..6 {
            t.redo();
        }
        assert_eq!(t.doc.layers.len(), 2);
    }

    #[test]
    fn edit_session_merges_drag_into_one_step() {
        let mut t = tab();
        let id = t.add_effect("atkinson");
        let steps = t.history.position();
        for i in 0..10 {
            t.begin_edit(id);
            t.doc.find_mut(id).unwrap().opacity = i as f32 / 10.0;
        }
        assert!(t.edit.is_open());
        t.commit_edit();
        assert_eq!(t.history.position(), steps + 1);
        assert_eq!(t.history.labels().last().unwrap(), "Edit");
        t.undo();
        assert_eq!(t.doc.find(id).unwrap().opacity, 1.0);
        // Зміна, повернута до вихідного стану, не створює кроку.
        t.begin_edit(id);
        t.commit_edit();
        assert_eq!(t.history.position(), steps);
    }

    #[test]
    fn replace_algorithm_keeps_custom_names() {
        let mut t = tab();
        let id = t.add_effect("atkinson");
        t.replace_algorithm("stucki");
        assert_eq!(t.doc.find(id).unwrap().name, "Stucki");
        t.doc.find_mut(id).unwrap().name = "Mine".into();
        t.replace_algorithm("burkes");
        assert_eq!(t.doc.find(id).unwrap().name, "Mine");
    }

    #[test]
    fn open_save_round_trip_and_errors() {
        let dir = std::env::temp_dir().join(format!("gc-app-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("a.png");
        Image::from_pixel(5, 4, image::Rgba([9, 8, 7, 255]))
            .save(&png)
            .unwrap();
        let (mut t, w) = open_path(&png).unwrap();
        assert!(w.is_empty());
        assert_eq!((t.doc.width, t.title.as_str()), (5, "a.png"));
        t.add_effect("bayer-matrix");
        assert!(t.dirty);
        let proj = dir.join("a.gcraft");
        save_project(&mut t, &proj).unwrap();
        assert!(!t.dirty);
        let (back, _) = open_path(&proj).unwrap();
        assert_eq!(back.doc, t.doc);
        let bad = dir.join("bad.png");
        std::fs::write(&bad, b"not an image").unwrap();
        assert!(open_path(&bad).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn selection_applies_effect_to_area_and_masks_undo() {
        use crate::selection::{Selection, Shape};
        let mut t = DocTab::new(Document::new(Image::new(40, 30)), "t");
        t.selection = Some(Selection::new(
            Shape::Rect {
                a: [0.0, 0.0],
                b: [20.0, 30.0],
            },
            0.0,
        ));
        t.apply_effect("atkinson");
        assert!(t.selection.is_none());
        let id = t.selected.unwrap();
        // Маска переживає undo/redo додавання шару.
        t.undo();
        t.redo();
        assert!(t.doc.find(id).unwrap().mask.is_some());
        let m = t.doc.find(id).unwrap().mask.clone().unwrap();
        assert_eq!((m.get(5, 5), m.get(30, 5)), (255, 0));
        // Наступний ефект без виділення — новий шар без маски; перший не змінюється.
        let second = t.apply_effect("bayer-matrix");
        assert_eq!(t.doc.layers.len(), 2);
        assert!(t.doc.find(second).unwrap().mask.is_none());
        assert!(t.doc.find(id).unwrap().mask.is_some());
        t.selected = Some(id);
        t.invert_mask();
        assert_eq!(t.doc.find(id).unwrap().mask.as_ref().unwrap().get(5, 5), 0);
        t.undo();
        assert_eq!(
            t.doc.find(id).unwrap().mask.as_ref().unwrap().get(5, 5),
            255
        );
        t.remove_mask();
        assert!(t.doc.find(id).unwrap().mask.is_none());
        t.undo();
        assert!(t.doc.find(id).unwrap().mask.is_some());
    }

    #[test]
    fn strokes_are_single_history_steps() {
        let mut t = DocTab::new(Document::new(Image::new(64, 64)), "t");
        let id = t.add_effect("atkinson");
        let steps = t.history.position();
        let b = Brush {
            radius: 4.0,
            hardness: 1.0,
            flow: 1.0,
        };
        // Перший штрих кистю створює порожню маску й малює.
        assert!(t.begin_stroke(true, b));
        for x in 5..30 {
            t.stroke_to([x as f32, 10.0]);
        }
        t.end_stroke();
        assert_eq!(t.history.position(), steps + 1);
        let m = t.doc.find(id).unwrap().mask.clone().unwrap();
        assert_eq!((m.get(10, 10), m.get(50, 50)), (255, 0));
        // Другий штрих гумкою — MaskPatch.
        t.begin_stroke(false, b);
        t.stroke_to([10.0, 10.0]);
        t.end_stroke();
        assert_eq!(t.history.position(), steps + 2);
        assert_eq!(
            t.doc.find(id).unwrap().mask.as_ref().unwrap().get(10, 10),
            0
        );
        t.undo();
        assert_eq!(
            t.doc.find(id).unwrap().mask.as_ref().unwrap().get(10, 10),
            255
        );
        t.undo();
        assert!(t.doc.find(id).unwrap().mask.is_none());
    }

    #[test]
    fn preset_group_gets_fresh_ids_and_selection_mask() {
        use crate::selection::{Selection, Shape};
        let mut t = tab();
        let a = t.add_effect("atkinson");
        let layers = vec![t.doc.find(a).unwrap().clone()];
        t.selection = Some(Selection::new(
            Shape::Ellipse {
                a: [0.0, 0.0],
                b: [8.0, 8.0],
            },
            0.0,
        ));
        let g = t.add_group("Preset", layers);
        let group = t.doc.find(g).unwrap();
        assert!(group.mask.is_some());
        assert_ne!(group.children().unwrap()[0].id, a);
        t.undo();
        assert!(t.doc.find(g).is_none());
    }

    #[test]
    fn transforms_are_single_steps_and_refit() {
        use crate::selection::{Selection, Shape};
        use gc_core::transform::Transform;
        let mut t = DocTab::new(Document::new(Image::new(40, 30)), "t");
        t.add_effect("atkinson");
        let steps = t.history.position();
        t.view.fit_pending = false;
        assert!(t.transform(Transform::Rot90, "Rotate"));
        assert_eq!((t.doc.width, t.doc.height), (30, 40));
        assert!(t.view.fit_pending);
        assert_eq!(t.history.position(), steps + 1);
        t.undo();
        assert_eq!((t.doc.width, t.doc.height), (40, 30));
        assert_eq!(t.doc.layers.len(), 1);
        // Обрізання по межах виділення.
        t.selection = Some(Selection::new(
            Shape::Rect {
                a: [5.0, 4.0],
                b: [25.0, 14.0],
            },
            0.0,
        ));
        let (x, y, w, h) = t.selection_bounds().unwrap();
        assert!(t.transform(Transform::Crop { x, y, w, h }, "Crop"));
        assert_eq!((t.doc.width, t.doc.height), (w, h));
        assert!((19..=21).contains(&w) && (9..=11).contains(&h), "{w}x{h}");
        assert!(t.selection.is_none());
    }

    #[test]
    fn history_keys() {
        assert_eq!(history_key("Add layer"), "hist-add-layer");
        assert_eq!(history_key("Replace algo"), "hist-replace-algo");
    }
}

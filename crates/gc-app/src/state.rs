//! Стан застосунку без UI: документи, вибір, дії над шарами через історію, відкриття/збереження.
use crate::canvas::View;
use gc_core::history::{AddLayer, Batch, Command, History, MoveLayer, RemoveLayer, ReplaceLayer};
use gc_core::{
    Adjustments, Document, EffectInstance, Layer, LayerId, LayerKind, doc::reassign_ids, project,
};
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
    pub selected: Option<LayerId>,
    pub view: View,
    /// Збільшується при кожній зміні документа (для фонового рендеру).
    pub generation: u64,
    pub edit: EditSession,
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
            view: View::default(),
            generation: 1,
            edit: EditSession::default(),
        }
    }

    /// Позначити документ зміненим.
    pub fn changed(&mut self) {
        self.dirty = true;
        self.generation += 1;
    }

    fn fix_selection(&mut self) {
        if let Some(id) = self.selected
            && self.doc.find(id).is_none()
        {
            self.selected = self.doc.layers.last().map(|l| l.id);
        }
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
        if self.history.undo(&mut self.doc).unwrap_or(false) {
            self.changed();
            self.fix_selection();
        }
    }

    pub fn redo(&mut self) {
        self.commit_edit();
        if self.history.redo(&mut self.doc).unwrap_or(false) {
            self.changed();
            self.fix_selection();
        }
    }

    pub fn jump(&mut self, n: usize) {
        self.commit_edit();
        if self.history.jump(n, &mut self.doc).is_ok() {
            self.changed();
            self.fix_selection();
        }
    }

    /// Викликати перед живою зміною шару `id` з UI: перший виклик серії запам'ятовує стан
    /// шару до змін (один знімок на серію, без клонування на кожному кадрі).
    pub fn begin_edit(&mut self, id: LayerId) {
        if self.edit.snapshot.as_ref().is_some_and(|s| s.id != id) {
            self.commit_edit();
        }
        if self.edit.snapshot.is_none() {
            self.edit.snapshot = self.doc.find(id).cloned();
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
                .record(Box::new(ReplaceLayer::new(before, "Edit")));
        }
    }

    /// Батьківська група й позиція для вставки нового шару: над вибраним або нагорі.
    fn insert_point(&self) -> (Option<LayerId>, usize) {
        match self.selected.and_then(|id| self.doc.locate(id)) {
            Some((parent, i)) => (parent, i + 1),
            None => (None, self.doc.layers.len()),
        }
    }

    pub fn add_layer(&mut self, kind: LayerKind, name: &str) -> LayerId {
        let id = self.doc.alloc_id();
        let (parent, index) = self.insert_point();
        self.push(Box::new(AddLayer::new(
            parent,
            index,
            Layer::new(id, name, kind),
        )));
        self.selected = Some(id);
        id
    }

    pub fn add_effect(&mut self, algo_id: &str) -> LayerId {
        let name = gc_algos::get(algo_id).map_or(algo_id, |e| e.meta().name);
        let mut inst = EffectInstance::new(algo_id);
        inst.params = default_params(algo_id);
        self.add_layer(LayerKind::Effect(Box::new(inst)), name)
    }

    pub fn add_adjustment(&mut self, name: &str) -> LayerId {
        self.add_layer(LayerKind::Adjustment(Adjustments::default()), name)
    }

    /// Загорнути вибраний шар у нову групу.
    pub fn group_selected(&mut self, name: &str) {
        let Some(id) = self.selected else { return };
        let Some((parent, index)) = self.doc.locate(id) else {
            return;
        };
        let layer = self.doc.find(id).expect("located").clone();
        let gid = self.doc.alloc_id();
        let group = Layer::new(
            gid,
            name,
            LayerKind::Group {
                children: vec![layer],
            },
        );
        self.push(Box::new(Batch {
            label: "Group".into(),
            cmds: vec![
                Box::new(RemoveLayer::new(id)),
                Box::new(AddLayer::new(parent, index, group)),
            ],
        }));
        self.selected = Some(gid);
    }

    pub fn delete_selected(&mut self) {
        let Some(id) = self.selected else { return };
        let Some((parent, index)) = self.doc.locate(id) else {
            return;
        };
        if self.push(Box::new(RemoveLayer::new(id))) {
            let sib = match parent {
                None => Some(&self.doc.layers),
                Some(p) => self.doc.find(p).and_then(|l| l.children()),
            };
            self.selected = sib
                .and_then(|s| s.get(index.saturating_sub(1)).or(s.first()))
                .map(|l| l.id)
                .or(parent);
        }
    }

    pub fn duplicate_selected(&mut self, copy_suffix: &str) {
        let Some(id) = self.selected else { return };
        let Some((parent, index)) = self.doc.locate(id) else {
            return;
        };
        let mut copy = self.doc.find(id).expect("located").clone();
        copy.name = format!("{} {copy_suffix}", copy.name);
        let mut next = self.doc.next_id;
        reassign_ids(std::slice::from_mut(&mut copy), &mut || {
            next += 1;
            next - 1
        });
        self.doc.next_id = next;
        let new_id = copy.id;
        self.push(Box::new(Batch {
            label: "Duplicate".into(),
            cmds: vec![Box::new(AddLayer::new(parent, index + 1, copy))],
        }));
        self.selected = Some(new_id);
    }

    /// Підняти (`up = true`) або опустити вибраний шар серед сусідів.
    pub fn move_selected(&mut self, up: bool) {
        let Some(id) = self.selected else { return };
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
        t.duplicate_selected("copy");
        assert_eq!(t.doc.layers.len(), 3);
        assert_eq!(t.doc.layers[2].name, "Atkinson copy");
        let dup = t.selected.unwrap();
        assert!(dup != a && dup != b);
        t.group_selected("G");
        assert_eq!(t.doc.layers[2].children().unwrap()[0].id, dup);
        t.delete_selected();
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
    fn history_keys() {
        assert_eq!(history_key("Add layer"), "hist-add-layer");
        assert_eq!(history_key("Replace algo"), "hist-replace-algo");
    }
}

//! Snapshot-based undo/redo and the editing session wrapper.

use crate::scene::SceneDoc;

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub label: String,
    pub doc: SceneDoc,
}

/// Bounded undo/redo stacks of full document snapshots.
///
/// Scene files are small (hundreds of entities at most), so snapshots are simpler
/// and far less error-prone than per-operation inverse commands.
#[derive(Clone, Debug)]
pub struct History {
    pub undo: Vec<Snapshot>,
    pub redo: Vec<Snapshot>,
    pub limit: usize,
}

impl History {
    pub fn new(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
        }
    }

    pub fn record(&mut self, label: impl Into<String>, before: SceneDoc) {
        self.redo.clear();
        self.undo.push(Snapshot {
            label: label.into(),
            doc: before,
        });
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
    }

    pub fn undo(&mut self, current: &mut SceneDoc) -> Option<String> {
        let snapshot = self.undo.pop()?;
        self.redo.push(Snapshot {
            label: snapshot.label.clone(),
            doc: current.clone(),
        });
        *current = snapshot.doc;
        Some(snapshot.label)
    }

    pub fn redo(&mut self, current: &mut SceneDoc) -> Option<String> {
        let snapshot = self.redo.pop()?;
        self.undo.push(Snapshot {
            label: snapshot.label.clone(),
            doc: current.clone(),
        });
        *current = snapshot.doc;
        Some(snapshot.label)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|snapshot| snapshot.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|snapshot| snapshot.label.as_str())
    }
}

impl Default for History {
    fn default() -> Self {
        Self::new(100)
    }
}

/// A scene document plus undo history and dirty tracking.
///
/// All undoable mutations should go through [`Session::edit`] (or
/// [`Session::commit`] for continuous drags). [`Session::doc_mut`] is an escape
/// hatch for read-modify-write UI code and marks the session dirty without adding
/// an undo entry.
#[derive(Clone, Debug)]
pub struct Session {
    doc: SceneDoc,
    history: History,
    dirty: bool,
    /// Snapshot of the last saved revision, used to clear the dirty flag when
    /// undo/redo brings the document back to exactly that state.
    saved: SceneDoc,
}

impl Session {
    pub fn new(doc: SceneDoc) -> Self {
        Self {
            saved: doc.clone(),
            doc,
            history: History::default(),
            dirty: false,
        }
    }

    pub fn with_history_limit(doc: SceneDoc, limit: usize) -> Self {
        Self {
            saved: doc.clone(),
            doc,
            history: History::new(limit),
            dirty: false,
        }
    }

    fn refresh_dirty(&mut self) {
        self.dirty = self.doc != self.saved;
    }

    pub fn doc(&self) -> &SceneDoc {
        &self.doc
    }

    /// Mutable access without an undo snapshot. Prefer [`Session::edit`].
    pub fn doc_mut(&mut self) -> &mut SceneDoc {
        self.dirty = true;
        &mut self.doc
    }

    /// Apply an edit, recording an undo snapshot when the document changed.
    pub fn edit<R>(&mut self, label: impl Into<String>, f: impl FnOnce(&mut SceneDoc) -> R) -> R {
        let before = self.doc.clone();
        let result = f(&mut self.doc);
        if self.doc != before {
            self.history.record(label, before);
            self.refresh_dirty();
        }
        result
    }

    /// Commit a pre-edit snapshot, for continuous interactions (gizmo drags) that
    /// update the document every frame and should produce one undo entry.
    pub fn commit(&mut self, before: SceneDoc, label: impl Into<String>) {
        if self.doc != before {
            self.history.record(label, before);
            self.refresh_dirty();
        }
    }

    pub fn undo(&mut self) -> Option<String> {
        let label = self.history.undo(&mut self.doc)?;
        self.refresh_dirty();
        Some(label)
    }

    pub fn redo(&mut self) -> Option<String> {
        let label = self.history.redo(&mut self.doc)?;
        self.refresh_dirty();
        Some(label)
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.history.undo_label()
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.history.redo_label()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.doc.clone();
        self.dirty = false;
    }

    /// Replace the document and clear history (opening a scene).
    pub fn replace(&mut self, doc: SceneDoc) {
        self.saved = doc.clone();
        self.doc = doc;
        self.history.clear();
        self.dirty = false;
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn history_mut(&mut self) -> &mut History {
        &mut self.history
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc_with_entity() -> SceneDoc {
        let mut doc = SceneDoc::new("Test");
        doc.add_entity("A", None);
        doc
    }

    #[test]
    fn edit_records_only_when_changed() {
        let mut session = Session::new(doc_with_entity());
        session.edit("noop", |_| {});
        assert!(!session.can_undo());
        session.edit("add", |doc| {
            doc.add_entity("B", None);
        });
        assert!(session.can_undo());
        assert_eq!(session.undo_label(), Some("add"));
        assert!(session.is_dirty());
    }

    #[test]
    fn undo_redo_round_trip() {
        let mut session = Session::new(doc_with_entity());
        session.edit("add", |doc| {
            doc.add_entity("B", None);
        });
        let after_add = session.doc().clone();
        assert_eq!(session.undo().as_deref(), Some("add"));
        assert_eq!(session.doc().entities.len(), 1);
        assert_eq!(session.redo().as_deref(), Some("add"));
        assert_eq!(session.doc(), &after_add);
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut session = Session::new(doc_with_entity());
        session.edit("add B", |doc| {
            doc.add_entity("B", None);
        });
        session.undo();
        assert!(session.can_redo());
        session.edit("add C", |doc| {
            doc.add_entity("C", None);
        });
        assert!(!session.can_redo());
    }

    #[test]
    fn commit_uses_external_snapshot() {
        let mut session = Session::new(doc_with_entity());
        let before = session.doc().clone();
        session.doc_mut().add_entity("B", None);
        session.commit(before, "drag");
        assert_eq!(session.undo_label(), Some("drag"));
    }

    #[test]
    fn replace_clears_state() {
        let mut session = Session::new(doc_with_entity());
        session.edit("add", |doc| {
            doc.add_entity("B", None);
        });
        session.replace(doc_with_entity());
        assert!(!session.can_undo());
        assert!(!session.is_dirty());
    }

    #[test]
    fn undo_back_to_saved_revision_clears_dirty() {
        let mut session = Session::new(doc_with_entity());
        session.edit("add", |doc| {
            doc.add_entity("B", None);
        });
        session.mark_saved();
        session.edit("rename", |doc| {
            doc.rename(1, "Renamed");
        });
        assert!(session.is_dirty());
        session.undo();
        assert!(!session.is_dirty(), "undo to the saved revision is clean");
    }

    #[test]
    fn history_limit_drops_oldest() {
        let mut history = History::new(2);
        for i in 0..4 {
            history.record(format!("edit {i}"), SceneDoc::new("x"));
        }
        assert_eq!(history.undo.len(), 2);
        assert_eq!(history.undo[0].label, "edit 2");
    }
}

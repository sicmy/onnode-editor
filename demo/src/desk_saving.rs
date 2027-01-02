//! Saving, and leaving a document or the window only when nothing can be lost.

use super::*;

impl Desk {
    pub fn is_saving(&self, index: usize) -> bool {
        self.sheets[index].saving.is_some()
    }

    /// Sends the shown document off to be saved. A second one waits for the answer to the first.
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_sheet(self.shown, window, cx);
    }

    pub(super) fn save_sheet(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_saving(index) {
            self.sheets[index].again = true;
            return;
        }
        match self.sheets[index]
            .editor
            .update(cx, |editor, cx| editor.snapshot(cx))
        {
            Ok(snapshot) => {
                self.sheets[index].saving = Some(snapshot);
                self.note = t("Saving", "저장 중").into();
                if let Some(delay) = self.delay {
                    let timer = cx.background_executor().timer(delay);
                    cx.spawn_in(window, async move |desk, cx| {
                        timer.await;
                        desk.update_in(cx, |desk, window, cx| {
                            desk.answer(index, !desk.fails, window, cx)
                        })
                        .ok();
                    })
                    .detach();
                }
            }
            Err(error) => {
                self.stay(cx);
                self.note = format!("{}{}", t("Not saved yet: ", "저장 보류: "), refusal(&error));
            }
        }
        cx.notify();
    }

    /// The server's answer to the save under way.
    pub fn answer(
        &mut self,
        index: usize,
        stored: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.sheets[index].saving.take() else {
            return;
        };
        let again = std::mem::take(&mut self.sheets[index].again) || self.leaving.is_some();
        cx.notify();
        let stored = stored
            && self.folder.as_ref().is_none_or(|folder| {
                std::fs::write(folder.join(format!("{}.txt", index + 1)), &snapshot.text).is_ok()
            });
        if !stored {
            self.stay(cx);
            self.note = t(
                "Saving failed. What was typed is still here",
                "저장 실패. 편집 내용은 그대로 있습니다",
            )
            .into();
            return;
        }
        let state = self.sheets[index]
            .editor
            .update(cx, |editor, cx| editor.mark_saved(&snapshot, cx));
        self.sheets[index].stored = snapshot.text;
        if let Some(diff) = self.diff.clone().filter(|_| index == self.shown) {
            let stored = self.sheets[index].stored.clone();
            diff.update(cx, |diff, cx| diff.set_original(&stored, window, cx));
        }
        self.note = t("Saved", "저장됨").into();
        match (state, self.leaving) {
            (Ok(SaveState::Current), Some(Leave::To(to))) if index == self.shown => {
                self.show(to, window, cx)
            }
            // The next one, until there is none.
            (Ok(SaveState::Current), Some(Leave::Out)) => {
                if self.can_leave(Leave::Out, window, cx) {
                    window.remove_window();
                }
            }
            // More was typed since, and that is to be saved too.
            (Ok(SaveState::Modified), _) if again => self.save_sheet(index, window, cx),
            _ => {}
        }
    }

    /// Goes to another document as soon as nothing of this one can be lost.
    pub fn go(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.stay(cx);
        if to == self.shown {
            return;
        }
        if self.can_leave(Leave::To(to), window, cx) {
            self.show(to, window, cx);
        }
    }

    /// Whether the window may close now. If not, it closes by itself once everything is saved, also what a change
    /// has done to the other documents.
    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.stay(cx);
        let editor = self.sheets[self.shown].editor.clone();
        editor.update(cx, |editor, cx| editor.commit_composition(window, cx));
        self.can_leave(Leave::Out, window, cx)
    }

    /// The document is not left after all.
    pub(super) fn stay(&mut self, cx: &mut Context<Self>) {
        self.leaving = None;
        if let Some(going) = self.going.take() {
            self.forget(going.from, cx);
        }
    }

    pub(super) fn can_leave(
        &mut self,
        leave: Leave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut left = match leave {
            Leave::To(_) => self.shown..self.shown + 1,
            Leave::Out => 0..self.sheets.len(),
        };
        let is_unsaved = |index: &usize| {
            self.is_saving(*index) || self.sheets[*index].editor.read(cx).is_modified()
        };
        if self.sheets[self.shown].editor.read(cx).is_composing(cx) {
            self.note = t(
                "Finish the letter that is being composed first",
                "조합 중인 글자를 먼저 확정하세요",
            )
            .into();
            cx.notify();
        } else if let Some(index) = left.find(is_unsaved) {
            self.leaving = Some(leave);
            self.save_sheet(index, window, cx);
        } else {
            return true;
        }
        false
    }
}

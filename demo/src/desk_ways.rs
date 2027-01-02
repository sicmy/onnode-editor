//! Where the user has been: going to a place in any document, and the way back and forth.

use super::*;

impl Desk {
    pub(super) fn learn(&mut self, index: usize, cx: &mut Context<Self>) {
        let editor = &self.sheets[index].editor;
        if let Ok(snapshot) = editor.update(cx, |editor, cx| editor.snapshot(cx)) {
            self.learn_text(&snapshot);
        }
    }

    /// The names in a page are for the page alone.
    pub(super) fn learn_text(&self, snapshot: &Snapshot) {
        if language_of(&snapshot.key.id) != Language::Html {
            self.service.learn(snapshot);
        }
    }

    /// Whether the place is of the text as it is now.
    pub(super) fn holds(&self, index: usize, place: &Location, cx: &App) -> bool {
        let editor = self.sheets[index].editor.read(cx);
        let now = (editor.key().generation, editor.version());
        place.of.is_none_or(|of| of == now)
    }

    /// Shows a place in another document, after this one is saved.
    pub(super) fn go_to(&mut self, place: Location, window: &mut Window, cx: &mut Context<Self>) {
        let index = self
            .sheets
            .iter()
            .position(|sheet| sheet.editor.read(cx).key().id == place.document);
        let Some(index) = index else {
            return;
        };
        if self.holds(index, &place, cx) {
            self.set_out(index, Aim::Place(place), window, cx);
        } else {
            self.note = t(
                "That document has changed. Search again",
                "그 문서가 바뀌었습니다. 다시 찾으세요",
            )
            .into();
            cx.notify();
        }
    }

    /// To the place before the last jump, or forward again.
    pub fn travel(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let way = if back {
            &mut self.back
        } else {
            &mut self.forward
        };
        // The text of some may be gone.
        while let Some((index, mark)) = way.last().copied() {
            if self.sheets[index].editor.read(cx).has_mark(mark) {
                let aim = if back { Aim::Back } else { Aim::Forward };
                self.set_out(index, aim, window, cx);
                return;
            }
            way.pop();
        }
    }

    /// The way is not written down before the arrival: the document may not be left after all.
    pub(super) fn set_out(
        &mut self,
        to: usize,
        aim: Aim,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.sheets[self.shown].editor.clone();
        if editor.read(cx).is_composing(cx) {
            self.note = t(
                "Finish the letter that is being composed first",
                "조합 중인 글자를 먼저 확정하세요",
            )
            .into();
            cx.notify();
            return;
        }
        let from = (self.shown, editor.update(cx, |editor, cx| editor.mark(cx)));
        let going = Going { aim, from };
        self.go(to, window, cx);
        if self.shown == to {
            self.arrive(going, cx);
        } else if self.leaving.is_some() {
            self.going = Some(going);
        } else {
            self.forget(from, cx);
        }
    }

    pub(super) fn arrive(&mut self, Going { aim, from }: Going, cx: &mut Context<Self>) {
        let index = self.shown;
        let editor = self.sheets[index].editor.clone();
        let (target, other) = match aim {
            Aim::Place(place) => {
                let there = self.holds(index, &place, cx)
                    && editor
                        .update(cx, |editor, cx| editor.select(place.range, cx))
                        .is_ok();
                if !there {
                    self.note = t(
                        "That document has changed. Search again",
                        "그 문서가 바뀌었습니다. 다시 찾으세요",
                    )
                    .into();
                }
                self.back.push(from);
                self.forget_forward(cx);
                return;
            }
            Aim::Back => (self.back.pop(), &mut self.forward),
            Aim::Forward => (self.forward.pop(), &mut self.back),
        };
        other.push(from);
        if let Some(target) = target {
            editor.update(cx, |editor, cx| editor.go_to_mark(target.1, cx));
            self.forget(target, cx);
        }
    }

    pub(super) fn forget(&mut self, (index, mark): (usize, MarkId), cx: &mut Context<Self>) {
        self.sheets[index]
            .editor
            .update(cx, |editor, _| editor.forget_mark(mark));
    }

    pub(super) fn forget_forward(&mut self, cx: &mut Context<Self>) {
        for place in std::mem::take(&mut self.forward) {
            self.forget(place, cx);
        }
    }
}

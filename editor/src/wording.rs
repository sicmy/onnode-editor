//! Everything the editor itself says, in every language it knows.
//!
//! The language is the one of gpui-component, so that a host sets it once. What a host sends, such as the message of a diagnostic, is shown as it is.

use crate::{document::EditError, structure::Kind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wording {
    English,
    Korean,
}

/// The language that is set now.
pub(crate) fn wording() -> Wording {
    Wording::of(&gpui_component::locale())
}

/// `1 change`, `2 changes`.
fn counted(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

impl Wording {
    /// `ko` and `ko-KR` are Korean. What is not known here is English, as in gpui-component.
    fn of(locale: &str) -> Self {
        match locale.split(['-', '_']).next() {
            Some(language) if language.eq_ignore_ascii_case("ko") => Self::Korean,
            _ => Self::English,
        }
    }

    /// Another language is one more argument here, and the compiler then finds every text without it.
    fn pick<T>(self, english: T, korean: T) -> T {
        match self {
            Self::English => english,
            Self::Korean => korean,
        }
    }

    // Lists and fields

    pub(crate) fn completions(self) -> &'static str {
        self.pick("Completions", "완성 후보")
    }

    pub(crate) fn fixes(self, count: usize) -> String {
        match count {
            0 => self
                .pick("No fixes found", "수정 방법을 찾지 못했습니다")
                .into(),
            1 => self.pick("1 quick fix".into(), "빠른 수정 1개".into()),
            _ => self.pick(
                format!("{count} quick fixes"),
                format!("빠른 수정 {count}개"),
            ),
        }
    }

    pub(crate) fn lenses(self, count: usize) -> String {
        match count {
            0 => self
                .pick("No lenses here", "여기에는 렌즈가 없습니다")
                .into(),
            1 => self.pick("1 lens".into(), "렌즈 1개".into()),
            _ => self.pick(format!("{count} lenses"), format!("렌즈 {count}개")),
        }
    }

    pub(crate) fn references(self, count: usize) -> String {
        match count {
            0 => self
                .pick("No references found", "참조를 찾지 못했습니다")
                .into(),
            _ => self.pick(counted(count, "reference"), format!("참조 {count}개")),
        }
    }

    /// Stands before the place of a reference.
    pub(crate) fn declaration(self) -> &'static str {
        self.pick("Declaration ", "선언 ")
    }

    pub(crate) fn line_field(self) -> &'static str {
        self.pick("Line[:column]", "줄[:열]")
    }

    pub(crate) fn go_to_line(self) -> &'static str {
        self.pick("Go to line", "줄 이동")
    }

    pub(crate) fn symbol_field(self) -> &'static str {
        self.pick("Symbol name", "심벌 이름")
    }

    pub(crate) fn symbols(self) -> &'static str {
        self.pick("Symbols", "심벌")
    }

    pub(crate) fn symbol_search(self) -> &'static str {
        self.pick("Search symbols", "심벌 검색")
    }

    pub(crate) fn symbol(self, kind: Kind, line: impl std::fmt::Display) -> String {
        let kind = match kind {
            Kind::Function => self.pick("Function", "함수"),
            Kind::Class => self.pick("Class", "클래스"),
            Kind::Type => self.pick("Type", "타입"),
            Kind::Variable => self.pick("Variable", "변수"),
        };
        format!("{kind} {line}")
    }

    pub(crate) fn new_name(self) -> &'static str {
        self.pick("New name", "새 이름")
    }

    pub(crate) fn rename(self, places: usize) -> String {
        self.pick(
            format!(
                "{} · Enter to rename · Esc to cancel",
                counted(places, "place")
            ),
            format!("{places}곳 · Enter 바꾸기 · Esc 취소"),
        )
    }

    pub(crate) fn unusable_name(self) -> &'static str {
        self.pick("This name cannot be used", "이 이름으로 바꿀 수 없습니다")
    }

    pub(crate) fn at_line(self, line: usize, message: &str) -> String {
        self.pick(
            format!("Line {line}: {message}"),
            format!("{line}줄: {message}"),
        )
    }

    pub(crate) fn peek(self, document: impl std::fmt::Display) -> String {
        self.pick(
            format!("{document} · Enter to open · Esc to close"),
            format!("{document} · Enter 이동 · Esc 닫기"),
        )
    }

    pub(crate) fn proposal(self, rest: &str) -> String {
        self.pick(
            format!(
                "Suggestion: {rest}. Tab to insert all, Ctrl+Right for one word, Esc to dismiss"
            ),
            format!("제안: {rest}. Tab 모두 넣기, Ctrl+오른쪽 한 단어, Esc 취소"),
        )
    }

    pub(crate) fn other_pane(self) -> &'static str {
        self.pick("Other pane", "다른 창")
    }

    // The comparison. A label has the keys behind it, or nothing.

    pub(crate) fn original(self) -> &'static str {
        self.pick("Original", "원본")
    }

    pub(crate) fn comparing(self) -> &'static str {
        self.pick("Comparing", "비교하는 중")
    }

    /// `current` is the number of the change with the caret, from 1.
    pub(crate) fn changes(self, current: Option<usize>, count: usize) -> String {
        match (current, count) {
            (_, 0) => self.pick("No changes", "변경 없음").into(),
            (Some(current), _) => self.pick(
                format!("Change {current} / {count}"),
                format!("변경 {current} / {count}"),
            ),
            (None, _) => self.pick(counted(count, "change"), format!("변경 {count}개")),
        }
    }

    pub(crate) fn coarse(self) -> &'static str {
        self.pick(
            "Too many differences for an exact comparison",
            "차이가 많아 정확히 비교하지 못했습니다",
        )
    }

    pub(crate) fn previous(self, keys: &str) -> String {
        format!("{}{keys}", self.pick("Previous", "이전"))
    }

    pub(crate) fn next(self, keys: &str) -> String {
        format!("{}{keys}", self.pick("Next", "다음"))
    }

    pub(crate) fn restore(self, keys: &str) -> String {
        format!(
            "{}{keys}",
            self.pick("Undo this change", "이 변경 되돌리기")
        )
    }

    pub(crate) fn inline(self, keys: &str) -> String {
        format!("{}{keys}", self.pick("Inline", "한 화면"))
    }

    pub(crate) fn removed(self, text: &str) -> String {
        self.pick(
            format!("Removed lines: {text}"),
            format!("지워진 줄: {text}"),
        )
    }

    pub(crate) fn more_lines(self, count: usize) -> String {
        self.pick(
            format!("… {}", counted(count, "more line")),
            format!("… {count}줄 더 있음"),
        )
    }

    // Changes in several documents

    pub(crate) fn preview(self, documents: usize, places: usize) -> String {
        self.pick(
            format!(
                "Preview of changes: {}, {}",
                counted(documents, "document"),
                counted(places, "place")
            ),
            format!("변경 미리 보기: 문서 {documents}개, {places}곳"),
        )
    }

    pub(crate) fn places_in(self, document: &str, places: usize) -> String {
        self.pick(
            format!("{document} · {}", counted(places, "place")),
            format!("{document} · {places}곳"),
        )
    }

    pub(crate) fn apply_all(self) -> &'static str {
        self.pick("Apply all Enter", "모두 적용 Enter")
    }

    pub(crate) fn cancel(self) -> &'static str {
        self.pick("Cancel Esc", "취소 Esc")
    }

    /// Why a document cannot be changed.
    pub(crate) fn problem(self, error: EditError) -> &'static str {
        match error {
            EditError::Composing => self.pick(
                "A letter is being composed. Finish it and apply again",
                "조합 중인 글자가 있습니다. 확정한 뒤 다시 적용하세요",
            ),
            EditError::ReadOnly => self.pick("The document is read-only", "읽기 전용 문서입니다"),
            EditError::Stale => self.pick(
                "The document has changed since the preview was created",
                "미리 보기를 연 뒤에 문서가 바뀌었습니다",
            ),
            EditError::NotOpen => self.pick("The document is not open", "열려 있지 않습니다"),
            EditError::Duplicate => self.pick(
                "The document is in the changes twice",
                "같은 문서가 두 번 있습니다",
            ),
            _ => self.pick(
                "The changes do not fit the text",
                "수정안이 본문과 맞지 않습니다",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Wording::{self, English, Korean};

    #[test]
    fn the_language_is_found_by_its_first_part() {
        for korean in ["ko", "ko-KR", "KO_kr", "ko-Kore-KR"] {
            assert_eq!(Wording::of(korean), Korean, "{korean}");
        }
        for other in ["en", "en-US", "fr", "kok", ""] {
            assert_eq!(Wording::of(other), English, "{other}");
        }
    }

    #[test]
    fn one_is_not_many() {
        let references = [0, 1, 2].map(|count| English.references(count));
        assert_eq!(
            references,
            ["No references found", "1 reference", "2 references"]
        );
        let fixes = [0, 1, 2].map(|count| English.fixes(count));
        assert_eq!(fixes, ["No fixes found", "1 quick fix", "2 quick fixes"]);
        let lenses = [0, 1, 2].map(|count| English.lenses(count));
        assert_eq!(lenses, ["No lenses here", "1 lens", "2 lenses"]);
        assert_eq!(
            English.preview(1, 2),
            "Preview of changes: 1 document, 2 places"
        );
        assert_eq!(
            English.preview(2, 1),
            "Preview of changes: 2 documents, 1 place"
        );
        assert_eq!(English.more_lines(1), "… 1 more line");
        assert_eq!(English.more_lines(2), "… 2 more lines");
        assert_eq!(Korean.references(2), "참조 2개");
        assert_eq!(Korean.preview(1, 2), "변경 미리 보기: 문서 1개, 2곳");
    }

    #[test]
    fn a_comparison_tells_where_it_is() {
        let told = [(None, 0), (Some(1), 3), (None, 1), (None, 3)];
        let english = told.map(|(current, count)| English.changes(current, count));
        assert_eq!(
            english,
            ["No changes", "Change 1 / 3", "1 change", "3 changes"]
        );
        let korean = told.map(|(current, count)| Korean.changes(current, count));
        assert_eq!(korean, ["변경 없음", "변경 1 / 3", "변경 1개", "변경 3개"]);
    }
}

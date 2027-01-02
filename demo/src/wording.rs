//! The language of the demo's own texts. The editor and gpui-component follow the same setting.

use onnode_editor::EditError;

const ENGLISH: &str = "en";
const KOREAN: &str = "ko";

/// The text for the language that is set.
pub fn t<T>(english: T, korean: T) -> T {
    match &*gpui_component::locale() == KOREAN {
        true => korean,
        false => english,
    }
}

/// Takes the language from `ONNODE_LOCALE`, or else from Windows.
pub fn set_language() {
    let chosen = std::env::var("ONNODE_LOCALE");
    gpui_component::set_locale(chosen.map_or_else(|_| of_system(), |chosen| known(&chosen)));
}

/// The one of the two languages that a tag such as `ko-KR` stands for, so that the demo, the editor and gpui-component agree.
fn known(tag: &str) -> &'static str {
    match tag.split(['-', '_']).next() {
        Some(language) if language.eq_ignore_ascii_case(KOREAN) => KOREAN,
        _ => ENGLISH,
    }
}

#[cfg(windows)]
fn of_system() -> &'static str {
    const LANG_KOREAN: u16 = 0x12;
    // SAFETY: it takes nothing and only reads a setting. The lower ten bits are the language without its country.
    let language = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    match language & 0x3ff {
        LANG_KOREAN => KOREAN,
        _ => ENGLISH,
    }
}

#[cfg(not(windows))]
fn of_system() -> &'static str {
    ENGLISH
}

/// Why the editor refused something.
pub fn refusal(error: &EditError) -> String {
    t(error.to_string(), in_korean(error).into())
}

fn in_korean(error: &EditError) -> &'static str {
    match error {
        EditError::Composing => "조합 중인 글자가 있습니다",
        EditError::ReadOnly => "읽기 전용 문서입니다",
        EditError::Stale => "그 뒤에 문서가 바뀌었습니다",
        EditError::OutOfBounds => "본문 밖의 범위입니다",
        EditError::SplitsCharacter => "글자 하나를 가르는 범위입니다",
        EditError::Overlapping => "수정할 범위가 서로 겹칩니다",
        EditError::Unsaved => "저장하지 않은 내용이 있습니다",
        EditError::OutsidePart => "스크립트나 스타일의 경계를 넘습니다",
        EditError::NotCompared => "차이가 많아 비교하지 못했습니다",
        EditError::NestedComment => "안에 다른 주석이 있습니다",
        EditError::NotOpen => "문서가 열려 있지 않습니다",
        EditError::Duplicate => "같은 문서나 줄이 두 번 있습니다",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_is_one_of_the_two_languages() {
        let found = ["ko", "KO-KR", "ko_KR", "kok", "en-US", "fr", ""].map(known);
        assert_eq!(found, ["ko", "ko", "ko", "en", "en", "en", "en"]);
    }
}

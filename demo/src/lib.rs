//! A small host for the editor: documents in memory, saves that can be late or fail, and a stand-in for a language service.

pub mod answers;
pub mod desk;
pub mod measure;
pub mod service;
pub mod wording;

/// The text as the editor holds it: every line ends with LF.
pub fn with_lf(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter == '\r' {
            letters.next_if_eq(&'\n');
            out.push('\n');
        } else {
            out.push(letter);
        }
    }
    out
}

/// Where a byte of the original text is for the editor: in UTF-16 units of the text with LF. None: the byte is inside a letter or behind the end.
pub fn place_of_byte(text: &str, byte: usize) -> Option<usize> {
    let before = with_lf(text.get(..byte)?);
    Some(before.chars().map(char::len_utf16).sum())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_end_becomes_lf() {
        assert_eq!(with_lf("a\r\n\r\nb\rc\n\r"), "a\n\nb\nc\n\n");
    }

    #[test]
    fn a_byte_is_found_in_utf16_units() {
        let text = "값\r\n😀=1\r";
        assert_eq!(place_of_byte(text, text.find('=').unwrap()), Some(4));
        assert_eq!(place_of_byte(text, text.len()), Some(7));
        assert_eq!(place_of_byte(text, 1), None);
        assert_eq!(place_of_byte(text, text.len() + 1), None);
    }
}

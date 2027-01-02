//! Comments in an HTML text. The library has one kind of comment for a text and takes whole lines; here it is that of the part the caret is in, and
//! the tags around the part stay as they are.

use crate::{
    document::{EditError, Language},
    fixes::{Command, Failure},
    marks::Pieces,
    parts::Parts,
    structure::Outline,
    view::CodeEditor,
};
use gpui::{AppContext as _, Context, Window};
use gpui_component::input::{Rope, RopeExt as _, ToggleComments};
use std::ops::Range;

/// The lines of `rows` as far as they are within `limit`, in bytes, and what stands in them.
fn lines(text: &Rope, rows: &Range<usize>, limit: &Range<usize>) -> Vec<(usize, String)> {
    let line = |row| {
        let start = text.line_start_offset(row).max(limit.start);
        let end = text.line_end_offset(row).min(limit.end);
        (start, text.slice(start..end.max(start)).to_string())
    };
    rows.clone().map(line).collect()
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// `//` before every line, or away from all of them.
fn by_line(lines: &[(usize, String)]) -> Pieces {
    let is_blank = |line: &str| line.trim().is_empty();
    let all_blank = lines.iter().all(|(_, line)| is_blank(line));
    let lines = lines
        .iter()
        .filter(|(_, line)| all_blank || !is_blank(line));
    let has_comment = |line: &str| line.trim_start().starts_with("//");
    if lines.clone().all(|(_, line)| has_comment(line)) {
        let away = lines.map(|(start, line)| {
            let at = indent(line);
            let space = line[at + 2..].starts_with(' ');
            let at = start + at;
            (at..at + 2 + usize::from(space), String::new())
        });
        return away.collect();
    }
    let shared = |one: &'_ str, other: &'_ str| {
        let pairs = one.char_indices().zip(other.chars());
        let mut same = pairs.take_while(|((_, one), other)| one == other && one.is_whitespace());
        same.by_ref()
            .last()
            .map_or(0, |((at, letter), _)| at + letter.len_utf8())
    };
    let first = lines.clone().next().map_or("", |(_, line)| line.as_str());
    let column = lines.clone().map(|(_, line)| shared(first, line)).min();
    let column = column.unwrap_or(0);
    lines
        .map(|(start, _)| (start + column..start + column, "// ".to_string()))
        .collect()
}

/// One comment around all lines, or away from them. Comments of this kind do not hold one another: where there is one within, the first end would
/// be that of both.
fn by_block(lines: &[(usize, String)], open: &str, close: &str) -> Result<Pieces, EditError> {
    let mut full = lines.iter().filter(|(_, line)| !line.trim().is_empty());
    let Some(first) = full.next() else {
        let at = lines.first().map_or(0, |(start, line)| start + line.len());
        return Ok(vec![(at..at, format!("{open}  {close}"))]);
    };
    let last = full.next_back().unwrap_or(first);
    let (start, end) = (first.0 + indent(&first.1), last.0 + last.1.trim_end().len());
    let (begins, ends) = (first.1.trim_start(), last.1.trim_end());
    // The two must not share their letters, as in `/*/`.
    let is_comment = begins.starts_with(open)
        && ends.ends_with(close)
        && end - start >= open.len() + close.len();
    let whole: Vec<_> = lines.iter().map(|(_, line)| line.as_str()).collect();
    let whole = whole.join("\n");
    let within = match is_comment {
        true => {
            let whole = whole.trim();
            &whole[open.len()..whole.len() - close.len()]
        }
        false => &whole,
    };
    if within.contains(open) || within.contains(close) {
        return Err(EditError::NestedComment);
    }
    if !is_comment {
        return Ok(vec![
            (start..start, format!("{open} ")),
            (end..end, format!(" {close}")),
        ]);
    }
    let mut opened = start..start + open.len();
    let mut closed = end - close.len()..end;
    opened.end += usize::from(begins[open.len()..].starts_with(' ') && opened.end < closed.start);
    let before = &ends[..ends.len() - close.len()];
    closed.start -= usize::from(before.ends_with(' ') && opened.end < closed.start);
    Ok(vec![(opened, String::new()), (closed, String::new())])
}

/// What to change for all selections, in bytes.
fn toggled(parts: &Parts, selections: &[Range<usize>]) -> Result<Pieces, EditError> {
    let text = &parts.text;
    let mut blocks: Vec<(Language, Range<usize>, Range<usize>)> = Vec::new();
    let mut selections = selections.to_vec();
    selections.sort_by_key(|range| (range.start, range.end));
    for range in selections {
        let units = |range: &Range<usize>| {
            text.offset_to_offset_utf16(range.start)..text.offset_to_offset_utf16(range.end)
        };
        let part = parts.around(&units(&range));
        let (language, limit) = match part {
            Some(part) => {
                let byte = |at| text.offset_utf16_to_offset(at);
                (part.language, byte(part.range.start)..byte(part.range.end))
            }
            None => (parts.language, 0..text.len()),
        };
        let first = text.offset_to_point(range.start).row;
        let mut last = text.offset_to_point(range.end).row;
        // A line of which nothing is selected is not meant.
        if last > first && range.end == text.line_start_offset(last) {
            last -= 1;
        }
        if part.is_none() {
            let line = text.line_start_offset(first)..text.line_end_offset(last);
            if !parts.allows(Some(&units(&range)), &units(&line)) {
                return Err(EditError::OutsidePart);
            }
        }
        match blocks.last_mut() {
            Some((_, within, rows)) if *within == limit && first < rows.end => {
                rows.end = rows.end.max(last + 1)
            }
            _ => blocks.push((language, limit, first..last + 1)),
        }
    }
    let changes = blocks.into_iter().map(|(language, limit, rows)| {
        let lines = lines(text, &rows, &limit);
        match language {
            Language::TypeScript | Language::JavaScript => Ok(by_line(&lines)),
            Language::Css => by_block(&lines, "/*", "*/"),
            Language::Html => by_block(&lines, "<!--", "-->"),
            Language::Plain => Ok(Vec::new()),
        }
    });
    let changes = changes.collect::<Result<Vec<_>, _>>()?;
    Ok(changes.into_iter().flatten().collect())
}

/// The comment within its marks, or the selections within a comment each. Also where a caret is and how many bytes it goes back, to stand between
/// the marks.
fn by_selection(
    parts: &Parts,
    outline: &Outline,
    selections: &[Range<usize>],
) -> Result<(Pieces, Vec<(usize, usize)>), EditError> {
    let text = &parts.text;
    let mut selections = selections.to_vec();
    selections.sort_by_key(|range| (range.start, range.end));
    let (mut changes, mut carets) = (Pieces::new(), Vec::new());
    let mut last = None;
    for range in selections.iter().cloned() {
        let units =
            text.offset_to_offset_utf16(range.start)..text.offset_to_offset_utf16(range.end);
        if !parts.allows(Some(&units), &units) {
            return Err(EditError::OutsidePart);
        }
        let (open, close) = match outline.language_at(&range) {
            Language::TypeScript | Language::JavaScript | Language::Css => ("/*", "*/"),
            Language::Html => ("<!--", "-->"),
            Language::Plain => continue,
        };
        let chosen = text.slice(range.clone()).to_string();
        let start = range.start + indent(&chosen);
        let end = (range.start + chosen.trim_end().len()).max(start);
        if let Some(around) = outline.comment_around(&(start..end)) {
            // Several selections can be in the same one, and it can be long.
            if last.as_ref() == Some(&around) {
                continue;
            }
            let comment = text.slice(around.clone()).to_string();
            let within = comment.strip_prefix(open);
            if let Some(within) = within.and_then(|within| within.strip_suffix(close)) {
                let blanks = match within {
                    " " => (1, 0),
                    _ => (
                        usize::from(within.starts_with(' ')),
                        usize::from(within.ends_with(' ')),
                    ),
                };
                let opened = around.start..around.start + open.len() + blanks.0;
                let closed = around.end - close.len() - blanks.1..around.end;
                changes.extend([(opened, String::new()), (closed, String::new())]);
                last = Some(around);
                continue;
            }
            // Within a comment of one line the marks would mean nothing, and around its start they would bring the rest of it to life.
            let length = comment.trim_end().len();
            let is_whole = (around.start..around.start + length) == (start..end);
            let is_before = range.is_empty() && range.start == around.start;
            if comment.starts_with("//") && !is_whole && !is_before {
                return Err(EditError::NestedComment);
            }
        }
        // In a string, or where the text does not parse, the marks are no comment. They go again all the same.
        let (opened, closed) = (format!("{open} "), format!(" {close}"));
        let is_there = |at: usize, mark: &str| {
            let mut bytes = mark.bytes().enumerate();
            at + mark.len() <= text.len() && bytes.all(|(next, byte)| text.byte(at + next) == byte)
        };
        let before = range.start.checked_sub(opened.len());
        let is_marked =
            before.is_some_and(|before| is_there(before, &opened)) && is_there(range.end, &closed);
        if is_marked && !chosen.contains(open) && !chosen.contains(close) {
            let marks = [
                range.start - opened.len()..range.start,
                range.end..range.end + closed.len(),
            ];
            // Another selection would lose what it stands in.
            let is_taken = |mark: &Range<usize>| {
                let next = selections.partition_point(|other| other.end <= mark.start);
                (selections.get(next)).is_some_and(|other| other.start < mark.end)
            };
            if marks.iter().any(is_taken) {
                return Err(EditError::NestedComment);
            }
            changes.extend(marks.map(|mark| (mark, String::new())));
            continue;
        }
        // With a slash before it, other than in a string or at the end of a comment, the mark would begin a comment of one line, which takes the rest of that line along.
        let is_script = matches!(
            outline.language_at(&range),
            Language::TypeScript | Language::JavaScript
        );
        let before = range.start.saturating_sub(1)..range.start;
        if is_script
            && is_there(before.start, "/")
            && !before.is_empty()
            && (outline.is_code(&before) || outline.is_regex(&before))
        {
            return Err(EditError::NestedComment);
        }
        // An end within another comment, or within its marks, would leave half of it outside.
        let is_cut = |at: usize| {
            let around = outline.comment_around(&(at..at));
            around.is_some_and(|around| {
                let is_inside = around.start < at && at < around.end;
                is_inside && !(around.start <= range.start && range.end <= around.end)
            })
        };
        // What comes behind a comment of one line is still in it.
        let is_behind = {
            let before = text
                .slice(..range.start)
                .chars_at(range.start)
                .reversed()
                .next();
            let last = before.map_or(0, char::len_utf8);
            let around = outline.comment_around(&(range.start - last..range.start));
            around.is_some_and(|around| {
                around.end == range.start && text.slice(around).to_string().starts_with("//")
            })
        };
        let is_cut = is_behind || is_cut(range.start) || is_cut(range.end);
        if is_cut || chosen.contains(open) || chosen.contains(close) {
            return Err(EditError::NestedComment);
        }
        if range.is_empty() {
            carets.push((range.start, close.len() + 1));
            changes.push((range, format!("{open}  {close}")));
        } else {
            changes.push((range.start..range.start, format!("{open} ")));
            changes.push((range.end..range.end, format!(" {close}")));
        }
    }
    // Two selections can have a mark in common, or what is between them.
    let mut ranges: Vec<_> = changes.iter().map(|(range, _)| range).collect();
    ranges.sort_by_key(|range| (range.start, range.end));
    if ranges.windows(2).any(|pair| pair[0].end > pair[1].start) {
        return Err(EditError::NestedComment);
    }
    Ok((changes, carets))
}

impl CodeEditor {
    /// A comment around just what is selected, or away from it.
    pub(crate) fn toggle_block_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let window = window.window_handle();
        self.at_caret(cx, move |editor, outline, cx| {
            let (of, moves) = ((editor.key.clone(), editor.version), editor.moves);
            let editor = cx.entity();
            // The outline comes without the window.
            cx.defer(move |cx| {
                _ = window.update(cx, |_, window, cx| {
                    editor.update(cx, |editor, cx| {
                        editor.sync(cx);
                        let now = (editor.key.clone(), editor.version);
                        if now == of && editor.moves == moves && !editor.is_composing(cx) {
                            editor.comment_block(&outline, window, cx);
                        }
                    })
                });
            });
        });
    }

    fn comment_block(&mut self, outline: &Outline, window: &mut Window, cx: &mut Context<Self>) {
        let places = self.state.read(cx).selections();
        let selections: Vec<_> = places.iter().map(|(range, _)| range.clone()).collect();
        let (changes, carets) = match by_selection(&self.parts, outline, &selections) {
            Ok(found) => found,
            Err(error) => {
                return self.fail(Command::ToggleComments, Failure::Edit(error), cx);
            }
        };
        self.change_within(&changes, &carets, window, cx);
    }

    pub(crate) fn toggle_comments(
        &mut self,
        _: &ToggleComments,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.language != Language::Html {
            return;
        }
        cx.stop_propagation();
        if self.read_only || self.is_composing(cx) {
            return;
        }
        self.sync(cx);
        self.drop_questions(cx);
        let parts = self.parts.clone();
        if parts.is_ready() {
            return self.comment(window, cx);
        }
        self.questions.listing = Some(cx.spawn_in(window, async move |editor, cx| {
            cx.background_spawn(async move { _ = parts.all() }).await;
            _ = editor.update_in(cx, |editor, window, cx| {
                // A change that nobody has told of yet ends the waiting here.
                editor.sync(cx);
                if editor.questions.listing.take().is_some() && !editor.is_composing(cx) {
                    editor.comment(window, cx);
                }
            });
        }));
    }

    fn comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selections = self.state.read(cx).selections();
        let selections: Vec<_> = selections.into_iter().map(|(range, _)| range).collect();
        match toggled(&self.parts, &selections) {
            Ok(changes) => self.change(&changes, window, cx),
            Err(error) => self.fail(Command::ToggleComments, Failure::Edit(error), cx),
        }
    }
}

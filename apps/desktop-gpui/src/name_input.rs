//! The reader and preset forms limit names to 40 UTF-16 units.
use super::*;
use std::ops::Range;

const LIMIT: usize = library::presets::MAX_NAME_CHARS;

pub fn new(window: &mut Window, cx: &mut Context<InputState>) -> InputState {
    let field = cx.weak_entity();
    let handle = window.window_handle();
    InputState::new(window, cx).validate(move |proposed, cx| {
        if proposed.encode_utf16().take(LIMIT + 1).count() <= LIMIT {
            return true;
        }
        // Reject the overlong edit before it reaches undo history. GPUI
        // validates the entire proposed buffer. Once the field is available
        // again, apply just the part of the insertion that fits.
        let field = field.clone();
        let proposed = proposed.to_owned();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = field.update(cx, |field, cx| {
                    let old = field.value();
                    if let Some((range, text)) =
                        clipped_edit(&old, field.selected_range(), &proposed)
                    {
                        field.begin_undo_group();
                        field.replace_text_in_range(Some(range), text, window, cx);
                        field.end_undo_group();
                    }
                });
            });
        });
        false
    })
}

/// Use the live selection to resolve repeated letters. IME commits and
/// programmatic replacements can supply a different range.
fn replaced(old: &str, selection: Range<usize>, proposed: &str) -> Range<usize> {
    if proposed
        .strip_prefix(&old[..selection.start])
        .is_some_and(|rest| rest.ends_with(&old[selection.end..]))
    {
        return selection;
    }
    let common = |(x, y): &(char, char)| x == y;
    let bytes = |(x, _): (char, char)| x.len_utf8();
    let left: usize = old
        .chars()
        .zip(proposed.chars())
        .take_while(common)
        .map(bytes)
        .sum();
    let right: usize = old[left..]
        .chars()
        .rev()
        .zip(proposed[left..].chars().rev())
        .take_while(common)
        .map(bytes)
        .sum();
    left..old.len() - right
}

/// The selection is in bytes. GPUI's input handler accepts UTF-16 offsets.
fn clipped_edit<'a>(
    old: &str,
    selection: Range<usize>,
    proposed: &'a str,
) -> Option<(Range<usize>, &'a str)> {
    let total = old.encode_utf16().count();
    if total > LIMIT {
        // GPUI allows users to edit a pre-existing overlong value down.
        return None;
    }
    let range = replaced(old, selection, proposed);
    let prefix = &old[..range.start];
    let suffix = &old[range.end..];
    let insertion = &proposed[prefix.len()..proposed.len() - suffix.len()];
    let before = prefix.encode_utf16().count();
    let after = suffix.encode_utf16().count();
    let mut units = before + after;
    let bytes: usize = insertion
        .chars()
        .take_while(|ch| {
            units += ch.len_utf16();
            units <= LIMIT
        })
        .map(char::len_utf8)
        .sum();
    (bytes > 0).then(|| (before..total - after, &insertion[..bytes]))
}

//! Pure safe state machine and diff engine bridging Android `GameTextInput` state snapshots
//! and `EditorInfo` actions to incremental text editing events.

use std::collections::VecDeque;

const MAX_IME_TEXT_BYTES: usize = 65_536;
const MAX_PENDING_TEXT_EVENTS: usize = 256;
const MAX_REPEAT_STEPS: usize = 4_096;

/// Android `EditorInfo.IME_ACTION_UNSPECIFIED`.
pub const IME_ACTION_UNSPECIFIED: i32 = 0;
/// Android `EditorInfo.IME_ACTION_NONE`.
pub const IME_ACTION_NONE: i32 = 1;
/// Android `EditorInfo.IME_ACTION_GO`.
pub const IME_ACTION_GO: i32 = 2;
/// Android `EditorInfo.IME_ACTION_SEARCH`.
pub const IME_ACTION_SEARCH: i32 = 3;
/// Android `EditorInfo.IME_ACTION_SEND`.
pub const IME_ACTION_SEND: i32 = 4;
/// Android `EditorInfo.IME_ACTION_NEXT`.
pub const IME_ACTION_NEXT: i32 = 5;
/// Android `EditorInfo.IME_ACTION_DONE`.
pub const IME_ACTION_DONE: i32 = 6;

/// Bitflag indicating a password input field (`TYPE_TEXT_VARIATION_PASSWORD`).
pub const IME_SESSION_FLAG_PASSWORD: i32 = 1;
/// Bitflag indicating a multi-line text field (`TYPE_TEXT_FLAG_MULTI_LINE`).
pub const IME_SESSION_FLAG_MULTILINE: i32 = 2;

/// Incremental editing event decoded from an Android `GameTextInput` state change or IME action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AndroidTextEditEvent {
    /// Insert literal UTF-8 text at the current caret (never empty and free of `\r` / `\n`).
    InsertText(String),
    /// Delete the active selection once, or delete `N` characters backward from the caret.
    Backspace(usize),
    /// Delete `N` characters forward from the caret.
    DeleteForward(usize),
    /// Move the caret horizontally (`< 0` moves left, `> 0` moves right).
    MoveCaret(isize),
    /// Extend or create a selection `N` characters to the right using Shift+ArrowRight.
    SelectRight(usize),
    /// Submit a single-line field or insert a newline in a multi-line field.
    Enter,
    /// Soft keyboard was dismissed while text input was active.
    KeyboardDismissed,
}

/// Converts a Java/Android UTF-16 code-unit offset into a Unicode scalar (`char`) index in `text`.
///
/// Negative offsets (used by `GameTextInput` when no selection range is set) resolve to the end
/// of `text`. Offsets falling inside a UTF-16 surrogate pair snap cleanly to the char boundary.
#[must_use]
pub fn utf16_offset_to_char_index(text: &str, utf16_offset: i32) -> usize {
    if utf16_offset < 0 {
        return text.chars().count();
    }
    let target = utf16_offset as usize;
    let mut u16_acc = 0usize;
    let mut char_idx = 0usize;
    for ch in text.chars() {
        if target <= u16_acc {
            return char_idx;
        }
        let next_acc = u16_acc.saturating_add(ch.len_utf16());
        if target < next_acc {
            return char_idx;
        }
        u16_acc = next_acc;
        char_idx += 1;
    }
    char_idx
}

/// Converts a Unicode scalar (`char`) index in `text` into a Java/Android UTF-16 code-unit offset.
#[must_use]
pub fn char_index_to_utf16_offset(text: &str, char_index: usize) -> i32 {
    let mut u16_len = 0usize;
    for ch in text.chars().take(char_index) {
        u16_len = u16_len.saturating_add(ch.len_utf16());
    }
    u16_len.min(i32::MAX as usize) as i32
}

fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn common_prefix_len(a: &[char], b: &[char]) -> usize {
    a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count()
}

fn common_suffix_len(a: &[char], b: &[char]) -> usize {
    a.iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count()
}

fn emit_inserted_chars(chars: &[char], out: &mut Vec<AndroidTextEditEvent>) {
    let mut run = String::new();
    let mut idx = 0usize;
    while idx < chars.len() {
        let ch = chars[idx];
        if ch == '\r' || ch == '\n' {
            if !run.is_empty() {
                out.push(AndroidTextEditEvent::InsertText(std::mem::take(&mut run)));
            }
            out.push(AndroidTextEditEvent::Enter);
            if ch == '\r' && chars.get(idx + 1).copied() == Some('\n') {
                idx += 1;
            }
        } else {
            run.push(ch);
        }
        idx += 1;
    }
    if !run.is_empty() {
        out.push(AndroidTextEditEvent::InsertText(run));
    }
}

fn push_move_caret(delta: isize, out: &mut Vec<AndroidTextEditEvent>) {
    if delta == 0 {
        return;
    }
    let steps = delta.unsigned_abs().min(MAX_REPEAT_STEPS);
    if steps == 0 {
        return;
    }
    let signed = if delta < 0 {
        -(steps as isize)
    } else {
        steps as isize
    };
    out.push(AndroidTextEditEvent::MoveCaret(signed));
}

fn emit_caret_change_only(
    prev_s: usize,
    prev_e: usize,
    new_s: usize,
    new_e: usize,
    out: &mut Vec<AndroidTextEditEvent>,
) {
    if (new_s, new_e) == (prev_s, prev_e) {
        return;
    }
    let caret = if prev_s < prev_e {
        if new_s >= prev_e {
            out.push(AndroidTextEditEvent::MoveCaret(1));
            prev_e
        } else {
            out.push(AndroidTextEditEvent::MoveCaret(-1));
            prev_s
        }
    } else {
        prev_s
    };
    let delta = new_s as isize - caret as isize;
    push_move_caret(delta, out);
    if new_s < new_e {
        let count = (new_e - new_s).min(MAX_REPEAT_STEPS);
        if count > 0 {
            out.push(AndroidTextEditEvent::SelectRight(count));
        }
    }
}

fn best_diff_split(
    base_chars: &[char],
    new_chars: &[char],
    base_caret: usize,
    new_caret: usize,
) -> (usize, usize, usize) {
    let full_prefix = common_prefix_len(base_chars, new_chars);
    let p_a = full_prefix.min(base_caret).min(new_caret);
    let s_a = common_suffix_len(&base_chars[p_a..], &new_chars[p_a..]);
    let cost_a = (base_chars.len() - p_a - s_a) + (new_chars.len() - p_a - s_a);

    let p_b = full_prefix;
    let s_b = common_suffix_len(&base_chars[p_b..], &new_chars[p_b..]);
    let cost_b = (base_chars.len() - p_b - s_b) + (new_chars.len() - p_b - s_b);

    let (prefix, suffix) = if cost_a <= cost_b {
        (p_a, s_a)
    } else {
        (p_b, s_b)
    };
    let old_end = base_chars.len() - suffix;
    let new_end = new_chars.len() - suffix;
    (prefix, old_end, new_end)
}

fn emit_edit_region(
    base_caret: usize,
    prefix: usize,
    old_end: usize,
    new_chars: &[char],
    new_end: usize,
    out: &mut Vec<AndroidTextEditEvent>,
) {
    let del_count = old_end.saturating_sub(prefix);
    if del_count == 0 {
        push_move_caret(prefix as isize - base_caret as isize, out);
    } else if base_caret == prefix {
        out.push(AndroidTextEditEvent::DeleteForward(
            del_count.min(MAX_REPEAT_STEPS),
        ));
    } else if base_caret > prefix && base_caret <= old_end {
        let back = (base_caret - prefix).min(MAX_REPEAT_STEPS);
        let fwd = (old_end - base_caret).min(MAX_REPEAT_STEPS);
        if back > 0 {
            out.push(AndroidTextEditEvent::Backspace(back));
        }
        if fwd > 0 {
            out.push(AndroidTextEditEvent::DeleteForward(fwd));
        }
    } else {
        push_move_caret(old_end as isize - base_caret as isize, out);
        out.push(AndroidTextEditEvent::Backspace(
            del_count.min(MAX_REPEAT_STEPS),
        ));
    }
    if new_end > prefix {
        emit_inserted_chars(&new_chars[prefix..new_end], out);
    }
}

fn diff_text_state(
    prev_chars: &[char],
    prev_s: usize,
    prev_e: usize,
    new_chars: &[char],
    new_s: usize,
    new_e: usize,
) -> Vec<AndroidTextEditEvent> {
    let mut out = Vec::new();
    if new_chars == prev_chars {
        emit_caret_change_only(prev_s, prev_e, new_s, new_e, &mut out);
        return out;
    }

    let mut owned_base = Vec::new();
    let (base_chars, base_caret) = if prev_s < prev_e {
        out.push(AndroidTextEditEvent::Backspace(1));
        owned_base.reserve(prev_chars.len().saturating_sub(prev_e - prev_s));
        owned_base.extend_from_slice(&prev_chars[..prev_s]);
        owned_base.extend_from_slice(&prev_chars[prev_e..]);
        (owned_base.as_slice(), prev_s)
    } else {
        (prev_chars, prev_s)
    };

    if base_chars == new_chars {
        push_move_caret(new_s as isize - base_caret as isize, &mut out);
    } else {
        let (prefix, old_end, new_end) = best_diff_split(base_chars, new_chars, base_caret, new_s);
        emit_edit_region(base_caret, prefix, old_end, new_chars, new_end, &mut out);
        push_move_caret(new_s as isize - new_end as isize, &mut out);
    }

    if new_s < new_e {
        let count = (new_e - new_s).min(MAX_REPEAT_STEPS);
        if count > 0 {
            out.push(AndroidTextEditEvent::SelectRight(count));
        }
    }
    out
}

/// Shadow buffer and event queue tracking the active Android `GameTextInput` session.
#[derive(Default)]
pub struct AndroidImeState {
    session_generation: u64,
    is_multiline: bool,
    prev_chars: Vec<char>,
    prev_sel_start: usize,
    prev_sel_end: usize,
    pending_events: VecDeque<AndroidTextEditEvent>,
}

impl AndroidImeState {
    /// Returns the monotonic generation token of the current IME session.
    #[must_use]
    pub fn session_generation(&self) -> u64 {
        self.session_generation
    }

    fn enqueue_event(&mut self, event: AndroidTextEditEvent) {
        if self.pending_events.len() >= MAX_PENDING_TEXT_EVENTS {
            let _ = self.pending_events.pop_front();
        }
        self.pending_events.push_back(event);
    }

    /// Starts a fresh IME tracking session seeded with `text` and character selection `[sel_start_char, sel_end_char]`.
    pub fn reset_session(
        &mut self,
        text: &str,
        sel_start_char: usize,
        sel_end_char: usize,
        is_multiline: bool,
    ) -> u64 {
        let bounded = truncate_utf8_bytes(text, MAX_IME_TEXT_BYTES);
        let chars: Vec<char> = bounded.chars().collect();
        let len = chars.len();
        let s = sel_start_char.min(sel_end_char).min(len);
        let e = sel_start_char.max(sel_end_char).min(len);

        self.session_generation = self.session_generation.wrapping_add(1).max(1);
        self.is_multiline = is_multiline;
        self.prev_chars = chars;
        self.prev_sel_start = s;
        self.prev_sel_end = e;
        self.pending_events.clear();
        self.session_generation
    }

    /// Applies an Android `GameTextInput.Listener.stateChanged` snapshot, returning `true` if
    /// any incremental events were queued.
    pub fn push_state_update(
        &mut self,
        session_gen: u64,
        raw_text: &str,
        sel_start_utf16: i32,
        sel_end_utf16: i32,
        dismissed: bool,
    ) -> bool {
        if session_gen != self.session_generation {
            return false;
        }
        let bounded = truncate_utf8_bytes(raw_text, MAX_IME_TEXT_BYTES);
        let new_chars: Vec<char> = bounded.chars().collect();
        let new_len = new_chars.len();
        let a = utf16_offset_to_char_index(bounded, sel_start_utf16);
        let b = utf16_offset_to_char_index(bounded, sel_end_utf16);
        let new_s = a.min(b).min(new_len);
        let new_e = a.max(b).min(new_len);

        let events = diff_text_state(
            &self.prev_chars,
            self.prev_sel_start,
            self.prev_sel_end,
            &new_chars,
            new_s,
            new_e,
        );
        let had_events = !events.is_empty() || dismissed;
        for ev in events {
            self.enqueue_event(ev);
        }
        if dismissed {
            self.enqueue_event(AndroidTextEditEvent::KeyboardDismissed);
        }

        self.prev_chars = new_chars;
        self.prev_sel_start = new_s;
        self.prev_sel_end = new_e;
        had_events
    }

    /// Translates an Android `EditorInfo` action callback into an `Enter` submission event for
    /// single-line fields, returning `true` if an event was queued.
    pub fn push_editor_action(&mut self, session_gen: u64, action: i32) -> bool {
        if session_gen != self.session_generation {
            return false;
        }
        if !self.is_multiline
            && matches!(
                action,
                IME_ACTION_DONE
                    | IME_ACTION_GO
                    | IME_ACTION_SEARCH
                    | IME_ACTION_SEND
                    | IME_ACTION_UNSPECIFIED
            )
        {
            self.enqueue_event(AndroidTextEditEvent::Enter);
            return true;
        }
        false
    }

    /// Drains all queued incremental text-edit events in arrival order.
    pub fn drain_events(&mut self) -> Vec<AndroidTextEditEvent> {
        self.pending_events.drain(..).collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    struct TextBufSim {
        chars: Vec<char>,
        sel_start: usize,
        sel_end: usize,
        multiline: bool,
        enter_submissions: usize,
        dismissed_count: usize,
    }

    impl TextBufSim {
        fn new(initial: &str, sel_start: usize, sel_end: usize, multiline: bool) -> Self {
            let chars: Vec<char> = initial.chars().collect();
            let len = chars.len();
            Self {
                chars,
                sel_start: sel_start.min(sel_end).min(len),
                sel_end: sel_start.max(sel_end).min(len),
                multiline,
                enter_submissions: 0,
                dismissed_count: 0,
            }
        }

        fn text(&self) -> String {
            self.chars.iter().collect()
        }

        fn delete_selection(&mut self) {
            if self.sel_start < self.sel_end {
                self.chars.drain(self.sel_start..self.sel_end);
                self.sel_end = self.sel_start;
            }
        }

        fn apply_events(&mut self, events: &[AndroidTextEditEvent]) {
            for ev in events {
                match ev {
                    AndroidTextEditEvent::InsertText(s) => {
                        self.delete_selection();
                        let ins: Vec<char> = s.chars().collect();
                        let len = ins.len();
                        self.chars.splice(self.sel_start..self.sel_start, ins);
                        self.sel_start += len;
                        self.sel_end = self.sel_start;
                    }
                    AndroidTextEditEvent::Backspace(n) => {
                        for _ in 0..*n {
                            if self.sel_start < self.sel_end {
                                self.delete_selection();
                            } else if self.sel_start > 0 {
                                self.chars.remove(self.sel_start - 1);
                                self.sel_start -= 1;
                                self.sel_end = self.sel_start;
                            }
                        }
                    }
                    AndroidTextEditEvent::DeleteForward(n) => {
                        for _ in 0..*n {
                            if self.sel_start < self.sel_end {
                                self.delete_selection();
                            } else if self.sel_start < self.chars.len() {
                                self.chars.remove(self.sel_start);
                            }
                        }
                    }
                    AndroidTextEditEvent::MoveCaret(delta) => {
                        if *delta < 0 {
                            for _ in 0..delta.unsigned_abs() {
                                if self.sel_start < self.sel_end {
                                    self.sel_end = self.sel_start;
                                } else if self.sel_start > 0 {
                                    self.sel_start -= 1;
                                    self.sel_end = self.sel_start;
                                }
                            }
                        } else {
                            for _ in 0..(*delta as usize) {
                                if self.sel_start < self.sel_end {
                                    self.sel_start = self.sel_end;
                                } else if self.sel_start < self.chars.len() {
                                    self.sel_start += 1;
                                    self.sel_end = self.sel_start;
                                }
                            }
                        }
                    }
                    AndroidTextEditEvent::SelectRight(n) => {
                        for _ in 0..*n {
                            if self.sel_end < self.chars.len() {
                                self.sel_end += 1;
                            }
                        }
                    }
                    AndroidTextEditEvent::Enter => {
                        if self.multiline {
                            self.delete_selection();
                            self.chars.insert(self.sel_start, '\n');
                            self.sel_start += 1;
                            self.sel_end = self.sel_start;
                        } else {
                            self.enter_submissions += 1;
                        }
                    }
                    AndroidTextEditEvent::KeyboardDismissed => {
                        self.dismissed_count += 1;
                    }
                }
            }
        }
    }

    #[test]
    fn utf16_char_roundtrip_handles_polish_cjk_emoji_and_hostile_offsets() {
        let sample = "Łódź😀文";
        assert_eq!(utf16_offset_to_char_index(sample, -1), 6);
        assert_eq!(utf16_offset_to_char_index(sample, 0), 0);
        assert_eq!(utf16_offset_to_char_index(sample, 4), 4);
        assert_eq!(utf16_offset_to_char_index(sample, 5), 4);
        assert_eq!(utf16_offset_to_char_index(sample, 6), 5);
        assert_eq!(utf16_offset_to_char_index(sample, 7), 6);
        assert_eq!(utf16_offset_to_char_index(sample, 999), 6);

        assert_eq!(char_index_to_utf16_offset(sample, 4), 4);
        assert_eq!(char_index_to_utf16_offset(sample, 5), 6);
        assert_eq!(char_index_to_utf16_offset(sample, 6), 7);
        assert_eq!(char_index_to_utf16_offset(sample, 99), 7);
    }

    #[test]
    fn sequential_typing_diacritics_emoji_and_backspace_replay_cleanly() {
        let mut ime = AndroidImeState::default();
        let g = ime.reset_session("", 0, 0, false);
        let mut sim = TextBufSim::new("", 0, 0, false);

        let steps = [
            ("K", 1, 1),
            ("Ka", 2, 2),
            ("Kar", 3, 3),
            ("Karo", 4, 4),
            ("Karol", 5, 5),
            ("Karolł", 6, 6),
            ("Karolł😀", 8, 8),
            ("Karolł", 6, 6),
            ("Karol", 5, 5),
        ];
        for &(txt, s, e) in &steps {
            assert!(ime.push_state_update(g, txt, s, e, false));
            let evs = ime.drain_events();
            sim.apply_events(&evs);
            assert_eq!(sim.text(), txt);
            let s_char = utf16_offset_to_char_index(txt, s);
            let e_char = utf16_offset_to_char_index(txt, e);
            assert_eq!((sim.sel_start, sim.sel_end), (s_char, e_char));
        }

        // Duplicate identical snapshot emits nothing.
        assert!(!ime.push_state_update(g, "Karol", 5, 5, false));
        assert!(ime.drain_events().is_empty());
    }

    #[test]
    fn middle_of_word_repeated_chars_and_autocorrect_minimal_diff() {
        let mut ime = AndroidImeState::default();
        let g = ime.reset_session("helo", 3, 3, false);
        let mut sim = TextBufSim::new("helo", 3, 3, false);

        // Insert another 'l' at caret 3 -> "hello" at caret 4.
        assert!(ime.push_state_update(g, "hello", 4, 4, false));
        let evs = ime.drain_events();
        assert_eq!(evs, vec![AndroidTextEditEvent::InsertText("l".into())]);
        sim.apply_events(&evs);
        assert_eq!(sim.text(), "hello");
        assert_eq!((sim.sel_start, sim.sel_end), (4, 4));

        // Backspace in middle at caret 2 -> "hllo" at caret 1? Reset to caret 2 first.
        assert!(ime.push_state_update(g, "hello", 2, 2, false));
        sim.apply_events(&ime.drain_events());
        assert_eq!((sim.sel_start, sim.sel_end), (2, 2));

        assert!(ime.push_state_update(g, "hllo", 1, 1, false));
        let evs = ime.drain_events();
        assert_eq!(evs, vec![AndroidTextEditEvent::Backspace(1)]);
        sim.apply_events(&evs);
        assert_eq!(sim.text(), "hllo");
        assert_eq!((sim.sel_start, sim.sel_end), (1, 1));

        // Autocorrect replacement in a multi-word sentence.
        let g2 = ime.reset_session("teh quick fox", 3, 3, false);
        let mut sim2 = TextBufSim::new("teh quick fox", 3, 3, false);
        assert!(ime.push_state_update(g2, "the quick fox", 3, 3, false));
        sim2.apply_events(&ime.drain_events());
        assert_eq!(sim2.text(), "the quick fox");
        assert_eq!((sim2.sel_start, sim2.sel_end), (3, 3));
    }

    #[test]
    fn selection_replacement_deletion_and_cursor_scrubbing() {
        let mut ime = AndroidImeState::default();
        let g = ime.reset_session("hello world", 6, 11, false);
        let mut sim = TextBufSim::new("hello world", 6, 11, false);

        // Replace selected "world" with "Rust"
        assert!(ime.push_state_update(g, "hello Rust", 10, 10, false));
        sim.apply_events(&ime.drain_events());
        assert_eq!(sim.text(), "hello Rust");
        assert_eq!((sim.sel_start, sim.sel_end), (10, 10));

        // Select "hello" [0, 5] then collapse cursor to middle without editing text
        assert!(ime.push_state_update(g, "hello Rust", 0, 5, false));
        sim.apply_events(&ime.drain_events());
        assert_eq!((sim.sel_start, sim.sel_end), (0, 5));

        assert!(ime.push_state_update(g, "hello Rust", 3, 3, false));
        sim.apply_events(&ime.drain_events());
        assert_eq!((sim.sel_start, sim.sel_end), (3, 3));

        // Forward-delete after caret 3 -> "hel Rust" at caret 3
        assert!(ime.push_state_update(g, "hel Rust", 3, 3, false));
        sim.apply_events(&ime.drain_events());
        assert_eq!(sim.text(), "hel Rust");
        assert_eq!((sim.sel_start, sim.sel_end), (3, 3));
    }

    #[test]
    fn multiline_newlines_editor_actions_and_dismiss_preserve_final_text() {
        let mut ime = AndroidImeState::default();
        let g_multi = ime.reset_session("line1", 5, 5, true);
        let mut sim_multi = TextBufSim::new("line1", 5, 5, true);

        // Newlines split cleanly into Enter events; editor action ignored in multiline.
        assert!(!ime.push_editor_action(g_multi, IME_ACTION_DONE));
        assert!(ime.push_state_update(g_multi, "line1\r\nline2", 12, 12, true));
        let evs = ime.drain_events();
        assert_eq!(
            evs,
            vec![
                AndroidTextEditEvent::Enter,
                AndroidTextEditEvent::InsertText("line2".into()),
                AndroidTextEditEvent::KeyboardDismissed,
            ]
        );
        sim_multi.apply_events(&evs);
        assert_eq!(sim_multi.text(), "line1\nline2");
        assert_eq!(sim_multi.dismissed_count, 1);

        // Singleline accepts DONE/GO/SEARCH/SEND and ignores NONE/NEXT; stale gen rejected.
        let g_single = ime.reset_session("", 0, 0, false);
        assert!(!ime.push_state_update(g_multi, "stale", 5, 5, false));
        assert!(!ime.push_editor_action(g_multi, IME_ACTION_DONE));
        assert!(!ime.push_editor_action(g_single, IME_ACTION_NONE));
        assert!(!ime.push_editor_action(g_single, IME_ACTION_NEXT));
        assert!(ime.push_editor_action(g_single, IME_ACTION_DONE));
        assert_eq!(ime.drain_events(), vec![AndroidTextEditEvent::Enter]);
    }

    #[test]
    fn hostile_oversized_strings_and_queue_caps_never_panic() {
        let mut ime = AndroidImeState::default();
        let g = ime.reset_session("", 999_999, 5, false);
        let huge = "😀".repeat(MAX_IME_TEXT_BYTES);
        assert!(ime.push_state_update(g, &huge, -1, 999_999, false));
        let evs = ime.drain_events();
        assert!(!evs.is_empty());

        for idx in 0..400 {
            let s = format!("step{idx}");
            let len = s.chars().count() as i32;
            assert!(ime.push_state_update(g, &s, len, len, false));
        }
        let drained = ime.drain_events();
        assert!(drained.len() <= MAX_PENDING_TEXT_EVENTS);
    }

    #[test]
    fn deterministic_fuzz_transitions_preserve_exact_text_and_selection() {
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next_u32 = || -> u32 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 32) as u32
        };
        let alphabet = ['a', 'b', 'a', 'ł', '😀', ' ', '\n', 'X'];

        for &multiline in &[false, true] {
            let mut ime = AndroidImeState::default();
            let g = ime.reset_session("init", 2, 2, multiline);
            let mut sim = TextBufSim::new("init", 2, 2, multiline);

            for _ in 0..160 {
                let mut chars: Vec<char> = sim.text().chars().collect();
                let op = next_u32() % 5;
                let (ns, ne) = match op {
                    0 => {
                        // Replace random range with 0..4 random chars.
                        let a = if chars.is_empty() {
                            0
                        } else {
                            (next_u32() as usize) % (chars.len() + 1)
                        };
                        let b = if chars.is_empty() {
                            0
                        } else {
                            (next_u32() as usize) % (chars.len() + 1)
                        };
                        let (lo, hi) = (a.min(b), a.max(b));
                        let ins_len = (next_u32() % 4) as usize;
                        let mut ins = Vec::with_capacity(ins_len);
                        for _ in 0..ins_len {
                            let mut ch = alphabet[(next_u32() as usize) % alphabet.len()];
                            if !multiline && ch == '\n' {
                                ch = 'Z';
                            }
                            ins.push(ch);
                        }
                        chars.splice(lo..hi, ins);
                        let p = lo + ins_len;
                        (p, p)
                    }
                    1 | 2 => {
                        // Move or set selection on unchanged text.
                        let a = if chars.is_empty() {
                            0
                        } else {
                            (next_u32() as usize) % (chars.len() + 1)
                        };
                        let b = if next_u32().is_multiple_of(3) && !chars.is_empty() {
                            (next_u32() as usize) % (chars.len() + 1)
                        } else {
                            a
                        };
                        (a.min(b), a.max(b))
                    }
                    _ => {
                        // Single backspace or append at current selection.
                        if sim.sel_start < sim.sel_end {
                            chars.drain(sim.sel_start..sim.sel_end);
                            (sim.sel_start, sim.sel_start)
                        } else if sim.sel_start > 0 && !chars.is_empty() {
                            let idx = sim.sel_start.min(chars.len()) - 1;
                            chars.remove(idx);
                            (idx, idx)
                        } else {
                            chars.push('a');
                            (chars.len(), chars.len())
                        }
                    }
                };
                let next_str: String = chars.iter().collect();
                let u16_s = char_index_to_utf16_offset(&next_str, ns);
                let u16_e = char_index_to_utf16_offset(&next_str, ne);
                ime.push_state_update(g, &next_str, u16_s, u16_e, false);
                sim.apply_events(&ime.drain_events());
                assert_eq!(sim.text(), next_str);
                assert_eq!((sim.sel_start, sim.sel_end), (ns, ne));
            }
        }
    }
}

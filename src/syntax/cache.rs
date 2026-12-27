use std::ops::Range;

use meridian_toolkit::{CodeBuffer, CodeSpan};

use super::markdown::{BlockState, highlight_markdown_line};

const CHECKPOINT_STRIDE: usize = 32;

pub(super) struct WindowBuf {
    pub(super) start: usize,
    pub(super) spans: Vec<Vec<CodeSpan>>,
    pub(super) states: Vec<BlockState>,
}

#[derive(Default)]
pub(super) struct HighlighterCache {
    pub(super) buffer_version: u64,
    pub(super) line_count: usize,
    pub(super) dark_mode: bool,
    pub(super) line_versions: Vec<u64>,
    pub(super) checkpoints: Vec<BlockState>,
    pub(super) window_start: usize,
    pub(super) window_spans: Vec<Vec<CodeSpan>>,
    pub(super) window_states: Vec<BlockState>,
    end_state: Option<(usize, BlockState)>,
    #[cfg(test)]
    pub(super) parsed_lines: usize,
}

impl HighlighterCache {
    pub(super) fn take_window(&mut self) -> WindowBuf {
        WindowBuf {
            start: self.window_start,
            spans: std::mem::take(&mut self.window_spans),
            states: std::mem::take(&mut self.window_states),
        }
    }

    pub(super) fn reset(&mut self, dark_mode: bool) {
        self.buffer_version = 0;
        self.line_count = 0;
        self.dark_mode = dark_mode;
        self.line_versions.clear();
        self.checkpoints.clear();
        self.window_start = 0;
        self.window_spans.clear();
        self.window_states.clear();
        self.end_state = None;
    }

    pub(super) fn ensure_root_checkpoint(&mut self) {
        if self.checkpoints.is_empty() {
            self.checkpoints.push(BlockState::Normal);
        }
    }

    pub(super) fn first_dirty_line(&self, buffer: &CodeBuffer, limit: usize) -> usize {
        let shared = self.line_versions.len().min(limit);
        for (idx, &version) in self.line_versions.iter().enumerate().take(shared) {
            if buffer.line_version(idx).unwrap_or(0) != version {
                return idx;
            }
        }
        shared
    }

    fn last_dirty_line(&self, buffer: &CodeBuffer, from: usize, limit: usize) -> usize {
        let shared = self.line_versions.len().min(limit);
        for idx in (from..shared).rev() {
            if buffer.line_version(idx).unwrap_or(0) != self.line_versions[idx] {
                return idx;
            }
        }
        from
    }

    pub(super) fn rewind_for_edit(&mut self, dirty_from: usize, start_visible: usize) -> usize {
        let keep = (dirty_from / CHECKPOINT_STRIDE) + 1;
        self.checkpoints.truncate(keep);
        self.ensure_root_checkpoint();
        let resume_line = (self.checkpoints.len() - 1) * CHECKPOINT_STRIDE;
        resume_line.min(start_visible) / CHECKPOINT_STRIDE
    }

    pub(super) fn downstream_spans_changed(
        &self,
        dirty_from: usize,
        prev_start: usize,
        prev_spans: &[Vec<CodeSpan>],
    ) -> bool {
        let prev_end = prev_start + prev_spans.len();
        let cur_end = self.window_start + self.window_spans.len();
        let overlap_start = (dirty_from + 1).max(self.window_start).max(prev_start);
        let overlap_end = cur_end.min(prev_end);
        for idx in overlap_start..overlap_end {
            if self.window_spans[idx - self.window_start] != prev_spans[idx - prev_start] {
                return true;
            }
        }
        false
    }

    fn state_before_dirty(
        &mut self,
        buffer: &CodeBuffer,
        dirty_from: usize,
        prev: &WindowBuf,
        dark_mode: bool,
    ) -> BlockState {
        if dirty_from > prev.start {
            return prev.states[dirty_from - 1 - prev.start].clone();
        }
        let anchor_idx = (dirty_from / CHECKPOINT_STRIDE).min(self.checkpoints.len() - 1);
        let anchor_line = anchor_idx * CHECKPOINT_STRIDE;
        let mut state = self.checkpoints[anchor_idx].clone();
        let mut line_buf = String::new();
        let mut hl_state = None;
        for idx in anchor_line..dirty_from {
            let text = buffer.line(idx).unwrap_or("");
            let _ = highlight_markdown_line(
                text,
                &mut line_buf,
                &mut state,
                &mut hl_state,
                dark_mode,
                false,
            );
            #[cfg(test)]
            {
                self.parsed_lines += 1;
            }
        }
        state
    }

    fn move_prev_slice(prev: &mut WindowBuf, range: Range<usize>, out: &mut WindowBuf) {
        for idx in range {
            let rel = idx - prev.start;
            out.spans.push(std::mem::take(&mut prev.spans[rel]));
            out.states.push(std::mem::take(&mut prev.states[rel]));
        }
    }

    fn install_window(&mut self, buf: WindowBuf, end_line: usize) {
        self.window_start = buf.start;
        self.end_state = buf.states.last().cloned().map(|s| (end_line, s));
        self.window_spans = buf.spans;
        self.window_states = buf.states;
    }

    pub(super) fn try_converging_edit(
        &mut self,
        buffer: &CodeBuffer,
        visible: Range<usize>,
        dirty_from: usize,
        prev: &mut WindowBuf,
        dark_mode: bool,
    ) -> Option<bool> {
        let prev_end = prev.start + prev.spans.len();
        if prev.spans.is_empty()
            || prev.states.len() != prev.spans.len()
            || visible.start < prev.start
            || visible.end > prev_end
            || dirty_from < prev.start
        {
            return None;
        }
        let cap = visible.end - visible.start;
        let mut next = WindowBuf {
            start: visible.start,
            spans: Vec::with_capacity(cap),
            states: Vec::with_capacity(cap),
        };
        if dirty_from >= visible.end {
            Self::move_prev_slice(prev, visible.clone(), &mut next);
            self.install_window(next, visible.end);
            return Some(false);
        }
        let mut state = self.state_before_dirty(buffer, dirty_from, prev, dark_mode);
        let last_dirty = self.last_dirty_line(buffer, dirty_from, visible.end);
        Self::move_prev_slice(prev, visible.start..dirty_from.min(visible.end), &mut next);

        let mut line_buf = String::new();
        let mut hl_state = None;
        let mut downstream_changed = false;
        let mut converged_at = None;
        for idx in dirty_from..visible.end {
            let text = buffer.line(idx).unwrap_or("");
            let collect = idx >= visible.start;
            let spans = highlight_markdown_line(
                text,
                &mut line_buf,
                &mut state,
                &mut hl_state,
                dark_mode,
                collect,
            );
            #[cfg(test)]
            {
                self.parsed_lines += 1;
            }
            let version = buffer.line_version(idx).unwrap_or(0);
            if idx < self.line_versions.len() {
                self.line_versions[idx] = version;
            } else {
                self.line_versions.push(version);
            }
            let next_line = idx + 1;
            if next_line.is_multiple_of(CHECKPOINT_STRIDE) {
                self.store_checkpoint(next_line / CHECKPOINT_STRIDE, &state);
            }
            let rel = idx - prev.start;
            if collect {
                if idx > dirty_from && spans != prev.spans[rel] {
                    downstream_changed = true;
                }
                next.spans.push(spans);
                next.states.push(state.clone());
            }
            if idx >= last_dirty && state == prev.states[rel] {
                converged_at = Some(idx);
                break;
            }
        }

        if let Some(converged_idx) = converged_at {
            Self::move_prev_slice(
                prev,
                (converged_idx + 1).max(visible.start)..visible.end,
                &mut next,
            );
        } else {
            let keep = (visible.end / CHECKPOINT_STRIDE) + 1;
            self.checkpoints.truncate(keep);
            self.line_versions.truncate(visible.end);
            downstream_changed = true;
        }
        self.install_window(next, visible.end);
        Some(downstream_changed)
    }

    fn parse_range(
        &mut self,
        buffer: &CodeBuffer,
        lines: Range<usize>,
        collect_from: usize,
        state: &mut BlockState,
        dark_mode: bool,
        out: &mut WindowBuf,
    ) {
        let mut line_buf = String::new();
        let mut hl_state = None;
        for idx in lines {
            let text = buffer.line(idx).unwrap_or("");
            let spans = highlight_markdown_line(
                text,
                &mut line_buf,
                state,
                &mut hl_state,
                dark_mode,
                idx >= collect_from,
            );
            #[cfg(test)]
            {
                self.parsed_lines += 1;
            }
            let next_line = idx + 1;
            if next_line.is_multiple_of(CHECKPOINT_STRIDE) {
                self.store_checkpoint(next_line / CHECKPOINT_STRIDE, state);
            }
            if idx >= self.line_versions.len() {
                self.line_versions
                    .push(buffer.line_version(idx).unwrap_or(0));
            }
            if idx >= collect_from {
                out.spans.push(spans);
                out.states.push(state.clone());
            }
        }
    }

    pub(super) fn advance_window(
        &mut self,
        buffer: &CodeBuffer,
        anchor_idx: usize,
        visible: Range<usize>,
        dark_mode: bool,
    ) {
        let anchor_line = anchor_idx * CHECKPOINT_STRIDE;
        let mut state = self.checkpoints[anchor_idx].clone();
        let cap = visible.end.saturating_sub(visible.start);
        let mut out = WindowBuf {
            start: visible.start,
            spans: Vec::with_capacity(cap),
            states: Vec::with_capacity(cap),
        };
        self.parse_range(
            buffer,
            anchor_line..visible.end,
            visible.start,
            &mut state,
            dark_mode,
            &mut out,
        );
        self.window_start = visible.start;
        self.window_spans = out.spans;
        self.window_states = out.states;
        self.end_state = Some((visible.end, state));
    }

    pub(super) fn scroll_window(
        &mut self,
        buffer: &CodeBuffer,
        visible: Range<usize>,
        dark_mode: bool,
    ) {
        let prev_start = self.window_start;
        let prev_end = prev_start + self.window_spans.len();
        if visible.start >= prev_start && visible.end <= prev_end {
            return;
        }
        if visible.start >= prev_start
            && visible.start <= prev_end
            && visible.end > prev_end
            && let Some((_, mut state)) = self.end_state.take_if(|(line, _)| *line == prev_end)
        {
            let keep_start = visible
                .start
                .saturating_sub(CHECKPOINT_STRIDE)
                .max(prev_start);
            let drop_count = keep_start - prev_start;
            let mut out = self.take_window();
            out.start = keep_start;
            out.spans.drain(..drop_count);
            out.states.drain(..drop_count);
            let extra = visible.end - prev_end;
            out.spans.reserve(extra);
            out.states.reserve(extra);
            self.parse_range(
                buffer,
                prev_end..visible.end,
                prev_end,
                &mut state,
                dark_mode,
                &mut out,
            );
            self.window_start = keep_start;
            self.window_spans = out.spans;
            self.window_states = out.states;
            self.end_state = Some((visible.end, state));
            return;
        }
        if visible.start < prev_start && visible.end > prev_start && visible.end <= prev_end {
            let anchor_idx = (visible.start / CHECKPOINT_STRIDE).min(self.checkpoints.len() - 1);
            let anchor_line = anchor_idx * CHECKPOINT_STRIDE;
            let mut state = self.checkpoints[anchor_idx].clone();
            let keep_end = (visible.end + CHECKPOINT_STRIDE).min(prev_end);
            let cap = keep_end - visible.start;
            let mut out = WindowBuf {
                start: visible.start,
                spans: Vec::with_capacity(cap),
                states: Vec::with_capacity(cap),
            };
            self.parse_range(
                buffer,
                anchor_line..prev_start,
                visible.start,
                &mut state,
                dark_mode,
                &mut out,
            );
            let overlap = keep_end - prev_start;
            out.spans.extend(self.window_spans.drain(..overlap));
            out.states.extend(self.window_states.drain(..overlap));
            self.install_window(out, keep_end);
            return;
        }
        let anchor_idx = (visible.start / CHECKPOINT_STRIDE).min(self.checkpoints.len() - 1);
        self.advance_window(buffer, anchor_idx, visible, dark_mode);
    }

    fn store_checkpoint(&mut self, slot: usize, state: &BlockState) {
        if slot < self.checkpoints.len() {
            self.checkpoints[slot] = state.clone();
        } else {
            debug_assert_eq!(slot, self.checkpoints.len());
            self.checkpoints.push(state.clone());
        }
    }
}

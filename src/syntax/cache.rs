use std::ops::Range;

use meridian_toolkit::{CodeBuffer, CodeSpan};

use super::markdown::{BlockState, highlight_markdown_line};

const CHECKPOINT_STRIDE: usize = 32;

#[derive(Default)]
pub(super) struct HighlighterCache {
    pub(super) buffer_version: u64,
    pub(super) line_count: usize,
    pub(super) dark_mode: bool,
    pub(super) line_versions: Vec<u64>,
    pub(super) checkpoints: Vec<BlockState>,
    pub(super) window_start: usize,
    pub(super) window_spans: Vec<Vec<CodeSpan>>,
    end_state: Option<(usize, BlockState)>,
    #[cfg(test)]
    pub(super) parsed_lines: usize,
}

impl HighlighterCache {
    pub(super) fn reset(&mut self, dark_mode: bool) {
        self.buffer_version = 0;
        self.line_count = 0;
        self.dark_mode = dark_mode;
        self.line_versions.clear();
        self.checkpoints.clear();
        self.window_start = 0;
        self.window_spans.clear();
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

    fn parse_range(
        &mut self,
        buffer: &CodeBuffer,
        lines: Range<usize>,
        collect_from: usize,
        state: &mut BlockState,
        dark_mode: bool,
        out_spans: &mut Vec<Vec<CodeSpan>>,
    ) {
        let mut line_buf = String::new();
        for idx in lines {
            let text = buffer.line(idx).unwrap_or("");
            let spans =
                highlight_markdown_line(text, &mut line_buf, state, dark_mode, idx >= collect_from);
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
                out_spans.push(spans);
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
        let mut spans = Vec::with_capacity(visible.end.saturating_sub(visible.start));
        self.parse_range(
            buffer,
            anchor_line..visible.end,
            visible.start,
            &mut state,
            dark_mode,
            &mut spans,
        );
        self.window_start = visible.start;
        self.window_spans = spans;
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
            let mut spans = std::mem::take(&mut self.window_spans);
            spans.drain(..(visible.start - prev_start));
            spans.reserve(visible.end - prev_end);
            self.parse_range(
                buffer,
                prev_end..visible.end,
                prev_end,
                &mut state,
                dark_mode,
                &mut spans,
            );
            self.window_start = visible.start;
            self.window_spans = spans;
            self.end_state = Some((visible.end, state));
            return;
        }
        if visible.start < prev_start && visible.end > prev_start && visible.end <= prev_end {
            let anchor_idx = (visible.start / CHECKPOINT_STRIDE).min(self.checkpoints.len() - 1);
            let anchor_line = anchor_idx * CHECKPOINT_STRIDE;
            let mut state = self.checkpoints[anchor_idx].clone();
            let mut spans = Vec::with_capacity(visible.end - visible.start);
            self.parse_range(
                buffer,
                anchor_line..prev_start,
                visible.start,
                &mut state,
                dark_mode,
                &mut spans,
            );
            let overlap = visible.end - prev_start;
            spans.extend(self.window_spans.drain(..overlap));
            self.window_start = visible.start;
            self.window_spans = spans;
            if visible.end < prev_end {
                self.end_state = None;
            }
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

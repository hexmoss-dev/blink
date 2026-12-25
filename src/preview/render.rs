use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

use meridian_toolkit::prelude::*;
use pulldown_cmark::Alignment;

use super::{
    HEADING_SCALES, PreviewBlock, PreviewDoc, PreviewSearch, TableCell, TaskBox, alert_color_rgba,
    formula_inline_run,
};
use crate::{
    conflict::FileFingerprint,
    markdown::{self, html::HtmlAlign},
    math,
};

/// Callbacks and rendering parameters for turning a [`PreviewDoc`] into views.
pub struct PreviewViewOpts<'a, M> {
    pub tab_id: u64,
    pub dark_mode: bool,
    pub font_size: f32,
    pub content_width: f32,
    pub text_font: Option<&'a str>,
    pub monospace_font: Option<&'a str>,
    pub details_open: &'a HashMap<usize, bool>,
    pub search: &'a PreviewSearch,
    pub active_match: Option<usize>,
    pub on_link: Rc<dyn Fn(String) -> M>,
    pub on_toggle_task: Rc<dyn Fn(usize) -> M>,
    pub on_toggle_details: Rc<dyn Fn(usize, bool) -> M>,
    pub on_copy_code: Rc<dyn Fn(usize) -> M>,
}

const MAX_IMAGE_DIM_CACHE: usize = 256;

pub(super) fn cached_image_dimensions(path: &Path) -> Option<(u32, u32)> {
    type ImageDimCache = HashMap<PathBuf, (FileFingerprint, Option<(u32, u32)>)>;
    thread_local! {
        static CACHE: RefCell<ImageDimCache> = RefCell::new(HashMap::new());
    }
    let fp = FileFingerprint::read_from_path(path).ok()?;
    CACHE.with_borrow_mut(|cache| {
        if let Some((cached_fp, dims)) = cache.get(path)
            && *cached_fp == fp
        {
            return *dims;
        }
        let dims = crate::picture::dimensions(path);
        if cache.len() >= MAX_IMAGE_DIM_CACHE {
            cache.clear();
        }
        cache.insert(path.to_path_buf(), (fp, dims));
        dims
    })
}

/// Renders a compiled [`PreviewDoc`] into a column view ready to place in a scroll container.
pub fn render_preview<M: Clone + 'static>(
    doc: &PreviewDoc,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let body = render_blocks(&doc.blocks, opts);
    col![body]
        .clamp(opts.content_width, opts.content_width)
        .align(Align::Fill, Align::Start)
        .margin(Insets::xy(28.0, 20.0))
        .expand_width()
        .into()
}

fn body_font(opts: &PreviewViewOpts<'_, impl Clone>) -> Font {
    let base = Font::BODY.size(opts.font_size);
    match opts.text_font {
        Some(family) => base.family(family),
        None => base,
    }
}

fn code_font(opts: &PreviewViewOpts<'_, impl Clone>) -> Font {
    let base = Font::MONOSPACE.size((opts.font_size * 0.88).max(9.0));
    match opts.monospace_font {
        Some(family) => base.family(family),
        None => base,
    }
}

fn render_blocks<M: Clone + 'static>(
    blocks: &[PreviewBlock],
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let views: Vec<View<M>> = blocks
        .iter()
        .map(|block| render_block(block, opts))
        .collect();
    column(views)
        .spacing(12.0)
        .align(Align::Fill, Align::Start)
        .expand_width()
        .into()
}

fn render_block<M: Clone + 'static>(
    block: &PreviewBlock,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    match block {
        PreviewBlock::Heading {
            level,
            id,
            runs,
            align,
            rich_id,
        } => render_heading(*level, id.as_deref(), runs, *align, *rich_id, opts),
        PreviewBlock::Paragraph {
            runs,
            align,
            anchors,
            rich_id,
        } => render_paragraph(runs, *align, anchors, *rich_id, opts),
        PreviewBlock::DisplayMath {
            latex,
            formula,
            rich_id,
        } => render_display_math(latex, formula, *rich_id, opts),
        PreviewBlock::CodeBlock {
            language,
            runs,
            rich_id,
            ..
        } => render_code_block(language, runs, *rich_id, opts),
        PreviewBlock::BlockQuote { alert, blocks } => {
            let accent = Some(match alert {
                Some(kind) => Paint::Color(alert_color_rgba(*kind, opts.dark_mode)),
                None => Paint::Foreground(0.32),
            });
            callout_box(accent, render_blocks(blocks, opts))
        }
        PreviewBlock::ListItem {
            depth,
            marker,
            task,
            blocks,
        } => render_list_item(*depth, marker, task.as_ref(), blocks, opts),
        PreviewBlock::Table { alignments, rows } => render_table(alignments, rows, opts),
        PreviewBlock::Details {
            id,
            summary,
            default_open,
            blocks,
            summary_rich_id,
        } => render_details(*id, summary, *default_open, blocks, *summary_rich_id, opts),
        PreviewBlock::Image {
            path,
            alt,
            width,
            align,
            dimensions,
        } => render_image(path, alt, *width, *align, *dimensions, opts),
        PreviewBlock::DefinitionTerm { runs, rich_id } => {
            make_rich_view(runs.clone(), body_font(opts).bold(), None, *rich_id, opts)
        }
        PreviewBlock::DefinitionDesc { blocks } => col![render_blocks(blocks, opts)]
            .margin(Insets {
                left: 20.0,
                ..Insets::default()
            })
            .expand_width()
            .into(),
        PreviewBlock::Rule => empty()
            .min_size(0.0, 1.0)
            .background(Paint::Foreground(0.18))
            .margin(Insets::y(6.0))
            .expand_width()
            .hidden_from_access(),
    }
}

fn make_rich_view<M: Clone + 'static>(
    runs: Vec<RichRun>,
    font: Font,
    align: Option<HtmlAlign>,
    rich_id: usize,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let (highlights, active) = opts.search.highlights_for(rich_id, opts.active_match);
    let on_link = Rc::clone(&opts.on_link);
    let mut rt = rich_text(runs)
        .font(font)
        .highlights(highlights, active)
        .on_link(move |href| on_link(href));
    if align == Some(HtmlAlign::Center) {
        rt = rt.centred();
    }
    let view: View<M> = rt
        .expand_width()
        .key(("preview-rich", opts.tab_id, rich_id))
        .into();
    match align {
        Some(HtmlAlign::Center) => col![view.align(Align::Center, Align::Start)]
            .expand_width()
            .into(),
        Some(HtmlAlign::Right) => col![view.align(Align::End, Align::Start)]
            .expand_width()
            .into(),
        _ => view,
    }
}

fn render_heading<M: Clone + 'static>(
    level: u8,
    id: Option<&str>,
    runs: &[RichRun],
    align: Option<HtmlAlign>,
    rich_id: usize,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let idx = usize::from(level.clamp(1, 6) - 1);
    let scale = HEADING_SCALES[idx];
    let font = body_font(opts).size(opts.font_size * scale).bold();
    let top_margin = if level <= 2 { 10.0 } else { 6.0 };
    let mut view = make_rich_view(runs.to_vec(), font, align, rich_id, opts).margin(Insets {
        top: top_margin,
        ..Insets::default()
    });
    if let Some(anchor) = id {
        view = col![view]
            .expand_width()
            .key(("anchor", opts.tab_id, anchor.to_owned()))
            .into();
    }
    view
}

fn render_paragraph<M: Clone + 'static>(
    runs: &[RichRun],
    align: Option<HtmlAlign>,
    anchors: &[String],
    rich_id: usize,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let mut view = make_rich_view(runs.to_vec(), body_font(opts), align, rich_id, opts);
    for anchor in anchors {
        view = col![view]
            .expand_width()
            .key(("anchor", opts.tab_id, anchor.clone()))
            .into();
    }
    view
}

fn render_display_math<M: Clone + 'static>(
    latex: &str,
    formula: &Rc<math::Formula>,
    rich_id: usize,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let run = formula_inline_run(Rc::clone(formula), latex, opts.font_size, None);
    let (highlights, active) = opts.search.highlights_for(rich_id, opts.active_match);
    rich_text([run])
        .font(body_font(opts))
        .centred()
        .highlights(highlights, active)
        .expand_width()
        .margin(Insets::y(6.0))
        .key(("preview-rich", opts.tab_id, rich_id))
        .into()
}

fn render_code_block<M: Clone + 'static>(
    language: &str,
    runs: &[RichRun],
    rich_id: usize,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let (highlights, active) = opts.search.highlights_for(rich_id, opts.active_match);
    let code_view = rich_text(runs.to_vec())
        .font(code_font(opts))
        .wrap(false)
        .highlights(highlights, active)
        .key(("preview-rich", opts.tab_id, rich_id));

    let copy_msg = (opts.on_copy_code)(rich_id);
    let copy_btn = icon_button("edit-copy-symbolic", crate::tr!("copy-code"))
        .on_press(copy_msg)
        .align(Align::End, Align::Start);

    let header: Option<View<M>> = (!language.is_empty()).then(|| {
        label(language.to_owned())
            .font(Font::SMALL)
            .opacity(0.62)
            .align(Align::Start, Align::Center)
            .into()
    });

    let top_row = row![..header, empty().expand_width(), copy_btn]
        .spacing(8.0)
        .align(Align::Fill, Align::Center);

    let scrolled_code = scroll(Axis::Across, code_view)
        .max_content_size(f32::INFINITY)
        .expand_width();

    col![top_row, scrolled_code]
        .spacing(4.0)
        .padding(Insets::xy(14.0, 10.0))
        .background(Paint::Foreground(0.045))
        .border(1.0, Paint::Foreground(0.12))
        .radius(10.0)
        .expand_width()
        .into()
}

fn render_list_item<M: Clone + 'static>(
    depth: usize,
    marker: &str,
    task: Option<&TaskBox>,
    blocks: &[PreviewBlock],
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let indent = (depth as f32) * 20.0;
    let leading: View<M> = match task {
        Some(task_box) => {
            let toggle = (opts.on_toggle_task)(task_box.source_offset);
            let task_label = if task_box.checked {
                crate::tr!("task-checked")
            } else {
                crate::tr!("task-unchecked")
            };
            check(task_box.checked)
                .on_press(toggle)
                .accessible_name(task_label)
                .align(Align::Start, Align::Start)
                .margin(Insets {
                    top: 2.0,
                    ..Insets::default()
                })
                .key(("task", task_box.source_offset))
        }
        None => label(marker.to_owned())
            .font(body_font(opts).bold())
            .align(Align::Start, Align::Start)
            .into(),
    };
    let content = render_blocks(blocks, opts);
    row![leading, content]
        .spacing(8.0)
        .align(Align::Fill, Align::Start)
        .margin(Insets {
            left: indent,
            ..Insets::default()
        })
        .expand_width()
        .into()
}

fn render_table_row<M: Clone + 'static>(
    alignments: &[Alignment],
    cells: &[TableCell],
    row_font: &Font,
    is_header: bool,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let cell_views: Vec<View<M>> = cells
        .iter()
        .enumerate()
        .map(|(col_idx, cell)| {
            let align = match alignments.get(col_idx) {
                Some(Alignment::Center) => Some(HtmlAlign::Center),
                Some(Alignment::Right) => Some(HtmlAlign::Right),
                _ => None,
            };
            make_rich_view(
                cell.runs.clone(),
                row_font.clone(),
                align,
                cell.rich_id,
                opts,
            )
            .margin(Insets::xy(10.0, 8.0))
            .min_size(88.0, 0.0)
            .expand_width()
        })
        .collect();
    let mut table_row = row(cell_views)
        .homogeneous()
        .align(Align::Fill, Align::Start)
        .expand_width();
    if is_header {
        table_row = table_row.background(Paint::Foreground(0.06));
    }
    table_row.into()
}

fn render_table<M: Clone + 'static>(
    alignments: &[Alignment],
    rows: &[Vec<TableCell>],
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let regular_font = body_font(opts);
    let header_font = regular_font.clone().bold();
    let mut row_views = Vec::with_capacity(rows.len() * 2);
    for (row_idx, cells) in rows.iter().enumerate() {
        if row_idx > 0 {
            row_views.push(
                empty()
                    .min_size(0.0, 1.0)
                    .background(Paint::Foreground(0.14))
                    .expand_width()
                    .hidden_from_access(),
            );
        }
        let font = if row_idx == 0 {
            &header_font
        } else {
            &regular_font
        };
        row_views.push(render_table_row(
            alignments,
            cells,
            font,
            row_idx == 0,
            opts,
        ));
    }
    let table_box = column(row_views)
        .background(Paint::Foreground(0.02))
        .border(1.0, Paint::Foreground(0.16))
        .radius(10.0)
        .clip()
        .expand_width();
    scroll(Axis::Across, table_box)
        .max_content_size(f32::INFINITY)
        .expand_width()
        .into()
}

fn render_details<M: Clone + 'static>(
    id: usize,
    summary: &str,
    default_open: bool,
    blocks: &[PreviewBlock],
    summary_rich_id: usize,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let is_open = opts.details_open.get(&id).copied().unwrap_or(default_open);
    let icon_name = if is_open {
        "pan-down-symbolic"
    } else {
        "pan-end-symbolic"
    };
    let toggle_msg = (opts.on_toggle_details)(id, !is_open);
    let (highlights, active) = opts
        .search
        .highlights_for(summary_rich_id, opts.active_match);
    let header_label = rich_text([RichRun::text(summary.to_owned()).bold()])
        .font(body_font(opts))
        .selectable(false)
        .highlights(highlights, active)
        .key(("preview-rich", opts.tab_id, summary_rich_id));
    let header = row![
        icon(icon_name, 14.0).align(Align::Center, Align::Center),
        header_label.expand_width(),
    ]
    .spacing(8.0)
    .padding(Insets::xy(12.0, 8.0))
    .hover_background(Paint::Foreground(0.05))
    .on_press(toggle_msg)
    .role(Role::Button)
    .accessible_name(summary.to_owned())
    .key(("details", id));

    let body = is_open.then(|| {
        col![render_blocks(blocks, opts)]
            .padding(Insets::new(4.0, 14.0, 12.0, 26.0))
            .expand_width()
    });

    col![header, ..body]
        .background(Paint::Foreground(0.03))
        .border(1.0, Paint::Foreground(0.12))
        .radius(10.0)
        .clip()
        .expand_width()
        .into()
}

pub(super) fn preview_image_box(
    raw_w: u32,
    raw_h: u32,
    width: Option<i32>,
    content_width: f32,
) -> (f32, f32) {
    let (shown_w, shown_h) =
        markdown::shown_size((raw_w.cast_signed(), raw_h.cast_signed()), width);
    let max_w = (content_width - 56.0).max(120.0);
    let target_w = (shown_w.max(1) as f32).min(max_w);
    let target_h = (target_w * (shown_h.max(1) as f32) / (shown_w.max(1) as f32)).max(1.0);
    (target_w, target_h)
}

pub(super) fn render_image<M: Clone + 'static>(
    path: &Path,
    alt: &str,
    width: Option<i32>,
    align: Option<HtmlAlign>,
    dimensions: Option<(u32, u32)>,
    opts: &PreviewViewOpts<'_, M>,
) -> View<M> {
    let Some((raw_w, raw_h)) = dimensions else {
        return label(alt.to_owned())
            .font(body_font(opts).italic())
            .wrap()
            .into();
    };
    let (target_w, target_h) = preview_image_box(raw_w, raw_h, width, opts.content_width);

    let horizontal = match align {
        Some(HtmlAlign::Right) => Align::End,
        _ => Align::Center,
    };
    let pic = fitted_picture(path.to_path_buf())
        .aspect_fit(target_w, target_h)
        .radius(6.0)
        .accessible_name(alt.to_owned())
        .align(horizontal, Align::Start);
    col![pic].expand_width().into()
}

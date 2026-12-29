// Block-level markdown parser and renderer: streaming markdown, headings, rules,
// blockquotes, nested/task lists, and clean de-boxed horizontal-rule tables.
use super::highlight::{render_code_fence, render_code_fence_indexed};
use super::inline::{
    build_inline_job, prose_segs, render_prose_paragraph, render_selectable_inline, SegKind,
};
use crate::gui::theme::*;
use eframe::egui::{self, Align, Align2, CornerRadius, RichText, Sense, Vec2};

pub(crate) fn markdown_stream(ui: &mut egui::Ui, rest: &str, col_w: f32) {
    let mut in_code = false;
    let mut code = String::new();
    let mut cur_lang = String::new();
    let mut fence_idx = 0usize;
    let mut para: Vec<String> = Vec::new();
    let flush = |ui: &mut egui::Ui, para: &Vec<String>| {
        if !para.is_empty() {
            render_blocks(ui, para, col_w, 1.0);
        }
    };
    for l in rest.lines() {
        if l.trim_start().starts_with("```") {
            flush(ui, &para);
            para.clear();
            if in_code {
                let body = code.trim_end().to_string();
                render_code_fence_indexed(ui, col_w, &body, &cur_lang, fence_idx);
                fence_idx += 1;
                in_code = false;
                code.clear();
            } else {
                in_code = true;
                cur_lang = l
                    .trim_start()
                    .trim_start_matches("```")
                    .trim()
                    .to_string();
            }
            continue;
        }
        if in_code {
            code.push_str(l);
            code.push('\n');
        } else if l.trim().is_empty() {
            flush(ui, &para);
            para.clear();
        } else {
            para.push(l.to_string());
        }
    }
    if in_code {
        let body = code.trim_end().to_string();
        if !body.is_empty() {
            render_code_fence_indexed(ui, col_w, &body, &cur_lang, fence_idx);
        }
    }
    flush(ui, &para);
}

pub(crate) fn hash_str(salt: &str, body: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    salt.hash(&mut h);
    body.hash(&mut h);
    h.finish()
}

pub(crate) fn render_live_markdown(ui: &mut egui::Ui, rest: &str, col_w: f32) {
    ui.add_space(8.0);
    markdown_stream(ui, rest, col_w);
    ui.add_space(2.0);
}

fn is_ordered_list_item(t: &str) -> bool {
    t.split_once(". ")
        .map(|(num, rest)| {
            !num.is_empty() && !rest.is_empty() && num.chars().all(|c| c.is_ascii_digit())
        })
        .unwrap_or(false)
}

fn is_bullet_list_item(t: &str) -> bool {
    t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ")
}

pub(crate) fn is_list_item(t: &str) -> bool {
    is_bullet_list_item(t) || is_ordered_list_item(t)
}

fn table_cell_plain(raw: &str) -> String {
    prose_segs(raw).into_iter().map(|(t, _)| t).collect()
}

pub(crate) fn render_blocks(
    ui: &mut egui::Ui,
    lines: &[String],
    col_w: f32,
    heading_scale: f32,
) {
    let col_w = col_w.max(1.0);
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim_start();
        if t.is_empty() {
            i += 1;
            continue;
        }
        if lines[i].starts_with("    ") || lines[i].starts_with('\t') {
            let mut body: Vec<String> = Vec::new();
            while i < lines.len() {
                let raw = &lines[i];
                if let Some(stripped) = raw.strip_prefix("    ") {
                    body.push(stripped.to_string());
                } else if let Some(stripped) = raw.strip_prefix('\t') {
                    body.push(stripped.to_string());
                } else if raw.trim().is_empty() {
                    body.push(String::new());
                } else {
                    break;
                }
                i += 1;
            }
            while body.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
                body.pop();
            }
            if !body.is_empty() {
                render_code_fence(ui, col_w, &body.join("\n"), "");
            }
            continue;
        }
        let hashes = t.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            let size = match hashes {
                1 => 23.0,
                2 => 20.5,
                3 => 18.5,
                4 => 17.5,
                5 => 17.0,
                _ => 17.0,
            } * heading_scale;
            let color = if hashes >= 5 { theme().muted } else { theme().ink };
            let font = if hashes <= 2 { fb(size) } else { fm(size) };
            ui.add_space(12.0 * heading_scale);
            ui.add(
                egui::Label::new(RichText::new(t[hashes..].trim()).font(font).color(color))
                    .selectable(true)
                    .wrap(),
            );
            ui.add_space(6.0 * heading_scale);
            i += 1;
            continue;
        }
        if t == "---" || t == "***" || t == "___" {
            ui.add_space(10.0);
            let (hr, _) = ui.allocate_exact_size(Vec2::new(col_w, 1.0), Sense::hover());
            ui.painter().rect_filled(hr, CornerRadius::ZERO, theme().hair);
            ui.add_space(10.0);
            i += 1;
            continue;
        }
        if t.starts_with('>') {
            let mut quote: Vec<String> = Vec::new();
            while i < lines.len() {
                let qt = lines[i].trim_start();
                if !qt.starts_with('>') {
                    break;
                }
                let body = &qt[1..];
                let body = body.strip_prefix(' ').unwrap_or(body);
                quote.push(body.to_string());
                i += 1;
            }
            let x0 = ui.cursor().min.x;
            let qw = (col_w - 18.0).max(120.0);
            let q_resp = ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                for q in &quote {
                    render_prose_paragraph(ui, q, qw, 14.0);
                }
            });
            let y0 = q_resp.response.rect.min.y;
            let y1 = q_resp.response.rect.max.y;
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    egui::pos2(x0, y0),
                    Vec2::new(3.0, (y1 - y0).max(1.0)),
                ),
                CornerRadius::same(1),
                theme().guide_line,
            );
            ui.add_space(6.0);
            continue;
        }
        if is_list_item(t) {
            let bullet = is_bullet_list_item(t);
            ui.add_space(4.0);
            while i < lines.len() {
                let lt = lines[i].trim_start();
                let is_item = if bullet {
                    is_bullet_list_item(lt)
                } else {
                    is_ordered_list_item(lt)
                };
                if !is_item {
                    break;
                }
                let indent = (lines[i].len() - lines[i].trim_start().len()) / 2;
                let mut task: Option<bool> = None;
                let (marker, text) = if bullet {
                    let body = lt[2..].to_string();
                    if let Some(t) = body.strip_prefix("[ ] ") {
                        task = Some(false);
                        (String::new(), t.to_string())
                    } else if let Some(t) = body
                        .strip_prefix("[x] ")
                        .or_else(|| body.strip_prefix("[X] "))
                    {
                        task = Some(true);
                        (String::new(), t.to_string())
                    } else {
                        (String::new(), body)
                    }
                } else {
                    let (num, rest) = lt.split_once(". ").unwrap_or(("1", lt));
                    (format!("{num}."), rest.to_string())
                };
                let ind = 8.0 + indent as f32 * 12.0;
                let y0 = ui.cursor().min.y;
                let x0 = ui.cursor().min.x;
                let row_h = ui.ctx().fonts_mut(|fv| fv.row_height(&f(T_PROSE)));
                let cy = y0 + row_h * 1.12 * 0.5;
                let body_off = if let Some(checked) = task {
                    paint_checkbox(
                        ui.painter(),
                        egui::pos2(x0 + ind + 10.0, cy),
                        checked,
                        false,
                    );
                    28.0
                } else if bullet {
                    ui.painter()
                        .circle_filled(egui::pos2(x0 + ind + 7.0, cy), 2.6, theme().muted);
                    20.0
                } else {
                    ui.painter().text(
                        egui::pos2(x0 + ind + 30.0, cy),
                        Align2::RIGHT_CENTER,
                        marker.as_str(),
                        f(T_PROSE),
                        theme().muted,
                    );
                    38.0
                };
                render_prose_paragraph(
                    ui,
                    &text,
                    (col_w - ind - body_off).max(120.0),
                    ind + body_off,
                );
                ui.add_space(3.0);
                i += 1;
            }
            ui.add_space(3.0);
            continue;
        }
        if t.starts_with('|') {
            let mut rows: Vec<Vec<String>> = Vec::new();
            let mut aligns: Vec<u8> = Vec::new();
            while i < lines.len() && lines[i].trim_start().starts_with('|') {
                let cells = split_table_row(lines[i].trim());
                let is_sep = !cells.is_empty()
                    && cells.iter().all(|c| {
                        !c.is_empty()
                            && c.contains('-')
                            && c.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')
                    });
                if is_sep {
                    if aligns.is_empty() {
                        aligns = cells
                            .iter()
                            .map(|c| {
                                let c = c.trim();
                                let l = c.starts_with(':');
                                let r = c.ends_with(':');
                                if l && r {
                                    1
                                } else if r {
                                    2
                                } else {
                                    0
                                }
                            })
                            .collect();
                    }
                } else {
                    rows.push(cells);
                }
                i += 1;
            }
            if !rows.is_empty() {
                render_table(ui, &rows, &aligns, col_w);
            }
            continue;
        }
        let mut para: Vec<String> = Vec::new();
        while i < lines.len() {
            let pt = lines[i].trim_start();
            let ph = pt.chars().take_while(|&c| c == '#').count();
            if pt.is_empty()
                || pt.starts_with('>')
                || pt.starts_with('|')
                || ((1..=6).contains(&ph) && pt[ph..].starts_with(' '))
                || pt == "---"
                || pt == "***"
                || pt == "___"
                || is_list_item(pt)
                || lines[i].starts_with("    ")
                || lines[i].starts_with('\t')
            {
                break;
            }
            para.push(lines[i].clone());
            i += 1;
        }
        if !para.is_empty() {
            ui.add_space(5.0);
            render_prose_paragraph(ui, &para.join(" "), col_w.max(120.0), 0.0);
            ui.add_space(5.0);
        }
    }
}

pub(crate) fn split_table_row(row: &str) -> Vec<String> {
    let s = row.strip_prefix('|').unwrap_or(row);
    let s = if s.ends_with('|') && !s.ends_with("\\|") {
        &s[..s.len() - 1]
    } else {
        s
    };
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut in_tick = false;
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'|') {
            cur.push('|');
            chars.next();
        } else if ch == '`' {
            in_tick = !in_tick;
            cur.push(ch);
        } else if ch == '|' && !in_tick {
            cells.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

/// De-boxed prose-flush markdown table with crisp horizontal 1px row rules and
/// selectable inline-formatted cells.
fn render_table(ui: &mut egui::Ui, rows: &[Vec<String>], aligns: &[u8], col_w: f32) {
    ui.add_space(8.0);
    let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
    let parsed_segs: Vec<Vec<Vec<(String, SegKind)>>> = rows
        .iter()
        .map(|r| {
            (0..ncols)
                .map(|k| prose_segs(r.get(k).map(|s| s.as_str()).unwrap_or("")))
                .collect()
        })
        .collect();
    let cell_pad_x = |k: usize| -> (f32, f32) {
        let l = if k == 0 { 2.0 } else { 10.0 };
        let r = if k + 1 == ncols { 2.0 } else { 10.0 };
        (l, r)
    };
    let mut widths: Vec<f32> = vec![0.0; ncols];
    let mut floors: Vec<f32> = vec![0.0; ncols];
    let body_font = f(T_SMALL);
    for (ri, row) in rows.iter().enumerate() {
        let header = ri == 0;
        let font = if header { fb(T_SMALL) } else { f(T_SMALL) };
        for k in 0..ncols {
            let (pl, pr) = cell_pad_x(k);
            let pad = pl + pr;
            let plain = table_cell_plain(row.get(k).map(|s| s.as_str()).unwrap_or(""));
            let w = measure_text_w(ui, &plain, font.clone());
            widths[k] = widths[k].max(w + pad);
            let longest = plain
                .split_whitespace()
                .map(|word| measure_text_w(ui, word, body_font.clone()))
                .fold(0.0f32, f32::max);
            let need = (longest + pad).clamp(48.0, 160.0);
            floors[k] = floors[k].max(need.min(widths[k]));
        }
    }
    let avail_w = col_w.max(80.0);
    let total: f32 = widths.iter().sum();
    if total < avail_w && total > 0.0 {
        let scale = avail_w / total;
        for w in &mut widths {
            *w *= scale;
        }
    } else if total > avail_w && total > 0.0 {
        let sum_floors: f32 = floors.iter().sum();
        if sum_floors >= avail_w {
            let scale = avail_w / sum_floors;
            for k in 0..ncols {
                widths[k] = (floors[k] * scale).max(24.0);
            }
        } else {
            let extra_total: f32 = widths
                .iter()
                .zip(floors.iter())
                .map(|(w, f)| (w - f).max(0.0))
                .sum::<f32>()
                .max(1.0);
            let pool = avail_w - sum_floors;
            for k in 0..ncols {
                let extra = (widths[k] - floors[k]).max(0.0);
                widths[k] = floors[k] + pool * (extra / extra_total);
            }
        }
    }
    let total_after: f32 = widths.iter().sum();
    if total_after > avail_w && total_after > 0.0 {
        let scale = avail_w / total_after;
        for w in &mut widths {
            *w *= scale;
        }
    }
    let total_w: f32 = widths.iter().sum::<f32>().min(avail_w).max(1.0);
    let mut col_x: Vec<f32> = Vec::with_capacity(ncols);
    let mut acc = 0.0f32;
    for w in &widths {
        col_x.push(acc);
        acc += *w;
    }
    let base_h = ui.ctx().fonts_mut(|fv| fv.row_height(&f(T_SMALL)));
    let n_rows = parsed_segs.len();
    let t = theme();
    ui.vertical(|ui| {
        ui.set_width(total_w);
        ui.set_max_width(total_w);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        for (ri, row_segs) in parsed_segs.iter().enumerate() {
            let header = ri == 0;
            let color = if header { t.ink } else { t.soft };
            let mut cell_h_max = base_h;
            let mut cell_widths: Vec<f32> = Vec::with_capacity(ncols);
            for (k, segs) in row_segs.iter().enumerate() {
                let (pl, pr) = cell_pad_x(k);
                let wrap_w = (widths[k] - pl - pr).max(8.0);
                let (job, _) = build_inline_job(ui, segs, T_SMALL, color, header, wrap_w, 1.12);
                let sz = ui.painter().layout_job(job).size();
                cell_h_max = cell_h_max.max(sz.y);
                cell_widths.push(sz.x.min(wrap_w));
            }
            let pad_v = 14.0;
            let row_h = cell_h_max + pad_v;
            let (row_rect, _) =
                ui.allocate_exact_size(Vec2::new(total_w, row_h), Sense::hover());
            for (k, segs) in row_segs.iter().enumerate() {
                let (pl, pr) = cell_pad_x(k);
                let wrap_w = (widths[k] - pl - pr).max(8.0);
                let align = aligns.get(k).copied().unwrap_or(0);
                let offset = match align {
                    1 => ((wrap_w - cell_widths[k]) * 0.5).max(0.0),
                    2 => (wrap_w - cell_widths[k]).max(0.0),
                    _ => 0.0,
                };
                let cell_rect = egui::Rect::from_min_size(
                    egui::pos2(
                        row_rect.min.x + col_x[k] + pl + offset,
                        row_rect.min.y + pad_v * 0.5,
                    ),
                    Vec2::new((wrap_w - offset).max(8.0), cell_h_max + 4.0),
                );
                let mut cell_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(cell_rect)
                        .layout(egui::Layout::top_down(Align::LEFT)),
                );
                render_selectable_inline(&mut cell_ui, segs, T_SMALL, color, header, wrap_w, 1.12);
            }
            if ri + 1 < n_rows {
                let (sep, _) = ui.allocate_exact_size(Vec2::new(total_w, 1.0), Sense::hover());
                let rule_col = if header {
                    t.code_border
                } else {
                    with_alpha(t.hair, 170)
                };
                ui.painter().rect_filled(sep, CornerRadius::ZERO, rule_col);
            }
        }
    });
    ui.add_space(10.0);
}

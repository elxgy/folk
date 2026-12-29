// Transcript rendering module root: dispatcher, public actions/types, re-exports, and unit tests.
pub(crate) mod highlight;
pub(crate) mod inline;
pub(crate) mod markdown;
pub(crate) mod messages;
pub(crate) mod work_group;

#[allow(unused_imports)]
pub(crate) use highlight::hl_segments;
#[allow(unused_imports)]
pub(crate) use inline::SegKind;
#[allow(unused_imports)]
pub(crate) use markdown::{is_list_item, render_live_markdown};
#[allow(unused_imports)]
pub(crate) use messages::render_error;
#[allow(unused_imports)]
pub(crate) use work_group::{parse_subagent_sections, render_thought_chip, render_work_group};

use crate::gui::theme::*;
use crate::gui::ThoughtKey;
use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, Sense, Vec2};
use inline::render_prose_paragraph;
use messages::{render_compacted, render_final, render_turn_summary, render_you};
use std::collections::HashSet;
use work_group::{render_oracle_entry, render_subagent_entry};

#[derive(Default)]
pub(crate) struct MessageActions {
    pub(crate) retry: bool,
    pub(crate) open_settings: bool,
    pub(crate) regenerate: bool,
    pub(crate) quote: Option<String>,
    pub(crate) branch_at_final: Option<usize>,
    pub(crate) open_image: Option<(std::path::PathBuf, String)>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_message(
    ui: &mut egui::Ui,
    line: &str,
    col_w: f32,
    idx: usize,
    final_ordinal: Option<usize>,
    is_last_final: bool,
    can_regen: bool,
    is_find_active: bool,
    open_thoughts: &mut HashSet<ThoughtKey>,
    first_you: &mut bool,
    actions: &mut MessageActions,
    thumb_lookup: &mut dyn FnMut(&str) -> Option<(std::path::PathBuf, egui::TextureId, [usize; 2])>,
) -> bool {
    if let Some(rest) = line.strip_prefix("You: ") {
        let first = *first_you;
        *first_you = false;
        render_you(ui, rest, first, col_w, is_find_active, thumb_lookup, actions);
        return false;
    }
    if let Some(rest) = line.strip_prefix("@steer ") {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
            Frame::new()
                .fill(theme().sel_side)
                .corner_radius(CornerRadius::same(theme().r_chip))
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.label(RichText::new("Steered").font(fm(T_CAPTION)).color(theme().soft));
                });
            ui.add(
                egui::Label::new(RichText::new(rest).font(f(T_SMALL)).color(theme().soft))
                    .selectable(true)
                    .wrap(),
            );
        });
        ui.add_space(4.0);
        return false;
    }
    if let Some(rest) = line.strip_prefix("@oracle ") {
        render_oracle_entry(ui, rest, col_w);
        return false;
    }
    if let Some(rest) = line.strip_prefix("@subagent ") {
        return render_subagent_entry(ui, rest, idx, col_w, open_thoughts);
    }
    if let Some(rest) = line.strip_prefix("@loop ") {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            stroke_icon(ui.painter(), ir.center(), 15.0, Ico::Refresh, theme().link);
            ui.add(
                egui::Label::new(
                    RichText::new(rest)
                        .font(f(T_CAPTION))
                        .color(theme().muted),
                )
                .selectable(true)
                .wrap(),
            );
        });
        ui.add_space(4.0);
        return false;
    }
    if let Some(rest) = line.strip_prefix("thinking: ") {
        return render_thought_chip(ui, rest, ThoughtKey::Top(idx), open_thoughts);
    }
    if let Some(rest) = line.strip_prefix("--- final ---\n") {
        let (regen, quote, branch) =
            render_final(ui, idx, rest, col_w, is_last_final, is_last_final && can_regen);
        if regen {
            actions.regenerate = true;
        }
        if quote {
            actions.quote = Some(rest.to_string());
        }
        if branch {
            actions.branch_at_final = final_ordinal;
        }
        return false;
    }
    if line.starts_with("@turn ") {
        render_turn_summary(ui, line);
        return false;
    }
    if line.starts_with("[compacted:") {
        render_compacted(ui, line);
        return false;
    }
    if let Some(rest) = line.strip_prefix("@note ") {
        ui.add_space(8.0);
        ui.label(RichText::new(rest).font(f(T_MICRO)).color(theme().faint));
        ui.add_space(6.0);
        return false;
    }
    if let Some(rest) = line.strip_prefix("ERROR: ") {
        let (r, s) = render_error(ui, rest, col_w, false);
        actions.retry |= r;
        actions.open_settings |= s;
        return false;
    }
    ui.add_space(4.0);
    render_prose_paragraph(ui, line, col_w, 0.0);
    false
}

#[cfg(test)]
mod tests {
    use super::inline::{prose_segs, prose_words};
    use super::markdown::split_table_row;
    use super::*;

    #[test]
    fn prose_segs_nested_code_in_emphasis() {
        let segs = prose_segs("see **bold `code` here** ok");
        assert!(segs.contains(&("code".to_string(), SegKind::Code)));
        assert!(segs
            .iter()
            .any(|(t, k)| *k == SegKind::Bold && t.contains("bold ")));
        assert!(!segs.iter().any(|(t, _)| t.contains('`')));
    }

    #[test]
    fn prose_segs_preserves_link_urls() {
        let segs = prose_segs("read [docs](https://example.com/guide) and https://foo.bar");
        assert!(segs.contains(&(
            "docs".to_string(),
            SegKind::Link("https://example.com/guide".to_string())
        )));
        assert!(segs.contains(&(
            "https://foo.bar".to_string(),
            SegKind::Link("https://foo.bar".to_string())
        )));
    }

    #[test]
    fn prose_words_keeps_adjacency() {
        let words = prose_words("Here `x`: ok");
        assert_eq!(words.len(), 4);
        assert_eq!(words[1], ("x".to_string(), SegKind::Code, true));
        assert_eq!(words[2], (":".to_string(), SegKind::Plain, false));
    }

    #[test]
    fn is_list_item_detects_items() {
        assert!(is_list_item("- x"));
        assert!(is_list_item("* x"));
        assert!(is_list_item("+ x"));
        assert!(is_list_item("12. x"));
        assert!(!is_list_item("--"));
        assert!(!is_list_item("# head"));
        assert!(!is_list_item("2026 is great. More text"));
        assert!(!is_list_item("12a. not a list"));
    }

    #[test]
    fn hl_segments_uses_syntok_handles_escapes_and_lifetimes() {
        let segs = hl_segments("fn f<'a>(s: &'a str) { let x = \"a\\\"b\"; }", "rust");
        assert!(segs.contains(&("fn".to_string(), SynTok::Keyword)));
        assert!(segs.contains(&("'a".to_string(), SynTok::Keyword)));
        assert!(segs.contains(&("\"a\\\"b\"".to_string(), SynTok::String)));
        assert!(
            SynTok::Keyword.color(theme_storm_slate_dark())
                != SynTok::Keyword.color(theme_storm_slate_light())
        );
    }

    #[test]
    fn split_table_row_preserves_escaped_and_code_pipes() {
        let row = split_table_row("| a \\| b | `c|d` | e |");
        assert_eq!(row, vec!["a | b", "`c|d`", "e"]);
    }

    #[test]
    fn prose_segs_trims_bare_url_trailing_punctuation() {
        let segs = prose_segs("see https://example.com/a(b). Next");
        assert!(segs.contains(&(
            "https://example.com/a(b)".to_string(),
            SegKind::Link("https://example.com/a(b)".to_string())
        )));
    }
}

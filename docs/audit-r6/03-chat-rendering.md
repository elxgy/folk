# R6-03 · minag chat rendering audit vs T3 Code

Scope: transcript rendering only — `src/gui_render.rs`, transcript/scroll/stream in `src/gui_main.rs`, type scale + faces in `src/gui_util.rs`.
T3 metrics from source only: `t3code/apps/web/src/index.css`, `components/ChatMarkdown.tsx`, `components/chat/{MarkdownCodeBlock,TimelineUserMessageRow,TimelineWorkGroupRows,TimelineWorkEntryRow,MessageCopyButton,MarkdownTable,MessagesTimeline}.tsx`.
**Correction:** `shots/t3-reference-rendered.png` is a mislabeled minag capture, not T3 — used below only as evidence of minag's own user-bubble rendering.

## Annotated screenshots (legend)
- `annotated/chat-rich-annotated.png` — full rich fixture, callouts 1–14.
- `annotated/chat-rich-zoom-chips.png` — 1.7× zoom: 1, 2, 3, 5.
- `annotated/chat-rich-zoom-fence-table.png` — 1.7× zoom: 8–13 + 15–17.
- `annotated/offline-error-annotated.png` — A user bubble, B error card.

| # | Spot | Deficiency (minag file:line) |
|---|------|------------------------------|
| 1 | "Thought" chip | 24px row, label 14px `C_FAINT` #8e8e98 ≈4.0:1 on #0f0f11; hover fill only inside a fixed 96px box, not the row — `gui_render.rs:183-240` |
| 2 | "Used 1 tool" row | same faint 14px; hover = label color swap only (no row bg); no per-tool icon; exit shown as red mono "exit N" text at right — `gui_render.rs:72-133` |
| 3 | stacked chips | ad-hoc gaps 6+6+4 around chips vs uniform lane rhythm — `gui_render.rs:78,135,190,239` |
| 4 | "Review" h2 | 20px bold; every level uses same 20/8 margins; h5=15, h6=14 < prose 17 → inverted hierarchy; bold=700 not 600 — `gui_render.rs:739-756` |
| 5 | inline code chip | mono 14px inside 17px prose → chip text visibly smaller than its sentence — `gui_render.rs:1590-1598`, `T_MONO` `gui_util.rs:360` |
| 6 | bullet list | 2.2px dot r, 8px gutter + 18px body offset; markers not tabular; no nested list-style variants — `gui_render.rs:810-898` |
| 7 | numbered list | marker painted at 16px while item text is 17px — `gui_render.rs:877-883` |
| 8 | code fence surface | fill #151518 vs page #0f0f11 (Δ≈6/255, measured) → card nearly invisible; 1px #2b2b32 border too dark; radius 10 vs T3 8 — `gui_render.rs:405-457`, colors `gui_main.rs:26,36,37` |
| 9 | fence header/copy | label 13px `C_FAINT`; "Copy" = icon+text 13px always visible, width ≈90px; T3 is icon-only 12px ghost — `gui_render.rs:419-434,320-401` |
| 10 | table | header 14px bold `C_MUTED` vs body 16px → header SMALLER than body (inverted); no outer border/rounding, no header bg; hairline under EVERY row incl. last; cell pad 8px; table shrink-wraps content instead of lane width; overflow crushed by column scaling instead of scroll — `gui_render.rs:687-702,899-1074` |
| 11 | blockquote | 2px bar #2b2b32 barely visible; text same ink/size as body — `gui_render.rs:772-808` |
| 12 | task list | static 15px checkboxes (ok), unchecked stroke `C_FAINT` weak; no hover/target — `gui_render.rs:850-870` |
| 13 | "Copy answer" | always-visible 13px `C_MUTED` bottom-right; no error toast; persistent id = cursor-y → collisions — `gui_render.rs:302-317,320-322` |
| 14 | composer | placeholder 17px ok; screenshot shows cyan focus ring but code says grey `C_HOVER_STRONG` (`gui_main.rs:2690-2700`) — likely stale build, verify |
| 15 | fence bg vs page | measured fence (21,21,24) vs bg (15,15,17): indistinguishable at a glance |
| 16 | table cells | body row cells left-padded 8, numbers align by column-parse only; no header emphasis beyond bold |
| 17 | quote bar | bar contrast Δ≈10/255 vs bg |
| A | user bubble | fill #18181c on #0f0f11 visible but flat; pad 14/10; max-w min(80%,640px); radius 16 ✓ — `gui_render.rs:50-68` |
| B | error card | neutral grey card for a red-class failure; hint text `C_FAINT` 14px ≈4.0:1; no retry action; flush under bubble (8px) — `gui_render.rs:607-659` |

Cross-cutting: chrome/meta text (chips 14, mono meta 13, fence label 13, copy 13, turn summary 13 — `gui_util.rs:356-361`) reads small on a 1896px-wide window; that is the "font too small" complaint. Prose 17px itself is fine, but line spacing is a hack: `prose_flow` inserts `add_space(row_h*0.32)`≈7px per wrap (`gui_render.rs:1500-1501`) instead of a real line-height, and paragraph gaps are 6+6 (`gui_render.rs:1097-1101`).

## Findings vs T3 (severity · what T3 does · egui fix)

### F1 · Type scale & line-height — P0
T3: prose `text-sm leading-relaxed` = 14px / 22.75px real line-height, lane `max-w 46rem` (736px) (`ChatMarkdown.tsx:2689-2691`, `index.css:168`). minag: 17px prose with fake 7px inter-line gaps and 13–14px chrome.
Fix (chat-scoped bump in `gui_util.rs:356-361`): `T_MICRO 13→14`, `T_SMALL 14→15`, `T_MONO 14→15`; chips/labels/copy/fence-header use `T_SMALL`; keep prose 17 but raise `prose_flow` gap from `row_h*0.32` to `row_h*0.42` (≈9px ⇒ ~1.45 leading) (`gui_render.rs:1501`). Bump sidebar sizes only if the same complaint lands there (separate audit).

### F2 · Code fence card — P0
T3: `rounded-lg` 8px, border `border-border/70`, dark surface `--code-background` + `--contrast-border` (clearly lighter than canvas) (`MarkdownCodeBlock.tsx:63-70`, `index.css:1728-1733`); header `pl-3 pr-1.5 pt-1.5`, label `font-mono text-2xs` 11px at 72% code-fg (`index.css:1743-1745`); body font `--font-size-code`, `leading-snug` 1.375; wrap toggle (`WrapTextIcon`) with `wrapped=true` default; shiki tokens incl. types/comments.
minag fixes (`gui_render.rs:405-457`): fill `#151518→#1b1b21`, border `#2b2b32→#3a3a44`; header label `T_SMALL` (15) color `#b9b9c2`; copy = icon-only 14px (`copy_button` icon mode) right `pr-1.5`; code line-height `row_h*1.1`; extend `hl_segments_raw` (`gui_render.rs:1132-1213`) with type/struct-name coloring (TitleCase words → `C_SYN_N` hue), comments italic, and add 24px right-aligned line-number gutter (mono 13 `C_FAINT`); keep soft-wrap (T3 default) but add a wrap toggle icon in header.

### F3 · Table — P0
T3 (`index.css:2579-2630`): `width:100%`, font `.875rem` (one step under prose), `th` weight 600 + `padding-block .55rem` + `border-bottom 1px` at 60% border color, `td` padding `.45rem .75rem` (7.2/12px), first column `padding-inline-start:0`, cells `max-width:24rem` with word-boundary wrap, horizontal `ScrollArea` with edge fade (`MarkdownTable.tsx:74-77`), copy menu (Markdown/CSV/HTML/PNG) under the table (`MarkdownTable.tsx:79-125`).
minag fixes (`gui_render.rs:687-702, 899-1074`): header font = body size (`T_UI` 16, `fb`), color `C_SOFT`; body 15 (`T_SMALL`+1 after F1); draw 1px rounded outer border `#2e2e36` + header row fill `#1c1c22`; row separators at 50% alpha, none under last row; cell padding 12px; distribute `total_w = col_w` (stretch columns) before falling back to scroll; when `sum(widths) > col_w` wrap the grid in `egui::ScrollArea::horizontal().show_horizontal_scrollbar` instead of squashing (`gui_render.rs:994-1021` floor-scaling stays as last resort).

### F4 · Tool/thought rows — P1
T3 (`TimelineWorkGroupRows.tsx:385-397`, `TimelineWorkEntryRow.tsx:548,641-682`, `MessagesTimeline.tsx:1993`): row = `text-sm leading-relaxed text-muted-foreground hover:text-foreground`, chevron `size-3.5` (14px), `rounded-md px-1`, `focus-visible:ring-2 ring-inset`, per-entry tool icon `size-4 stroke-2 text-icon-muted`, failure = X icon tint, lane `gap-1.5` (6px), active run shimmer.
minag fixes (`gui_render.rs:72-180, 183-240`): row height 26px, label 15px `C_MUTED` → `C_INK` on hover, hover fill `#1c1c22` across full row width (allocate rect first, paint before label); chevron 14px; expanded entries: 16px icon slot + command mono 14 + output mono 14 `C_MUTED` (cap 24 lines keep); failure = red X icon + "failed" text instead of right-aligned "exit N" mono.

### F5 · Inline code & links & images — P1
T3: inline code keeps sentence size ("stays relative to its sentence", `index.css:2043-2051`) on `--message-surface` chip; links `--info-foreground` = blue-400 #60a5fa dark, no underline, hover dotted 4×2px gradient (`index.css:1414, 2358-2377`); images render inline (`ChatMarkdownMedia`).
minag fixes: chip mono size `T_MONO+1` (16 after F1) (`gui_render.rs:1590-1598`); link color `#60a5fa` (`gui_main.rs:51`) + `RichText::underline()` on hover via hit-test; `![alt](url)` currently degrades to link text (`gui_render.rs:1304-1310`) — render local-path images with `egui::Image` (PngLoader exists, `gui_util.rs:366+`), cap height 320px.

### F6 · Streaming text & reasoning — P1
T3: streamed blocks fade in 600ms `@starting-style` opacity (`index.css:2560-2572`); reasoning rows are clamped (`line-clamp-4`) muted with dotted underline border (`TimelineWorkEntryRow.tsx:207`).
minag fixes: cursor `▌` is appended to raw text before parsing (`gui_render.rs:296`) so it lands inside chips/fences and never blinks — instead paint a 2×17px `C_INK` rect after the last galley + `request_repaint_after(500ms)` blink; reasoning tail (`gui_main.rs:2841-2867`): 15px, `C_MUTED`, keep 24px "Thinking" header, add subtle left bar like quote.

### F7 · Block rhythm & spacing — P1
T3: uniform block margin `.65rem` = 10.4px, `li+li` 4px, heading `20px top / 8px bottom`, lane `gap-1.5` 6px (`index.css:2151-2160, 2280`, `MessagesTimeline.tsx:1993`).
minag: 4/6/8/10/12/16/18/20/24 scattered (`gui_render.rs:43,51,67,78,135,190,239,303,316,406,456,589,751,759,812,893,896,1098`). Fix: constants `BLOCK_GAP=10, ITEM_GAP=4, HEAD_TOP=20, HEAD_BOT=8`; apply at all sites above.

### F8 · Headings — P1
T3: 20/18/16/14/14/14px, weight 600, line-height 1.3, h6 muted (`index.css:2162-2194`).
minag (`gui_render.rs:742-752`): 22/20/18/16/15/14 all-bold. Fix sizes to 20/18/16/15/14/14 (h1 can stay 22), h5+h6 `C_MUTED`; keep 20/8 margins (already T3-equal).

### F9 · Lists — P2
Fix marker font to prose size 17 (`gui_render.rs:877-883`), bullet r 2.2→2.5 `C_MUTED`, nested styles: depth2 circle, depth3 square (T3 `index.css:2266-2274`); keep hanging indent.

### F10 · Blockquote / hr — P2
T3: quote bar `2px currentcolor@35%` (≈#565660 on bg), `padding-inline-start .8rem` (12.8px) (`index.css:2381-2385`); hr margin `.65rem`, dark border `--contrast-muted-foreground` (≈#8e8e98) (`index.css:2387-2393`).
minag: bar #2b2b32 → #4a4a55, keep 12px indent; hr color → #55555f, margins 10 not 18 (`gui_render.rs:757-771, 796-805`).

### F11 · User bubble — P2
T3: `rounded-2xl` 16px ✓, `bg-message` dark = neutral-950 92% + white 8% ≈ #17171a (`index.css:1407`), `max-w-[80%]` no px cap, body `px-3 pb-3` (12px) (`TimelineUserMessageRow.tsx:507-531`).
minag (`gui_render.rs:50-68`): pad `Margin::symmetric(12,10)`; drop the 640px cap (keep 80%); fill `#1c1c22` for a touch more separation; text 17 ✓.

### F12 · Copy controls & behavior — P2
T3: icon-only 12px ghost button, tooltip "Copy message"/"Copied", success swaps to Check in primary color, failure shows anchored error toast (`MessageCopyButton.tsx:12-63`); table copy menu; code fence copy per-block.
minag (`gui_render.rs:320-401`): keep label+icon (good discoverability) but 15px; fix fragile persistent id (`ui.cursor().min.y`, line 322) → use `ui.id().with(tip)`; surface copy failures via existing toast (`gui_main.rs:185`); add table copy (markdown) menu later.

### F13 · Error card — P2
T3 banners use severity-tinted surfaces; minag card is neutral (`gui_render.rs:639-657`). Fix: fill `#1d1518`, border `#f8717140`, dot+headline stay, hint 15px `C_MUTED` (not `C_FAINT`), add "Retry" text button calling `submit()`.

### F14 · Scroll / follow / empty state — P2 (mostly fine)
Follow-to-bottom + wheel release + jump button exist and work (`gui_main.rs:2755-2768, 2884-2927`); scrollbar hidden-until-hover thin (`gui_main.rs:730-733`) — keep, but jump button should also appear on new streamed content while released. Empty/hero state (logo + heading + composer, `gui_main.rs:2778-2800`) matches T3 `DraftHeroHeadline` pattern — no action. Long-word breaking (`gui_render.rs:1502-1528`) and table floors are better than T3's `overflow-wrap:anywhere` — keep. Italic uses real NotoSans-Italic (`gui_util.rs:444-450`) — no synthetic slant; strike ✓.

## Implementation plan (visual impact order)
1. **P0-F1** type-scale bump + real line spacing (chips/mono/copy 14→15, prose leading 1.45) — answers "font too small" everywhere at once.
2. **P0-F2** fence surface (#1b1b21 / border #3a3a44), header 15px, icon-copy, line numbers, type coloring.
3. **P0-F3** table: header≥body, outer rounded border, header fill, 12px cells, lane-width columns, horizontal scroll.
4. **P1-F4** work rows: full-row hover, 15px labels, 14px chevron, tool icons, X-icon failures.
5. **P1-F7** spacing constants (10/4/20/8) applied across `gui_render.rs`.
6. **P1-F5/F6** inline-code size, link color+hover, image render; streaming caret repaint + reasoning 15px.
7. **P1-F8/F9** heading scale, list marker size/nested styles.
8. **P2** F10 quote/hr contrast, F11 bubble pad/cap, F12 copy id+toast, F13 error tint+retry, F14 jump-on-stream.

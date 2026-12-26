# T3 Code reference → concrete egui numbers for minag

**Correction applied:** `shots/t3-reference-rendered.png` is a mislabeled minag capture, NOT T3. All T3 metrics below come from source/CSS only (`/mnt/secondary/datasets/test/t3code/apps/web/src`, cited as `index.css:N` / `file.tsx:N`). Pixel measurements are from minag shots `hero.png` / `chat-rich.png` (both 1896x1014, DPR 1) only.

## 1. Typography & zoom model (why T3 reads bigger)
- Root font-size set in JS: `html { font-size: <sizeInterface>px }`, default **16px**, range 12–20 (`appearanceFonts.ts:100`; `packages/contracts/src/settings.ts:189-195`). All rem sizes scale off it. Prompt default **14px** (`settings.ts:203`; `--font-size-prompt` = `var(--text-sm)` fallback, `appearanceFonts.ts:101-105`), code default **13px** (`settings.ts:211`; `appearanceFonts.ts:106-108`).
- Tailwind scale (1rem=16px): `text-sm` 14px/1.43; custom `text-2xs` 11px (`index.css:223-224`), `3xs` 10px (`225-226`), `4xs` 8px, `5xs` 7px (`227-230`). Sans = Inter/system stack (`index.css:214-217`), mono = SF Mono/Menlo (`218-219`). Lucide stroke-width 1.75 (`1962-1965`).
- Sizes in use: assistant prose **14px, line-height 1.625 → 22.75px** (`components/ChatMarkdown.tsx:2688-2692`); composer **14px** same leading (`ComposerPromptEditorTiptap.tsx:2719,1552`); code **13px** (`index.css:2048-2052`); headings h1 **20** / h2 **18** / h3 **16** / h4-6 **14**, weight 600, lh 1.3, margins 20/8 (`index.css:2162-2190`); sidebar row title **14** (`SidebarThreadRow.tsx:1405`; `ui/sidebar.tsx:898-901`), meta **12**, badge **11** (`SidebarThreadRow.tsx:1859,1361`); header title **14 font-medium** (`ChatHeader.tsx:388`); hero headline **24→30 @sm**, normal weight, tracking-tight (`DraftHeroHeadline.tsx:257`); tables 14 (`index.css:2585`); inline code 0.85em≈12 (`2454`).
- **Diagnosis vs minag:** minag raw px are already ≥ T3 (T_PROSE 17, T_UI 16, T_TITLE 19; `gui_util.rs:356-362`; Noto Sans `gui_main.rs:70-71`, `gui_util.rs:444-449`; no zoom/pixels_per_point set anywhere in minag). T3 still looks larger because: (a) generous line-height 1.625 vs egui `row_height` ≈1.17–1.3× (`gui_render.rs:848,1500`); (b) much larger display type (hero 24–30, headings up to 20) vs flat T_TITLE 19; (c) high contrast: neutral-100 text on #000 vs minag's C_MUTED/C_FAINT grays; (d) Noto Sans Regular is thin — T3 uses font-medium on titles/rows; (e) big padding/row rhythm (36–38px rows, 12px bubble padding) makes the text column feel big. Measured minag: sidebar glyph bands ≈9px tall at 38px pitch (`hero.png` y157-165,195-203,235-243) and 42px pitch (`chat-rich.png` y121-129…331-339) — glyph size is fine; **spacing, weight and contrast are the gap**.

## 2. Color / surfaces / borders / radii / shadows
- Dark theme: canvas `--background:#000` (`index.css:1394`); fg `neutral-100` (#E5E5E5); card/popover `neutral-950 97% + white` ≈ #0A0A0A; border `white/8%`; input `white/11%`; muted `white/3%`; accent `white/4%`; muted-fg `neutral-400` (#A3A3A3); primary `oklch(0.571 0.21 264)`; info `blue-400`; destructive red-400 (`index.css:1394-1420`). Light: bg zinc-25, fg zinc-900, card white, border zinc-200, muted zinc-50/500, primary `oklch(0.488 0.217 264)` (`1308-1350`).
- User bubble surface: dark `neutral-950 92% + white` ≈ **#141414** (`index.css:1407`); light zinc-200 55%+zinc-100 (`1335`). Radius base `--radius:0.5rem` (`1311`); `--control-radius:0.5rem` (`135`).
- Radii: bubble/cards `rounded-2xl` **16px**, cards `rounded-xl` **12px**, code block `rounded-lg` **8px**, chips/controls **8px** (`--control-radius`), inline code **4px** (`index.css:2449`).
- Shadows: `--shadow-composer: 0 1px 2px rgb(0 0 0/5%)`, dark `0 14px 32px -18px rgb(0 0 0/75%)` (`index.css:238-239`). Glass: blur **12px** light / **16px** dark, opacity **80%**, saturation 1.14/1.08 (`152-154,189-191`). Composer surface = glass + `rounded-2xl` + shadow + 1px outline token (`ComposerSurface.tsx:18-44`).
- Scrollbars: width **6px**, thumb `rgb(217)` light / `white/36%` dark, radius 3px (`index.css:126-128,184-185,2124-2135`).
- Sidebar (light): `sidebar` zinc-50, row-hover zinc-25, row-active/selected white, control-surface zinc-100; border = fg mixed 8–10% (`index.css:1373-1382,1770-1786`). Dark sidebar via app-theme tokens (`1740-1768`).

## 3. Chat transcript
- Lane: `--chat-content-max-width: 46rem` = **736px**, centered (`.chat-content-lane`, `index.css:167,1141-1146`); wide 72rem / full 100% (`2655-2660`). Canvas layout: side padding **48**, min chat 640, max 768, preview gap 12, details clearance 32 (`chatCanvasLayout.ts:17-24`). Scroll padding 12px (<sm) / 48px (≥sm) (`index.css:2947-2985`).
- Assistant rows: `px-1 py-0.5` (4/2px) (`TimelineAssistantRows.tsx:54,164`). Prose `text-sm leading-relaxed`, fg at 90% opacity (`ChatMarkdown.tsx:2688-2692`).
- Blocks: p/ul/ol/blockquote/pre margin **0.65rem (10.4px) 0**; first/last child zeroed (`index.css:2143-2160`). `li+li` margin-top **4px** (`2294-2296`). Lists: ul indent **20px** disc→circle→square; ol decimal→lower-alpha→lower-roman, marker tabular-nums (`2192-2280`). Task list: no marker, checkbox pulled into gutter (`2299-2304`).
- Headings (above). Blockquote: `border-inline-start: 2px` currentcolor@35%, `padding-inline-start: 0.8rem (12.8px)` (`2377-2381`). HR: 1px border, dark uses muted-fg; margin 10.4px (`2383-2388,2404-2406`).
- Links: no underline by default, color `info-foreground`; hover = dotted radial-gradient underline (dot 0.75px, tile 4x2px) (`index.css:2345-2368`).
- Inline code: 0.85em, radius 4px, padding `0.1em 0.35em`, bg = fg@10%, transparent border (`2447-2456`). strong 700 (`2458-2460`).
- Code block chrome: wrapper `my-0.65rem rounded-lg border-border/70 bg-secondary leading-snug`, dark `bg-input/32` (`MarkdownCodeBlock.tsx:68`); header row `font-mono text-2xs (11px)` gap 6px, file icon 14px (`80,108`); copy button icon 12px, swaps to CheckIcon on copied (`203`); wrap toggle 12px → `data-wrap` pre-wrap/anywhere (`251`; `index.css:2506-2509`); pre font-size **13px** mono (`index.css:2048-2052`); bare `pre`: radius 8, border 1px, bg muted, padding `0.8rem 0.9rem` (12.8/14.4px), overflow-x auto (`2464-2475`).
- Tables: 14px, collapse, width 100%; th/td padding `0.45rem 0.75rem` (7.2/12px), first col ps 0, last pe 0.4em; thead border-bottom 1px@60%, `padding-block 0.55rem`, weight 600; tbody td same border; cell max-width 24rem (`index.css:2578-2617`).
- Footnotes: mt 20px, border-top, pt 12px, 12px muted; refs 11px/600 in 4px-radius chip (`2416-2442`).
- Streaming: each new block fades in `opacity 600ms ease-out` via `@starting-style` (`index.css:2554-2566`).
- User bubble: right column (`items-end`), `max-w-[80%]`, `rounded-2xl` **16px** (grouped turns: tr/br 6px), `p-3` **12px**, `bg-message` (`TimelineUserMessageRow.tsx:1188-1199`). Attribution/meta under bubble `text-2xs` 11px muted (`1154-1158`); actions: ghost buttons, icon 12px (`MessageCopyButton.tsx:59`).
- Scroll-to-end: centered pill (Button size xs, variant glass) + ChevronDown 14px + "Scroll to end" + muted summary; container `py-1.5`, absolute z-30, `mb-12` when shown (`TimelineOverlays.tsx:27-58`; `ChatComposer.tsx:2554-2556`; `index.css:2963-2968`).
- Top fade: 24px mask (`--workspace-titlebar-scroll-fade-height:1.5rem`, `index.css:167`) with stops transparent→10%@10%→30%@24%→58%@42%→82%@62%→96%@82%→black (`index.css:644-683`).

## 4. Tool / reasoning rows (WorkLog)
- Row: `min-h-6` **24px**, gap **6px**, `text-sm` 14px `leading-relaxed`; icon slot **24px** box with 16px icon; label `text-secondary-label` truncate; trailing meta 12px (`WorkLog.tsx:73-99`). List indent `ps-4` **16px**; group padding-bottom 8px (content 4px) (`WorkLog.tsx:26-45`).
- Sidebar-style grouping: `mx-3.5` (14px) + left border + `px-2.5 py-0.5` gap 4px (`ui/sidebar.tsx:968`).
- Thinking row label "Thinking" (`TimelineWorkGroupRows.tsx:506-524`); icons 16px `text-icon-muted` (`V2LifecycleRow.tsx:112-113,308-317`). Failure: icon `text-destructive`/warning 16px (`TimelineWorkEntryRow.tsx:537`), text `text-destructive-foreground` (`V2LifecycleRow.tsx:635,679`).
- Elapsed ("Worked for"): right-aligned `ms-auto text-xs` 12px muted tabular-nums, `min-w-14` (`AgentElapsed.tsx:50-53`).
- Expanded detail: mono **13px** leading-relaxed, `pre-wrap`, `max-h-64` (256px) scroll (`TimelineWorkEntryRow.tsx:263`; `V2ItemInspector.tsx:104`).
- Approval/pending card: `rounded-xl border bg-card px-3 py-2.5 text-sm` + 36px icon box w/ 16px icon (`TimelineAssistantRows.tsx:138-144`; `ChatMarkdown.tsx:360-373`).

## 5. Composer
- Surface: `rounded-2xl` **16px** glass card (bg surface-raised @80% + blur 12/16px), `shadow-composer`, 1px outline token; dark adds inset highlight (`ComposerSurface.tsx:18-44`). Context strip above input: `gap-2 px-2 pt-2` muted (`ComposerSurface.tsx:71`).
- Editor: prompt font **14px** (`--font-size-prompt`), `leading-relaxed` (22.75px), min-height **2lh + 8px ≈ 50px**, max-height `max-h-52` **208px**, padding 4px (with -4px margin), overflow-y auto; placeholder muted, same leading (`ComposerPromptEditorTiptap.tsx:1552,2719,2746`). Body area paddings `px-4 pb-2` / `px-3 pb-2` (`ChatComposer.tsx:5259,5463`).
- Footer controls row: `px-2 pb-2 gap-1` (`ChatComposer.tsx:5487`). Control pills: size sm = `h-7` **28px**, `px-2` gap 6px, 14px font-medium, icon 16px; size xs = `h-7`→`sm:h-6` **24px**, 14→12px, icon 16→14px; radius 8px, hover `bg-accent`, pressed accent bg+fg, disabled opacity 64% (`ComposerControl.tsx:10-21`).
- Send button: circle `h-9 w-9` **36px** (`sm:h-8` 32px), `rounded-full`, `bg-message-action` (primary), fg white, icon **16px** (PlayIcon fill / CornerUpRightIcon), shadow-xs + `shadow-message-action/24`, hover scale-105 + brighter, active pressed inset, disabled `bg-foreground/12` + `text-muted-foreground` opacity-64 (`ComposerPrimaryActions.tsx:512-554`).
- Stop/primary action pill: `rounded-full h-8 sm:h-7 px-3/4`, 16→14px font-medium, primary bg; Stop circle `size-8 sm:size-7` `bg-destructive/90 text-white` (`ComposerPrimaryActions.tsx:108-109,187-188,412`).
- Focus: controls `ring-2 ring-ring ring-inset ring-offset-1` on `focus-visible`; composer surface uses outline token + dark inset shadow (`ComposerControl.tsx:12`; `ComposerSurface.tsx:34`). Permissions popover: `w-72` 288px, `gap-1.5 px-2 py-1.5`, segmented `h-6 rounded-lg bg-input/40 p-0.5`, icons 14px (`ComposerFooterControls.tsx:124-168`).

## 6. Shell
- Topbar: height **52px** (`--workspace-topbar-height`, `index.css:157`; Electron `max(40px, titlebar)`, `199-201`); header row `px-3 sm:px-5`, title `text-sm font-medium` inline-editable, icons 14px (`ChatView.tsx:4205-4210`; `ChatHeader.tsx:388,425`). Window controls 32px, gap 12px (`index.css:158-159`).
- Sidebar: width **256px** (16rem), icon-mode 48px (`ui/sidebar.tsx:33-35`); content inset **8px**, control gap 8px, row inset **10px** (`index.css:135-140`); groups `px-8 pt-4 pb-8`, gap 8px; group list gap **4px** (`ui/sidebar.tsx:807,869`). Menu-button rows: md `h-8` **32px** radius 8 px-10 py-6 **14px**; sm `h-7` **12px**; lg `h-12` **48px** (`ui/sidebar.tsx:898-901`).
- Thread rows: `h-9` **36px**, gap **10px**, `px-2.5` **10px** (`SidebarThreadRow.tsx:1972-1973`); title 14px (`1405`), meta row `min-h-4 text-xs` 12px (`1859`); hover actions reveal right `px-1.5 text-xs` (`2091`); card height formula `(16+20+24+22|18[+20])/16` rem ≈ 5.6–7.3rem (`599-613`). Draft/"new chat" block: same card height, `h-5` label row, icon 16px, label `text-xs font-medium` (`SidebarDraftBlock.tsx:243-256`). Tree rows: `h-7` 28px `rounded-lg px-2 gap-2` icon 16px; nesting `mx-3.5 border-l px-2.5 py-0.5` (`ui/sidebar.tsx:968,1002`).
- Draft hero (empty thread): container `max-w-5xl` **800px** centered; H1 **24px→30px** normal tracking-tight; subtitle row `mt-2 h-6 text-sm`; icons 16px (`DraftHeroHeadline.tsx:251-276`).
- Settings: full workspace view (not modal): sidebar nav `flex-col gap-2`, section icons 16px `text-(--sidebar-icon-color)`, search row with 16px Search + 12px clear X (`SettingsSidebarNav.tsx:141,334-380`); breadcrumb icon 14px (`_chat.settings` route, `SettingsBreadcrumb` via `routes/_chat.settings.tsx:44`).
- Project picker rows behave as sidebar rows (32px, 14px) with 16px favicons (`SidebarDraftBlock.tsx:250-256`).

## 7. Adopt in minag (concrete numbers) — P0/P1/P2
minag today: T_MICRO 13, T_SMALL 14, T_UI 16, T_MONO 14, T_MONO_MICRO 13, T_PROSE 17, T_TITLE 19 (`gui_util.rs:356-362`); Noto Sans Regular/Medium/Bold/Italic (`gui_main.rs:70-71`; `gui_util.rs:444-449`); no zoom (`grep: none`). Measured minag rows: 9px glyph bands, 38–42px pitch (`hero.png`, `chat-rich.png`).

**P0 — make text read like T3 (perception, not raw px):**
- Line rhythm: set egui text row spacing so prose lines sit at ~1.55–1.65× size (14px→22px, 17px→27px). Use `FontData` + `TextStyles.body.line_spacing` or explicit `ui.add_space` between paragraphs; current `row_height` (egui ~1.17×, `gui_render.rs:848,1500`) is the main "small/janky" driver.
- Optional global scale at 1920×1080: `ctx.set_zoom_factor(1.1)` OR rescale ramp ×1.125: T_MICRO 13→14, T_SMALL 14→15, T_UI 16→18, T_PROSE 17→19, T_TITLE 19→21, T_MONO 14→15.5→16. Prefer line-spacing + weight first; zoom last (it scales everything incl. chrome).
- Weight/contrast: render all titles/row-labels with NotoSans-**Medium** (already loaded, `gui_util.rs:444`); body prose color #E5E5E5 (neutral-100) on #000/#0A0A0A canvas; meta #A3A3A3 (neutral-400); never use fg below ~65% for primary text.
- Display sizes: hero headline 24–30px; H1 20 / H2 18 / H3 16 weight 600(→Medium) (`index.css:2162-2190`).

**P0 — chat structure:**
- Lane: max width **736px** centered, side gutters 48px (`index.css:167,1141-1146`; `chatCanvasLayout.ts:17-24`).
- User bubble: right-aligned, max-width **80% of lane**, radius **16px**, padding **12px**, bg **#141414** dark (zinc mix light), text #E5E5E5 (`TimelineUserMessageRow.tsx:1188-1199`).
- Prose: 14–15px/1.6; paragraph gap **10px**; heading margins **20/8px**; `li+li` **4px**; list indent **20px**; blockquote 2px bar + **12.8px** pad (`index.css:2143-2304`).
- Inline code: 12px, radius 4, pad 2×6, bg white@10% (`2447-2456`). Code block: radius 8, border white@8%, bg white@3%, pad **13×14**, header 11px mono + 14px icon + 12px copy icon (Check feedback), body 13px/1.375 mono, wrap toggle (`MarkdownCodeBlock.tsx:68-251`). Tables: 14px, cell pad 7×12, header underline white@~5%, weight 600 (`index.css:2578-2617`).
- WorkLog rows: **24px** min height, icon **16px** in 24px slot, gap **6px**, indent **16px**, label 14px, meta 12px tabular right (`WorkLog.tsx:73-99`); detail panel mono 13px max-h 256px.
- Composer: min height **2 lines (~50px)**, max **208px**, radius 16, padding 8–12, text 14–15px/1.6, send circle **36px** (icon 16), control pills **28px** h, radius 8 (`ComposerPromptEditorTiptap.tsx:1552`; `ComposerPrimaryActions.tsx:512`).
- Transcript affordances: scroll-to-end pill centered above composer (py 6, icon 14); top fade 24px gradient; streaming blocks fade-in ~600ms (`TimelineOverlays.tsx:27-58`; `index.css:644-683,2554-2566`).

**P1 — shell:**
- Sidebar **256px**; rows **32px** (menu) / **36px** (threads), gap 10, px 10, radius 8; title 14 Medium, meta 12; hover bg white@4–8%; active bg white@~8% + Medium; tree indent 14px + 1px left border white@8% (`ui/sidebar.tsx:898-1002`).
- Topbar **52px**, title 14 Medium, controls 32px (`index.css:157`; `ChatView.tsx:4205`).
- Hero: 800px centered, H1 24–30, subtitle 14 (`DraftHeroHeadline.tsx:251-276`).
- Colors: canvas #000, raised surface #0A0A0A, border white@8%, input white@11%, muted white@3%, primary oklch(0.571 0.21 264)≈#5B5BD6-ish blue, info blue-400, destructive red-400, warning amber (`index.css:1394-1420`).

**P2 — polish:**
- Scrollbar 6px, thumb white@36% (hover 45%), radius 3 (`index.css:126-128,184-185`).
- Shadows: card `0 1px 2px black/5%`; composer dark `0 14px 32px -18px black/75%` (`238-239`).
- Focus ring 2px inset primary on all interactive rows/pills (`ComposerControl.tsx:12`).
- Icons: stroke 1.75, sizes 12/14/16 only (`index.css:1962-1965`).
- Footer notes/badges 11px; keyboard hints 10–11px (`index.css:223-226`).

Sources: T3 `apps/web/src/{index.css, appearanceFonts.ts, components/ChatMarkdown.tsx, components/chat/*, components/sidebar/*, components/ui/sidebar.tsx, components/settings/SettingsSidebarNav.tsx, routes/_chat.settings.tsx}`, `packages/contracts/src/settings.ts`; minag `src/gui_util.rs:356-362`, `src/gui_main.rs:70-71,444-449`, `src/gui_render.rs:848,1482-1622`.

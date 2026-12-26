# T3 Code UI/UX Reference for minag

Source inspected read-only at `/mnt/secondary/datasets/test/t3code` (shallow clone). Paths starting with
`apps/`, `packages/`, or `assets/` are repo-root-relative; shorthand such as `chat/...`, `sidebar/...`,
`ui/...`, `hooks/...`, `lib/...` means under `apps/web/src/components/` or `apps/web/src/`. **Target: the stock dark theme.**
T3 Code's separate built-in "T3 Chat" palette (`packages/shared/src/themePalettes.ts`) is a
mauve/oklch alternative; the default UI and values here come from `apps/web/src/index.css`.

License: root `LICENSE` is MIT, but `TRADEMARK.md` excludes the T3 wordmark, logos, app icons, and
trade dress from the license and requires forks/derivatives to use their own branding and not imply
affiliation. Nothing was copied into `t3-ref-assets/`; see §7.

## 1. Where the UI lives and how it is built

| Concern | Location / choice |
| --- | --- |
| Chat web app | `apps/web` (`@t3tools/web`), React + Vite + TanStack Router; Electron shell in `apps/desktop` |
| Styling | Tailwind CSS v4 via `@tailwindcss/vite`; `@import "tailwindcss"` + ~2.9k lines of tokens/utilities in `apps/web/src/index.css` |
| Primitives | `@base-ui/react` wrapped in `apps/web/src/components/ui/*`; `class-variance-authority`, `tailwind-merge`; icons `lucide-react` ^0.564.0 |
| Editors/renderers | Tiptap rich composer (`apps/web/src/components/ComposerPromptEditorTiptap.tsx`), Shiki code, `@pierre/diffs` diffs, `@pierre/trees` file icons, KaTeX/Mermaid |
| Data/state | Zustand stores (`rightPanelStore.ts`, `uiStateStore.ts`), Effect Atom, Legend List virtualization |
| Shell composition | `apps/web/src/components/AppSidebarLayout.tsx` wraps every route with `SidebarProvider` + `ThreadSidebar`; chat route `apps/web/src/routes/_chat.$environmentId.$threadId.tsx` → `ChatView.tsx` → `ChatCanvas.tsx` |
| Themes | Light/dark CSS vars in `index.css`; optional palettes in `packages/shared/src/themePalettes.ts` (`T3_CODE_DARK_THEME_COLORS`, `T3_CHAT_THEME`); applied via `themePalette.ts` / `hooks/useTheme.ts` |

## 2. Visual system (stock dark)

### 2.1 Color tokens (`apps/web/src/index.css`; resolved hex added for egui use)

| Token | Dark declaration | Resolved / meaning |
| --- | --- | --- |
| `--background` | `#000` | True-black app canvas, chat column, terminal |
| `--card`, `--popover`, `--surface-raised` | `color-mix(in srgb, neutral-950 97%, white)` | `#111111` raised cards, menus, composer glass surface |
| `--message-surface` (`bg-message`) | `color-mix(in srgb, neutral-950 92%, white)` | `#1e1e1e` user bubble |
| `--sidebar` (`[data-app-sidebar]`) | `#000` | Sidebar is also pure black; separated by 1px border, not a lighter fill |
| `--muted`, `--secondary`, `--accent` | `white / 3%`, `white / 3%`, `white / 4%` | Faint fills; `--input` is `white / 11%` |
| `--foreground` | `neutral-100` | `#f5f5f5`; prose renders at `90%` (`calc(90% + contrast boost)`) |
| `--muted-foreground`, `--placeholder` | `neutral-400` | `#a1a1a1` |
| `--icon-muted`, `--secondary-label` | inherit muted | `#a1a1a1` in chat; inside `[data-app-sidebar]` dark: `--sidebar-foreground:#f1f3f7`, `--sidebar-muted-foreground:#a3a3a3`, `--secondary-label:#8f8f8f` |
| `--border` | `white / 8%` | `#141414` over black; ~`#242424` over `#111` |
| `--input` | `white / 11%` | Input strokes and subtle code-block fill (`bg-input/32`) |
| `--primary` / `--ring` | `oklch(0.571 0.21 264)` | `#346bf1` (T3 blue) |
| `--message-action` / hover | `var(--primary)` / `color-mix(in srgb, primary 90%, background)` | Send button: `#346bf1`; hover ≈`#2f60d9` (palette lists `#3061d9`); foreground `#fff` |
| `--code-background` | `mix(card 90%, background)` | ~`#0f0f0f`; code text inherits foreground |
| Composer chrome (dark) | surface `--surface-raised` `#111` at 80% + blur 16px; outline `white / 5%`; inset highlight `white / 3%` | Defined directly in `ComposerSurface.tsx` |
| `--sidebar-row-hover` / `-selected` / `-active` (sidebar) | foreground at `8%` / `7%` / `11%` alpha | Plus `--sidebar-border`; active/hover are translucent white, no blue tint |
| `--success` / `-foreground` | emerald-500 / emerald-400 | `#00d492` foreground |
| `--warning` / `-foreground` | amber-500 / amber-400 | `#fe9a00` / `#ffb900`; `--warning-surface` = warning 16% |
| `--error` / `-foreground` | red-500 90% + white / red-400 | `#fb414a` / `#ff6467`; `--error-surface` = error 16%; `--tool-error-icon:#fca5a5` |
| `--info-foreground` / `--update-foreground` | blue-400 | `#51a2ff` |
| `--guest-foreground` | fuchsia-300 | `#f4a8ff` |
| `--diff-addition` / `--diff-deletion` | success / destructive | Text foregrounds emerald-400 / red-400; diff theme defaults to green/red |
| Scrollbar | 6px wide; thumb `white / 36%`, hover `white / 45%` | `--app-scrollbar-width`, `--app-scrollbar-thumb*` |

`bg-sidebar`, `text-sidebar-*`, `bg-message`, etc. are Tailwind utilities generated from these vars
(`index.css` `@theme inline`, lines 217–340). Contrast boost system multiplies/re-mixes all semantic
tokens via `--contrast-*` (default 100% base, 0% boost); not needed for minag v1.

### 2.2 Radii, shadows, glass

- `--radius: 0.5rem` → `sm 4px`, `md 6px`, `lg 8px`, `xl 12px`, `2xl 16px`, `3xl 20px`; `--control-radius: 8px`.
- Cards/popovers/menus: 8–12px; composer, user bubbles, details card, banners: 16px; grouped chat
  bubble corners tighten to 6px (`rounded-tr-md` / `rounded-br-md`); badges 4px; pills 9999px.
- Button elevation: inset top highlight `0 1px rgb(255 255 255 / 16%)`, pressed `0 1px rgb(0 0 0 / 8%)`;
  primary buttons add `0 1px 2px` tinted shadow at 24%.
- Menus/popovers (dark): `0 18px 44px -18px rgb(0 0 0 / 80%)`; light is half-strength. Popups use
  `dropdown-glass` (popover color at ~80% alpha + blur) and 1px white-10% border; scale 0.98 + fade in.
- Composer elevation: light `--shadow-composer: 0 1px 2px rgb(0 0 0 / 5%)`; dark `shadow-none` at
  rest, attached banners use `--shadow-composer-dark: 0 14px 32px -18px rgb(0 0 0 / 75%)`.
  `--glass-blur: 16px`, `--glass-opacity: 80%`, `--glass-saturation: 1.08` (dark).
- No heavy gradients in core chat; stage artwork only behind stage-labelled sidebar headers
  (`SidebarStageBackdrop.tsx`) and optional decoration. `surface-grain` is a subtle texture utility.

### 2.3 Typography (`index.css` `@theme`, `appearanceFonts.ts`, `packages/contracts/src/settings.ts`)

- Sans: `-apple-system, BlinkMacSystemFont, "Inter Variable", "Segoe UI", system-ui, sans-serif`; Inter
  Variable loaded in `main.tsx` via `@fontsource-variable/inter`.
- Mono: `ui-monospace, "SF Mono", "SFMono-Regular", Menlo, Consolas, "Liberation Mono", monospace`.
- Root/interface default **16px** (range 12–20); prompt default **14px** (12–20); code default **13px**
  (10–18); terminal default **12px** (8–20). Sidebar width/min are in rem so they scale with interface size.
- Tailwind scale used: `text-3xs` 10/14px, `text-2xs` 11/16px, `text-xs` 12/16px, `text-sm` 14/20px,
  `text-base` 16/24px; `text-2xl` 24px, `text-3xl` 30px. `leading-relaxed` = 1.625.
- Roles: prose/transcript body 14px / 1.625, assistant text 90% foreground; user bubble prose 14px;
  work/tool rows 14px / 1.625; metadata/timestamps 12px `tabular-nums`; dense badges/hints 11px;
  code 13px; sidebar title 14px medium; sidebar section/shelf label 12px medium muted; empty title 20px
  semibold (compact 17px); draft hero 24→30px normal with `tracking-tight`; modal/dialog title 20px semibold.
- Weights: 400 body, 500 labels/buttons/row titles, 600 headings/empty title, 700 `<strong>`/brand mark.
- Focus/disabled: focus ring is 2px **inset** `#346bf1` with 1px background offset (or 1px `ring/70` in
  compact/sidebar inputs). Disabled is `opacity: .64` + no pointer events; send disabled instead uses
  `foreground / 12%` fill and muted icon. Non-menu buttons active-scale to `0.97`.

## 3. Layout and responsive behavior

Values in `index.css` (`:root`, lines 123–176), `threadSidebarWidth.ts`, `AppSidebarLayout.tsx`,
`ChatView.tsx`, `ChatCanvas.tsx`, `ChatTerminalDrawers.tsx`, `usePreviewPanelInlineSize.ts`.

| Region | Geometry |
| --- | --- |
| Left sidebar | **256px** default (`16rem`; `THREAD_SIDEBAR_DEFAULT_WIDTH`), **208px** min (`13rem × 16`), max `viewportWidth − 640px` (`THREAD_MAIN_CONTENT_MIN_WIDTH`); drag-resizable + persisted (`chat_thread_sidebar_width`), double-click rail resets. Collapses off-canvas; focus moves to trigger. |
| Mobile sidebar | `< 768px` (`max-md`): `Sheet` width `calc(100vw − 12px)`, not inline. |
| Top bar | `--workspace-topbar-height: 52px` (Electron WCO uses `max(40px, env(titlebar-area-height, 52px))`). Header is 52px, `bg-background`, no bottom border. Horizontal gutter 12px, `sm:` 20px (`--workspace-gutter`). |
| Chat header | Breadcrumb: project favicon + project name (muted) `/` [origin] `/` thread title (foreground, 14px medium); title chevron appears on hover; double-click renames. Panel toggles (`SquareMenu`, `PanelBottom`, `PanelRight`) at right; right panel open reserves `pr-10`/`pr-24` for controls. |
| Main chat column | `--chat-content-max-width: 46rem` (**736px**); settings `data-chat-width="wide"` → `72rem` (1152px), `"full"` → 100%. `.chat-content-lane` is centered `max-width` and timeline/composer use it. |
| Lane gutters | 12px below `sm`; **48px (3rem)** each side at ≥640px on timeline and composer lanes. Width probe is `box-content` 736px + padding, so outer footprint ~832px. |
| Timeline | ScrollArea fills column behind composer; top spacer 12px/16px; scroll fade mask top (1.5rem, `topbar-scroll-fade`) and thin 6px scrollbar. |
| Composer placement | Overlays bottom of transcript: wrapper `absolute inset-x-0 bottom-0 z-20`, `pointer-events-none`; inner stack `pointer-events-auto mx-auto max-w-(--chat-content-max-width)`. Bottom safe-area spacer 16px/20px. Timeline adds bottom inset so last messages clear the composer. |
| Draft hero | Empty new thread: composer is vertically centered in the free pane; stack gets `before:basis-[max(0px,calc(50% − 5rem))]`, hero headline sits above composer. |
| Thread details / inspector | Floating **280px** card (`--thread-details-panel-width: 17.5rem`) anchored top-right on the canvas, or inline beside preview; `dropdown-glass`, 16px radius, independently scrollable; toggled by `Cmd/Ctrl+Shift+B`. |
| Right panel | Inline above 980px: default **540px**, min **360px**, max `min(70vw, rowWidth − 360px)`; resize handle on left; `maximized` takes full row and hides chat (`w-0` + inert). `≤980px` becomes right sheet: `min(42vw, 28rem)`, min 320px, max 448px; `<760px` `min(88vw, 24rem)`. Panel width animates only on open/close. |
| Bottom terminal drawer | Sits below chat in the same column (not over composer): default **280px**, min 180px, max min(75vh, column − header − composer); top border `foreground/17`, 6px drag handle; `Cmd/Ctrl+J` toggles. |

## 4. Transcript rendering

Row orchestration: `apps/web/src/components/chat/MessagesTimeline.tsx` (`TimelineRowContent`), rows built
in `MessagesTimeline.logic.ts`, row types: `message` (user/assistant), `assistant-meta`, `work`,
`work-live`, `work-toggle`, `thinking`, `working`, `turn-fold`, `attempt-fold`, `proposed-plan`,
`context-compaction`, `worktree-setup`, `event`, etc. Standard row bottom padding **16px** (`pb-4`);
grouped consecutive messages `4px` (`pb-1`), assistant without meta `8px`, work/tool blocks 0–8px; top
list spacer 12/16px.

### User message (`TimelineUserMessageRow.tsx`)
- Right-aligned bubble, `max-w-[80%]`, `rounded-2xl bg-message text-message-foreground` (16px radius,
  `#1e1e1e`), inner padding `p-3` (12px). Consecutive messages from the same group tighten joining
  corners to `rounded-tr-md`/`rounded-br-md` (6px).
- Content rendered with `ChatMarkdown` at 14px prose, `lineBreaks`, `user-message-markdown`, raw HTML off.
  Inline code is foreground 10% fill; code fences override plain-text fences to global foreground.
- Media-only messages are bare rounded media (no bubble); images above text sit outside bubble; file
  cards are `w-64 rounded-2xl bg-message`; standalone files/audio have no bubble.
- Delivery marker above bubble (steer/failed/cancelled/unread), `text-xs` destructive for failures;
  message from another agent folds to one line.
- Footer actions: timestamp (12px muted `tabular-nums`, tooltip full date) + copy (ghost icon-xs) +
  prompt-link / revert when applicable. Hidden at `opacity-0` until `.group:hover` / `:focus-within`,
  always shown on coarse pointers; 200ms opacity transition. Copy flips Copy→Check (primary) for 1s.
- Agent-authored (`t3code`) messages show "Sent by T3 Code" `text-2xs` muted above the bubble.

### Assistant message (`TimelineAssistantRows.tsx`, `components/ChatMarkdown.tsx`)
- **No bubble and no visible avatar or name.** Author heading ("T3 Code") is `sr-only h3`; text sits
  directly on black, `px-1 py-0.5`, `text-sm leading-relaxed` at ~90% foreground. This is the largest
  visual difference from minag's current labelled transcript style.
- Markdown CSS (`index.css` lines 2141–2640): blocks `margin: 0.65rem 0`; headings margin `1.25rem 0 .5rem`,
  weight 600, line-height 1.3 (h1 20px, h2 18px, h3 16px, h4-h6 14px, h6 muted); lists 1.25rem gutter,
  nested ol lower-alpha/lower-roman; blockquote 2px 35% left bar + 0.8rem padding; hr border;
  inline code mono `.85em`, radius 4px, foreground-10% fill, padding `.1em .35em`; tables 14px,
  row separators only, `padding .45rem .75rem`; footnotes 12px muted with top border.
- Code blocks (`chat/MarkdownCodeBlock.tsx`, `index.css` 2466–2568): container `rounded-lg` 8px, 1px
  border (light) / transparent (dark) + `dark:bg-input/32`, header row `pt-1.5 pr-1.5 pl-3` with 11px
  mono language/filename + file icon (Pierre), actions right: wrap toggle, "Run in terminal" (play) only
  for complete non-streaming shell fences, copy (flips Check for 1.2s). Header is `sticky top-0 z-10 bg-code` when wrapping allowed. `<pre>` padding `.8rem .9rem`, mono 13px default via
  `--font-size-code`, radius inherited, no inner border. While streaming, code is highlighted
  incrementally and line structure preserved to keep selection.
- Other markdown islands: images/galleries (expand dialog), KaTeX math, Mermaid, file-link chips with
  file icons, thread links, external-link favicons, artifact template cards, safe link handling.
- Streaming: `data-streaming` set while text grows; newly inserted top-level blocks / Shiki / Mermaid fade
  from opacity 0 over 600ms (`@starting-style`, reduced-motion off). No typewriter cursor. Copy button is
  hidden while streaming; streaming text updates without remounting existing blocks.
- Meta row below final text (`AssistantMessageMeta`): status pill if interrupted/etc. (mono 10px in
  rounded-full border), copy, fork-from-response, reply, read-aloud, timestamp. Wrapper `.group/assistant`
  uses `opacity-0 group-hover/assistant:opacity-100 focus-within:...`; coarse pointers always show.
  Usually `mt-1.5`; if tool rows follow the text, meta can be emitted later as `assistant-meta` row.

### Reasoning, tools, commands, files (`TimelineWorkEntryRow.tsx`, `TimelineWorkGroupRows.tsx`, `WorkLog.tsx`, `V2ItemInspector.tsx`, `ShellCommandBlock.tsx`, `CommandOutputPanel.tsx`)
- Shared `WorkLogRow`: `min-h-6` (24px), `px-0.5 py-0.5` standalone (`py-0` grouped), radius 6px, 14px /
  1.625; no card fill at rest. 16px tool icon inside 24px left column (`size-4`, stroke-2, muted/
  `text-icon-muted`), label `text-secondary-label` (dark `#a1a1a1`; `#8f8f8f` inside sidebar), tool rows truncate to one line,
  chevron/right and timestamp are hidden until row hover/focus (or coarse pointer). Expanded rows get
  no row background; a chevron rotates 90° over 200ms.
- Reasoning uses same row: collapsed shows a one-line (or inline markdown, clamp-4 for live thought)
  preview labeled **Thinking** while live / **Thought** when done, in muted text with brain icon.
  Expanded body `WorkLogDetails kind="text"`: `ms-7 max-h-96 overflow-auto py-1 px-0.5 flex-col gap-3`,
  full markdown, selectable, follows live edge within 4px while streaming. No bordered "thinking box".
- Live work: `Working for m:ss` row (`WorkingTimelineRow`, border-b `border-border/60`, 14px muted
  `tabular-nums`, height 24px), optional `Working · N active agents` disclosure; `ThinkingTimelineRow`
  uses brain/bot icon + shimmer sweep; preparing worktree / compacting use spinner or minimize icon.
  Tool group header/`WorkGroupToggleTimelineRow`: one summary row with icon, label, timestamp, error
  state; expanded group uses `WorkLogList` (`ps-4`, nested 16px indent) and virtualized scroller max
  `min(18rem, 50dvh) + expanded overflow`, 28px row estimate.
- Command execution expanded (`V2ItemInspector` → `ShellCommandBlock`): command strip `bg-foreground/5 px-3 py-1.5`, mono `$` muted, command in `font-mono whitespace-pre-wrap wrap-anywhere` clamped to 4
  lines with inline "Show more/less". Non-zero exit adds `exit N` in `text-destructive font-mono` at
  right of header. Output region `border-t border-border px-3 py-1.5 font-mono whitespace-pre-wrap wrap-anywhere`; streaming output uses `CommandOutputPanel` (auto-follow if within 8px of bottom,
  `max-h-80` / compact `max-h-16`, optional drag-resize 16–640px capped 60dvh, truncated notice + Copy
  log path). Outer block `rounded-lg border border-border bg-code`.
- File changes: collapsed row says e.g. edited `path`; expanded inspector lists paths mono, `+N −M`
  counts (`text-diff-addition`/`text-diff-deletion`) and outline xs **Open diff** button. Full diff
  view: `DiffPanel.tsx`, `DiffPanelShell.tsx`, `diffs/*`, `lib/diffTheme.css`; toolbar in 40px header
  (collapsed to 28px inside inline right panel) with diff stats, scope picker, stacked/split toggle,
  wrap toggle, hide-tests; file headers collapsible; add/del backgrounds are color-mixes of
  code-background with diff colors (dark add 70% bg + 30% emerald, delete 70% + 30% red).
- Failed tools/commands show destructive icon/row text, trailing X (when icon can't tint), and failure
  wording in accessible label; usage-limit errors use warning tone with retry/reset text.
- Timestamps in tools/turn folds: 12px muted, hover-revealed (some rows, such as errors, pass
  `alwaysVisible`; `TimelineRowTimestamp`, `TimelineRowParts.tsx`). Turn/attempt folds are `border-b border-border/60 pb-2 pt-1` disclosure rows. Tool group expanded states are per-thread and remembered.

## 5. Composer

Files: `chat/ChatComposer.tsx` (~5.8k lines), `ComposerSurface.tsx`, `ComposerControlsBar.tsx`,
`ComposerPrimaryActions.tsx`, `ComposerFooterControls.tsx`, `ComposerControl.tsx`, `ComposerModelEffort.tsx`,
`ProviderModelPicker.tsx`, `ModelPickerContent.tsx`, `ModelPickerSidebar.tsx`, `ModelListRow.tsx`,
`components/ComposerPromptEditorTiptap.tsx`, `composer-logic.ts`, `composerPlaceholder.ts`.

- **Surface**: `ComposerSurface.Shell` (max-width = chat column, `@container/composer-surface`) →
  `Host` (`rounded-2xl` 16px, 1px outline white-5% dark, inset highlight, optional glass 80% + blur
  16px). It sits over the timeline, not in a separate footer. Optional `ContextStrip` under the card
  (`surface-glass px-2 pt-2`, 12px, `text-foreground/70`; shows environment, worktree/branch, git
  status; inline below `@xl` container width). Height comes from editor + footer, never fixed.
- **Body**: `px-4 pb-2 pt-3.5 sm:pt-4`; footer `px-2 pb-2`; controls row right-aligned `gap-2`.
- **Input**: Tiptap rich-text editor (`data-testid="composer-editor"`), visually renders markdown while
  keeping markdown source; font `--font-composer` (or sans), size 14px (`--font-size-prompt`), line-height
  1.625. Class: `block max-h-52 min-h-[round(up,calc(2lh+--spacing(2)),1px)] overflow-y-auto p-1 whitespace-pre-wrap wrap-break-word bg-transparent leading-relaxed text-foreground`; i.e. **two-line minimum, 208px max before internal scroll**.
  Placeholder: `Ask anything. @ files, $ skills, / commands` (`composerPlaceholder.ts`), rendered at
  `text-placeholder`; context-dependent placeholders for approval/answering/no-provider. Tab-completes a
  suggested prompt (shown with `Kbd` "⇥ Tab").
- **Triggers**: `/` commands (built-in `/model`, `/plan`, `/default`, `/secret`, `/side`, `/btw`, `/fork`, `/clear`, provider commands, skills), `@` file/path/thread/environment mentions, `$` or `:skill` skills, `#` pull requests. Floating `ComposerCommandMenu` (`role=listbox`) keyboard-navigable; chips become inline drawer tokens.
- **Attachments**: images/files/video/audio above editor; paste/drop files/folders; pending image
  compression keeps send-on-hold state (`Sending when ready`) with opacity 65%; attachment strip and
  pasted-secret chips live inside the card. Context chips appear as colored pills (user bubble chips
  recolor ink via `--context-chip-message`).
- **Footer controls** (`ComposerControl`): chips `h-7` (28px) default; compact icon controls (`xs`) are
  28px→24px at `sm+`; `rounded-(--control-radius)`, 13/12px labels, hover `bg-accent`, pressed
  `bg-accent`, `aria-pressed` accent. Left-to-right model
  picker trigger (provider logo, model name truncated, effort word/bars or context window suffix,
  shortcut tooltip) → permissions chip (only when mode differs from default or in overflow) → overflow
  `…` menu when width is tight. Controls collapse into icon-only/overflow via container queries and
  `resolveComposerControlsOwnership`; on mobile the editor collapses to a one-line preview bar with
  send/stop button and expands on tap.
- **Model picker** (opens upward, aligned end; locked width): content `w-screen max-w-90` (**360px**),
  optional docked effort column `w-48` (192px) and **fixed height `h-86.5` 346px** (short windows shrink).
  Left rail 44px (`w-11`, `bg-muted/30`) with Favorites star, provider icons, `+` add provider, active
  3px primary bar sliding 200ms. Search input `Search models...`, virtualized rows (~32px) with provider
  icon, model name 14px, selected check, `New` / `Unavailable` badges, favorite star on hover, jump
  `Kbd`. Right effort column: 32px radio rows, selected check, "Default" hint when unselected; keyboard
  Right from search enters column, Left returns. `Cmd/Ctrl+Shift+M` toggles; `Cmd/Ctrl+1..9` jump.
  Trigger tooltip is `model · effort · shortcut`.
- **Permissions** (`ComposerPendingApprovalActions` sibling `ComposerFooterModeControls`,
  `runtimeModeConfig.ts`): four modes with icons — **Supervised** (lock), **Auto-accept edits** (pen),
  **Auto** (shield-check), **Full access** (shield-off); segmented control `h-6`, selected `bg-input/72`,
  description preview under it. Chip shows a lock icon + label when non-default; icon-only when tight.
- **Banners / drawers**: attached above composer using `ComposerBanner` (`rounded-t-2xl`, glass tinted
  error 8%/warning 8%, bottom tucked under card), plus detached banner cards below in draft hero.
  Pending user-input questions and approval/waiting notices dock here. Composer stash badge pulses when
  text is stashed (`Cmd/Ctrl+S`).
- **Keyboard & send semantics** (`packages/shared/src/keybindings.ts`, `packages/contracts/src/settings.ts`,
  `composer-logic.ts`): default `sendShortcut="enter"`: **Enter sends, Shift+Enter newline**; Alt+Enter
  never sends; setting can require Mod+Enter. While a turn runs, default `followUpBehavior="steer"`:
  primary button becomes **Steer** (corner-up-right icon) and sends into the running turn; hold
  Cmd/Ctrl (or alternate shortcut) turns it into **Queue** (list-plus icon). Button hover/pointer tracks
  the modifier live and tooltip says "Click to steer, ⌘/Ctrl-click to queue". Send triggers queued runs;
  while empty and running, primary becomes red **Stop** (32px circle, 12px rounded square glyph; disabled
  with "Stopping" while stop is pending; resume state uses Play icon). Escape stops when allowed;
  `Cmd/Ctrl+Shift+Enter` steers next queued; `Alt+ArrowUp` edits queued; `Cmd/Ctrl+Enter` = alternate
  send action when running / send-and-next otherwise; `Cmd/Ctrl+Shift+O` new thread; `Cmd/Ctrl+F` find
  in thread; `Cmd/Ctrl+Shift+H/E/A/X/G/L` focus host/effort/mode/workspace/branch/worktree pickers;
  `Ctrl+Shift+,/.` step effort. `Cmd/Ctrl+K` command palette, `Cmd/Ctrl+B` sidebar.
- **Send button geometry**: 36px circle mobile, 32px at `sm+` (`h-9 w-9 sm:h-8 sm:w-8`), primary
  `#346bf1`, white 14px arrow SVG (stroke 1.8, round caps); hover ≈`#2f60d9` + `scale 1.05`; active no
  shadow + inset pressed; busy/held shows `LoaderCircle` 12–14px spinner; disabled removes hover scale.
  Tooltip label doubles as status ("Submitting message", "Sending when ready", etc.).
- **Smart pre-send compaction**: when context exceeds threshold, a chip appears left of send showing
  `Compact <tokens>` / pressed state `Keep`; tooltip explains "Summarize N tokens of history, then send".

## 6. Sidebar and navigation

Files: `components/Sidebar.tsx`, `ui/sidebar.tsx`, `sidebar/SidebarChrome.tsx`,
`sidebar/SidebarThreadHeader.tsx`, `sidebar/SidebarThreadRow.tsx`, `sidebar/SidebarProjectFolderHeader.tsx`,
`sidebar/SidebarThreadGroup.tsx`, `sidebar/SidebarListMarkers.tsx`, `ui/collapsible-section-header.tsx`,
`sidebar/sidebarRowLayout.ts` + `packages/shared/src/sidebarRowLayout.ts`.

- **Shell**: sidebar inner is `bg-sidebar` (#000) with subtle grain; 1px right border; top brand row is
  the 52px topbar: inline `T3Wordmark` (`h-[1cap]` currentColor) + "Code" in muted 70%, then compact
  history back/forward icon buttons in Electron. Browser window controls sit over the same bar.
- **Fixed header group** (padding 8px = `--sidebar-content-inset`, row gap 4px): search field `h-8`,
  radius 8px, `bg-transparent`, icon 16px, placeholder "Search", hover `bg-sidebar-row-hover`, focus-within
  `ring-1 ring-ring/70`; project-scope filter icon button; `SquarePen` new-thread icon button 28px
  (`Shift+click` = new thread in current project; tooltip explains). Search is server-backed across
  threads/messages (`useThreadSearch`, `SidebarSearchResults.tsx`), replaces list with ranked results +
  message excerpts, supports ↑/↓/Enter/Esc, keeps recent queries on focus, and remembers history.
- **Scroll list**: `SidebarContent` with hidden scrollbars, 0.75rem fade mask top/bottom. Group padding
  8px. Default "cards" layout (`DEFAULT_STORED_SIDEBAR_ROW_LAYOUT`): **top line** = project favicon (14px)
  + project name (12px muted) + status icon (running spinner, PR/issue) or relative time; **middle** =
  thread title 14px (medium/500 when active or unread, normal when receded; truncated, optional 2-line
  wrap); **bottom** = environment ("Local"/machine) + spacer + terminals/subagent/PR/issue/provider
  icons. Row height 60px base, 78px with bottom items, +20px if reserved wrapped title.
  Each row: 8px vertical gap between cards, 10px horizontal inset (`--sidebar-row-content-inset`), 6px
  radius. Active row: `bg-sidebar-row-active` (white 11%), foreground title, 1px light-mode ring only.
  Hover: white 8%; receded/settled rows dim title to 75% + hover reveals.
  Status label replaces timestamp on the top line (Working/Input/No changes etc.), and hover swaps the
  time/status slot for controls (settle check, snooze, discard draft X) without shifting layout. Running
  row also shows duration `tabular-nums`.
- **Sections and shelves** (`Sidebar.logic.ts`, `packages/client-runtime/src/state/threadList.ts`):
  resting order is `Pinned`, `Active`, then shelves pushed to the bottom with `mt-auto`: `Working`,
  `Snoozed`, `Settled` (latest 10 first, 25 more per page). `Pinned`/`Active` labels appear only while
  dragging; the persistent shelf headers are 32px (`h-8`), 12px medium muted label + 1px hairline +
  trailing count + rotating chevron. Empty placeholders are 36px dashed-outline drop zones during drag.
  Drag-and-drop reorders between pinned/active/sections and groups; `Cmd/Ctrl+1..9` jumps threads; jump
  hints replace row controls on modifier hold.
- **Projects / grouping**: default stock sidebar is a flat priority/shelf list; project folders exist as
  an alternate "boring sidebar" layout (`boringSidebarEnabled`): folder header 32px with project favicon,
  project name 14px medium, pin/dot/count/chevron and hover `+` new thread; rows become slim 36px one-line,
  collapsed preview 6 rows plus "Show N more". Custom thread groups ("outline" rows) render as a colored
  36px group header with chevron/icon/name/wake time/PR count/status and indented thread rows with a
  colored tint; group actions in hover `…` menu. Workspace/branch appear in row metadata except default
  branch hidden; project environment picked in header scope menu or draft hero.
- **Collapsed rail**: `Cmd/Ctrl+B` collapses to a 0-width offcanvas sidebar (not a persistent icon rail);
  a fixed trigger stays at the same top-left titlebar coordinates over the chat header, focus returns to
  the trigger, and width animates with the panel animation duration. Reopen restores the persisted width.
- **Footer**: 8px side/bottom padding; utility row with icon buttons 32px (`SidebarMenuButton size=icon`):
  Settings (with warning dot if MCP failures), Pull requests / Issues when supported, Usage; plus
  undo notice, update pill, host-pressure warning. It follows the flex-1 scroll area, pinning itself
  to the bottom. On utility pages (settings/usage) the row becomes a full-width "← Back" button. Footer buttons use hover/active row fills;
  tooltips show labels + shortcuts.
- **Command palette** (`Cmd/Ctrl+K`) exists as global navigation/command surface; not required for v1
  parity, but keyboard-first patterns (shortcut badges in rows/menus, jump hints, Escape layering) are
  core to T3's feel.

## 7. Icons and assets

- **UI icons**: `lucide-react` (ISC) — 24-unit grid, 2px stroke, rendered inline as React SVG; common
  sizes 12px (`size-3` metadata/tool trailing), 14px (`size-3.5` chevrons), 16px (`size-4` tool icons
  and default button glyphs), 18px (`size-4.5`) on larger controls. No icon font. Custom brand/provider
  SVGs live in `apps/web/src/components/Icons.tsx` (inline React components, `currentColor` where
  possible; provider logos tinted per theme).
- **Wordmark/logo**: `apps/web/src/components/T3Wordmark.tsx` is an inline SVG path (`viewBox="15.5309 37 94.3941 56.96"`, `fill="currentColor"`), paired with muted "Code"; `assets/prod/logo.svg` is the 128px
  rounded-square app mark (black tile + white T3); app icons live in `assets/{prod,dev,nightly}/` as
  `.icon` bundles + exported PNG/ICO; web copies in `apps/web/public/` (`favicon.ico`, favicons,
  `apple-touch-icon.png`, `icon-192x192.png`, `icon-512x512.png`, `manifest.webmanifest`). Boot splash
  (`apps/web/index.html`) centers `apple-touch-icon.png` at 64px on `#000`.
- **File icons**: `chat/PierreEntryIcon.tsx` + `pierre-icons.ts` resolve per-extension icons from the
  `@pierre/trees` sprite (mounted once as `#t3code-pierre-file-icon-sprite`), used in code block headers,
  file cards, diff headers. Mobile ships exported plain SVGs in `apps/mobile-nitro/src/ui/icons/files/*.svg`
  and `pierre-android/*.svg`; provider logos there in `.../modelPicker/icons/{slug}-{light,dark}.svg`;
  source-control icons in `.../settings/sourceControlIcons/*.svg`. `ProjectFavicon.tsx` falls back to
  favicon cache, emoji, colored monogram (`ProjectMonogram.tsx`), or Lucide override.
- **Reuse/licensing**: root `LICENSE` = MIT (Copyright 2026 T3 Tools Inc.), but `TRADEMARK.md` bars using T3 name, wordmark, logos, app icons, or trade dress in other projects unless clearly unofficial and without T3 marks. Provider/file SVG sets are third-party/brand assets (`@pierre/icons`, Tabler, Simple Icons/provider marks), and `@pierre/icons` is not listed in the repo's third-party license notices. **Decision: copy zero assets to `docs/t3-ref-assets/`.** For minag, keep its own brand; draw 16px lucide-style strokes in egui (`Painter`/`Shape::line`) with the 2px/24-grid language and own file glyphs.

## 8. Motion, feedback, empty and error states

- **Motion**: easing `--ease-drawer: cubic-bezier(0.32, 0.72, 0, 1)`; panel width/sidebar transitions use
  `--panel-animation-duration` (user setting, disabled for reduced motion); sidebar sheet and right panel
  sheet slide; popovers/menus/dialogs/tooltips start at `scale .98` + opacity 0 from transform origin.
  Sidebar rows animate layout moves; right-panel tab active state slides. No color-theme transition:
  `html.no-transitions *` zeroes transitions during theme switches.
- **Spinner**: `ui/spinner.tsx` = Lucide `LoaderCircle` with `motion-safe:visible-animate-spin`; sizes 12,
  14, 16, 20px; pauses when not visible (`observeVisibleAnimation`) and under reduced motion. Used in
  send/stop-held, preparing worktree, streaming tool status, model startup, loading buttons.
- **Skeleton**: `ui/skeleton.tsx` `bg-muted-foreground/15`, shapes block/card/pill; one shared `skeleton`
  keyframe: 2.4s loop, opacity 1→0.55 with `steps(4)` holds (cheap on compositor). Work-history skeleton =
  3 rows of 12px circle + 10px-tall pills 2/5, 3/5, 1/3 width. Diff panel has matching header/line skeleton.
- **Live activity shimmer**: `ActivityShimmerOverlay` duplicates the current label in a clipped overlay
  with a soft gradient mask sweeping every 2.2s in `steps(30)`; only animates while visible/streaming.
  "Working for …"/"Thinking"/"Compacting …" rows combine this with timers in `tabular-nums`. Status
  dots/pulses use 2s duty-cycled keyframes (`status-pulse` 1→.5 opacity steps(6), `status-ping` burst).
- **Streaming/arrival**: new markdown blocks fade in 600ms, no blinking caret; streaming copy hidden;
  command/tool output auto-scrolls only when at live edge; task steps use one-off `step-in` 180ms only.
- **Empty states**: `ui/empty.tsx` — `Empty` centered column, `gap-6 p-6 md:p-12`, compact `min-h-64`;
  `EmptyMedia variant="icon"` is a 36px rounded-md bordered tile with two rotated ghost tiles behind;
  title 20px semibold (compact 17px), description 14px muted centered max-w-sm. Transcript empty uses
  compact variant with `MessageSquareIcon`: "No messages yet" / "Send a message to start the conversation."
  Draft hero (`chat/DraftHeroHeadline.tsx`, `DraftHeroProjectHeading.tsx`): 24/30px normal center text
  "What should we build?" with project name as dotted-underline inline selector; scratch "What should we
  work on?"; subtitle `text-sm`; no suggestion-pill wall. Composer is the primary CTA.
- **Error banners**: `chat/ThreadErrorBanner.tsx` + `ChatBannerLane.tsx`; positioned absolute top center of
  canvas, `w-fit max-w-[min(48rem,calc(100%-2rem))] pt-3`, glass alert `rounded-xl px-3.5 py-3 text-sm`;
  error border `error/32`, warning border `warning/28`, text tinted `error/warning-foreground`; dismiss X
  icon-xs; usage-limit variant adds primary action. Composer-attached banners sit flush to composer top.
- **Tooltips**: 12px `rounded-md`, glass on dark, `max-w` from available width, 140 z-index; `Kbd` hints
  are 20px tall (`h-5 min-w-5`) rounded 4px, `bg-foreground/7%` (or outline `border-b-2` for physical key).
- **Toast/undo**: copy failures and thread-undo notices are anchored toasts, not blocking dialogs.

## 9. Notable product patterns (paths to skim)

| Pattern | How T3 represents it | Source |
| --- | --- | --- |
| Approval request | Inline transcript card (replaces tool row): 12px radius, `border-border/60 bg-card p-3`, warning shield, title + app, inner `bg-background rounded-lg` command box, reason, actions right (`Decline` outline / `Approve` primary; rest under `…`: Always allow session, project, Cancel) | `chat/TimelinePendingApprovalRow.tsx`, `chat/ComposerPendingApprovalActions.tsx`, `chat/ApprovalText.tsx` |
| Agent question / user input | Attached banner above composer; collapsible question card with header, counter 1/N, markdown question, radio/single or checkbox/multi options, digit shortcuts 1–9, description, auto-advance 200ms, custom answer stays in composer; primary becomes Next/Submit | `chat/ComposerPendingUserInputPanel.tsx`, `chat/ProposedPlanCard.tsx` (sibling) |
| Plan proposal | Inline transcript 16px radius `bg-card/70` card, `Plan` badge + title + `…` menu (copy/download/save workspace); >900 chars or >20 lines collapses to 10-line preview with bottom gradient and centered "Expand plan" | `chat/ProposedPlanCard.tsx`, `proposedPlan.ts` |
| Todos / tasks | In details card `Tasks` section: `done/total`, collapsed shows only current step; expanded list max-h-48, 14px icons check/ring/dot, colors success/primary/muted, completed text 60% muted, running 90% foreground, pending muted; duration `tabular-nums` 10px; inline `todo_list` inspector text uses `✓ / ◉ / ○` | `chat/ThreadDetailsTasks.tsx`, `chat/V2ItemInspector.tsx` |
| Context window & usage | Details card `Context` row: 3px muted-foreground progress bar (warning ≥80%, error ≥90%), 9px tick at auto-compact threshold, value `used / max`; row opens tooltip with counts, cache, compaction note. Separate `Usage limits` rows (3px bars, tone colors) link to `/usage` | `chat/ThreadDetailsUsage.tsx`, `chat/ThreadDetailsSection.tsx` |
| Thread details card | Fixed 280px glass card with sections: Environment, Workspace, Open in, Scripts, Branch/PR, Git, Repositories, Changes, Servers, Automations, Lineage, Side chats, Tasks, Usage, Context, Machine load; sections 8px inset, 32px rows, 12px medium uppercase-less labels, hover white 8% | `chat/ThreadDetailsCard.tsx`, `chat/ThreadDetailsPanel.tsx`, `chat/threadDetailsItems.ts`, `threadDetailsPanelStyles.ts` |
| Model + effort + permissions | One composer trigger per concern; model popover with provider rail + search + fixed-height effort column; permission chip opens segmented mode picker; all keyboard reachable, with shortcut labels | `chat/ProviderModelPicker.tsx`, `ModelPickerContent.tsx`, `ComposerFooterControls.tsx`, `runtimeModeConfig.ts` |
| Timeline minimap/find | Timeline scroll-position minimap and in-thread find bar (`Cmd/Ctrl+F`) with highlights that open collapsed rows/folds (via `findRevealRef`, CSS Custom Highlight API) | `chat/TimelineMinimap.tsx`, `ThreadFindBar.tsx`, `ThreadFindProvider.tsx`, `markdownFindContext.ts` |

## 10. What minag should copy vs skip

Assume minag keeps egui 0.38 `Panel`/central area, custom `Painter` widgets, and its `C_*` tokens in
`src/gui_main.rs`. Biggest wins are **surface hierarchy, typography, transcript density, composer
affordances, and tool/status detail** — not T3's web-only chrome.

### 10.1 Adopt (prioritized)

| Pri | Pattern | T3 source | Translation to minag (dark egui) |
| --- | --- | --- | --- |
| P0 | True-black canvas + raised `#111` + bubble `#1e1e1e` hierarchy | `index.css` 1390–1434; `ComposerSurface.tsx` | Move `C_BG`→`#000000`, `C_SIDE`→`#000000`, `C_RAISED`→`#111111`, `C_CODEBG`→`#0f0f0f`, add `C_BUBBLE=#1e1e1e`, `C_INPUT=rgba(255,255,255,.11)`, hairline `rgba(255,255,255,.08)` (`#27272d` currently is too blue/strong). Keep minag teal or switch accent to `#346bf1`; if switching, hover is ≈`#2f60d9`. |
| P0 | Assistant prose on canvas, no bubble; user bubbles right, max 80% | `TimelineAssistantRows.tsx` 54–110; `TimelineUserMessageRow.tsx` 1186–1197 | Remove any assistant card/bubble wrapper; render assistant markdown directly with 14px text, 1.6 line height, 90% ink, 10–12px paragraph spacing. User turns keep 16px rounded `#1e1e1e` bubble with 12px padding; mix 14px body. |
| P0 | 736px content lane + 48px gutters, composer in same lane overlaid at bottom | `index.css` 168, 2947–2985; `ChatView.tsx` 4446–4455 | Cap transcript/composer at `736px` inner + `48px` side gutters (total ~832px) or keep minag's 760px if window narrow; both must share exact left edge and width. Reserve dynamic bottom inset = composer height + 16px so last row clears. |
| P0 | Composer card: 16px radius, `#111` fill, 1px white 5% outline + top highlight, 2-line min/208px max editor | `ComposerSurface.tsx` 26–55; `ComposerPromptEditorTiptap.tsx` 1552 | Draw `Frame` with fill `#111`, stroke `Color32::from_white_alpha(13)`, corner 16; add subtle top highlight line `white 16%`; use TextEdit desired rows 2–9 and ScrollArea beyond 208px, 14px font. |
| P0 | Composer footer: model + effort + permissions chips, 28px high, 12–13px | `ComposerControl.tsx`; `ComposerControlsBar.tsx`; `ComposerFooterControls.tsx` | One row under editor: model button (provider dot/initial + model short name + effort), permissions button (lock/shield + mode if non-default), overflow `…`; hit height 28–30px, 6–8px gap, hover white 4–8% fill, 8px radius. |
| P0 | Send/Stop primary action: 32px circle, blue `#346bf1` → red stop square while running | `ComposerPrimaryActions.tsx` 128–190, 500–575 | Replace 30px text/arrow send button with painted 32px circle + 14px arrow (or `▲` if no icon path); while running show red `#fb414a` circle with 8×8 rounded square; disabled `white 12%` fill + muted glyph. |
| P1 | Tool rows as quiet 24px rows (icon + label, hover reveals timestamp/chevron) instead of boxes | `WorkLog.tsx` 45–113; `TimelineWorkEntryRow.tsx` 780–925 | In transcript, render tool steps 24–28px high, 16px icon at 24px column, 14px muted label, no box; on hover/focus show timestamp 12px at right + chevron; expanded detail indents to x=28px with full-width code/output frame. |
| P1 | Expanded command block + exit code + streaming output | `ShellCommandBlock.tsx`; `V2ItemInspector.tsx` 419–451; `CommandOutputPanel.tsx` | Draw command header strip `foreground/5%`, `$` + 13px mono, non-zero `exit N` right in red; output area border-top, mono 12.5–13px, light `#0f0f0f` fill, 8px radius, max ~320px with "show more" and copy button. |
| P1 | Reasoning as collapsed "Thinking/Thought" row expanding to full text; Working timer row | `TimelineWorkEntryRow.tsx` 296–360; `TimelineWorkGroupRows.tsx` 402–490, 506–640 | Collapse chain-of-thought into a 24px row with brain glyph + italic/muted "Thought" + one-line preview; click expands indented 14px muted text max 384px scroll. Add `Working for 0:12` row (14px muted, tabular digits) with a light sweep highlight while streaming. |
| P1 | Hover-revealed message actions + copy check feedback | `TimelineUserMessageRow.tsx` 1088–1140; `TimelineAssistantRows.tsx` 277–326; `MessageCopyButton.tsx` | Only show copy/timestamp on hovered/focused message (or always on touch); copy icon 12–14px, after click draw check in `#346bf1` for 1s; show 12px tabular timestamp tooltip. |
| P1 | Sidebar sections + T3 row anatomy + 8/11% hover/active fills | `SidebarListMarkers.tsx`; `SidebarThreadRow.tsx` 1305–1330; `collapsible-section-header.tsx` | Keep minag's 264px panel. Use 32px shelf headers (12px muted label + hairline + count + chevron) and T3-style rows: 10px side inset, 6–8px radius, top meta line (project/icon + relative time, 11–12px muted), title 14px medium, optional bottom icon/meta row. T3 cards are 60px bare / 78px with bottom items, or 36px in slim/dense mode. Hover `white 8%`, active `white 11%`. |
| P1 | Draft hero that frames composer instead of chat list | `DraftHeroHeadline.tsx` 250–283; `DraftHeroProjectHeading.tsx` | Empty new session: 24–30px normal-weight "What should we build?" (or minag's own wording), project/workspace selector as dotted-underline inline control above composer; no pill cloud. Center stack ~50% minus 80px. |
| P1 | Attached user-question / approval cards above composer | `ComposerBanner.tsx`; `ComposerPendingUserInputPanel.tsx`; `TimelinePendingApprovalRow.tsx` | If minag adds approvals/questions: draw 16px-top-radius panel `#141414` attached to composer top with warning/error 8% tint; option rows 28px, radio/check 14px, number `Kbd` badges 1–9, primary Submit/Approve and outline Decline/Cancel. |
| P2 | Details card (tasks, context, usage) as 280px inspector | `ThreadDetailsCard.tsx`; `ThreadDetailsTasks.tsx`; `ThreadDetailsUsage.tsx` | Add collapsible right-side 280px inspector (or popover from header) with `Tasks` (check/dot/circle, done/total, current step only when compact) and `Context` (3px bar + auto-compact tick + `used / max`). Hide by default; toggle via header icon and shortcut. |
| P2 | Inline plan card + collapsible long plans | `ProposedPlanCard.tsx` 150–270 | For plan artifacts: `#111` 70% opacity card, 16px radius, `Plan` badge + title + `…`, body markdown, collapse >~900 chars with gradient + "Expand plan". |
| P2 | Shell/monospace code surface and Kbd badges | `MarkdownCodeBlock.tsx`; `ui/kbd.tsx` | Code blocks: 8px radius, `#0f0f0f` bg, 13px mono, language label header 11px + copy icon; inline code 4px radius with 10% ink fill. Shortcuts as 20px `Kbd` chips (`white 7%` fill, 12px muted). |

### 10.2 Skip or adapt cautiously

- **Multiuser/cloud/mobile/desktop web chrome** — WCO traffic-light insets, `Sheet` sidebars, stage artwork backdrops, live browser preview/mini-player, PR/issue trackers, voice dictation, cloud environments, multi-provider fan-out, Tiptap rich chips, Shiki/Mermaid/KaTeX renderers, i18n plumbing. These are large and tied to T3's server/runtime; minag is a single local agent app.
- **Glassmorphism/blur** — egui has no cheap backdrop blur for arbitrary panels; use opaque `#111111`/`#141414` fills with 1px white 5–8% strokes. The hierarchy still reads correctly.
- **Exact Tailwind pixel font metrics** — minag's Noto Sans metrics differ from Inter/SF; keep explicit sizes (14px body, 13px mono, 11–12px meta) and tune line height by measurement like minag's `prose_flow`.
- **Animations** — skip sliding panels, scale-pop popovers, shimmer and layout animations in v1; keep spinner, streaming/activity hint and status text. egui's repaint cost and minag's "no idle frames" goal favor instant state changes plus a 50ms repaint tick only while streaming (already in minag).
- **True black everywhere** — T3's `#000` + `#111` works because hairlines and white-alpha hovers create depth; if minag keeps `#0f0f11` canvas, still move `C_RAISED` toward `#111` and halve border contrast instead of mixing schemes. Risk: pure black can look flat/harsh on uncalibrated displays and loses minag's subtle blue-grey separation; test on the target monitor before committing.
- **Copying T3 assets/text/wordmark** — prohibited by `TRADEMARK.md`; do not copy `T3Wordmark.tsx`, `assets/prod/logo.svg`, app icons, or provider logos. Keep minag naming and marks.
- **Model picker complexity** — the 44px provider rail + 192px effort column + 346px fixed height is overkill for minag's single-provider settings. Start with a compact 320px popup: list models, check selected, model name + 11px "Default" tag; effort segmented row at bottom; no rail/favorites.

### 10.3 Tradeoffs / risks

- **Closer to T3 vs identity**: T3's look is largely its blacks + blue `#346bf1` + 16px bubble/composer
  radii + 14px/1.625 prose. Keeping minag's teal `#0096af` and 264px sidebar retains identity but looks
  less like T3; adopting only surfaces/typography already gets ~70% of the resemblance.
- **Removing assistant bubbles** dramatically improves density and scannability for long agent output,
  but users who expect chat bubbles may initially read assistant text as page content; a subtle turn
  divider or hover timestamp helps orientation.
- **Hover-only affordances** (message actions, tool timestamps/chevrons) reduce clutter but hurt discoverability/touch; minag is desktop-only, so hover-reveal is safe, but keep copy visible for the last assistant answer (T3 supports `alwaysVisible` meta rows) and provide a keyboard-focus equivalent.
- **More chrome vs focus**: details inspector, tabs and banners add power but can crowd small windows;
  gate them behind header toggles/default-closed sections, matching T3's `defaultVisible` pattern.

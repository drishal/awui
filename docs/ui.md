# Finding and fixing a part of the web UI

How to go from "this part of the UI is broken" (or "looks off") to the file
that draws it, a way to see it without touching anyone's real chats, and a
check that the fix holds. The rules in AGENTS.md (House style, Web UI) still
apply: no hard-coded colours, no inline styles (the CSP refuses them), every
control reachable by keyboard and named for screen readers.

The design language itself (the shared scale of insets, radii and heights, the anatomy of a row, card, chip, form row and dialog, and the layout rules) is in [DESIGN.md](../DESIGN.md); read it before section 0. This file is the web's map, tokens and measuring steps.

## 0. The procedure for any UI change

Most UI that looks off was written without looking: a new class where one
already existed, a guessed colour, a 30 px button beside 32 px ones. Models
(and people) do best with a short list they can check, so every UI change,
by any agent, follows these steps in order. Skipping one is the usual cause
of a rework.

1. **Name the neighbour.** Before writing code, write down which existing
   screen the new part sits beside or resembles (the table in section 2 says
   where it lives), and open its component and stylesheet.
2. **List what you will reuse.** Name the components, classes and tokens
   from the list below that the change uses. Something new needs one
   sentence saying why nothing on the list fits; a one-off look is a bug.
3. **Write it from tokens only.** Colours, radii, heights, type sizes and
   durations are `var(--…)` from `tokens.css` and `motion.css` (section 3).
   Never a literal colour, never an invented token name: `npm test` runs
   `tests/unit/ui-guards.test.ts`, which fails on a token nothing defines, a
   keyframe nothing defines, and any new raw colour or duration, and names
   what to use instead.
4. **Give it its motion and its keyboard.** Open, fold, switch, add and
   remove each go through the existing piece (AGENTS.md, House style).
   Every control is a real `<button>`, `<a>`, or input with an accessible
   name, and Tab reaches it.
5. **Look at it and measure it, beside the neighbour.** Run a sandbox
   (section 4), then `scripts/ui-shot.mjs` (section 5) on the new part *and*
   the neighbour from step 1, in dark, `--light`, and `--phone`, and once
   under a base16 scheme (section 4). Open the PNGs and read them. Heights,
   radii, padding and font size must equal the neighbour's numbers unless
   step 2 gave a reason. Fix and shoot again until they do. Then crop the
   changed region at 2x and walk its edges: nothing touches a card's border
   (every child, nested card and right-aligned word keeps the card's own
   inset, 12 px by default), bullets and dots share their text's left edge,
   rows in one list share their columns, nothing is clipped that has room.
   Two real failures to learn from: a consultation card in Rune whose nested
   answer ran edge to edge while its header kept a 10 px inset, and the web's
   Settings list of added agents, which looked unfinished while the form that
   added them looked right. In both the code was fine and the picture was not.
6. **Test what a person does.** An e2e test drives the new control by role
   and name and asserts what is visible afterwards (section 6). Not a class
   name, not a token.
7. **Get a second pair of eyes on the pictures.** A change from a smaller or
   cheaper model is not done until a stronger model (a delegated reviewer,
   a second opinion, or the `ui-design-council` skill where the agent has
   it) has seen the step 5 screenshots next to the neighbour's and found
   nothing to fix. The reviewer gets the pictures and
   the numbers, not only the diff.

### What to reuse

Reach for these before writing a rule of your own. `rg -n '^\.<class>\b'
src/web/styles/` finds a class's rules.

| Need | Use | Where |
|---|---|---|
| A button | `btn` (`btn-primary`, `btn-danger`), `icon-btn` for a glyph only; `is-on` for a pressed toggle | `controls.css` |
| A menu or popover list | `<ul className="menu-list">` with plain `<button>` items (the list styles them), `useMenuKeys`, `useDismiss`, `useLeave` for its exit | `header.css`, `glass.css`, `hooks.ts` |
| A dropdown | `Select.tsx` (the composer's pill and its menu; `agentOption` for an agent, with its mark; typed letters find a row). Never a native `<select>`; in Rune's Settings `settings_ui.rs`'s `select_button`, with the list put on the window by the section's `overlay` | `model-picker.css` (`.pill-trigger`, `.harness-menu`) |
| A text field with suggestions | `ComboInput.tsx` (free text, with the same menu under it). Never a native `<datalist>` | `controls.css` |
| An agent, a model and a level | `AgentModelPicker.tsx` (the composer's three pickers in one pill, for a form); Rune's `pick_pill.rs` | `composer.css` |
| Two to five exclusive choices | `Segmented.tsx` (its face glides with `SlidingIndicator.tsx`) | `controls.css`, `indicator.css` |
| An on/off setting | `Switch.tsx` | `controls.css` |
| A dialog or a phone sheet | `Dialog.tsx` (its exit is `useSheetClose`) | `banners-dialogs.css`, `phones.css` |
| A form of settings | Settings' card of rows (`FormRow.tsx`) | `settings.css` |
| Something that opens and folds | `Collapse.tsx` (`unfurl` for a container, with `fill` for a transcript fold: the body drops out from under its head behind a soft moving edge; Rune's `fold_body` is the same; `within` names its scroller, so a body taller than the view opens to and shuts from the edge in view and the spring is seen), the `fold-chevron` class on its chevron | `motion.css` |
| Text that streams in (an answer, a thought) | `usePacedText` in `Markdown.tsx` over `stream-pace.ts` (`revealStep`/`revealCut`, the same pair atui and Rune use): a steady typing pace, faster when far behind, a whole word at a time. While a stream is live, `stream-fade.ts` marks only the last block's newest twelve words for `.stream-word`: an opacity-only 0.18 s fade-in (`--dur-enter`/`--ease-out`), with ordinal wrappers preserved so leaving the window does not restart their fade; code and old blocks stay plain. A settled answer, reduced motion or a reopened running chat draws everything at once with no marker spans. | `tests/unit/stream-pace.test.ts`, `tests/unit/stream-fade.test.ts`, `tests/e2e/stream-fade.spec.ts` |
| A pane beside the chat | `usePane`, `PaneResizer.tsx` | `side-pane.css` |
| A harness's mark or colour | `HarnessMark.tsx`, `--harness` via `harnessColor()` | `tokens.css` |
| A save, copy, or confirm answer | `SaveButton.tsx`, `CopyButton.tsx`, `ConfirmButton.tsx`, `HoldButton.tsx` | `controls.css` |
| A refresh glyph that spins while it asks | `RefreshButton.tsx` (the Git view's and the context figure's) | `controls.css`, `composer.css` |
| A notice | the toast stack (`toast-stack.ts`) | `toasts.css` |
| A spinner or progress | `Loader.tsx`, `WorkingRing.tsx` | `loader.css` |
| A part that may fail to draw or to load (a lazy dialog, a pane, a turn) | `CrashGuard`, or `GuardedSuspense` in place of `Suspense` (`CrashGuard.tsx`): a card in that part's place, the rest of the page untouched | `crash.css` |

The question to ask of every new rule: which existing rule would a person
expect this to look like, and why is it not that rule?

**Fallbacks** uses the Agents section’s form rows and inset list rows. Its transcript card uses the approval card’s actions and insets. The web and Rune have the fallback editor and the interactive limit card. The terminal has only the card (the same `y`/`n` keys as an approval), not a settings editor; the `idle` visibility rule still applies.

## 1. Wrong data, or wrong drawing?

The server decides **what** is shown; the web UI only decides **how**.

- **Wrong content** (a missing tool call, a reply in the wrong place, a
  duplicated message, a stale status) usually comes from the server: the
  adapter that translated the harness (`src/server/harness/<id>.ts`, see
  docs/harnesses.md) or the reducer that folds its events into items
  (`src/server/chats/chat.ts`). Check the chat's items first:
  `curl -s http://127.0.0.1:4783/api/chats/<chatId> | python3 -m json.tool`.
  Turns are grouped on the client in `src/web/turns.ts` (shared with atui), so
  a turn-level ordering bug lives there.
- **Wrong drawing** (size, spacing, colour, overflow, a control that does not
  respond) is the component and its stylesheet below.

What the client gets: `/api/bootstrap` (harnesses with their capabilities,
colours, and setup commands; the theme; UI settings; workspace roots; limits)
once, then for the open chat
a snapshot plus live events over SSE (`chat-stream.ts`, `stream.ts`).
Components draw from those; they never call a harness.

## 2. Where each part lives

On a phone, pull a sheet down by its grip or swipe a notice sideways. Let go past 90 px or flick
outward faster than 0.4 px/ms over the last 80 ms to dismiss it. A shorter, slower drag or a
cancelled pointer springs back. Grab it again during the return to continue from its current
position. Reduced motion skips the return. A redirected selection glide carries its current
position and speed into the new move.

On a phone session row, the first non-destructive swipe action gains opacity and scale with drag distance. At
70% of the row width it turns accent and semibold (its description reads “Release to Pin”); below that threshold release only opens or closes the
actions. Simple Motion and reduced motion draw the icon fully from the start. Readiness follows the held pointer
with no animation loop; Rune has no session-row swipe counterpart.

`App.tsx` is the shell: it owns which chat is shown and hands each region its
props. Styles are `src/web/styles/*.css`, imported in cascade order by
`src/web/styles.css`. Find a class's rules with
`rg -n '^\.<class>\b' src/web/styles/`: a few areas keep rules in a file named
after another section (an embedded page's under subagents.css, dialogs under
banners-dialogs.css), so search rather than guess.

| Region | Components | Main styles | Covered by |
|---|---|---|---|
| Page frame, header (one 44px row: project / title, then the state word, harness, a bot thread's mark and its memory size, lineage, agent status and device count on one baseline; Review, then the icon row (document, Terminal, GitHub, context, split, Commands, ⋯) in the person's order: `HeaderTools.tsx` drags it (a lifted icon on `--card` with `--shadow-float`, the passed ones stepping aside on `--spring`, a pointer drop gliding for 180 ms while keyboard reorders stay instant), `header-order.ts` keeps it; the agent status, then the harness, give way as it narrows; two lines on a phone, where the actions keep 4px steps and the folded tools leave no gaps; the offline status word), the optional status bar | `App.tsx`, `HeaderTools.tsx`, `StatusBar.tsx` | `app-frame.css`, `header.css` | `app.spec.ts`, `context-and-viewers.spec.ts`, `header-order.spec.ts` |
| Header Context badge and usage fallback | `App.tsx`'s `ContextButton` (`context-panel.ts` prioritises requests, active work, then hidden status news; `summaryBadge` caps at 9+), `ContextRing.tsx` with `header` whenever the main composer cannot use usage; both open the same `ContextDetails`, and `Dialog.tsx` restores focus to its invoker or its replacement | `header.css` (`.head-context-group`, `.head-usage`, `.head-badge`) | `tests/unit/context-panel.test.ts`, `tests/unit/view-golden`, `context-panel.spec.ts` |
| Sidebar: harness title, projects, sessions, the filter disclosure (`sidebar-filter.ts`), its three views (`sidebar-view.ts`, the flat list's model in `recent-view.ts`, Team's in `team.ts`), its menus and keyboard (`menu-focus.ts`, `focus-trap.ts`), the collapsed rail | `Sidebar.tsx`, `SidebarFilters.tsx`, `SidebarViewMenu.tsx`, `SidebarRail.tsx`, `HarnessMenu.tsx`, `SessionCard.tsx`, `TeamList.tsx`, `BotGlyph.tsx`, `SidebarResizer.tsx`, `WorkingRing.tsx`, `project-path.ts`; project badges: `ProjectBadge.tsx` (pick > repo logo > detected glyph > letter), `ProjectGlyph.tsx` (the sixteen glyphs), `ProjectIconDialog.tsx` (the picker), `project-icons.ts` (the server's icons from `SessionsOverview.icons`, saves laid over them) | `sidebar.css` (the All-projects tree: `.folder-group > .session-sublist` indented 14 px under a hairline centred on the badge via `--folder-inset`; the focused head's in-flow 24 px `.focus-back`; badge hues `--badge-1..6` in `tokens.css`, 5 and 6 only from a pick), `session-card.css`, `app-frame.css`, `responsive.css` | `app.spec.ts`, `tabs.spec.ts`, `sidebar-filter.spec.ts`, `sidebar-recent.spec.ts`, `sidebar-separation.spec.ts`, `sidebar-keys.spec.ts`, `sidebar-chrome.spec.ts`, `phone.spec.ts`, `team.spec.ts`, `bot-glyph.spec.ts`, `start-bot-task.spec.ts` |
| Session tabs: chats and rooms (drag to reorder, pin); a keyboard jump across another tab arrives on `TAB_IN` rather than sweeping the underline, while ordinary pointer switches use the shared leading/trailing edge insets; the strip itself is there only while another chat is open (`open-chats.ts` `stripShown`), opening and folding in height through `usePane` (`strip-in`/`strip-out`, eased out, never sprung) | `TabStrip.tsx` (order logic: `tab-order.ts`), `SlidingIndicator.tsx` (keyboard arrival reuses `glide()`; Simple bars/reduced motion snap) | `session-tabs.css`, `indicator.css` | `tabs.spec.ts`, `board.spec.ts` |
| Open chats as a list: the sidebar's section (chosen in Settings → This device; always in a phone's drawer), the strip's "All tabs" menu and the header's button while the sidebar is folded; one row model for all three, the shown row's face gliding down the list (`open-chats-face`) | `OpenChats.tsx` over `open-chats.ts` (pure rows, the per-browser place), `Collapse` for the section | `open-chats.css` | `open-chats.spec.ts`, `phone.spec.ts`, `tests/unit/open-chats.test.ts` |
| Open chats in Rune: the same three places, list, menu and header button, kept per app (`openChats`, `openChatsOpen` in its prefs). Intended differences: the button also stands in a room's header; a narrow window keeps the strip while another chat is open, where the web's phone lists the chats in the drawer; the section's heading and rows take the inset and chevron place of the sidebar they sit in (8 px, chevron last, in the classic one; 10 px, chevron after the name, in the unified one); the strip slides in by its own height (`TAB_H`) with a fade while the header glides down under it | `crates/awui-rune/src/open_chats_ui.rs`, `tab_browser.rs` (the strip), `awui-view/src/open_chats.rs` (`open-chats.ts`'s twin) | scenes `open-chats`, `-light`, `-compact`, `-unified`, `-menu`, `-menu-light`, `settings-device` | `open_chats_tests.rs`, awui-view's `open_chats` tests |
| Timing: a turn's time as a waterfall (opened from the answer's row, and by the context chip's **Show more**) | `TurnTiming.tsx` (over `Dialog.tsx`) and `TimingView.tsx`, which the chip's full view draws too; rows and axis in `waterfall.ts` | `timing.css` (and `usage-details.css` inside the chip's dialog) | `turn-timing.spec.ts`, `context-and-viewers.spec.ts` |
| Conversation: turns, the current-chapter spy (`turn-spy.ts`, shared with the Active work panel's Chapters card), evidence recaps, a code block's Copy as image (`code-picture.ts` paints it on a canvas from the block's computed colours; Rune's `code_picture.rs` lays the same card out off the window and takes it from the next frame), and the answer row's Read aloud (the same 32 px `ghost-icon` as Copy reply, `is-on` while its player reads; the text rules and one module-level blob: player are in `read-aloud.ts`); the rows under a prompt and an answer come with the pointer (Rune: `hover_group` + `group_opacity`), and a notice between calls is a row of their card (`JobEndRow` for a background task's end; Rune's `job_end_row`) with no dismiss | `Conversation.tsx`, `chapters.ts`, `turn-spy.ts`, `work-recap.ts`, `CodeBlock.tsx`, `TurnRail.tsx`, `StickyPrompt.tsx` | `conversation.css`, `reading-tools.css` | `app.spec.ts`, `usage-and-actions.spec.ts`, `reading-tools.spec.ts` |
| Adjacent project-document reader, safe Markdown outline/source and the active heading following the reading position (`activeHeading`: last rendered heading above the scroller's start, with the search-result 14% accent wash at `--r-sm`) | `DocumentReader.tsx`, `document-reader.ts`, `document-bus.ts` | `document-reader.css` | `document-reader.spec.ts` |
| Tool card: the "Worked for ..." header, icon stack, and tool rows (diffs, terminals in their bodies); PR/CI/watch and routine-proposal results read as a bounded heading plus short facts instead of raw JSON | `ProcessFold` and `ToolRow` in `Conversation.tsx`, `ToolBody.tsx`, `Collapse.tsx` (every fold's grow and shrink); a call's sentence (`shared/tool-row.ts`), facts read from its output (`shared/output-facts.ts`), the icon stack's kinds (`tool-kinds.ts`), the one muted failure mark and its `--tool-fail-ink` (`tokens.css`), the working phase (`working-phase.ts`), the orchestration summaries (`shared/orchestration-card.ts`, same bounded data live and in history), and the last turn's one Retry after an error (`TurnEndRetry`) | `tool-card.css` (over `conversation.css`'s `.process`/`.drow`; existing classes and tokens only; a thought, notice or request row's hover wash spans the card edge to edge like a call's, its head taking the wrapper's gutter back as margin; an opened thought's prose is the folded preview's size and runs the row's full width; a thought, notice, memory or request row opens on the card's spring like a body does, and its text also fades in along the moving edge (`Collapse`'s `fill`: a soft `--fill-fade` mask, widest as the edge starts and gone as it lands; `motion.css`); a thought's folded one-line preview expands into its body: the body's first line starts where the preview's words were and glides down into place on the same spring (`Collapse`'s `from`, `--fill-rise` letting it show above the edge for the glide), and furls back up into the preview's words as the row shuts (`anchor`; the preview is hidden while the line travels); the preview keeps the body's inline-code chips (`.drow-prose code`), so the line does not change its look on the way; pi-book's memory recall notice is Markdown, `recallMarkdown` in `agent-events.ts`; the zen skin (`:root[data-tool-style="zen"]`, the block at the end of `tool-card.css`) draws the line skin's rows as 24px lines on a hairline rail (the body's left border) and adds three effects, all on existing clocks: the **rail segment** (each row's `::before`, a 3px pill on the rail that grows from `scaleY(0.3)` on `--spring` over `--dur-spring` as it lights: `--accent` under the pointer or keyboard, `--harness` pulsing on `working-pulse`/`--dur-pulse` while running, `--tool-fail-ink` when failed, `--muted-text` while open, spanning the opened body), the **chevron slide-in** (hidden at rest, it arrives 4px from the left pointing at the words and turns down as the body opens, through `.fold-chevron`'s one transition), and in `motion.css` the **zen sheen** (a running line's sentence takes the working `shimmer`, off without fluid effects) and the settle pop (`icon-in` on `--spring` as a seen-running glyph returns); a glyph wakes to its `--cat-*` hue on hover and open) | `app.spec.ts` (tool cards), `tool-card.spec.ts`, `tool-card-more.spec.ts`, `zen-style.spec.ts`, `tests/unit/orchestration-card.test.ts` |
| A file path's hover preview | `FileLink.tsx` (shared by every path link) → `FilePreview.tsx`; delay and placement in `hover-card.ts` (also the sidebar's session card) | `file-viewer.css` (`.file-preview*`) | `json-and-preview.spec.ts` |
| A script's row and body (Pi's codemode, omp's eval): one row for the script, its inner calls folded into a bounded record (`ScriptInfo`, never rows of their own), the braces mark, omp's own title for a cell when it gave one, else a title from the calls it made ("Searched for 1 pattern, read 2 files, ran 1 command", "Ran 2 commands: grep, cat", or one call's own words; "Ran a script: <its opening comment>" until it makes one) with "N calls · N failed" | `ScriptBody.tsx` (drawn by `ToolBody.tsx`): Calls (each in its own row's words, status, time; the newest eight, "Show N earlier calls"), Script (coloured, folded past ten lines), the diff its edits made, Console, Error and Returned (`script-output.ts` splits Pi's output; a JSON value is a tree); an omp cell has Output in place of Console and Returned: `EvalOutput.tsx` draws the pieces `shared/eval-output.ts` finds (`commit`'s files as rows, its hunks as diffs, a shown value as a tree), all in one 440 px scroller, where Rune lets the card grow and each diff scroll by itself; the record from `server/harness/codemode.ts`, the sentence from `shared/tool-row.ts` (`scriptSummary`) | `tool-card.css` (`.script-*`, `.eval-*`; every label takes one 52 px column; existing tokens only: a stopped call is faded, a failed one's mark and error are `--danger`) | `json-and-preview.spec.ts`, `tests/unit/codemode-script.test.ts`, `tests/unit/omp-eval-cells.test.ts`, `tests/unit/tool-sentence.test.ts` |
| JSON arguments and results as a tree | `JsonTree.tsx` (rows from `json-tree.ts`), drawn by `ToolBody.tsx` | `conversation.css` (`.json-*`), colours `.tk-*` in `file-viewer.css` | `json-and-preview.spec.ts` |
| Subagents, agent-rendered pages, plans | `Subagents.tsx`, `HtmlRenderFrame.tsx`, `PlanCard.tsx` | `subagents.css`, `plan-card.css` | `app.spec.ts`, `composer-extras.spec.ts` |
| Empty chat, opening a chat; the desktop client draws the same loading screen (after the same 150 ms) in `crates/awui-rune/src/splash_ui.rs`, and, unlike the web, whose start only turns Send into a spinner, also gives its hero to it while a new chat's harness starts | `App.tsx` (hero), `SwitchSplash.tsx`, `Loader.tsx` | `hero.css`, `opening-chat.css`, `loader.css` | `app.spec.ts`, `tabs.spec.ts` |
| Composer card and its row of controls | `RunningSendRow.tsx` (one running send, its `menu-list` caret of Steer now / Queue (follow-up) / Then… / Stop and send, with `useMenuKeys` on menu and submenu and a phone sheet clamped into the window), `Composer.tsx`, `ChipEditor.tsx` (the box, its chips: `draft-chips.ts`, long pastes: `paste-ranges.ts`), `ComposerControls.tsx`, `ModelPicker.tsx`, `ThinkingPicker.tsx`, `PermissionPicker.tsx`, `HarnessMenu.tsx` (chip), `HandoffDialog.tsx` (what picking a handoff target opens: the Destination of This computer or Continue on… to a linked computer with its Computer and Repository revealed through `Collapse`, the model, how it continues, the "Have a model write it" box with its writer pickers, the progress clock and Stop, the notes; the same form is a pane of `ConfigSheet.tsx` on a phone; its words are `shared/handoff.ts`'s and `shared/continue-on.ts`'s; a continued-on chat's notice row offers Bring back through `Conversation.tsx`'s `BringBackContext`), `ContextRing.tsx` (the draft size beside it: `token-estimate.ts`; the panel's sparkline: `sparkline.ts`; its **Show more** opens `ContextDetails` in that file, which draws `DetailsBody` (the dashboard cards) over `TimingView.tsx`) | `composer.css`, `usage-details.css` (the full dialog), `model-picker.css` | `app.spec.ts`, `composer-extras.spec.ts`, `context-and-viewers.spec.ts` |
| Composer extras: stash, link note, usage-limit banner, dropped files (`@path` by name, the Add-to-project note) | `Composer.tsx`, `LimitRecovery.tsx` (drops: `file-drop.ts`, `upload.ts`) | `composer-extras.css` | `composer-extras.spec.ts` |
| Suggested next prompt: grey text in the empty box and its Tab key (an arrow on touch) | `Composer.tsx` (`.composer-ghost`, a `keycap`); offered by `src/server/suggestion.ts` and `chat.ts`; Rune draws the same in `composer_ui.rs` (`ghost`) | `composer.css` | `settings.spec.ts` |
| Status island: the pill, the bubble beside it, its peeks, and the sections it opens into (activity, queue and chain, plan, recap, git with the direnv row (whose logo, in its own `--direnv-folder` and `--direnv-leaf`, also sits in the branch's pill), and under `status_place: composer`, "Live Island", context); where it sits (above the composer, or as a column of cards portaled into the context panel's `.context-dock` slot on a phone or under `status_place: panel`, with the header button's `.head-badge` count) | `StatusIsland.tsx` (the surface, and what the pointer does to it), `island-motion.ts` (its springs and the neck to the bubble, as numbers), `island.ts` (what it names, what waits in the bubble, what peeks), `VoiceFace.tsx` and `voice-flight.ts` (dictation), `StatusStack.tsx` (the parts, for the island or the panel; the strip's counts: `job-progress.ts`; `inPanel`), `GitStatusView.tsx` (`GitSection`, the git panel as the island's own section, `GitRow`, `DirenvRow`; the poll: `git.ts`), `status-place.ts` (the setting, the slot, the counts), and for Live Island `ContextPanel.tsx`'s `part` (its cards without a panel, `.context-details.is-in-island`), `ContextRing.tsx`'s `ContextUsageSection`, `project-work.ts` (races, opinions, comments) and `islandPanel` in `context-panel.ts`, `sheet-pour.ts` (the file viewer, and the context panel's Git sheet, poured out of what was pressed) | `island.css`, `status-stack.css`, `queue-edit.css`, `chain.css`, `context-panel.css` (`.status-stack.is-in-panel`), `header.css` (`.head-badge`) | `island.spec.ts`, `voice.spec.ts`, `app.spec.ts`, `unified.spec.ts`, `direnv.spec.ts`, `phone.spec.ts`, `settings.spec.ts` |
| Delegated tasks: the parent's rows (state chip, agent, clock, Open / Cancel) in that stack | `DelegatedTasks.tsx` (its words: `delegated-tasks.ts`), fed by `chat-state.ts`'s `task` fold; the child's lineage chip is `LineageChip.tsx` in the chat header | `tasks.css`, `header.css` | `delegated.spec.ts` |
| Approvals and questions | `ApprovalStack.tsx` | `approvals.css` | `app.spec.ts` |
| Themes: the sidebar's theme menu, Settings' scheme cards, the theme editor, swatches | `ThemeMenu.tsx`, `ThemeLibrary.tsx`, `ThemeEditor.tsx`, `ThemeSwatch.tsx`; the shared list in `themes.ts`, the page preview in `theme.ts` | `themes.css` | `themes.spec.ts` |
| Dialogs: settings (a room nearly the window, up to 1240px wide and 880px of body; a 240px rail of sections whose open face glides down it by both of its edges; each section a centred column of at most 880px with its name as a 17px heading and its fields in one 12px-radius card of 64px rows; and one Save bar under both sections), folders, restore, palette, images; a phone's sheet grows out of the chip that opened it, and every backdrop wears the one overlay frost (`--glass-blur-overlay`), whose constant frost holds from the first frame while only its colour eases in and out (`scrim-in`/`scrim-out`), never its blur radius or opacity (animating blur re-blurs the window every frame; animating opacity lets the blur drop out for a frame); the git and review sheets leave the same way through `useSheetClose`; each footer's Save answers on itself (a check and the word on the success face for a beat, then the idle button; a danger face naming a refused write, with the live status beside it) and one footer's result never shows on the other's | `Dialog.tsx` (the sheet's growth: one clip on the dialog), `SettingsDialog.tsx` (its search's matching: `settings-search.ts`), `SlidingIndicator.tsx` (the rail's face), `SaveButton.tsx` (the footer's Save face), `WorkspacePicker.tsx`, `RestoreDialog.tsx`, `HerdrDialog.tsx`, `CommandPalette.tsx`, `ImageViewer.tsx`, `LoginForm.tsx` | `banners-dialogs.css`, `settings.css`, `indicator.css`, `phones.css`, `glass.css` | `settings.spec.ts`, `phone.spec.ts`, `app.spec.ts`, `herdr.spec.ts`, `remote-login.spec.ts` |
| Settings → Agents' agent list: a row per harness (grip, mark in its colour, name and **Default** chip, version or reason, Check again ↻ that turns on the `spin` keyframe while it asks, switch) on the card's well; a lifted row on `--card` with `--shadow-float`, the passed rows stepping aside on `--spring`, a pointer drop gliding for 180 ms while keyboard reorders stay instant; an off row at half strength; a built-in harness's gear (turning a quarter on `--spring` while open, in `--accent`) unfurls its launch editor under the row (`Collapse unfurl`): Command, Arguments and Environment rows (a name and a masked value, each arriving on `settle-in`) on a hairline, past the grip ; under the list, the Instances card: a row per instance (its base's mark, its name field, the harness it copies and its id in `--font-mono`, Remove), each arriving on `settle-in`, then the add form (harness picker, name, folder, **Add an instance**), stacking on a phone | `AgentList.tsx`, `LaunchEditor.tsx` (`launch-draft.ts`), `InstanceList.tsx` (`instance-draft.ts`) (its rules: `agent-order.ts`, the drag geometry: `header-order.ts`), `SettingsDialog.tsx` | `settings.css` | `settings.spec.ts` |
| Settings → ACP agents: the **Add an ACP agent** dialog steps through Agent → Identity → Config on one `acp-steps` track (a passed step is a way back, the current one wears the raised face with its number filled, a passed one its check), then one compact record per saved entry. Step 1 is the featured presets' two-column `acp-tiles` grid (one column, four tiles before "Show more", on a phone; the registry icon through `HarnessMark`'s mask, a built-in mark where the program is one awui ships, else a monogram square; "Not found" once detection says so, a check on the chosen tile), "Show more" for the rest of the catalogue, the divider into the ACP registry's bounded `acp-registry` scroll (search; each row's mark, name, one-line description and its `Install first` or `Unavailable` tag by the name; its website and one Add column, so every link and Add lines up), and the toolbar that starts a hand-typed agent from Identity ("Enter manually") or Config ("Local ACP command"); step 2 names it (the id slugged, editable and validated inline) with its icon preview, step 3 is the command line and the parsed command it runs, the auth method and the environment rows (NAME | value | ✕, their help under), with the preset's sign-in and install hints (a backticked command as inline code); the `acp-add-foot` pins Cancel, Configure manually or Back, and the primary action. Each record is `acp-record` (like the shared agent profiles' card) — mark and name on a head row, the command line beside it in `--font-mono`, Test and Remove, and an **Advanced** chevron (`fold-chevron`) that unfurls (`Collapse unfurl`) the id, command, arguments, auth method and environment fields and the agent-icon block; Test disabled until the entry is saved and has a command | `AcpAgentsSection.tsx` (`acp-agent-rows.ts` holds the row/patch converters), `AcpAddDialog.tsx` (`acp-add-flow.ts` holds the drafts, ids and environment rows), `SettingsDialog.tsx` | `settings.css` (`acp-record*`, `acp-advanced`), `acp-add.css` (the dialog) | `settings.spec.ts`, `tests/unit/acp-settings.test.ts`, `tests/unit/acp-add-flow.test.ts` |
| First run: two questions over the whole window, each from one fixed height so the heading does not jump between steps (**Agents**: Settings' agent rows without the grip, 12px on both sides, with Sign in, Try again or Get it beside the switch and the missing ones behind a `Collapse unfurl`; **Look**: the sidebar as two cards with a small list drawn in each, the theme as `ThemeSwatch` cards previewed on the page as they are picked; a step slides 18px in on `--spring` from the side it lies on; the foot bar never moves; under 480px a waiting sign-in's buttons take a line of their own). Steps are ACP's `acp-steps` track | `SetupScreen.tsx`, `setup.ts` (pure) | `setup.css`, `acp-add.css`, `settings.css`, `themes.css`; `setup.spec.ts`. Rune: `setup_ui.rs` over `awui_view::setup`, the same screens and numbers; its System card splits straight down the middle where the web's split is slanted (Rune clips to boxes) |
| Memory dialog and Settings → Memory: scoped chapters and appendices under You and projects, server search and safe Markdown, in-place note edits with Undo; the Settings switch and folder save with the other form settings; the `combobox` role carries the chapter's existing-chapter suggestions. Rune draws the same dialog (`memory_ui.rs`, scenes `memory*`, 980 px card, 260 px chapter column, the same folds and toasts; below 700 px one column with All chapters back) and the same Settings section after Tool cards | `MemoryDialog.tsx`, `MemorySettings.tsx`, `memory.ts` (pure groups and section rules); `crates/awui-rune/src/memory_ui.rs` | `memory.css`, Settings' existing `form-section` / `form-card` styles | `memory.spec.ts`, `settings.spec.ts`, `tests/unit/memory-view.test.ts`, `crates/awui-rune/src/memory_tests.rs`, `scripts/rune-align-check.py` |
| Settings → Connectors: the MCP servers each harness is set up to reach, read-only, and the Awui harness's own list apart (a bot's chat reads that one); one card per harness, a row per server with its transport and program or host, and the row's own mark for an entry switched off or awui's own | `ConnectorsPanel.tsx`; the grouping, the caps, and the words for a missing or refused file are the server's (`mcp-inventory.ts`), over the shapes in `shared/protocol.ts` | `settings.css` (`form-section`, `form-card`, `form-row`; no new tokens, no new stylesheet) | `tests/unit/mcp-inventory.test.ts` |
| Browse sessions (Titles / Messages scopes, harness/project/state/time filters, rows drawn like the sidebar's: harness logo, title, project · harness, a state word only when there is one), project search, find in chat (with "N earlier", the places in the conversation from before a compaction, opened in `TranscriptSheet`) | `ChatSearch.tsx`, `ProjectSearch.tsx`, `find.ts` | `chat-search.css`, `project-search.css`, `find.css` | `unified.spec.ts`, `composer-extras.spec.ts` |
| Experimental unified sessions: an inbox of the sessions worked in here (`inbox` mark), a wordmark head, **New chat** / **Search sessions** / **Team** nav rows whose keys fade in on hover, one **Sessions** heading with its ⋯ options (group by project, select, refresh, classic sidebar), rows led by the harness's logo (`SessionRow`'s `harnessLogo`, `.session-harness`; a row with a subline draws it as a 28px avatar tile spanning both lines, `.has-avatar`: the run is a ring on the tile's `::after` that swells on `working-pulse` / `--dur-pulse`, a question an amber ring and wash, both over `--dur-enter` in and `--dur-hover` out; the open row's rule is a free-standing 3 x 18 pill from `::before` on `.session-active-bg`), **Pinned**, **Needs you**, **Working**, **Done** and **Idle** heads (the All-work board's words, the classic sections' `SectionList`, each foldable with its `fold-chevron`; Idle's head only when another head stands above it), and the **Snoozed** fold at the foot on the same spring. A row that changes category is drawn again under another head, so `UnifiedRecentSidebar.tsx` keeps the box each row was last drawn in and glides it from there (`morph:inbox-row`, `glide` on `--spring` over `--dur-open`, the clock a fold opens on), reading layout offsets rather than the transformed rect so an entry lift is not mistaken for a move; `.session-item:has(> .session.is-gliding)` holds the travelling row at full strength, and a list that scrolled, moved or is mid-fold sends nothing. Team keeps the classic list with a plain back button (`.unified-back`). The collapsed rail drops the harness mark and its search opens Browse sessions. | `UnifiedRecentSidebar.tsx`, `unified-navigation.ts` (browser preference, the Pinned / Needs you / Working / Done / Idle places, named for the board's words while the marks stay the server's, their held placement, stable order, Browse filters), `Sidebar.tsx` (`SessionRow`, `SectionList`, Team), `SidebarRail.tsx` | `unified-navigation.css`, the ordinary row grid and transition tokens; no new colour system | `unified-navigation.spec.ts`, `unified-navigation.test.ts`, `unified.spec.ts`, `chat-search.test.ts` |
| File viewer, review (threads on diff lines, their pins in `review.ts`), file timeline | `FileViewer.tsx`, `ReviewPanel.tsx`, `TimelineDialog.tsx` | `file-viewer.css`, `banners-dialogs.css`, `timeline.css` | `unified.spec.ts`, `review.spec.ts` |
| Usage and limits (the heatmap of days: `heatmap.ts`) | `UsageDialog.tsx`, `LimitsMeter.tsx` | `usage.css` | `unified.spec.ts`, `usage-and-actions.spec.ts` |
| Saved prompts, shortcuts | `SavedPromptsDialog.tsx`, `ShortcutSheet.tsx` | `saved-prompts.css`, `shortcuts.css` | `unified.spec.ts` |
| A chat beside the main one | `SidePane.tsx` in `App.tsx`'s `.main-split`: a true split, flush to the window with one hairline divider, never a card. Its first row is `SideTabs.tsx` (`.side-strip`: the app strip's own tab, mark, ✕ and gliding underline from `session-tabs.css`, then the + menu and every side chat's list), as tall as whatever is first on the left (`--tab-h` beside the strip, else `--header-h`), and its second the facts row (`.side-sub`, `--header-h`), so both halves' rows line up. What the tabs are is `side-tabs.ts` (side chats per parent session, ordinary chats for the page's life); a new side chat's form is `SideThreadDialog.tsx` (the composer's `HarnessMenu`, `ModelPicker` and `ThinkingPicker` in one `composer-pill`), its rules `side-pick.ts`; where a side chat's own turns begin is `side-history.ts` (the parent's are the `.side-context` row, never drawn again); **Add to chat**'s words are `side-quote.ts`; Rune's is `side_ui.rs`, its tabs `side_tabs_ui.rs`, its frame `code_ui.rs`'s `split` (scenes `side-tabs*`, `side-split*`), over awui-view's `side.rs`: the same split, tabs and facts row, with these differences: its composer has no attachments or permission chip, its tool calls are plain rows rather than the main chat's card, and a side chat made main there shows its parent's turns | `side-pane.css` | `unified.spec.ts`, `side-chats.spec.ts`, `side-tabs.test.ts` |
| A chat in its own window, Rune only (an intended difference: a browser opens a chat's link in a new window by itself) | `crates/awui-rune/src/popout.rs` (a second process of the same program with a state folder of its own; what it held is merged back when it ends), rows in `menus_ui.rs`, `tab_browser.rs`, `palette_ui.rs` | none of its own | `popout_tests.rs` |
| Panes beside the chat and their widths: the work slot (terminal or GitHub), a document and the chat beside are splits of the window (`.main-split`): flush, full height, one hairline divider, no card and no gutter, each pane's head level with the window's first row (the tab strip, else the chat header). The Active work detail is the one card, inside the page beside the chat (`.context-work`), and is parked, `is-parked`, while a split leaves it no room; each reads `--pane-<kind>` (else a share of the room) and has a `PaneResizer` on its inner edge, the sidebar's handle mirrored: a 2px `--accent` line on hover, focus and drag, ←/→ with Shift, Home/End, Enter or double-click to reset; the main chat keeps `MAIN_MIN` (360px), and under 480px its header folds the project tools into the ⋯ menu and gives the title the project's room. Rune's page pane and chat beside share a window only when both fit (`side_ui::fits`), else the last one opened has the place | `pane-widths.ts` (bounds, keys, saved widths), `PaneResizer.tsx`, `App.tsx` | `side-pane.css` (the row, each pane's `flex-basis`, `.pane-resizer`, phones), `context-panel.css` (`--pane-context`) | `panes.spec.ts`, `unified.spec.ts` |
| Notice cards (finished, needs you, Undo): stacked, fanned on hover, swiped away on a phone; the dock's own face at 92 % (`--notice-face`) with a hairline, the menus' radius and no frost; they rise into their slot on `--dur-open`/`--spring`; docked 12 px above the composer's stack on a phone, else 12 px below the sticky prompt and the head of a pane beside the chat, and left of the context rail, gone once you open their chat; a chat's name in the words (`notice-name.ts`: a title two chats share carries its project and age) | `ToastStack.tsx` (`toast-stack.ts`) | `toasts.css` | `toasts-and-swipes.spec.ts`, `tabs.spec.ts`, `notice-name.test.ts` |
| Board rooms: sidebar section, room view (bot runs drawn as chat turns through `Conversation.tsx`'s `RunTranscript`, consultation folds, approvals), editors | `RoomList.tsx`, `RoomView.tsx`, `RoomHeader.tsx` (its pane-header status and actions, in `App.tsx`), `RoomConversation.tsx`, `BotRun.tsx`, `RoomComposer.tsx`, `RoomMembers.tsx`, `BotEditor.tsx`, `BotMemoryTab.tsx` (a bot's memory rows, their change list and About you), `RoomEditor.tsx`, `StarterTeamDialog.tsx` (fold: `room-state.ts`; stream: `use-room-stream.ts` over `stream.ts`'s shared core; mentions: `room-mentions.ts`; the starter team's plan and its undo: `starter-team.ts`) | `board.css` | `board.spec.ts`, `starter-team.spec.ts` |
| Project tools: worktrees, isolated comparison, and a comparison's races | `WorktreePicker.tsx`, `CompareDialog.tsx` (its runs' rules are `compare-runs.ts`, each run's pickers `AgentModelPicker.tsx`, whose pill loses its face in the list and stands in columns shared by every row; the prompt and its two typed capsules are one card in the composer's shape; Rune's `compare_ui.rs`, with `pick_pill.rs`'s `table` cells, over `awui-view`'s `compare_runs.rs`), `RacePanel.tsx` (a race's rows, named by `race-words.ts`'s `memberLabels`, file diffs, winner pick, loser cleanup); checkout lifecycle and metadata in server `worktrees.ts`, race records and their git in server `races.ts`; root lookup revalidation in `workspaces.ts` | `worktrees.css`, `banners-dialogs.css` | `worktrees.test.ts`, `races.test.ts`, `workspace-features.test.ts`, `api.test.ts`, `race.spec.ts` |
| Terminal: interactive workspace PTY | `TerminalPanel.tsx` and `terminal-shell.ts` (its iframe document) in the web client; the screen is `src/web/terminal/` (`surface.ts` events and DOM, `painter.ts` canvas rows, `metrics.ts` cells in whole device pixels, `keys.ts`); `server/terminal.ts` lifecycle/replay | `terminal.css`, `terminal-shell.css` (the canvas, the CSS cursor, which never blinks, the hidden input and screen-text mirror) | `terminal-state.test.ts`, `terminal-keys.test.ts`, `terminal-metrics.test.ts`, `ghostty-vt.test.ts`, `tests/e2e/terminal.spec.ts` |
| GitHub push, existing/new PR, checks, Write with the chat's agent: a pane in the work slot (head fixed, body scrolls), never a dialog, in the Git sheet's language (`.git-facts`, `.git-group-head` labels, `.github-card` faces on `--inset-well`, state chips from the status tokens, the stack fold on `Collapse unfurl` + `fold-chevron`) | `GitHubPanel.tsx`, server `github.ts` | `github.css` | `github-workflow.test.ts`, `panes.spec.ts`, `tour.spec.ts` |
| Live session and room metadata | `sessions.ts`, `rooms.ts`, `overview-stream.ts`, shared `overview-events.ts` | `SessionOverviewEvent` in `shared/protocol.ts`; server `overview-events.ts` | `overview-stream.test.ts`, `overview-events.test.ts` |
| Agent-rendered page visual preview | `HtmlRenderFrame.tsx`, server `render-preview.ts` | `subagents.css`, bounded in-memory Chromium only | `render-preview.test.ts`, `workspace-features.test.ts` |
| Agent-rendered page in Rune (an intended difference: a picture from the preview route where the web has a live frame, because Rune has no web view on Linux) | `crates/awui-rune/src/render_ui.rs`, `awui-view` `rendered_page.rs` | scenes `rendered-page`, `rendered-page-failed`, `pinned-page` | `render_ui.rs` tests |
| Team page pins and read-only page guest | `PageActionProvider.tsx` (chat/room frame owner choices), `PageFrameMenu.tsx`, `TeamPageList.tsx`, `PinnedPageDialog.tsx` (bounded version navigation and owner actions), `guest-view.tsx` (`/page-guest/:token`), owner paths in `page-actions.ts` | `pages.css` over existing sidebar rows and the `html-render*` opaque-origin frame classes | `pages.spec.ts`, `pinned-pages.test.ts`, `page-owner.test.ts` |
| Model list: the filter strip, the rows (brand mark, name, level, vision, state), favorite/compare models, model prefs (Favorites group, each row's ★ and Hide on the pointed or active row, the quieter Hidden group and its toggle on the Current line, the Add a model row), the strip with the highlighted model's whole key, and accessible reasoning-effort rail | `ModelPicker.tsx`, `ModelRow.tsx`, `model-rows.ts` (filters and row facts, pure; Rune's twin is awui-view's `model_rows.rs`), `model-pour.ts` (the panel out of its chip), `model-flow.ts` (highlight and row slides; Rune's list builds only the rows in sight, `Lines` in `picker_ui.rs`), `side-scroll.ts` (the filter strip under a plain mouse: the wheel turns it, ‹ and › lie over its ends and page it, each only while there is more past that end; Rune's `filter_steps` in `picker_ui.rs`), `model-morph.ts` (placement, and the picked name's trip to the chip), `model-capabilities.ts`, `model-prefs.ts` (`shared/model-prefs.ts`), `EffortSlider.tsx`; Compare's score chart (`model_scores`, off by default) is `FrontierChart.tsx` in a `Collapse unfurl` over the list, its numbers `shared/model-frontier.ts` (awui-view's `model_frontier.rs`; Rune draws it in `frontier_ui.rs`): the list is its table and its tooltip the highlighted row's, the dots glide when a filter rescales them and the line fades in (`frontier-in`) | `model-panel.css` (the panel, `.frontier*`), `model-picker.css` (pills and the shared popover) | `model-picker.spec.ts`, `side-scroll.test.ts`, `requests-and-picker.spec.ts`, `reading-tools.spec.ts`, `model-capabilities.test.ts`, `effort-assess.test.ts`, `app.spec.ts`, `effort-slider.spec.ts` |
| Usage, limits, recent usage projections and context composition; native liquid capillary and pressure/spring effort visuals (their shared preference belongs to Settings, not the data panel) | `UsageDialog.tsx`, `LimitsMeter.tsx`, `ContextRing.tsx`, `ContextCapacity.tsx`, `context-swatch.ts`, `capillary.ts`, `forecast.ts`, `context-insight.ts` | `usage.css`, `usage-details.css`, `insight-details.css`, `fluid-progress.css` | `forecast.test.ts`, `capillary.test.ts`, `context-and-viewers.spec.ts`, `reading-tools.spec.ts`, `fluid-progress.spec.ts`, `effort-slider.spec.ts` |
| Heavy auxiliary dialogs | `SettingsDialog.tsx`, `UsageDialog.tsx`, `TimelineDialog.tsx`, `RoutinesDialog.tsx`, board and project tools loaded through App.tsx's lazy boundaries | their area stylesheets; desktop chunks load only on open | build + relevant feature specs |
| Phones: drawer, sheets, long press, row swipe actions | `ActionSheet.tsx`, `gestures.ts` (`useRowSwipe` in `Sidebar.tsx`'s rows) | `phones.css`, `responsive.css`, `sidebar.css` | `phone.spec.ts`, `toasts-and-swipes.spec.ts` |
| Rune terminal | `crates/awui-rune/src/terminal_ui.rs` (the pane, keys, mouse), `term/screen.rs` (Ghostty's cells, read a changed row at a time), `term_paint.rs` (those cells as rows of Rune's `grid()`: styles, underlines, box and block characters), `term/link.rs` | Every cell keeps its column whatever its glyph's width; an unchanged row is handed back as it was, so it is not shaped again. The box-drawing table is the web's `box-glyphs.ts`, held to it by a test. Links are Rune's only: the web's terminal does not open them yet. Scene `terminal-styles` draws one of everything. | `terminal_regression_tests.rs`, tests in each file |
| Rune work and Context frames | `crates/awui-rune/src/code_ui.rs`, `context_ui.rs`, `ui.rs`, `terminal_ui.rs`, `github_ui.rs`; measured unit/runtime assertions in `pane_fixes_tests.rs`, plus `scripts/rune-align-check.py` | Work panes (terminal, GitHub, document, file viewer, review comments) are `code_ui.rs`'s `split_as`: flush splits as on the web, their heads at `open_chats_ui::first_row_h`; only the Context card sits 12px from its boundaries. Both clients share the fixed section-jump row under Context's head (and directly below the sheet's dialog head); no folded right shortcut rail remains. | `pane_fixes_tests.rs`, `context_panel_tests.rs`, `motion_pane_tests.rs`, `layout_rail_tests.rs` |
| Current-chat context details | `ContextPanel.tsx` (one stack of complete cards: the idle card, then one card per group) over the shared rows and cards in `ContextRows.tsx`; `context-panel.ts` derives their facts; `App.tsx`'s outer context-work slot holds the visible detail; `styles/context-panel.css`; native `tool-row`/`request-row` ids attach directly to original tools and permission forms, and race/comments/second-opinion interactions keep their existing owning views | Desktop Context is now a persistent in-flow column, saved per browser or Rune installation through `context.open` in the existing local preference store. It uses a stationary right slot whose face defaults to `clamp(240px, 20vw, 280px)` (220–560px), with 12px between the transcript and card, plus 12px at each outside edge. A short card follows its intrinsic stack height up to `available height − 24px`; after that, only the body scrolls. The chat loses the face width plus both 12px gaps and never goes below 360px, so the window/row threshold is 820/604 rather than the old 1180 pin restriction. Narrow widths use the existing modal sheet. Opening Terminal, GitHub, a document, viewer or side chat conceals Context without changing the intent; their live work stays mounted, hidden and inert until work closes or the user chooses Context again. A 44px frame head and a fixed **Jump to section** row precede the same cards in the desktop detail and the phone sheet. The row measures 45px including its bottom hairline and has 12px horizontal / 6px vertical padding, 6px gaps, equal-width 32px targets with `--r-control`, 16px glyphs, and inline 14px count pills (48px coarse targets). Chapters appear at three prompts; work jumps directly to a waiting request; empty, chosen and live races go through the real comparison UI. A jump unfolds, scrolls and focuses its group disclosure without toggling an open group closed; existing `Collapse` and `usePane` motion remains, and reduced motion lands immediately. Each group keeps its bubble face, hairline, `--r-lg` radius, and 6px separation under the 13px/600 "Active work" title. Closing Context removes all of its row allocation: there is no 40px shortcut rail or **Expand context panel** action. The left session rail and transcript chapter ticks are independent and remain. | `tests/e2e/context-panel.spec.ts`, `tests/e2e/context-and-viewers.spec.ts`, `tests/unit/context-panel.test.ts` |
| Motion and the ripple (turn entrance, start-screen mark and the hairline sheet under it (drawn on a canvas by `HeroGrid.tsx`/`hero-grid.ts`, not animated in CSS: soft 1.5px lines at one shared phase travel diagonally one 24px cell every 4s with the window's fade baked into each frame, because a CSS-moved 1px line is resampled unevenly by Chromium and snapped by Firefox; it holds only while the box has a draft, and reduced motion draws one still frame; the mark itself holds still), plus the accent wash's own slower swell; a fold's open spring — `--dur-open`/`--spring` for every body that unfolds (`<Collapse unfurl>`: a card, a thought row, a sidebar folder, section or Rooms, the context panel's status groups and todo phases, a git file's diff, a delegated task, a subagent run, a room's consult and budgets, the snooze menu), kept inside `Collapse.tsx`'s timers, and every disclosure chevron carries `.fold-chevron`, the one rule (motion.css) that turns it on that clock; a pane the header opens beside the chat (the document reader, the terminal, the chat beside, the wide context panel) wears `is-pane-in` / `is-pane-out` from `usePane` (hooks.ts): `pane-in` lands it from its side on `--spring`, `pane-out` slides it away on `--dur-hover`, and a pane open at load or remounting in place wears neither; the command palette takes the dialogs' `dialog-in` / `dialog-out` and scrim, and the header's ⋯ menu furls back into its button (`.menu-list.is-leaving`); one working clock, `--dur-pulse`/`working-pulse`, for a run's marks — a row's working ring is a whole ring that pulses as a whole, never a quarter arc that only dims, which read as the letter C; a loading `<Spinner>` keeps its 0.8 s turn, since a still progress arc reads as frozen) | `ripple.ts`, `arrivals.ts`, `morph.ts` (a box handed from one mount to the next: start screen → chat (a first send, and the dock gliding back from the hero card's box when a tab is picked again — that swap commits plain, never under a view transition, so the glide shows; the hero card's settled box is what is handed over, never a box read mid-glide), a sidebar title → the header; `glide()` for the sidebar's active wash; `viewTransition()` for a tab, settings, dashboard or work-panel swap — the app's only view transitions, started only while nothing visible streams and never on a handheld screen or under reduced motion; a Settings section change names just its detail pane; the page itself is never photographed (`:root` has no transition name), so unnamed content, a dialog's frosted backdrop included, stays live and cuts over at once) | `motion.css`, `ripple.css`, `view-transition.css`, `squircle.css` (corner-shape as an enhancement), `glass.css` (the frosted composer, the status dock's two fixed cards, and every menu — which takes the solid face while a run streams, a session works or anything scrolls, `backdrop-live.ts`; the sticky prompt stays opaque) | `app.spec.ts`, `motion.spec.ts`, `start-screen.spec.ts`, `start-flight.spec.ts`, `shell-motion.spec.ts`, `view-transition.spec.ts` |
The phone Context is a deliberate exception: Rune keeps its full-width bottom sheet with a grip, while the web uses its existing centred dialog. Both retain the same jump row and cards. Reduced-motion and work-slot behavior otherwise match on both clients.


Every component opens with a comment saying what it draws and why it is
shaped that way; read it before changing the file.

**Mermaid.** `MermaidDiagram` keeps Pele's mount/viewBox/zoom, and
`mermaid-motion.ts` carries matching ids between genuine edited layouts on
`--spring`. New nodes arrive at 0.96 on `--dur-enter`; removed ids fade on
`--dur-hover`. A frame-bound endpoint sampler follows moving centres. First
render and unkeyed diagram families fade, not glide. `finishSvg()` restores the
newest geometry, removes outgoing nodes and stops sampling on completion/cancel
or reduced motion. Rune uses its Mermaid canvas's own keyed native offsets.

**Task completion.** A genuine live incomplete-to-done todo/plan flip draws its
existing check over `--dur-check-draw` (180 ms) and a 1px label strike left to right
over `--dur-completion` (220 ms, `--ease-out`). Rune's matching constants are
`COMPLETION_CHECK` and `COMPLETION_STRIKE`. The original normal label tone fades
into `--muted-text` at the end. Mounts/history show only that end state. Undo
clears the completion phase immediately; reduced motion shows it at once. The
phase stays latched across subsequent identical snapshots, so another render
cannot truncate the draw.

**Shared pieces across workflow stages.** A selected model or effort option's label (`choice-morph.ts`) keeps its exact model/level ID from its outgoing row to the composer's `.pill-label`, measured as its own first-line text. `landTitle` applies its existing Spring landing (the 240 ms eased settle applies only to a distant one). A queued prompt carries a `queueId` only where the live queue really consumed that request (`queue-links.ts`): an edited row retains its ID, an intentional removal withdraws it and equal text alone never grants continuity. The row's spring glide reuses `glide()` over 380 ms. There is no second click target at either stage, no motion waits for events, and reduced motion shows the settled text directly.

**Wheel glide.** In the web a mouse notch glides as the browser decides. Rune glides it on `theme::WHEEL_CURVE`
(a 0.35 s spring with no bounce) instead of its toolkit's ease-in-out, which hardly moved for the first
30 ms and stood still between slow notches. A touchpad is followed directly on both.

**Bottom-anchored composer height.** A draft line wrap, an attachment, or the status area changes the composer's height without moving its bottom edge. `useMorph` uses the existing `--spring` for growth and `--dur-hover` (120 ms) `--ease-out` for shrinkage; the field keeps its new height and caret immediately, only the card's painted height follows the transition. Triggers are draft text, attachment and paste identity, not animating an observed height (which would cancel and restart its own observer flight). Parent width changes use the same path, but only the card is animated: its parts are laid out at each frame's width, so a glide of their own would move them twice. Reduced motion and Appearance → Motion Simple (`fluidEffectsOn()`) place the target height at once. Rune applies the same geometry with `SPRING_ANIM` for growth and `LEAVE` for shrinkage, selecting from its measured resting height rather than guessing from keystrokes.

**Composer focus pulse.** When the composer card takes focus from outside itself
(click, Tab, or the programmatic focus a link or a handoff lands there), its ring
expands and settles back once: the spread runs from the focused ring's 2 px to
2 + `--focus-pulse-grow` (6 px) on `--spring` over `--dur-focus-pulse` (460 ms),
then eases back on `--ease-out`. One hook arms it for both composers
(`composer-pulse.ts`'s `useFocusPulse`, on `Composer.tsx`'s card and the start
screen's), so autofocus on the start screen pulses like the chat's does. It is
driven by `is-pulsing`, set only when the box takes focus from outside the card:
a keystroke never changes focus, and a menu the composer opened returns focus to
a chip inside the card, so neither pulses again; outside blur clears a running
pulse, so a quick refocus starts a second. It is a box-shadow-spread animation
(motion.css's `composer-focus-pulse`), so the card's box, its children and the
caret never reflow. Rune draws the same spread on the ring's own shadow layer,
sampled from the frame clock (`composer_pulse.rs`; `theme::FOCUS_PULSE_SECONDS`,
`theme::FOCUS_PULSE_GROW`), keyed per card, with outside blur retiring a running
pulse. Reduced motion (the token rule, Appearance → Motion, or
`reduced_motion()`) and Simple bars (`appearance_ui::liquid(s)` off) draw the
settled focused ring with no pulse — the pulse is decoration, not a state.

**Send/Stop glyph morph.** When the harness's reducer starts or ends a run, `SendStateGlyph` in `Composer.tsx` and `RunningSendRow.tsx` holds the outgoing arrow with `useLeave` (120 ms `--dur-hover`), then puts the stop square or returning send arrow into the same fixed 40 px button on `--spring-press` over `--dur-enter`. Class changes cannot move or resize the button or delay Send/Stop; the glyph wrapper and any outgoing SVG have `pointer-events: none`. No check competes with the ordinary idle arrow. Reduced motion and Appearance → Motion Simple land the settled glyph at once. Rune portrays the actual session status with the same enter/leave curves, never simulating a completion that has not arrived.

**Working ring on Stop.** While a run is going, a short accent arc orbits the existing Stop
button's rim over `--orbit-period` (2.4 s; Rune `theme::ORBIT_PERIOD`). The web paints it on a
masked, rotating `::before`; Rune rotates only the arc inside that button's paint, never its glyph
or hit area. The button and 14 px glyph keep their settled geometry. The 22° stroke sits 2 px inside
the edge and stays on the disabled spinner until the server settles. Approval cards replace the
composer and keep their text Stop actions without a ring. At settlement, the arc holds its final
angle and fades over `--dur-quick` (120 ms). Reduced motion and Simple bars leave the arc static.
It is a transform, so the browser's compositor turns it at the display's own rate; it holds when the window loses focus.

**Adaptive persistent clocks.** A persistent mark that only moves or fades
(transform, opacity) plays on the browser's compositor at the display's rate, so
it stays even while the page is busy. The others (a gradient's sheen, a shape
inside an SVG) are stepped by `adaptive-motion.ts` at `--indicator-fps` (30 Hz;
Rune's `theme::INDICATOR_FPS` caps all of its marks, which it paints itself), so
draw a new mark with transform or opacity where you can. Marks are found by the
`animationstart` event, never by scanning the page, and both kinds hold for an
offscreen element, a hidden or unfocused window, reduced motion or reduced-data
mode. `useNow` uses `aligned-clock.ts`: elapsed labels tick on
coherent period boundaries and stay parked while hidden. Rune's `indicator.rs`
applies the same helper to every persistent rotation/pulse, leaving its native
offscreen/hidden-window loop gating intact. A loading spinner keeps its turn
since a static quarter arc reads as frozen; reduced-data uses a static ring.

**Chat column edges.** The desktop transcript's cards and the dock (including
requests and status cards) share the inner edges of the same width cap. Chapters
float in the right gutter without moving either edge. A session's hover preview
starts beside its row, not beside the inset actions button.

**Narrow screens and touch.** `responsive.css` (≤ 819 px: one column, the
sidebar becomes a drawer) and `phones.css` (touch sizes, sheets) override the areas
imported before them; the areas imported after them carry their own `@media`
rules. A fix that looks right on a desktop can be undone there: check both.

## 3. The design tokens

All in `src/web/styles/tokens.css`. A base16 theme replaces the base colours
(`theme.ts`); everything else is mixed from them, so a fix uses a token, never
a literal colour.

- **Harness marks and status dots:** the harness selectors (`HarnessMenu`, the start screen agent chip, and the phone config sheet) draw `HarnessMark.tsx`: a small locally bundled monochrome PNG mask in the harness accent, or the neutral ACP glyph for an unknown/custom id. Custom ACP marks come from Settings via `harness-icon-upload.ts` → a 64 × 64 PNG stored through `server/harness-marks.ts` (bounded, validated on read/write, versioned by content hash). Their inlay is not the running state; session rows/tabs keep the tiny identity dots, working rings, unread marks, and status explanations. Built-in icons are under `public/harness-marks/`, with exact source links and notices. The browser never downloads an icon registry. New harnesses add a mark only if their identity needs one, with docs/harnesses.md's file rows.
- **Colours:** `--bg`, `--surface`, `--surface-2`, `--text`, `--text-2`,
  `--muted`, `--accent`, `--link`, `--ok`, `--warn`, `--danger`; derived
  `--tool-fail-ink` (a failed tool call's one mark and its facts: `--danger`
  drawn 60 % towards `--muted-text`, so a step the agent corrected reads as a
  fact and not an alarm),
  `--hairline`, `--hairline-strong`, `--hover`, `--active`, and `--raised` (a
  face that sits above its track, like a segmented control's chosen pill: the
  surface on a light page, lightened on a dark one); `--dock-face` (glass.css) is
  the composer's own face, shared by every card in the status dock (the environment,
  a group, the branch lane) so the dock stands at one height in every scheme. A
  group folded to its head keeps that face and height: the head is the card, not a
  bare label between the lanes. The two hints in that same column (cold resume,
  rotation) wear that card too, so the notices above the prompt read as part of
  the strip. A harness's colour is `--harness`, set per element
  by `harnessColor()` from its `accent`.
- **Radii:** `--r-xs` 4, `--r-sm` 8, `--r-control` 8, `--r-md` 10, `--r-lg` 12,
  `--r-xl` 14, `--r-panel` 16 (px). A radius says what a thing is: controls
  (buttons, chips, segmented choices, pickers) take `--r-control`, in-page tiles
  `--r-md`, menus `--r-lg`, dialogs and the prompt bubble `--r-xl`, the
  status dock's cards `--r-lg` and the approval card `--r-panel`, and the
  composer one step rounder still (`--r-panel` + 4 px): it is the page's
  softest object, and the difference is what separates it from the cards above
  it. `999px` / `50%` is only for a dot or a single glyph (send, switches,
  status dots, the context ring). A browser that can draw `corner-shape: squircle` gives those radii a
  superellipse corner two to eight pixels larger instead (`squircle.css`): a superellipse cuts its corner less
  deeply, so the unchanged number would read as a tighter corner. Rune has no `corner-shape`
  renderer primitive: it draws the un-squircle fallbacks instead — dialog 14, composer 20, eligible
  pill 8 (the composer's capsules are plain round at half their height on both), menu/popover 12 — clipped to that same radius, with the glass rim's top/leading inset
  highlight following it.
- **Widths:** `--col` 960 px (review drawers), `--chat-col` (the conversation
  and composer; config.yml's `chat_width`), `--sidebar-w`.
- **The composer's row** (`.composer-bar`, one block in `composer.css`): capsules at `--capsule-r`
  (`--pill-h` / 2) with one face, one label and one hover for every segment, whatever component draws it; the rule
  between two segments is a `::before` on the `.model-picker` wrapper, since the trigger's own pseudo-elements are its
  sheen. A new control for the row joins those selector lists. `tests/e2e/composer-row.spec.ts` measures the row, and
  writes its pictures with `AWUI_SCREENSHOTS`. On a phone the two surfaces differ on purpose: the web keeps attach,
  permission and Send on the first row with who answers under them, where the folded card's settings chip already is,
  so nothing swaps places as the card opens; Rune has no folded card and puts who answers over the actions.
- **The pill family:** `--pill-h` 32 px is the composer's control height — the pill
  row, its pickers, the attach, capture and send buttons, the context ring, and the
  header's and sidebar rail's icon buttons — so a control's height is a token, never
  a literal. `--pill-press` 0.96 is the family's one press give (a segmented option,
  a ghost icon, a round send button); a whole-tile scheme card keeps 0.985 and a
  slider thumb 0.9 as their own documented scales. `--sheen` and `--sheen-filled`
  are the one specular sweep a pressed or keyboard-focused control catches: white at
  low alpha, so it is a gloss on a light page and on a dark one (a scheme's ink would
  sweep a dark band across a light page), the filled pair fainter still so a filled
  button's label keeps its contrast through it. A placement read takes the press give
  back out (`measure.ts`, `boxOf`), so a sliding pill, a popover, or a morphing card
  never lands on a box measured while the control was still springing back.
- **Density:** `--row-h`, `--head-h`, `--section-gap`, `--gap-turn`, `--gap-process`,
  `--drow-h`, `--composer-pad-*`, `--tab-h` (sidebar rows, turn and tool-row
- **Sidebar chrome:** the first 36 px row is the harness's name and the ⌄ that opens its menu, four pixels apart and inside one trigger sized to the two (the pill, and the target, is the title rather than the empty half of the row); New chat and collapse sit at 28 px at its end. The trigger's name is `Harness: <name>`, so a screen reader hears the harness it switches. Search takes one 32 px row and holds a Recent / Projects menu button before its 24 px filter trigger — a glyph, not a tile: no border or fill of its own, a `--hover` wash under the pointer, and the accent dot for an active filter. Under a 256 px rail the field's placeholder asks in one word (`Search`, else `Search sessions`): an input cannot ellipsise a placeholder, and `Search sessi` at the 236 px floor read as a typo. Its accessible name stays `Search sessions` at every width. The popover is as wide as the search field, at most 272 px, and hangs from the search field's left edge (clamped into the viewport: aligning to the chip's right edge put its labels off-screen), so it ends inside the rail. Outside the narrow phone's View radio fallback it holds Show, the hide options (what each takes out lives on the label's `title` and in a `visually-hidden` span outside the labels, referenced by the control's `aria-describedby` — inside a label Chromium folds the description into the accessible name; a count of 0 keeps its label and count in `--text-2`), a Reset text button at the Hide heading's right end only while something is hidden (11.5/500 accent, a 44 px hit area on a phone), and a `List actions` caption in the existing menu-label style above Refresh sessions and New room as plain column rows in `--text-2`; every row and action is on a 32 px pitch. Radios are drawn rings (appearance none, 1.5 px `--muted` border; checked = accent ring + dot), checkboxes share that drawn style: a 4px box, accent fill, and a CSS `--surface` check. It is a dialog (`role="dialog" aria-label="Filters"`, matching `aria-haspopup="dialog"` on the trigger), Tab walks its form controls and arrows select the Show radio group, Escape returns the focus to the chip, and focus inside it never lights the search field's ring. A row marks the search's hit inside its title with the accent's 24% wash (never its ink or a weight: those mean a run and unread), and with a query of two letters or more the "Search every chat" row starts its words on the titles' edge (its glyph takes the 10px mark column) and the list tucks up under it — the group's 14 px break goes and its first heading keeps 4 px of its own, so the heading's words start 11 px under the row (they sat 31 px under it, a gap that read as the end of the list). While a folder is focused, a typed query leaves that folder for every project (search is global) and its focus head for the flat list, so a muted 11.5 px note under the field says `Searching all projects` with a `Back to <folder>` text action that clears the query and returns to the folder's own list: its words start on the list's own text edge (the titles' 38 px, not the 16 px an aside sat at), and the action is a 24 px target, taken with padding outward from the note's own 16 px line (44 px under a thumb), so neither the line nor the list under it moves. The quick-filter token exists only while selected. Empty Rooms renders no band, and its section commands appear on hover/focus. The 36 px footer holds Usage, Theme and Settings, and the scroller's bottom fade is its last child, a sticky `.list-tray` as tall as the tray (`--sid-tray`, 36 px; 44 px on a phone) with no tail of its own on the scroller, so it rests on the list's real bottom edge: a mask on the scroller was a clipping stacking context, so the row menu's foot faded into the footer and the hover card beside the rail was cut away whole (its shadow was the band on the list's edge); now the tray is the scroller's in-flow tail (the list carries no bottom padding of its own), so the fade rests on the list's real bottom edge and at the end of the list covers its own empty box and nothing else; only its last 16 px reach ink, one supporting subline's line box: that second line dissolves fully while the title above it stays crisp, and the row the pointer, the focus or an open menu is on comes up one layer (z-index 3 over the scrims' 2) and is never dimmed at all. On touch, search/filter/New chat targets are at least 44 px; the filter takes its 44 px from the field's own right end (`position:absolute; right:4px; top:0; bottom:0; width:40px`) rather than drawing a bordered square beside it. The drawer's head is a 44 px touch row with 40 px icon buttons and no pencil (its sticky 44 px New chat pill is the one way to start a chat), its close is an ✕, and its scrolled list wears a 20 px `--surface` fade under the head (`.list-scrim`, rendered only while `scrollTop > 0`), and after a real scroll the drawer's rows and headings scroll-snap below its scrim (`scroll-snap-type: y proximity` and `scroll-padding-top: 20px` on the list's `is-scrolled` class, `scroll-snap-align: start` on `.session-item`, `.project-head` and `.date-divider`) so a settled scroll never opens on a title-less subline; at rest snapping is off, so the closed drawer's mount cannot choose a snap target and open the list at its foot. Below 375 px the narrow phone uses a View radio group in Filters and otherwise the same search-edge menu; a scrolled waiting list keeps a 44 px amber pill above New chat to open its first row. A row's menu items are 32px on a pointer (13.5px text, 6px a side) and keep the shared 44px floor on touch; flipped above a low row its foot clears the whole row, not just the ⋯, so the title it acts on stays readable. When Move up/down is absent the rule before Select sessions is skipped (it joins the state group: two rules), and with Move present it stays. A row's menu is capped at `calc(100vw - 16px)` and keeps 8 px from the window's right edge, so it fits a 360–390 px phone. Sidebar state colours mean: amber = needs you, accent ring/word = running, weight = unread, green = done; nothing else in the list is coloured, and a project's monogram — the one decoration — takes four different hues from `--badge-1..4` (teal, violet, orange, red), none of them the accent, the needs-you amber or the done green: a monogram in the run's own colour read as a run. The set of a sidebar's projects is worked out together (`projectSlots`), so no two folders beside each other wear one hue, and a folder keeps its hue from its head to the switch menu to the flat list's rows; its letter is 9px/700 on the 12px row badge, 10px on the 16px head, and takes a step toward the text ink so it clears 4.5:1 on its own wash in both schemes.
  spacing, composer, tab strip). config.yml's `density: compact` sets
  `data-density="compact"` on `<html>`, and `tokens.css` overrides them there,
  for a fine pointer only (touch keeps the comfortable sizes). Use a token, not
  a literal, for a new row height or gap.
- **Session tabs:** every unpinned tab is one width (`--tab-w`, 220 px, shrinking together to a 120 px floor before the strip scrolls); a long title ends in an ellipsis and the tab's tooltip names it in full. A tab's box answers to nothing else. Hover, focus, the shown tab, a running ring and
  the unread dot only repaint it. Two slots are reserved in every state — the ✕'s (`--tab-close-slot`: 20 px
  with its 6 px inset and 7 px gap, 28 px on a coarse pointer) and a 13 px leading mark slot
  (`--tab-mark-slot`, one width for the harness dot, the working ring, the asking dot and a room's glyph) — so
  no tab widens on hover, when a run starts, or when it becomes unread, and no neighbour moves. The unread dot
  and the ✕ share the close slot, absolutely placed. `tabs.spec.ts` holds each of those states to a pixel.
- **Session hover card:** the one tooltip a sidebar row has: the row carries no native `title` (a second tooltip showed beside the card), its whole line is the button's `aria-description`, and the marks inside it (asking dot, harness dot, state glyph) are named by `aria-label` alone. Each row owns its own card, so moving from one row to the next hands the closing card's box on (`morph.ts` `handoff`/`land`, key `session-card`) and the next card glides there in 220 ms instead of fading in fresh (`.is-gliding` turns its fade-in off); reduced motion shows it in place. The next card also skips its 500 ms rest when the last one closed under 300 ms ago (`WARM_MS`, `sessionCardWarmth` in `hover-card.ts`), so crossing rows never shows a blank beat; the handoff is left in a layout cleanup and the glide class added in a layout effect, because React can swap the two cards in one commit. A branch the row could not say shows in the card's meta line.
- **Scrollbars:** themed globally, once, in `tokens.css` (`*`): every scroller in the app takes an 8px thin bar, `--hairline-strong` on a transparent track, so a menu, a picker, a dialog, the composer or a code block never falls back to the platform's light bar; a container that hides its bar (`scrollbar-width: none` on the tab strips) or reserves a gutter (`scrollbar-gutter: stable` on the thread) says so itself.
- **Sidebar rows:** each title is one 14px line with an ellipsis. A row is 36px tall,
  or 54px with its supporting subline (the project it is out of, the agent's status, how the
  session began — `From <parent chat>` or `Scheduled routine` — or a branch that differs from its
  group's head), with 2px between rows and no hairline or rail on desktop at the default style; a row
  inside its own project with none of those stays one line, so a group mixes the two heights.
  The rows sit on a 12px panel gutter with 10px of row padding and a `--r-md` wash (the gutter is the same
  on both sides; what a hanging mark needs comes out of the rows' own text edge, never the panel's other
  padding). Titles start 26px into the row, and folder groups sit 16px apart. A focused folder's back
  button, in a list that draws no mark column, begins on the panel's edge and is `--sid-pad + --sid-edge`
  wide (22px on a mouse, 18px at the compact pitch, where the switch's name begins): under the target-size
  floor, with the switch's menu holding the full-size equivalent — its first item, "All projects", is the
  same action at a menu row's size. Its face (the hover wash and the focus ring) is a `::before` of that
  width, so neither ever crosses the name; the ring is inset a further pixel. The head's own hover face starts
  on the panel's edge and is the only one — the head paints no background of its own, the button paints no wash
  while the head is hovered (its ring still shows on keyboard focus), and that face is the head's first
  positioned child, so a hovered head is one rectangle with the words drawn over it.
  In Recent the tag is the project's badge, then — in the branch's place, and so before the project's
  name — the line the agent set for itself, then the project's name after a `·` (`ready to merge ·
  awui-wt`): a row states one fact beyond where it lives, and the fact that changed comes first. A
  blocked agent's state is that fact and its comment is a note under it, so the row says `blocked ·
  waiting on CI`: the word takes `--row-warn` while the note and the project stay muted (`TagFact`),
  where the note alone used to read as a finished row.
  The row's `aria-description` (it has no native `title`: a second tooltip showed beside the hover card) carries the whole of those words — the session's title, its fact, the project it
  is out of and a branch that is not the trunk's, each bounded to 100 characters (`rowTitle` in
  `session-state.ts`) — because neither a compact row nor a title's ellipsis shows all of them.
  Touch keeps 44px on one line and 48px with its subline. Compact style and compact density keep their own values.
  `session-state.ts` decides that subline and its state. A bot-tagged thread keeps the mark column for its
  bot (`BotGlyph.tsx`): an 8px tinted square in the profile's accent token, or its harness's mask when the
  profile states no accent, in a 16×20px button that ends where the title's text begins (so no word is taken
  by it). That column states the bot, so `rowState`'s `lead: "bot"` moves the run's ring or the amber
  question to the age's slot, and the row reserves the column with `.session-bot-slot` while the mark is
  drawn as the row's sibling — a button cannot hold another button. The same mark sits beside the harness's
  word in the chat header (`header.css`), where it is a plain inline control. On a two-line row the title
  takes the row's full width (10px right padding, no hover gutter). Its second line
  holds the project's badge and name on the left, and the age or allowed state word
  on the right. Hover or keyboard focus shows a 24px ⋯ at the subline's right end,
  bottom-aligned in the row, and fades that age out for it in 90ms: the title never
  changes width under the pointer (the 22px it used to give the control cut two
  letters off it), and no glyph is cut under the control. On a one-line row the age
  stays beside the title; hover or keyboard focus swaps it for the ⋯ with an opacity
  cross-fade inside the age's own box, so the title keeps its width. Touch keeps the ⋯
  on the open row only. Inside the Needs-you or Working section that already names the state, the row
  shows the age in the muted ink, not a repeating word and not a third amber cue (the section's icon and
  the row's dot already carry it). In the Working section that age is
  the run's own elapsed time ("12s", "1m 4s"), counting up on its own second clock in `--text-2`, tabular
  like every other time in the list — the age said "now" for the whole run, which is the one thing someone
  watching a run already knows; a run whose start the listing does not give keeps the age. The section's
  own mark does not spin (`WorkingRing`'s `still`): its rows each own a ring, and three rings turning in one
  column read as three runs. Unread is title weight (600) and
  full ink, with the word “Unread” only in a visually hidden span for assistive tech.
  `config.yml`'s `sidebar_style: compact` sets `data-sidebar="compact"` on `<html>`, and `sidebar.css` ends with the
  overrides that make the rows one 28px line, 1px apart. `Sidebar.tsx` reads the same attribute (`compact-rows.ts`),
  because the row's content changes too: the title, then the project's 12px badge, the state's mark, and the age on the
  rows' own column. The badge is drawn only where the project differs from the row above in the same day or section
  (`sameProject`), so it marks a change. There is no subline: its words are in the hover card, the row's
  `aria-description`, and a visually hidden span of its accessible name (`sublineWords`). A title that runs on fades
  over its last 24px (a mask in the title's own end padding, so one that fits keeps all its ink) instead of ending in
  "…". State is quiet (`rowState`'s `quiet`): a finished chat is a 6px `--row-ok` dot beside its age
  (`.session-done-dot`), a run its ring and its elapsed time, and only what waits on a person is a word: `Needs you`,
  `Review`, `Blocked`.
  Recent's date headings fold in this style (`DayGroup`): the heading is a button (`.day-toggle`, 22px, 44px on touch)
  with the shared `fold-chevron` and a `Collapse unfurl fill` body (every section, day and project of the list folds so,
  `within` `.session-list`; Rune's unified list drives its sections and projects on the same clock, `unified_fold`,
  while its classic list still folds at once), the choice kept per browser (`sidebarFoldedDays`). A
  folded day spends none of the page, so later days move up, and a search opens every day. The first page is as many
  rows as fit under the sections (`pageThatFits`), never fewer than twelve; it grows with the panel and never shrinks
  under the pointer, and starts over with a new view, harness or search.
  Rune measures the whole session list's height instead of the room under the sections (an intended difference: its
  list has no stable "under the sections" box between frames, and a page that tracked it would drop a row under the
  pointer); the fold choice is the same `sidebarFoldedDays` list in its prefs.
  It changes the row look only: heads, chips, hover cards, and the wash keep
  their own rules, and a phone's row is still at least 44px tall.
- **Sidebar list:** the sidebar draws one of three views (`sidebar-view.ts`, saved
  per browser; the view menu beside search (or a narrow phone's View radios) writes it). Team is the third: bots
  with their threads from every harness, then the rooms, and it is a view mode, not a home screen. It belongs to
  the Awui scope alone, because that is the scope Board lives in; `effectiveSidebarView` draws Recent in any other
  scope without overwriting the saved choice, so returning to Awui shows Team again (`team.ts` builds the model
  and the card's words — the harness's capability, the mode, the spend, each thread's own
  spend line with its live delegated-child count — and `TeamList.tsx` draws it with the
  ordinary row classes). When the Awui harness has no usable model, the empty state says so
  with a link to Settings → Awui. A card carries one action under its words: **Start a task** hands the profile's id
  back to `App.tsx`, which owns scopes and projects, so the card never picks a harness or a folder itself; it
  is a plain 16 px text row at every width, in the words' left column (`--text-2`, `--text` under the pointer
  or the focus), never a hover-only reveal, and 32 px tall under a thumb. Recent, the default, is one
  flat list across the shown harness's projects: the needs-you, working and
  pinned sections above, then `recent-view.ts`'s page — calendar headings from
  `session-groups.ts`'s `dateGroup`, rows newest first, each with the project it
  is out of as its tag, 12 rows and then 20 per "Show more"; a folder's preview
  is 4 rows (8 for the current one) and adds the same 20, and "Show more" is a
  row of the list itself: muted words at the row pitch with a 12px chevron after them
  and `--text-2` under the pointer, 44px on a phone.
  Projects is the grouped list (`groupByProject`, `focusProject`), where focus
  mode, the folder heads and drag order live; `GroupOptions`' place rules (what
  needs you, what works, what is pinned, and the settled/snoozed/archived
  toggles) apply to both.
- **Sidebar headings:** a calendar heading and a section head (Needs you, Working,
  Pinned, Rooms) are signposts: sentence case at 11.5px/500 in `--muted-text`,
  with no tracking, and the attention colour stays on the needs-you icon alone.
  A folder head is the folder's own name at 13px/600 in `--text-2`, with its
  16px badge (radius 4, 10px/700, no ring) hanging in the rows' mark column, its
  branch after a `·`, the fold chevron after the name, and its count (past the
  chevron) at every state — the folder's size, not a note about hidden rows, so one column
  holds one meaning; the pointer's `+` sits over that count's own place and fades it, as a
  row's `⋯` fades its age, so a head never spends 28px on a control (a touch screen keeps the
  `+` in the flow and the count beside it); "Show N more" then drops the folder's name the
  head already said; its rows are not indented under it, so
  a folder's titles are as wide as the flat list's. A folder's preview rows carry no date
  headings until the folder is opened: the age on each row already says when. Every list
  has one text edge: a date heading's text, "Show more" and the focused head's back arrow
  start on the rows' titles' edge (38px into a 292px panel where the list keeps its mark
  column, 22px where it draws none — the head's back arrow hangs 16px into the panel's own
  gutter there, so its glyph stays whole and the switch's name lands on that edge), and every
  count ends on the age column. That edge follows the list's own mark rule, set as `data-marks` on the group:
  a list that shows harness identity (`harness`, a panel mixing harnesses) keeps a 10px
  mark column, so its words start 26px in and only marks hang in that column (18px); a list
  of one harness has no identity to show and draws **no** column (`none`), so its words
  start on the row's own padding — 10px, or 8px at compact density and in the compact style.
  A folder badge or section icon stays in its head's mark slot there too, so it lines up with the
  search field's left inner edge, and the head's name follows it, a mark slot and its gap (16px) right
  of those titles.
  The list bleeds out to the panel's gutter (`--sid-pad`, the panel's own padding), so its clip
  never cuts the focused head's back arrow, which hangs there; the rows' words do not move,
  because the padding grows with that arrow's negative margin. A run's ring and a question's amber dot then state themselves in the
  meta slot, before "Working"/"Needs you" or the age, so no run moves a title. A date heading carries its bucket's
  size there — or, where the page stopped inside that bucket, how much of it the page drew
  (`12 of 15`, 11px, the rest in its `title`) — and a section head outranks it: the state a
  section names reads in
  `--text-2` at 600 where a date is `--muted-text` at 500, its count likewise. Both
  are `role="heading"` at `aria-level` 3 for assistive tech, and every count carries
  its unit ("4 sessions", not a bare number; a foldable section head says its own name
  and count as words, since the spans would otherwise run together). Date
  headings are plain dividers, not sticky labels (a stuck heading's fade ghosted a search's first
  result and cut a passing row in half on a phone); the scrolled list's own top fade (12px, 24px on a phone, enough to shade a whole title row) is
  the only edge a row meets. At the default style on a fine pointer, folders leave 16px between them
  and 6px from a head to its first row; compact style and compact density keep their own gaps;
  only 8px (6px at compact density) above the dates under it, two ranks of one list rather than two places.
  A folder head names its branch
  once for its rows: any branch off the trunk, and the trunk too when another folder
  shares the repository; its rows never repeat it (`rowSubline`'s `groupBranch`). Branch
  names are in the UI sans face, muted.
- **Sidebar state, the colour contract:** `session-state.ts` decides a row's two
  state slots — a 10px leading mark and either the age or one word in its place
  — and exactly four things in the list are coloured: **amber** (`--warn`) is
  needs-you — its dot, its word outside its own section, and the `blocked` a blocked row says before its
  note;
  **the accent** is a run, its ring or word, and an agent's `Review` waiting for a person's check; **green** (`--ok`)
  is done, and only the agent's own made verdict earns it (`ready for review` says `Review`, not `Done`);
  and **weight** is unread (the title at 600 and full ink, read titles at 86 % of the text ink: one rank
  above the muted annotations, not the 78 % that read as disabled beside the bold rows).
  The section's state word stays outside it; inside it no second word replaces the age, and the age itself
  keeps the muted ink. The More control expands its pointer box from 24 to 28px, without moving the glyph or shifting
  the age's column.
  Nothing else in the list states anything by colour: a project's monogram is the one
  decoration: four different hues from `--badge-1..4` — teal, violet, orange, red — none the
  accent, and none the amber of needs-you or the green of done, so no row can be mistaken for a
  run; its letter takes a step toward the text ink, which measures 4.7–5.3:1 in light and
  5.3–6.6:1 in dark on its own 22 % wash, at 9px/700 on the 12px row badge (10px on the 16px
  head); and
  liveness is a server detail (the hover card
  says "Open in this server"), and parked / herdr / handed-over share one 12px muted
  glyph, in that priority, with the whole story in the card. Sidebar-local `--hover`
  is 9% ink (1.2:1 on the panel) with a 90ms background transition (removed with the
  rest of motion), and the row a menu was opened from keeps that wash while the menu
  is up (`.is-menu-open` on the `.session` inside it), so a menu still names its row
  where it covers it. The state words take sidebar-local `--row-warn`, `--row-accent` and
  `--row-ok`, each a step from its token toward `--text` so it clears 4.5:1 on the
  panel; the open row deepens them further and gives its title `--text` and its meta
  and subline a step from `--muted-text` toward `--text` (72/28), so the row keeps its
  second rank on the wash — 5.6–6.0:1 in the two shipped schemes and 4.57:1 on the owner's
  darkest theme, where 88/12 measured 4.16:1 (#a2a5b1 on #3b4057) and even 78/22 reached only
  4.42; halfway from `--text-2` to
  `--text` read 10.6:1 in light — and every word clears 4.5:1. That wash is
  `--sidebar-active-wash`, drawn on `.session-active-bg` at the indicator family's radius (`--r-control`,
  as the segmented pill and the settings rail face), and it glides on `--spring-indicator` at `--dur-lag`:
  12% of the row's harness colour over `--surface-2`, and 8% on a light page,
  where 12% read as a selected tab among grey rows rather than as the open chat (the title then measures
  14.6:1 and the subline 5.5:1, so the step is quieter without losing a word). The 2px rule stays in both.
- **Sidebar menus, keys, and the rail:** each action menu (a row's ⋯ menu, the view
  menu and the project switch) is one tab stop: ↑/↓ and Home/End walk its items
  (`menu-focus.ts`; the walk is `menuStep`, pure and tested; Tab closes the menu without preventDefault, so the focus moves on). Filters is a form dialog:
  native Tab order and native radio arrow-select apply; Escape closes it and puts
  the focus back on the button that opened it. The session list is one tab stop too
  (`Sidebar.tsx`'s `useListKeys`): ↑/↓ between rows, Enter opens, and Shift+F10 (or the
  ContextMenu key) opens that row's menu, so a row is not two stops. A row's hover card
  also opens on keyboard focus, under the row (`SessionCard`'s `side`). On a phone the
  drawer is a real modal: `focus-trap.ts` keeps Tab inside it, the chat behind it is
  `inert`, and closing it returns the focus to the Open-menu button. Folded at ≥ 1100 px
  the sidebar leaves `SidebarRail.tsx`, a 44 px strip (expand, new chat, the palette, and
  the needs-you and running counts, each opening its list); each icon's title carries its
  shortcut from `shortcuts.ts` (`new`, `palette`), a count's badge is a 15px pill (10px/600 on `--surface-2`, a `--hairline-strong` ring) riding its own glyph's
  top-right corner (half over the icon, inside the strip, never clipped), and Usage, Theme
  and Settings stay in a cluster at the strip's bottom, where the tray would be. Narrower it
  hides completely and the chat header's expand button returns it. The project switch menu
  orders itself as places then actions: All projects, every folder with the one you are in
  checked (`role="menuitemradio"`), a rule, then "Set an icon…". The focus head is a separate
  24 px muted **All projects** back button (its glyph in the mark column, or in the panel's
  gutter where the list draws no column — the button hangs 16px left, centred on its own box,
  and never takes the current project's accent, since the `is-current` accent rule excludes
  `.focus-back-chevron`), then the
  switch (name at the rows' title edge, branch after its `·` only off the trunk, ⌄), then **+**; the
  Every menu row reserves a 13px check slot, so all counts share one right edge.
  focused rows sit at the list's own edge (`.focus-group .session-sublist{padding-left:0}`),
  and its Needs-you/Working sections are scoped to the focused folder (a workspace-narrowed
  overview feeds `sidebarSections`; the rail's and the tab title's counts stay global).
  `project-path.ts` words a folder for the switch menu: home-relative, middle-cut
  (`~/…/dotfiles`), the full path on hover.
- **Text:** `--chat-font` = 14.5 px × `--chat-scale` (config.yml's text size).
  A small uppercase section label (Recent, Todos, Actions) is 600 weight at
  `--label-size` with `--label-tracking`, in `--muted-text`; headings (the chat
  title, dialog titles, the start screen) take `--tracking-tight`.
- **Control sizes:** the composer's row is 32 px tall on desktop, its
  chips and icon buttons at `--r-control`, and Send a round 40 px. On a phone
  the core attachment, settings, context and Send controls are at least 44 px.
  The folded card has a prompt/action row above a full-width settings row;
  the complete model, role and effort fit without cutting a word into fragments.
  Both phone states keep attachment, context and Send on one action row, with
  settings full-width below that row. The sheet opens the chat settings and
  retains a native Back/focus path.
  Keep a row of controls one height: mismatched heights and radii are what makes a
  part "look off".
- **The transcript's floor** (`conversation.css`, `Composer.tsx`): the transcript scrolls on under the dock
  instead of stopping at a line above it. The composer measures its own box into `--dock-h` on its column (a
  `ResizeObserver`, so a dock that grows with todos or a branch lane moves the floor with it); the scroll area
  reaches the column's floor with a negative margin of that height, the thread keeps that much room under its last
  line, and the wrap's `::after` fades the text into `--bg` over the 32 px above the dock's box (solid 14 px into
  it, where its first card begins), stopping 10 px short of the scrollbar. **Jump to latest** is a 32 px circular arrow
  beside the transcript's right edge, `8px` above the dock over that fade. On a pointer device it reveals on conversation
  hover or keyboard focus, on `--dur-hover`; touch keeps it visible. It keeps its accessible name without a visible label,
  rises in on `--spring` and sinks out quickly (`useLeave`). At the end of the chat it is gone, so the last turn keeps
  only `--gap-turn` under it.
- **Fields, checkboxes, radios** (`controls.css`): a text field (`.input`) is a
  `--bg` well with a `--hairline-strong` edge that firms under the pointer; on focus
  the edge turns `--accent` with a 1 px accent ring and a soft 18 % accent halo that
  eases in on `--ease-out` (it replaces the page's outline ring, which a text field
  shows on every click); `aria-invalid="true"` draws it in `--danger`; disabled
  recedes to 55 %. A number field has no OS spin arrows (↑/↓ still step). A
  `textarea.input` grows with its text (`field-sizing: content`, its `rows` as the
  least it shows, sixteen lines at most, then it scrolls) instead of carrying a resize
  grip. Every checkbox but the `Switch` and every radio is drawn: a 16 px box (or
  ring) on the same well, filled with `--accent` when on while the tick (a CSS L, so
  the CSP allows it) or the dot springs in on `--spring`, a dash for indeterminate,
  and a press dip on `--spring-press`. These rules sit under `:where()` at zero
  specificity, so an area's own size or margin wins (the sidebar's filter menu draws
  them at 14 px). Never add `accent-color` or a native look back.
- **Motion:** short and eased out; `prefers-reduced-motion` turns it all off
  (the rule at the end of `tokens.css`).
- **Colour jobs (one hue, one job):** identity `--harness` (a dot, a chip wash,
  a spinner — never body text or a large fill); attention `--warn` (needs you,
  approvals, questions — never ordinary emphasis); outcome `--ok`/`--danger`
  (added/removed, pass/fail, done/failed, Stop — never tool categories);
  category `--cat-look`/`--cat-write`/`--cat-run`/`--cat-web`/`--cat-agent`/
  `--cat-plan` (tool glyphs and kind-stack glyphs only — never row backgrounds,
  labels, or paths); live/primary `--accent` (Send with a draft, focus — never
  state). `--info` is the cyan "look" hue; `--brown` (base0F) and `--rare` are
  harness hues, never status. Tints (`--tint` 10 %, `--tint-strong` 14 %,
  `--edge` 40 %) build `--tone-wash`/`--tone-edge` from a per-element `--tone`
  on the element that sets it; usage heat uses `--heat-0..4`; project badges
  `--badge-1..4`.
- **Restraint:** at rest ≤ 3 accent hues per region; only running and failed
  tool rows tint their row; the approval card is the loudest object; answer
  prose, paths, timestamps, model names, section labels, and card backgrounds
  stay grey. Never colour alone: glyph, word, and shape stay.
- **The composer's chip row:** the agent, model, and thinking controls are actual
  native triggers, not one link that shares a chevron. Model and thinking sit in
  one neutral sentence beside a **named harness chip with its own chevron** for an
  exceptional handoff; its accessible name includes the same harness label the
  user sees (for example, `Hand off from OpenCode to another harness`). The
  primary-role trigger stays quieter and separate: a 12px family break before the
  model sentence, not two equal identity pills. StartScreen's harness chooser
  keeps its own meaning instead of inheriting handoff semantics.
  `model-morph.ts` (`morphShift` and `usePopupMorph`) gives all these surfaces a
  190 ms rise/settle toward the trigger's facing edge and a 140 ms return. The
  travel is **8px with a brief 0.86→1 opacity ramp on the panel as a whole**, so
  the first visible frame is in motion rather than a finished pop; it lands fully
  opaque. Popovers **anchor to their own chip**: 8px below the composer's card
  (or above it when the viewport has no room below), left-aligned to the trigger
  and clamped to the viewport. A leave fades to 0 through a mid-stop; the outgoing
  popover is gone before the next surface substitutes it. `will-change: transform`
  is owned only while that motion runs and restored afterwards, including on a
  cancelled reopen. The complete panel, heading, choices and selection check stay
  laid out at full size throughout; the glide never slices words or scales text.
  The CSS fallback follows the same facing-axis movement and ends opaque, without
  a clip wipe.
  The context ring's usage panel takes it too (`ContextRing.tsx` calls `usePopupMorph` with `ownPlacement`, so
  the hook borrows the glide and the panel keeps its own anchors); every composer picker shares that one
  surface — the dock's face (`--dock-face`), a hairline and `--r-lg`, never a frost layer of its own.
  A form's field takes that same measured path (`Select.tsx`, `usePopupMorph`): the
  theme list and every settings popover rise toward its chip on the 190 ms facing
  glide and leave the same way, placed and clamped inside the pane that actually
  clips it rather than against the window: the nearest scrolling ancestor (Settings'
  `.settings-pane`, which also fades its last rows — `--pane-fade`, the one number
  its mask and the placement both read), so a field low in a long section opens a
  menu above that fade rather than inside it. An inline `max-width` is written only
  when the pane is narrower than the stylesheet's own cap, so a Dashboard, Room or
  Bot Select keeps its 360 px. `motion.css` keeps the old corner
  spring for the detached harness menus only. Reduced motion returns before any
  WAAPI work, so the menu simply appears and disappears.
  The phone's role sheet portals its one scrim and the panel together; Tab closes
  the listbox and returns focus to the invoking chip, exactly as Escape does. The
  native role sub-pane has the same modest composed entrance inside its one owning
  dialog—not a second sheet. Back leaves the current role root briefly, then the
  shared `Dialog` eases its measured body height to settings and restores focus.
  Only detached harness menus carry the generic `harness-menu` motion style; within
  the native role pane, `AgentOptions` uses shared option-row styles, because the
  detached class would add an unwanted second spring/clip. The pane's first sample
  must fit every choice inside its owning dialog, not just the lowest row.
  The composer's menus (agent, model, permission, folder) share one rule in `model-morph.ts`: each opens
  above its own chip with its left edge 4px outside the chip's, unfurls from the chip's edge, and furls back
  into it on close (a vertical crop plus a short drift toward the chip, never a scale). A menu that opens
  within 320ms of another in the same `.composer-card` closing starts at that menu's corner and size and grows
  to its own (`lastClosed`), so choosing between chips reads as one surface changing. The effort slider draws
  its focus ring only for keyboard use (`data-ring`): it takes focus when its popover opens, and a chord such
  as a window manager's Super+S must not light it.
  `AgentOptions.tsx` owns the one focused primary-role list (arrows, Home, End,
  Enter, Escape), reused by `AgentPicker.tsx`; on a phone `ConfigSheet.tsx` shows
  it as a sub-pane of the existing native dialog, with Back and focus restoration.
  A setting waits for its native apply. Other configuration controls and handoffs
  stay disabled until the request settles. `applying` guards the role pane's own
  Back/Escape, while `closeLocked` guards Close, backdrop Cancel, and swipe
  dismissal. Disabled controls dim without losing the current selection or
  keyboard-navigation cues. On phones, Primary agent and Hand off share one
  dialog. The grip, title and Close button stay in place. The old body pane
  becomes an inert preview that recedes 12 px to 65% opacity and fades
  through the card color as the new pane takes focus. The body springs from its current
  layout height to the new height over `--dur-open`. Back restores focus
  immediately and moves the outgoing preview up 8 px over `--dur-hover`
  on `--ease-out`. Reopening cancels the return. Reduced motion skips both
  transitions. Rune opens these controls directly from the composer and
  has no parent Chat settings sheet to return to. Close restores the
  composer settings invoker even if it hid the previous inner focus owner. A
  configuration failure stays in the awaiting pane as its one error announcement;
  Back clears it. Composer controls use `onConfigError` for their original single
  failure notice rather than creating duplicate inline and global errors.
  A role choice opens as a sub-pane inside the settings dialog instead of floating
  a second sheet over its parent. When Harness default starts a fresh chat, the old
  chip or pane owner is detached with the previous chat, so the new composer takes
  focus if the close left it on the document body. Common choices lead; the harness handoff list
  follows, and a harness there opens the handoff pane inside this same sheet (Back returns focus to its row). The permission mode stays separate, always a full pill (shield, mode word,
  chevron) on every harness, with a cautious mode in its warning wash; its menu opens straight above its own pill.
  Send is the row's one solid and one control a size larger, 40px round; a coarse
  pointer raises Send, Stop and the context chip to 44px, and hides attachment
  controls while the one running-send/caret/Stop group owns the row instead of stranding a lone
  `+` above it. Stop keeps a 30% danger wash at rest and a 40% wash on hover, behind
  a 55% danger edge. While a run is active, the composer's own empty prompt begins
  `Working · …` (or `Stopping`/`Compacting`), so the state is named at the point of
  typing as well as in the header and sidebar.

- **Where the effort slider sits:** `EffortSlider.tsx` is the slider alone; `ThinkingPicker.tsx` wraps it in the composer's pill and popover (the chat's own level), and `ModelPicker.tsx` draws it inline as the footer of the model list (the level a new chat starts on, on the start screen and in Board rooms), where its first stop is "Model default" and a model with other levels is a new slider. A change still settling is sent when its surface closes, never on a model switch (the stops it belonged to are gone).
- **The model panel's motion:** the panel pours out of its chip on the status island's springs (`model-pour.ts`: a bare
  `.model-shell` grows from the chip's box to the panel's while the words, laid out once at rest, are cut to it and come
  into focus; `data-pouring` keeps the panel's own face off meanwhile). One highlight (`.model-face`) glides between
  neighbouring rows and arrives when it has more than three to cross; a search or a filter slides the rows that stay
  (`model-flow.ts`, 180 ms) and fades in the new ones, while the list keeps the height it began at. A phone's sheet and
  reduced motion take none of it. A menu opened while the composer is still travelling to a new height lifts the card's
  clip (`motion.css`), which it would otherwise be measured inside.
- **The status island never cuts:** whatever it does, one surface changes shape. The first thing to say wells up from a dot
  while its row opens (`is-late`), and with nothing left it goes back into one as the row closes (`is-leaving`), so the
  transcript glides. A section that empties while it is open slides out for the next one, or stays drawn until the
  surface has closed over it; the tab strip fades and the page under it moves up; the bubble glides to the width of
  other words. The branch's pill or bubble opens the git panel as the island's own section (`.stack-body.is-git`, up to
  560px and never past `--island-up`, the room under the chat's header): the surface grows into it and no window comes up. With Live Island chosen the Context section is a panel of the same
  height, and the Active work cards sit bare on the island's face, on the edge its own rows keep. Every tab is laid out
  on the one row grid of DESIGN.md ("Rows of the status island"): titles start 34px in, chevrons and arrows share the
  last 12px, and counts, statuses and figures end just before them.
  Its usage is the panel's one row until it is pressed; the report then unfolds under it (`Collapse`) and the surface
  grows with it. A fold that shuts inside the island carries the surface down on its own edge, from the part in view
  (`Collapse`'s `within`), so nothing chases it.
  A press that does lead to a sheet (a recap's file) pours it out of the very part that was pressed
  and back into it on closing, or into the pill when that row has gone (`sheet-pour.ts`, on `model-pour.ts`; `.sheet-shell`
  is the bare surface, `is-poured` the sheet that has one). Such a sheet dims the page without blurring it, since a blur
  would cut in and out. The file viewer's chunk is fetched as soon as a row that opens it is there
  (`lazy-file-viewer.ts`). A sheet opened from anywhere else still slides in from its edge, and reduced motion lands all of it.
- **Dictation is the island's too:** when recording starts a drop leaves the mic (`voice-flight.ts`, one curve sampled into
  keyframes, ten beads close enough to stay one body) and the pill swells into `VoiceFace.tsx` where it lands: 340 x 46 px
  (56 for a finger), its foot on the row, the bars the microphone's own level (`voice.ts`'s `soundLevel`). What it said
  tears off into the bubble, which hangs at the taller face's middle. Transcribing, the same bars settle and pass one
  swell along. At the end the drop falls onto the caret with the words, or back into the mic without them. The start
  screen, and a chat whose status sits in the context panel, mount the island for this alone (`VoiceIsland`); on the start
  screen it stands where the example prompts are and they fade for it. Reduced motion shows the face at once, nothing
  flies, and the bars change place four times a second.
- **Thinking defaults as actual choices:** `supportsThinkingDefault` is declared only by a harness that can clear its override. It gives the slider a separate **Default** stop rather than renaming the weakest real level. Each real or previewed stop keeps its own name and `aria-valuetext`; Escape refocuses the thinking trigger. `Chat.setConfig` rejects an empty clear on every other harness, so reset semantics cannot be fabricated by the picker. On an OpenCode session, that reset omits the variant override, preserving model identity and the selected primary agent.
- **The context ring's bead** (`ring-swell`) breathes only while the chat runs or compacts (`.context-ring.is-live`); at rest it is paused at
  its fullest. Even a 3 px endless animation keeps a resting page drawing every frame.
- **The effort slider's liquid:** the bead and its shadow share a transform. An analytic SVG neck must taper into the bead, not become a thin stick between two circles; its gap stays at most 22 px. The violet wash follows the bead by a bounded lag and reaches a stop before that stop turns violet. Ring only an actual bead-centre crossing, with at most two live animations per dot. `effort-spring.ts` and `effort-slider.spec.ts` own the geometry, containment, crossing, focus and fallback checks. Reduced motion and low-end coarse pointers use the static slider, including its selected-stop coloring. Test forced-colors strokes against the computed system `Highlight`, not a hard-coded RGB value.
- **Work recap evidence rows:** each row is a `<button>` in the status dock, so it sets `appearance: none` and a transparent `background`: otherwise Chromium paints its own `ButtonFace` (a grey slab in dark mode, near-invisible in light), and a `background-image` wash only tints that slab. Hover replaces the face with `--hover`. The kind is the row's accessible word ("Issue: …", "Check: …"), never a repeated column of labels, and the name carries everything the row shows — a file's `+N −M`, and "Check failed" for a failed check, whose only visible difference from a pass is its mark's colour (WCAG 1.4.1) — with severity living on the leading 14 px mark alone: `--danger` alert for a failure, `--danger` flask for a failed check, `--ok` flask for a pass, the amber asking dot for a waiting question, and a `--muted-text` file glyph for an edit. A failed check is listed once: its own row carries the failure in its mark and its totals, followed by the failing test's first line ("1 passed · 1 failed · keeps the order of two lists"), so the recap never repeats it as an Issue (a turn's separate failures keep their own rows); failed checks come before passing ones, each in the order it ran, so the six-row cap cannot drop the red one. The message stays `--text-2` (12.5 px sans; 12 px mono for a path), so amber text never lands on a light surface.

## 3a. Rune's documented differences from the web (Settings)

The native Rune client matches the web's Settings room (outer bounds, rail, inset search,
version footer, list/detail under 641 px, the Appearance card grid). These differences are
intentional, and this is where they are recorded:

- **Motion has two rows, not one.** The web offers only Motion = Liquid / Simple bars, a
  browser-local progress-style preference. Rune carries the same row (device-local
  `liquidEffects`, on by default, in its own prefs.json — never config.yml) and keeps a second
  row, **Reduce motion**, as a native-only accessibility override for windows whose OS does not
  report `prefers-reduced-motion`. The OS signal is honoured on its own in both clients; the two
  switches never change each other. Simple bars drops the wash, meniscus and neck from the effort
  slider and the liquid progress bar while keeping their lit stops, bead and numbers.
- **Performance HUD** under **This device** is a Rune-only device preference, off by default. **F12**
  and the **Performance HUD** command in the palette toggle the same saved switch. The card
  fades in on the shared spring and out on the quick exit, with instant changes under reduced
  motion. Frame, input and fold/view percentiles cover the last two seconds. awui draws only when
  something changes, so a frame counts by what it took on the UI thread (drawable wait to present),
  never by the pause before it: a missed refresh is a frame that took longer than one. Input to
  frame runs from the latest key or pointer event until its frame was encoded. CPU shows process usage
  as a percentage of one core, and RSS shows resident memory. Both read as `n/a` outside Linux.
  Chat SSE counts payloads per second and accumulates reconnect attempts while the HUD is open.
  Idle redraws count frames when the visible chats are idle, excluding HUD-only refreshes.
- **Window zoom** (Ctrl and +, −, 0; `crates/awui-rune/src/zoom.rs`) is Rune's alone: on the web those keys belong to the
  browser, whose own zoom already does it. It scales the whole layout through `cx.zoom`, so a zoomed window
  reflows as a smaller one would, and the stop is kept in this device's prefs.json, never config.yml.
- **The font choice is named Inter and System**, exactly the web's `BUNDLED_FONT` labels; the
  underlying config.yml value is unchanged (`font: bundled`/`system`), so no migration exists.
- The web's warn dot on a rail row whose section holds an invalid field is not drawn: Rune's
  `issue()` does not map a reason to its section yet.
- **The bot editor's Delegation section** is a `form-card` group on the web and loose fields in Rune, whose bot editor
  draws none of its sections as cards; the fields, switches and their order are the same.
- The pane's bottom fade (web `--pane-fade` mask) is not a Rune mask; rows clip at the edge.
- The phone sheet keeps its cap height when a search leaves few sections (the web shrinks to its
  content).
- Rune has no `corner-shape: squircle`, so the dialog keeps the 14 px fallback radius (web: 18
  only through the squircle enhancement).

Dictation in Rune is the web's (`voice_ui.rs`, `island_ui.rs`; the numbers in `awui-view/src/voice.rs`, held to the web's by a
test): the same drop, face and bubble. One thing differs on purpose: the drop falls to the end of the prompt's last line as Rune
estimates it, not to a caret in the middle of the text.

Reading aloud in Rune is the web's (`read_aloud.rs` in `awui-view` for the words and pieces, `voice_ui.rs` for the
reading state, `voice_playback.rs` for the WAV player). The answer row's speaker button sits between Reply and
Copy turn as Markdown, with the web's `is-on` pressed fill while it plays.

## 3a. Rune: what the person tells a chat

A send, stop, answer or config change goes through the chat's lane (`lanes.rs`): one at a time, its effect drawn at once
(`Lanes::overlay` lays it back over each stream snapshot) and undone on a refusal, asked again under the same Idempotency-Key
for a minute when the server cannot be reached. The `sending-card` above the composer (scenes `sending`, `sending-light`)
says a prompt is still on its way after 150 ms. The web has no such row (an intended difference): the browser sends each
request itself and keeps the prompt in its composer until the server has taken it.

Pictures (`image_store.rs`) are fetched and decoded on at most four threads, newest first. A tile draws a copy no longer
than 960 px; the viewer asks for the sharp one (2048 px) when it opens. A picture let go to keep the budget leaves its size,
so its tile keeps its place, and drawing that tile asks for it again.

## 3a. Rune: opening and switching chats

Nothing that waits on the server or folds a record runs on the window's thread. A press moves the tab strip and the sidebar's
highlight at once; `State::open_off_thread` then opens the chat and folds it on a worker, under the loading screen
(`splash_ui.rs`) once the wait passes 150 ms. An open that fails goes back to the tab before it. `chat_page.rs` keeps the folded
page of the last eight open tabs, so switching back folds only what arrived since. Every chat is drawn in the one `transcript`
scroller, so a switch always places it: at the saved line, or at the end for a chat that was following it. A new
chat's first prompt, a chat continued from another computer and a chat beside the main one open the same way.

## 3a. Rune: a call's time

Rune says how long a call has been going, and then how long it took, only once the call is opened; the web keeps `tool-time` on
the row, open or shut. An opened command carries it as a chip beside its timeout (`tool_body::stopwatch`: a clock and digits that
roll each second, in the accent while it runs, then quiet). Any other call has no timeout to stand beside, so its own row says it
while it is open, from the web's 1.5 s threshold. A quiet command changes nothing between seconds, so `poll` counts the second
itself as a change while an opened call runs, focused window or not.

## 3b. Rune's motion against the web's

Web `SlidingIndicator` and Rune `sliding_indicator.rs` share the horizontal face for tabs and segmented controls. The leading edge eases out over 160 ms. The tail starts 80 ms later on the 380 ms spring and stops at its first crossing of the target. Both edges restart from their drawn positions. Distant keyboard selections arrive in place over 200 ms. Simple bars and reduced motion land immediately.

Every Rune motion below is sampled at 120 Hz through real input on the headless runtime and compared with the web's
keyframes and transitions at the same timestamps (`crates/awui-rune/src/motion_presence_tests.rs`, `motion_fold_tests.rs`,
`job_ui.rs`, `context_sweep.rs`, `tests.rs`); each matches within 0.01 px and 0.001 opacity unless listed here. The
remaining differences, all known:

- **Unfocused window.** Rune draws its window at no more than 60 frames a second while another window has the focus; a
  browser keeps the display's rate for what still moves.
- **Pop clip.** The web's `pop-down`/`pop-up` uncovers a menu through a clip that runs 24 px past the box, so its shadow
  shows from the first frame; Rune's clip stops at the box's own edge.
- **Model panel.** Rune pours the panel out of its chip on the same springs (`picker_pour.rs`) and glides the same
  highlight, but shuts it with a clip from the bottom edge and an 8 px slide (what has left Rune's tree cannot be
  sampled), and a search or a filter changes the rows at once, without the web's slide.
- **Sibling menu glide.** The web glides a menu across to a sibling trigger over 260 ms; Rune closes one and opens the other.
- **Group arrival.** `:--batch-delay` is the user-initiated Group by project entrance's optional paint delay: 20 ms per revealed entry, limited to four, with no waiting mount or focus. Existing `settle-in`’s timing covers the initial 60 ms as well. Reduced motion drops the arrival entirely in both surfaces.
- **Presence phase.** A Rune transition's clock starts at the commit that handled the input, one frame before the
  browser's first animation frame (the tables compare at `(i + 1)` frames for that reason).
- **Approval fold.** The web's folded answer (`approval-fold`) also unblurs from 5 px and its height collapses as it
  leaves; Rune fades it on the same clocks without the blur or the collapse.
- **Status island.** Both name, order and peek alike (`island.ts`, `awui_view::island`), and both move on springs that
  keep their velocity when interrupted and are damped for the trip they make: a mark is overrun by the same few pixels
  (about 11 opening, 5 for a peek) whether it is a word away or half the window (`island-motion.ts`'s `dampingRatio`,
  `island_ui.rs`'s `spring`). On both, a pointer swells the pill by 14 x 4 px, a press squeezes the whole surface from its
  foot (0.94 shut, 0.988 open, 0.88 for the bubble), its face leans towards the colour of its news and glows once with a
  peek (`island-glow`), words rise in as the last ones go up out of it, a count rolls, the tabs and cards rise in one after
  the other (`island-rise`), and another section comes in from its tab's side (`island-page-in`). The web gives width,
  height, radius and shift a spring each, thins and rounds the surface halfway, ties the contents' focus to how far it is
  open, and draws a liquid neck while the bubble parts from the pill; Rune's box follows its layout on one spring, its
  contents resolve on a clock, and its bubble slides out without the neck. On both, the island's row opens and closes under
  it, and a section that empties slides on to the next. On both, the Git section is the Git panel itself: the island grows into it
  over the composer and shrinks back into the pill, with no window and no dimmed page; only the context panel's Git lane
  still pours a sheet (`sheet-pour.ts`, `sheet_pour.rs`). Rune's is as tall as the room under the header, the web's stops
  at 560px. The web's island wells up from a dot, Rune's from half its size (the engine's
  floor); and Rune opens a recap's file in the docked reader, which
  is a pane beside the chat and not a sheet, so it does not pour. Under Live Island both hold the Active work panel's cards
  in Activity and Context with heads like the island's own groups, on one row grid; the web's Stage / Unstage takes the
  place of a file's figures while the row is hovered or focused, Rune's stands before them; both keep the usage a row that unfolds
  in place, a row again each time the section opens; Rune adds the chat's computer to Context, and its
  panel shortcut opens and shuts the island there. A row that leads somewhere else shuts the island. Reduced motion lands it all at once on both.
- **Ripple strength.** The ripple's clocks match `ripple.ts` (450 ms grow, 220/340 ms hold, 280 ms ease-out fade). Rune's
  shared `ripple::on` handles small controls and `ripple::row` handles unscaled rows; a pointer starts ink where it landed,
  Enter/Space starts it at the measured control centre, and both retire it through the same release tail. Small buttons,
  chips, pills and segmented choices give to `--pill-press` (Rune `PILL_PRESS`, 0.96); a large tile uses the browser's 0.985
  (`TILE_PRESS`). Session rows, tabs and menu rows ink without a scale, as the browser's full-width rows do. Neutral
  controls share the browser's 0.16 wash, primary/danger/round buttons 0.26, and reduced motion suppresses both ink and scale.
  The `ripple`, `ripple-row` and `ripple-tab-menu` scenes freeze representative ink for review.
- **Restore notice.** Rune's restore notice settles from 0.98 scale, which has no web counterpart.

Rune's start composer springing into the dock on the first send, and a new tab's card landing from the old dock, are
on both surfaces (`StartScreen.tsx`'s `land("start-card")`, `start_ui.rs`'s matched `start-card`).
So is every other way between a chat and a start screen (switching to a draft tab, closing one): the web's `leaveCard`
(`App.tsx`) leaves the card's painted box behind, mid-flight or not, and no view transition runs over it. While a card
flies, `useMorph` keeps its hands off (`flightOf`) and the start screen's box holds the height it will land at (`is-held`).

## 4. See it without touching real chats

The user's server (port 4783) holds their live chats: look at it, don't
experiment on it. Run a sandbox with the fake harnesses instead, in tmux, and
tear it down afterwards:

```bash
npm run build                                   # the built UI; or use npm run dev below for hot reload
SB=$(mktemp -d); mkdir -p $SB/projects/demo $SB/state
tmux new-session -d -s awui-sandbox "AWUI_CONFIG_DIR= AWUI_HARNESSES=fake,fake-b AWUI_HERDR=0 \
  PORT=4795 WORKSPACE_ROOTS=$SB/projects XDG_STATE_HOME=$SB/state node dist/server/server/index.js"
B=http://127.0.0.1:4795
WS=$(curl -s -X POST $B/api/workspaces/open -H 'content-type: application/json' \
  -d "{\"path\":\"$SB/projects/demo\"}" | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')
CID=$(curl -s -X POST $B/api/chats -H 'content-type: application/json' \
  -d "{\"harnessId\":\"fake\",\"workspaceId\":\"$WS\"}" | python3 -c 'import json,sys; print(json.loads(sys.stdin.read(),strict=False)["chatId"])')
curl -s -X POST $B/api/chats/$CID/messages -H 'content-type: application/json' \
  -d '{"text":"make a todo list and edit things","mode":"normal"}'
# … look, measure, fix …
tmux kill-session -t awui-sandbox                # then check: nothing listens on 4795
```

With the same variables, `npm run dev` serves the UI from Vite on
http://127.0.0.1:5173 with hot reload instead.

To see it under a base16 scheme, give the sandbox a settings folder of its
own instead of the empty one. The theme is re-read on every page load, so
the same server shows both looks: shoot once, edit `config.yml`, shoot again.

```bash
mkdir -p $SB/config/themes && cp tests/fixtures/themes/stylix.yaml $SB/config/themes/stylix.yml
printf 'theme: base16\ntheme_scheme: stylix\n' > $SB/config/config.yml
# start the server as above, with AWUI_CONFIG_DIR=$SB/config in place of AWUI_CONFIG_DIR=
```

The fake harness answers scripts chosen by words in the prompt, so any state
can be produced on demand: `tool`, `edit`, `showcase` (one call of every tool
kind), `todo`, `ask` (an approval), `quiz` (a question), `formquestion` (one whole HTML form), `subagents`, `planned`,
`ratelimit`, `slow` (to act mid-run), `fail`, and the rest listed in
`src/server/harness/fake.ts` and AGENTS.md (Testing). `fake-b` declares fewer
capabilities, for checking what hides.

## 5. Measure it

```bash
node scripts/ui-shot.mjs "$B/#chat=$CID" ".composer" /tmp/composer.png            # desktop, dark
node scripts/ui-shot.mjs "$B/#chat=$CID" ".composer" /tmp/composer-phone.png --phone
```

It prints every control inside the selector with its size, radius, padding,
and font, and saves a screenshot of that element (`--phone`, `--narrow`,
`--light` switch the viewport and scheme). Read the numbers before the
picture: the composer once mixed 30 px pills, a 34 px send button, square and
round hovers, and a chip narrower than it was tall, and the table showed all of
it at a glance. Run it inside `devenv shell` on NixOS (Playwright's browsers
come from nixpkgs). For the full set of reference frames, use
`AWUI_SCREENSHOTS=<dir> npx playwright test screenshots`.

For the native Rune client, run `python3 scripts/rune-align-check.py` before
merging any Rune UI change. It lays out every scene with Rune's `--tree`, and
fails on a nested card or text less than 6 px from its container's inner edge.
It honours intentional full-bleed diff, divider, clipped-content and image
regions, with a small commented path allowlist for compact controls. Use
`--scene NAME` during iteration, `--binary PATH` with an existing debug binary,
or `--json` for the full report. `--baseline FILE` hides recorded findings;
`--update-baseline --baseline FILE` records them intentionally. The guard does
not replace looking at the screenshots, and the Rust build needs the same
headless graphics environment as other Rune stills (`VK_ICD_FILENAMES` to Mesa
is supplied automatically on NixOS). `cargo test -p awui-rune` must pass too.

## 6. Check the fix

- Measure again: the numbers you meant to change changed, and nothing else.
- `npx vitest run tests/unit/ui-guards.test.ts`: no token or keyframe that
  nothing defines, and no new raw colour or duration. When you removed one,
  it asks you to lower that file's count in the test.
- `npm run typecheck`, then the e2e spec that covers the region (table above):
  `npx playwright test tests/e2e/<spec> --reporter=line` after `npm run build`.
  The whole suite (`npm run test:e2e`, ~3 min) before a commit that moves
  layout.
- Look at a phone viewport and at the light scheme; tab through the controls
  you touched.
- For a pure move of CSS (splitting or reordering files), build before and
  after and compare `dist/web/assets/index-*.css`: it must be byte for byte the
  same.

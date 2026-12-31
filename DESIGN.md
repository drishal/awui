# awui design system

awui is an operational control surface for coding agents. Its design favors quiet inspection, explicit state, and reversible expert workflows over decorative application chrome. See `docs/ui.md` for the component map and `docs/theme.md` for token configuration.

**Read this file first for any UI work on any surface** (the web UI, the native Rune client, the terminal client). It is the one place the numbers and the rules live; the other files carry detail:

| Need | Where |
|---|---|
| The numbers (insets, radii, heights) and the shape of each recurring component | [One scale, three surfaces](#one-scale-three-surfaces) and [Component anatomy](#component-anatomy), below |
| The rules that keep a layout from looking wrong, and the failures that taught them | [Layout rules](#layout-rules-that-prevent-yuck-ui) and [Failures that taught us](#failures-that-taught-us), below |
| What a UI change must show before it merges (works for any model, any harness) | [The proof a UI change carries](#the-proof-a-ui-change-carries), below, and `docs/ui.md` section 0 |
| Which web file draws a part, its tokens, sandbox and measuring steps | `docs/ui.md` (map, tokens, sections 4 to 6) |
| Base16 themes and how colours derive | `docs/theme.md`, `src/web/styles/tokens.css` |
| Rune's colours, type ramp, springs | `crates/awui-rune/src/theme.rs`, `controls.rs` |
| The terminal client's roles and icon sets | `crates/awui-tui/src/theme.rs`, `icons.rs`, `docs/terminal.md` |

## Character and structure

- Terminal-instrument calm: precise typography, real state, subdued chrome, and no ornamental interface numbers, mascot narratives, or generic dashboard cards.
- Work stays in nested hierarchy, not landed cards. Each status, tool, room, and reader can own its own inset when hierarchy demands it; do not turn every section into a card.
- Harness colors identify ownership, without changing text or public status colors. Danger, warning, and success remain semantic rather than harness accents.
- Conversation uses `--chat-font`, `--chat-small`, and `--chat-code`, multiplied by `--chat-scale`. Auxiliary controls use `--font-sans`; measurements and transcripts use `--font-mono`. The font is not decorative enterprise branding.

## System tokens

Tokens live in `src/web/styles/tokens.css`. Base16/base24 themes override foundational colors; hairlines, chips, shadows, and surfaces are derived through `color-mix`. Add new colors as tokens with contrast checks, never one-off literals.

- Surfaces: `--bg`, `--surface`, `--surface-2`, `--card`, `--code-bg`.
- Text: `--text`, `--text-2`, `--muted-text`. Secondary copy is readable; gray is not an accessibility shortcut.
- Ownership: `--harness` and `--harness-<id>`, distinct from `--accent`, `--thinking`, `--danger`, `--warn`, `--ok`.
- Interaction states: `--hairline`, `--hairline-strong`, `--hover`, `--active`, `--control-border`, `--selection`, compact density through tokens rather than blanket CSS scaling.
- Radii and layout: `--r-sm` through `--r-xl`, `--col`, `--chat-col`, `--sidebar-w`.

## One scale, three surfaces

The web is the reference. Rune and the terminal client draw the same design with their own primitives; a value that differs between surfaces is a bug unless this table says why.

| Role | Web (`tokens.css`) | Rune (`crates/awui-rune`) | Terminal (`crates/awui-tui`) |
|---|---|---|---|
| Inset inside any bordered, filled or rounded container (text, dots, glyphs, nested cards) | 12 px (`padding: 6px 12px` for a compact row, never 0, never 8) | 12 px: wrap a nested block in `.px(12.0)` | 1 cell beside the stroke and at the right edge; a row above the text and half a row under it (`frame::card`) |
| Small control radius (buttons, chips, fields, pickers) | `--r-control` 8 | `.radius(8.0)` | none: a control is a word, its key beside it |
| In-page tile / compact row | `--r-sm` 8 or `--r-md` 10 | 8 or 10 | none: rows, never tiles |
| Menu, status-dock card | `--r-lg` 12 | 12 | a flat face (`sheet.rs`); the dock is plain rows |
| Dialog, prompt bubble | `--r-xl` 14 | 14 | a flat face, centred, over a dimmed page; a prompt is a quieter face than the input's, with the same stroke, a row of air above and half a row below |
| Approval card, panel | `--r-panel` 16 | 16 | a flat face with a warn stroke, in the input's place |
| Action chip inside a rounded bar (bulk bar, toolbar) | fully round (`--pill-h` / 2) | `.radius(h / 2)` | words with their keys |
| Composer | `--r-panel` + 4: the page's softest object | 24 (`composer_ui.rs` header): its capsules are the web's (`CAPSULE_R`) | a flat face with a thin stroke (`┃`), accent while focused; the settings row colours the harness (accent) and the effort (thinking) and leaves the model in text ink; a menu over it keeps its stroke, text column and right edge; the footer keeps its two edges |
| Control height | `--pill-h` 32 (the composer's pills); a list row's head is at least 38 | `pill()` is 32 (`ui.rs`); compact controls 28 to 30 | 1 row |
| Hairline | `--hairline`, `--hairline-strong` | `theme.hairline()`, `hairline_strong()` | `Role::SurfaceBorder` |
| Colours | CSS custom properties, derived with `color-mix` from the base16 seeds | `theme.rs` methods (`card()`, `raised()`, `dock()` …) from the same server theme | `Role` enum, true colour with a 256 and 16 colour fallback. A call's mark wears its kind's hue (info: read, search; link: web; orange: edit, write; thinking: agents; muted: the rest), its verb is bold text, red, green and yellow only say how something ended, reasoning is a hueless grey (`Thought`), and the tree's lines step back (`Rail`). `theme.rs` lifts any word to 4.5:1 on the face it is written on |
| Motion | `--spring`, `--ease-out`, `--spring-press`, `--pill-press`, `--dur-hover`, `motion.css` | `SPRING_ANIM`, `EASE_OUT`, `ENTER`, `LEAVE` (0.12 s), `TAB_IN`, `SETTLE_IN`, `LIMIT_IN`, `FOLD_AWAY`, `FOLD_TURN`, `PILL_TURN`, `PRESS_DOWN`/`PRESS_UP`/`PILL_PRESS`, `HOVER`, `pop_down()`/`pop_up()`, `settle_in()` in `theme.rs` | none, except cursor and spinner |

The terminal draws no boxes at all: rounded corners made of characters cost two rows and two columns each and never line up with a fill.

Prefer rounded corners (owner's rule): a filled bar, strip or banner gets a radius too, never a square fill, and its actions are pills.

Never hard-code a colour, radius, duration or font size where a token exists; `tests/unit/ui-guards.test.ts` fails on a new raw value on the web.

## Component anatomy

Build a new thing from the nearest of these. If none fits, say in the hand-off why, then add it to this table.

- **Row in a list** (a harness, an ACP agent, an instance, a session): inset well fill, 1 px `--hairline`, `--r-sm`, `6px 12px` padding. **One head row**, at least 38 px high: mark on the left, the name over a muted mono second line (a command, a path, an id), and the row's controls (Test, a switch, Remove) on that same row at the right. A secondary panel (Advanced, launch) unfurls underneath through `Collapse`. Reference: `.agent-row` and `.acp-record` in `settings.css`.
- **Card** (a status card, a tool run, a consultation, a plan): its header and everything under it share the card's 12 px inset. A nested card sits in a wrapper that carries that inset. Only a diff line, a selected-row wash or a divider may run edge to edge, and it says so in a comment.
- **Composer row** (web `composer.css`, Rune `composer_ui.rs` / `start_ui.rs`): a set of matching capsules, 32 px high and fully round, 6 px apart in a 40 px row. Harness, model and effort are one capsule, 12 px inside its round ends, 8 px either side of a 1 x 14 px `--hairline-strong` rule; the permission mode and the folder or branch have their own. One label (13 px / 500 / `--text-2`), marks and tools 16 px, shield and folder 14, chevrons 12. One face at rest (`--hover`), one under the pointer or open (`--active`, `--text`); only the harness mark, the shield and a cautious mode's wash carry colour. Attach, mic, stash and context have no face until touched. While a run goes: an accent capsule and its round caret 4 px apart, then 12 px before Stop. As it narrows the empty stash and the context figure go first and the model's name ellipsises last; a phone gives who answers a row of its own, with 44 px targets.
- **Rows of the status island** (web `status-stack.css`, `island.css`; Rune `composer_ui.rs::group_head`, `context_ui.rs::row_on`): one grid for every tab. 8 px in from the wash, an 18 px lead column (icon, ring, letter or pie, starting on the head's own text edge), 8 px, the title, then status or figures, 8 px, and a last 12 px column kept free for the row's mark. A head has no lead: name (13 px / 600, sentence case), count (12 px, muted), mark. The mark is always last: a **chevron only ever folds** (right shut, down open), an **arrow → leads elsewhere**, and a row with neither leaves the column empty so statuses still line up under the counts.
- **Chip / pill** elsewhere (a picker in a dialog, a filter): `--pill-h`, `--r-control`, label then chevron, never a marker dot floating over its corner. State shows as the label's colour or a leading glyph inside the chip's padding.
- **Form row** (Settings): label and description on the left, control on the right, `10px 14px` padding, 54 px minimum, the card's hairline between rows. A stack row puts the control under the text.
- **Dialog and menu**: a header row with the title left and Close right, a hairline under it, a body inset 12 px, actions right-aligned (the primary one last). A menu is `menu-list`; a dialog keeps itself mounted through its exit.
- **Status dot and badge**: a dot shares its text's left edge with the lines above and below; a count badge sits fully inside or fully outside its icon, never half over the edge of an unrelated control.

## Layout rules that prevent yuck UI

1. **Find the sibling, measure it, match it.** Before drawing a list, card or control, open the screen it sits beside, read its radius, padding, height and font (`scripts/ui-shot.mjs` prints them on the web; `--tree` on Rune), and use those numbers. Never invent a number the neighbours already have.
2. **Nothing sits on an edge.** Text, glyphs and nested cards stay at least 12 px from a container's border (1 cell in the terminal). The Rune guard checks this automatically.
3. **Identity left, controls right, one row.** Buttons never drop to their own line on a desktop width. On a phone they may wrap under the text, still right-aligned.
4. **Content never outgrows its card.** A long command, path or id ellipsises (`min-width: 0`, `overflow: hidden`, `text-overflow: ellipsis`; `contain: inline-size` on a list that is a flex child), it never pushes the card past its parent. Check at 390 px wide.
5. **Same role, same shape.** A second copy of an existing component (a hand-made toggle beside `Switch`, a custom menu beside `menu-list`) is a bug.
6. **Every interaction has motion** from the existing pieces (`Collapse`, `usePane`, `useLeave`, `glide`, `morph`), and reduced motion turns it off.
7. **State is a word or a glyph a person can read**, not colour alone (WCAG 1.4.1), and every control has an accessible name and keyboard reach.

## Failures that taught us

| What shipped | Cause | Rule it broke |
|---|---|---|
| A consultation card's nested run touched the card's border (Rune) | The inner block was laid out edge to edge because "the parent has padding" | 2: the inset belongs to the wrapper of every nested block |
| Added ACP agents drew as a 4 px card with Test and Remove on their own lines, 8 px from the edge | The row was invented, not copied from the harness rows above it | 1 and 3 |
| The same list ran out of its card on a phone | A flex child sized to its widest unbroken command | 4 |
| A grey dot floated on the corner of the model chip (Rune start screen) | A "non-default" marker drawn over the chip instead of inside it | Chip anatomy |

Cause in every case: the author did not look at the rendered picture. Compiling, type checks and e2e tests do not fail on a misplaced box.

## The proof a UI change carries

Any model or harness, including bare ones (Pi, OpenCode, ACP agents) that bring no design prompt of their own, must put this in the hand-off. A change without it is not finished.

1. **The reuse list**: the neighbouring screen, the component or class copied, and its measured numbers. A new class or component needs one sentence on why nothing existing fits.
2. **Pictures**: dark, light, a phone width (web) or both terminal sizes (TUI), cropped to the changed region at 2x and opened, with the edge walk done (text touching a border, columns not lining up, a crowded right label, uneven gaps, controls of different heights in one row).
3. **The guards pass**: `npx vitest run tests/unit/ui-guards.test.ts` (web), `python3 scripts/rune-align-check.py` (Rune), and an e2e or unit assertion on the geometry of anything new (position, width, no overflow), by role and accessible name.
4. **A stronger reviewer** looks at those pictures when a smaller or cheaper model made the change (a delegate, a second opinion, `ui-design-council`).

When briefing a delegate on UI work, paste this section's four items and the sibling to copy into the brief; do not rely on the model finding this file.

## Porting a web component to Rune (arrows, indicators, cards)

How a smaller model carries a web component over without inventing anything:

1. **Find the web original** (docs/ui.md's region table → the component and `src/web/styles/<area>.css`) and write down its
   measured numbers with `node scripts/ui-shot.mjs` (padding, radius, height, font). Those numbers go in the Rune code as the
   same values, from `theme.rs` tokens where one exists.
2. **Find the nearest Rune sibling** in `crates/awui-rune/src/` (cards: `output_ui.rs`, `chat_ui.rs`; rows and chips: `inbox.rs`, `computers_ui.rs`; sheets: `pairing_ui.rs`, `dialog.rs`; icons: `icons.rs`; controls: `controls.rs`) and copy its structure; a second copy of a control that already exists is a defect.
3. **Motion map** (web → Rune): a box that moves or changes between states takes `.transition_motion(theme::SPRING_ANIM, theme::LEAVE)` (enter on the spring, leave quick and never sprung, as `chat_ui.rs` does for its cards); press feedback is `PRESS`; `EASE_OUT`, `ENTER` and `LEAVE` are the plain tweens. A fold arrow is `chevron()` in `chat_ui.rs` (reuse it, do not draw a second one); a fold's body is `fold_body()`, whose glides ride `fold_give::spring()`, and a head pressed by hand calls `fold_give::start()`, which draws `Collapse.tsx`'s own curves from the frame clock (the height on `--spring`, the shut keyframes and their give, the 10 px ride, the fill mask, a thought's line glide, the chevron's turn) while every transcript stack lands at once (`fold_give::growth()`/`riding()` around each row), so the rows below move with the edge as the web's reflow does; a row a run brings while the chat is on screen goes through `arrivals::arrive()` (the web's `row-in`/`slide-in`/`turn-in` by `arrivals.ts`'s rule) and a settled call's glyph through `arrivals::pop()` (`icon-in`); a loading mark is `chat_ui::spinner()` (the web's `Spinner`, 0.8 s linear) and the run's own mark `working_rays()` (`RaySpinner`, eight rays on `--dur-pulse`, never turning); a status dot that pulses is `.looping(crate::pulse())` as in `chat_ui.rs`; a selection indicator glides to its new row on the same spring. Honour the reduced-motion switch the sibling honours. Do not write a new curve.

   Rune's presence rules that the web does not have, and that every port trips on: only the **outermost** node that arrives or leaves plays its transition, and everything inside rides it, so a wrapper mounted with its first child (a chip strip, a toast stack, the tab overlays) takes `.transition(Transition::none())` or its default fade multiplies into the child's own. An insertion's opacity follows its own `transition_opacity_motion`, not the spatial one: give both (`transition_motion(X, exit)` and `transition_opacity_motion(X, exit)`) when the web's keyframe fades on the same curve it moves on. The web's exits exist only where its CSS has an `.is-leaving`/`[data-leaving]` rule; where it has none, the exit is `Anim::INSTANT`, not `LEAVE`. A menu anchored to a control goes through `menus_ui::anchored(menu, anchor, side, align, gap, leaves)` (`anchored_fit` + `instant_changes` + `pop_down()` on the spring; `leaves` only where the web's menu has its `-leave` keyframe); kit `popover::anchored` overrides both motions and is not for menus. Chevrons: a fold's turns on `FOLD_TURN` (`.fold-chevron`), a pill trigger's on `PILL_TURN` (150 ms `--ease-out`), the start folder chip's not at all. Any control that scales on press takes `.press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP)`; hover is `HOVER` (0.12 s `ease`), set once on the root through `hover_motion_within`. Progress fills move their width on `Curve::tween(0.5, EASE_OUT)` (`.job-track-fill`, `.test-meter-fill`); the composer's context ring sweeps through `context_sweep` (a path has no animatable sweep); the composer card's resize springs bottom-anchored as `useMorph`, except on the frame a dock row appears (`dock_rows_seen`). Prove a motion with a frame-by-frame table against the web's numbers (`motion_presence_tests.rs`, `motion_fold_tests.rs`), not by eye.
4. **Indicator and arrow states** are drawn from the view model (`crates/awui-view`), never decided in the drawing code: online/connecting/offline, read-only, pending, failed each have one glyph, one colour role from `theme.rs`, and one place that words them.
5. **Prove it**: register one scene per state (dark, light, phone width), render with `--snap`, open the PNGs, crop the changed region at 2x, walk the edges, run `scripts/rune-align-check.py`. A change with no PNGs opened is not finished.

## Interaction hierarchy

1. Current work: prompt, response, ongoing tool stream, approvals, next action.
2. Immediate task context: model, thinking and permission mode, project, context/usage when meaningful.
3. Working state: running, stopping, compaction, pending question, disconnected/reconnecting, failed, done.
4. Secondary tools: image operations, stash, handoff, review, git, render previews, and project operations. Keep rarely needed actions on their own surface rather than growing primary chrome continuously.
5. Auxiliary workflows: Worktrees, Terminal, GitHub. Each is an accessible named panel on the project surface, not a new home screen. Bots and rooms live in the Awui harness scope as the sidebar's Team view; a bot's chat opens in its own harness's scope, marked with a small bot glyph that leads back to Team. Team is not a home screen.

Every action uses accessible names and keyboard operation. Tooltips supplement, not replace, those names. Do not hide safety boundaries behind hover-only affordances.

## Motion contract

Motion makes state and spatial relation legible, not another activity stream.

- **Continuity:** FLIP where composition changes (queue-to-prompt, shared headers, tab geometries, disclosures). Do not crossfade a text-heavy whole transcript to fake continuity.
- **Feedback:** 100–150 ms settled changes when a user causes an immediate action; status colors alone can replace motion if spatial movement adds nothing.
- **Identity:** short spring for a touched control, damped easing for incoming agent output, never perpetual bounce on per-turn churn. Clip and grid transitions keep text crisp; no scale-blurred menus.
- **Navigation:** short header/project cues and preserved scroll/draft state. Cached warm tab switches are immediate; do not display a loader behind a warm session.
- **Dialogs:** 120 ms inert exits while inputs remain rejected, followed by restored focus. Pop and modal states own their lifecycle; pending timers die on unmount.
- **Interruption:** running transitions can be reopened or cancelled without jumps or stale completion effects. Log only actionable failures, not each animation.

Reduced motion is intentional, not an accessibility afterthought. Spatial movement, breathing, shimmer, ripples, and FLIP transitions go off; instantaneous semantic states and meaningful color/feedback persist. Do not make completion depend on an animation finishing.

## Terminal and rendered content

Agent-rendered HTML has an opaque frame origin: `sandbox="allow-scripts allow-forms"` with no same-origin privilege. A headless visual preview is a separate authenticated capture restricted to the stored page, inline assets, bounded console, and timeout. It never calls an arbitrary URL or leaks an app cookie into an agent document.

The real PTY renderer is trusted awui code running in a different, origin-checked child document, because its screen engine is WebAssembly and only that page may compile it. Its narrowly scoped CSP and same-origin-only messages permit orientation/resizing and input through existing terminal APIs. It cannot inspect the parent or receive a command, arbitrary URL, credential, or transcript injection. Agent pages do not use it. Main chat CSP does not change.

## Review checklist

- Render desktop and mobile at actual shipping widths; check density, focus order, names, and readable settled text.
- The two-pane and work-panel layouts must compose, not stack accidental 100% columns or cause a 100vh child to exceed its parent.
- Loading states must not erase subscriptions, input ownership, or scroll/draft identity.
- Remote and rendered content actions match explicit server authorization; no client-only trust guard is security.
- Lifecycle is bounded: no hidden terminal/PTY left after its last viewer, no expired plaintext, no unbounded replay or console data.
- Motions, failure states, and cleanup verified in source and rendered surfaces. Do not claim accessibility from CSS/readability alone; physical touch gestures need device validation.

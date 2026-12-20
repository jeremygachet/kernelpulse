English | [Français](DESIGN-GUIDE.fr.md)

# Design guide — KernelPulse

*Version 1 — 6 December 2026. French version: `DESIGN-GUIDE.fr.md` (task T00b).*
*Recommendations established from the default rules of the UI/UX skill (accessibility, contrast,
typography, charts); the skill's database could not be loaded.*

## 1. Principles

1. **Clear before complete** — in simple mode, an understandable sentence is worth more than a number.
2. **Never colour alone** — each state (impact, severity, signature) also has an icon and a word.
3. **Light by construction** — no continuous animation (it would force redraws and cost CPU), no decorative
   image, two fonts at most, Latin subset only.
4. **Two densities, one language** — airy simple mode, dense advanced mode, same colours and icons.
5. **Bilingual without breakage** — plan for +30 % length for French; no label with a fixed width.

## 2. Identity

- **Name:** KernelPulse — "the pulse of the kernel".
- **Logo:** rounded square (22 % radius) on *Ink* background `#0F1419`, crossed by a pulse line
  (electrocardiogram trace: flat, high peak, dip, medium peak, flat) in *Pulse* `#2DD4BF`, 2.5 px stroke at
  48 px. Versions: colour, light monochrome, dark monochrome; minimum size 16 px (the trace simplifies to a single peak).
- **Where the logo lives (colour version, H13):** `scripts/generate-icons.py` draws it from the values above
  (Python standard library only) and writes `crates/kernelpulse/assets/kernelpulse.ico` (16 to 256 px) and
  `assets/icon-256.png` (window icon); change the drawing there and run `python scripts/generate-icons.py`.
  The `.ico` goes into both executables as a Windows resource (`assets/*.rc`, compiled to `.res` with
  `llvm-rc`, linked by each crate's `build.rs`; command in the `.rc`), the shortcut and the "Installed apps"
  entry point at the icon of the installed `kernelpulse.exe`.
- **Logotype:** "Kernel" in regular weight in the text colour + "Pulse" in semi-bold in the *Pulse* colour.
- **Tone:** direct, reassuring, no jargon in simple mode ("Firefox has been slowing your PC for 10 min"),
  precise in advanced mode ("firefox · 62.4 % CPU · 1.2 GiB").

## 3. Colours

All colours are **tokens** (`theme::tokens`), never values written inside screens.
Target contrast: ≥ 4.5:1 for text, ≥ 3:1 for graphical elements and useful borders.

### Neutrals

| Token | Dark (default) | Light | Use |
|---|---|---|---|
| `bg` | `#0F1419` | `#F7F9FB` | window background |
| `surface` | `#171D24` | `#FFFFFF` | panels, cards |
| `surface_alt` | `#1F2731` | `#EEF2F6` | alternating rows, fields |
| `border` | `#2A3441` | `#D5DCE3` | decorative separators (exempt from the 3:1 rule) |
| `border_strong` | `#66758A` | `#76828F` | outline of controls, buttons, fields (≥ 3:1 on every surface) |
| `text` | `#E6EDF3` | `#12181F` | main text |
| `text_muted` | `#9AA7B4` | `#5B6875` | secondary text (≥ 4.5:1 on `surface`) |

### Brand and interaction

| Token | Dark | Light | Use |
|---|---|---|---|
| `accent` (*Pulse*) | `#2DD4BF` | `#0F766E` | main button, active tab, focus, selection |
| `on_accent` | `#04201C` | `#FFFFFF` | text on `accent` |
| `selection` | `accent` at 16 % | `accent` at 12 % | selected-row background + 3 px `accent` left bar |
| `focus_ring` | `accent`, 2 px, offset 2 px | same | keyboard navigation, always visible |

### Semantics (severity, impact, state)

| Meaning | Token | Dark (text / background) | Light (text / background) | Icon | Words FR / EN |
|---|---|---|---|---|---|
| Normal / low impact | `ok` | `#4ADE80` / `#4ADE80` 14 % | `#137A38` / `#DCFCE7` | ticked circle | Faible / Low |
| Info | `info` | `#60A5FA` / 14 % | `#1D4ED8` / `#DBEAFE` | circled "i" | Info |
| Warning / medium impact | `warn` | `#FBBF24` / 14 % | `#AB4D07` / `#FEF3C7` | triangle | Moyen, Attention / Medium, Warning |
| Critical / high impact | `crit` | `#FB7C7C` / 14 % | `#B91C1C` / `#FEE2E2` | octagon | Élevé, Critique / High, Critical |
| Verified (signature) | `ok` | | | ticked shield | Vérifié / Verified |
| Unsigned | `warn` | | | crossed shield | Non signé / Unsigned |

CPU / memory gauges in advanced mode follow the same scale: < 50 % `ok`, 50–80 % `warn`, > 80 % `crit`.

### Chart series (distinct from the semantic colours)

| Series | Dark | Light | Stroke |
|---|---|---|---|
| CPU | `#2DD4BF` | `#0F766E` | solid |
| Memory | `#A78BFA` | `#6D28D9` | solid |
| Disk | `#F472B6` | `#BE185D` | long dashes |
| Network | `#38BDF8` | `#0369A1` | short dashes |
| GPU | `#A3E635` | `#4D7C0F` | dotted |
| User inactivity | `text_muted` bands at 8 % (reserved: the timeline does not draw them yet) | same | hatched area |

The different stroke styles guarantee readability without colour (colour blindness, printing).

## 4. Typography

| Role | Font | Size | Weight |
|---|---|---|---|
| Screen title | Inter | 22 px | semi-bold |
| Section title | Inter | 17 px | semi-bold |
| Body (simple mode) | Inter | 15 px | regular |
| Body (advanced mode) | Inter | 13 px | regular |
| Secondary label | Inter | 12 px (absolute minimum) | regular |
| Numbers, PIDs, sizes, advanced table | Hack (monospace font supplied by egui) | 13 px | regular, tabular figures |

- **Inter** (OFL licence, free) embedded as a **Latin + Latin-1 subset** (French accents), two weights only
  (≈ 180 KB in total). It replaces egui's default font, which is too thin
  (Ubuntu Light) and less readable at small sizes.
- Line height 1.4; never text below 12 px; no capitals for whole sentences.
- Numbers: separators depend on the language (`1 234,5` in French, `1,234.5` in English), binary units
  translated (Mio / MiB).

## 5. Spacing, shapes, density

- **4 px grid:** 4, 8, 12, 16, 24, 32.
- **Radii:** 6 px (buttons, fields, badges), 10 px (cards), 22 % (application icon).
- **Row height:** simple mode 44 px (comfortable click area), advanced mode 20 px (htop density).
- **Click targets:** two sizes, according to the control. The buttons of a row of the simple list (Kill, the "..." menu) and its header row are 32 px (`TARGET` in `ui/simple/app_list.rs`), and the whole row (44 px) is a target too. Every other control, in both modes, is at least 24 × 24 px: the icon-only buttons (`theme::icon_button`) and the minimum height of the standard controls (`theme::TARGET_SIZE`). 8 px between two targets.
- **Elevation:** no drop shadows (rendering cost, sober style); hierarchy through `surface` / `surface_alt` / `border`.

## 6. Iconography

- **Single set: Phosphor Icons** (MIT licence, icon font compatible with egui), "Regular" style,
  subset of the ~40 icons used. **No emoji:** they do not display with egui's font
  (finding of 6 December: empty squares instead of ⚙ ⏸ 🔎 🚀 💾).
- Size 16 px (advanced mode) or 20 px (simple mode), colour of the text it accompanies.
- Any button made of a single icon has a tooltip and an accessible label (screen reader via AccessKit).
- Application icons: those of the system (Windows executable, Linux theme), in a 24 px rounded square;
  otherwise, the application's initial on a `surface_alt` background.

## 7. Components

| Component | Rule |
|---|---|
| Main button | `accent` background, `on_accent` text, only one per area |
| Secondary button | `border_strong` outline, `text` text |
| Destructive button (Close, Kill) | `crit` text, `crit` outline; `crit` background only in the confirmation window |
| Impact / severity badge | semantic background at 14 %, semantic text, icon + word |
| Gauge (advanced mode) | thin 8 px bar, **value written to the right of the bar, never over it** (fixes the overlap seen in the screenshots) |
| Application card (simple mode) | `surface`, radius 10, padding 16; icon, name, publisher + signature badge, impact, description sentence |
| Confirmation window | title = verb + object ("Close Firefox?"); number of processes concerned; destructive button on the right |
| Alert (feed) | severity icon, simple sentence, relative time, "View" and "Ignore in future" actions |
| System notification | title ≤ 40 characters, one sentence, no sensitive data |
| Language selector | "FR | EN" in the top bar, active segment in `accent` |
| Mode switch | "Simple | Advanced" in the top bar, next to the language |
| Period strip (all views) | next to the list of periods; 26 px high, `surface_alt`, radius 6; the system CPU curve of the whole history in 1 px with the CPU series style; the start and end times in `text_muted` at both ends; the displayed window is a frame filled with `accent` at 18 % and outlined in 2 px `accent`, moved by dragging its body and resized by its edges (cursor changes accordingly); one slider for screen readers, with the keyboard keys in its hint |
| Row menu (simple list) | the "..." button (32 px) of a row, or a right click; the same entries in both: Kill (destructive), Priority (Higher, Normal, Lower), Events..., Details..., Open file location; an entry that cannot be used is greyed out and says why in its tooltip |
| Lowered alert | Information badge plus the line "within the usual range of this program" (never a colour alone), in Problems, on the cards of the simple mode and on the rows of the History; visible with "Show info alerts"; a line above the list (Problems, simple mode) says how many were lowered |
| Incident row (Problems, "By incident") | one row per incident: period, programs (10 at most), kinds, highest severity, number of alerts, cause when known ("probably restarted by ...") |
| Task row (Diagnostic, "Background tasks") | name, state badge (Scheduled, Waiting with its reason, Running, Suspended, Done, Failed, Cancelled), progress, and Suspend / Resume / Cancel buttons (a task cannot be postponed there); an unavailable action is greyed out; a failure is a plain sentence with the raw reason in its tooltip; the analyses put off are not tasks of this list |
| Send later (AI page) | secondary button on its own row under Analyze; opens an inline group (not a window) with the trigger (now, when idle, at a time) and "On AC power only", and lists the analyses put off; the only window is the dialog of a missed analysis, which asks "Send it now?" and never leaves on its own |
| Preview curve (simple list) | in the CPU, Memory and Disk columns: a curve 14 px high, the last minutes (60 points at most), drawn with the stroke style and colour of the series (section 3) and an area at 12 %; the current value is written under it and is highlighted (`warn` badge) when high; the scale has a floor so that noise near zero does not look like a load |

## 8. Charts

- 1.5 px stroke; area under the curve at 12 % opacity for the main series only.
- Discreet horizontal grid (`border` at 50 %), no vertical grid in simple mode.
- Horizontal axis in real clock times ("14:30") in simple mode, relative ("-5 min") in advanced mode.
- Legend always visible; hover tooltip with value, time and the application responsible for the peak.
- Timeline (simple mode): four stacked panels as small multiples rather than one overloaded graph
  (CPU, memory, disk; the network panel stays empty, "No data recorded", until a network history exists);
  idle periods are meant to be hatched but are not drawn yet; selected range in `accent` at 12 %.
- No chart animates continuously: it is redrawn only when a new sample arrives.

## 9. Motion

- Transitions of 120 to 150 ms (hover, expanding); no looping animation; the system option
  "reduce motion" is respected (no transitions).

## 10. Accessibility

- Contrasts from the table in §3 verified by an automated test (ratio computed on each token pair).
  The light `ok` and `warn` text colours were darkened slightly (`#15803D` → `#137A38`, `#B45309` →
  `#AB4D07`) so that they also reach 4.5:1 on `surface_alt` (striped rows). Dark `crit` is `#FB7C7C` and the hover fill of controls is a 3 % tint in the light theme
  so that every text colour also reaches 4.5:1 on the `selection` and `hover` fills. Fonts: Inter, with
  Ubuntu Light as fallback (Latin, Cyrillic, Greek); CJK names are not covered yet.
- Full keyboard navigation: Tab, arrows in tables, Enter to open, Delete to close,
  Escape to cancel; focus always visible.
- Accessibility tree (AccessKit, built into egui): every control has a name.
- Adjustable text size (90 % to 150 %) in the settings.

## 11. Implementation (for the plan)

- Module `ui/theme.rs`: dark / light tokens, fonts, icons; **no hard-coded colour elsewhere**
  (test that walks `ui/` and refuses `Color32::from_rgb` outside `theme.rs`).
- Default theme: the system's (light / dark), changeable in the settings.
- Reference screenshots of each screen in both themes and both languages.

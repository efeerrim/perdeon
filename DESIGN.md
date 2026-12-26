# Perdeon — Design Direction (`DESIGN.md`)

## Who it is for
People who work at one screen while others look at a second one: a doctor, a shop, a class. They do not know what a daemon, a
backend or a configuration file is, and the window never asks them to. Whoever does know finds everything under *Advanced
settings*.

> Design Read: a desktop utility for people without technical knowledge, in a calm, native settings style, dial ENERGY 1 / RHYTHM 2 / MOTION 1.

## Identity & Character
Perdeon ("Your displays, your rules.") is calm and direct. Its motif is **the stage**: the user's own screens, drawn as they
stand on the desk, with what is on them right now. The stage is on the home page, in every step of the setup and in the
settings, and the three modes use the same two screens as small glyphs. It replaces icons, and it is also the answer to
"what is on the other screen?".

## Dials
- **ENERGY: 1.** People open the window to change one thing. The only colorful part is their own poster.
- **RHYTHM: 2.** Stage first, then choices, then text links. Settings pages are plain rows.
- **MOTION: 1.** Hover, focus and press feedback. Nothing moves by itself.

## Structure
| Level | Pages | Rule |
|---|---|---|
| Everyday | Home, Poster, Automatic, Settings | No technical word. One sentence of explanation at most |
| Advanced | Screens, Rules, Profiles, Capabilities, Service | Complete and precise. Technical words are fine |

- **Home answers five questions without a click:** is Perdeon running, which screen does it control, what is on it, how do I
  share, how do I get the poster back.
- **A problem is a sentence with a button** that solves it. The technical message is behind *Details*.
- **One filled button per page.** It is the next step. Everything else is outlined.
- **Changes are saved at once.** There is no *Apply* on the everyday pages, so nothing can be forgotten.

## Decisions and reasons
- **Mode tiles instead of a menu:** three choices of equal rank, all visible, with one sentence each on what others will see.
- **"Your screen" and "poster screen"** instead of primary and output: this is how people point at them.
- **Accent blue** only for the chosen item, the next step and the focus ring, so it always means "this one".
- **Arrow pointer on buttons,** not a hand: native programs on all three systems do this.
- **System fonts:** the window should look like it belongs to the computer. Headings use the semibold of the same family.
- **`strict` protection in new setups on Windows and GNOME:** the taskbar or the overview would cover the poster.

## Palette (WCAG AA >= 4.5:1 Verified)
- **Light Mode:**
  - Canvas: `#F5F6F8`
  - Surface / Card: `#FFFFFF` (1px hairline `#DCE0E6`)
  - Text Primary: `#16181D` (17.76:1 on card)
  - Text Secondary: `#525866` (7.13:1 on card)
  - Deliberate Accent (primary CTA, active segment, focus ring): `#1D5FD6` (`#FFFFFF` label = 5.74:1)
  - Semantic (always paired with text/label): Active `#137333` (5.95:1), Warning `#B06000`, Error `#C5221F` (5.80:1)
- **Dark Mode:**
  - Canvas: `#14161B`
  - Surface / Card: `#1C1F26` (1px hairline `#2D323D`)
  - Text Primary: `#F1F3F7` (14.85:1 on card)
  - Text Secondary: `#A1A8B8` (6.92:1 on card)
  - Deliberate Accent: `#2563EB` (`#FFFFFF` label = 5.17:1) / `#6BA3FF` (text/focus ring = 6.52:1)
  - Semantic: Active `#4ADE80` (9.46:1), Warning `#FBBF24`, Error `#F87171` (5.96:1)

## Typography & Spacing
- System Sans font loaded at runtime (Ubuntu / Noto Sans / DejaVu Sans fallback with full Turkish Latin Extended-A support: `ğ ü ş ı İ ö ç`).
- Base grid: 8px rhythm, 16px card padding, 24px content margins, 6px input radius, 10px card radius.
- Copy: concise, natural Turkish and English (no em dashes, no marketing buzzwords, no decorative emoji, specific action labels).

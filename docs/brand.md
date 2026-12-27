# The Hexcomb brand

How Hexcomb looks and sounds. All the files are in [`docs/brand`](brand).

## The idea

![The Hexcomb logo beside a change in the app](brand/social-preview.png)

**A cell, cut in two.** The left half is the code as it was. The right half is what an agent made of it: one step on, and in honey, because it is waiting for you.

It is a honeycomb cell, a side-by-side diff, and two windows next to each other. The honey colour means the same as in the app: *this needs your attention*.

## The logo

| Use | File |
|---|---|
| On white or a light colour | [`logo-on-light.svg`](brand/logo-on-light.svg), [`mark-on-light.svg`](brand/mark-on-light.svg) |
| On black or a dark colour | [`logo-on-dark.svg`](brand/logo-on-dark.svg), [`mark-on-dark.svg`](brand/mark-on-dark.svg) |
| Only one colour possible, or on honey | [`logo-black.svg`](brand/logo-black.svg), [`mark-black.svg`](brand/mark-black.svg), and the same in white |
| 48 pixels or smaller | [`mark-small-on-light.svg`](brand/mark-small-on-light.svg) and its three siblings |
| Profile pictures and app icons | [`icon.svg`](brand/icon.svg) |
| Browser tabs | [`favicon.svg`](brand/favicon.svg), [`favicon.ico`](brand/favicon.ico) |
| Link previews | [`social-preview.png`](brand/social-preview.png), 1280 by 640 |

PNG versions are in [`docs/brand/png`](brand/png). The SVG files are the originals.

**Do**

- Keep space around it, at least as wide as one half of the mark.
- Use the small mark at 48 pixels and below. Its gap is wider, so the halves stay apart.
- Keep the logo at least 100 pixels wide. Below that, use the mark alone.

**Don't**

- Line the halves up, swap them or turn them. The step is the idea.
- Make the left half honey, or use other colours.
- Put the logo on a busy picture, or add shadows, outlines or gradients.
- Fill the background with honeycomb patterns, or add bees. Many other products do.

## In a terminal

```
<|> hexcomb
```

These are plain characters, so they work everywhere. If there is colour, make the `>` honey. Where there is room for more:

```
 ▗█▌
▗██▌▐█▙
 ▜█▌▐██▘
    ▐█▘
```

The left half takes the terminal's own text colour, and the right half is honey.

## Colours

| Colour | Value | Use |
|---|---|---|
| **Ink** | `#101114` | Dark areas and text. The app's background |
| **White** | `#ffffff` | Light areas, and text on ink |
| **Honey** | `#f5b83d` | Whatever needs attention, and one large area per page |
| **Slate** | `#5f6570` | Quiet text on white |
| **Line** | `#d9dce2` | Thin lines on white |

Text on honey is always ink. Never set honey text on white, because it is too pale to read. On ink it is fine.

## Type

| For | Font |
|---|---|
| The logo and headings | **Archivo**, weight 750, a little wide (104 to 108) |
| Everything else | **Instrument Sans**, 400 to 700 |
| Commands and keys | The reader's own fixed-width font |

The name in the logo is drawn as shapes, so nobody needs the font to see it.

## Layout

Big pages can use the idea too: ink on the left, honey on the right, a narrow gap between them and the right side one step lower. The [homepage](../site/index.html) and the social preview do this. Corners are square.

## Words

- **The name** is Hexcomb in a sentence. It is all lowercase only in the logo and as a command: `hexcomb`, or `hxc` for short.
- **The promise:** The lean IDE in your terminal, made for coding with agents.
- **The line below it:** Code, search, Git and review in one light program. Beside Claude and Codex, or on its own. Use it wherever there is room.
- **What comes first:** Hexcomb is an IDE. Reviewing the work of agents is what it does best, and the plugins for Claude and Codex are how it gets next to the chat. Never call it a review tool, a Git tool or a plugin. Where the plugins are the topic, this line fits: Review what your coding agents did, and land it, without leaving the chat.
- **Keyboard and mouse:** everything works with the keyboard alone. If there is a mouse, it works too, and adds something. Never suggest that something needs one.
- **Systems:** always name all three: macOS, Linux and Windows. Give each command its own box, so it is easy to copy.
- **A lean IDE, not a mini one.** What is left out is left out on purpose: the debugger is out, your agent is in. Say so openly, together with what Hexcomb has instead.
- **An early version.** Say what is still missing, and don't promise what isn't there.
- **Our own identity.** Never use another product's name, logo, colours or style to describe the brand. Claude and Codex may be named where it says what Hexcomb works with, but not in the promise. A comparison with other editors is fine if it is true, fair, and says what they do better.
- Plain, short sentences. No claims we haven't measured.

## Pictures

- Show the real app, and only with the made-up "orchard" project.
- Make them with the [`picture` example](../crates/hexcomb-tui/examples/picture.rs), so anyone can repeat them.
- Keep the text readable. Cut to the part that matters instead of making everything small.

## Licences

| What | Licence |
|---|---|
| The logo files and pictures | Made for Hexcomb, and part of this repository |
| [Archivo](https://github.com/Omnibus-Type/Archivo) | [SIL Open Font License 1.1](brand/licences/Archivo-OFL.txt) |
| [Instrument Sans](https://github.com/Instrument/instrument-sans) | [SIL Open Font License 1.1](brand/licences/InstrumentSans-OFL.txt) |

Both fonts may be used and shared for free, also inside other files, as long as their licence comes with them. The homepage contains cut-down copies of both.

The Apache-2.0 licence doesn't give permission to use the Hexcomb name or logo as your own. Section 6 of [the licence](../LICENSE) says so.

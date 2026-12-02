# 0050. Set the site in Inter and make it plain

- Status: accepted
- Date: 2026-12-02
- Supersedes: the font and the "warm rounded" look of [ADR 0049](0049-set-the-site-in-allo-and-add-a-prerendered-agents-guide.md) and [ADR 0042](0042-set-the-site-in-rubik-atkinson-and-martian-mono.md)

## Context

Handset is a serious open source tool, and its site is the first thing people read to decide whether to install it
and trust it with their phone. The Allo type, the yellow highlighter, tilted pills and a tap-to-check list read as
playful, and put the look ahead of the facts: what it is, how to install it, the licence, and what it collects.

## Decision

- The whole site is set in Inter (the variable font from `@fontsource-variable/inter`, SIL Open Font License 1.1),
  with Martian Mono kept for code. Both are served from the site itself. The licence is at `/fonts/Inter-OFL.txt`.
- The look is plain: a cool white page, near-black ink, hairline borders, radii of 6 to 12 px, and one blue for the
  main action, links and focus. No highlighter, no tilt, no gradients, no shadows.
- The home page leads with what Handset is, the download for the visitor's system, the package-manager command to
  copy, the licence, the supported systems and the claim that it collects nothing (backed by the privacy page).
- Under the hero buttons a short list shows the latest release and its date, the download count, the GitHub star
  count and the licence. The star count is one more request to `api.github.com`, the host the site already asks for
  releases; if it fails the line leaves the number out.
- A four-item strip follows the hero (use, capture, share, automate), each item linking to its feature row.
- "Is Handset for you?" is two plain lists instead of a tap-to-check list.
- The Open Graph picture is redrawn in the same style (`site/og.html` is its source).

## Consequences

Allo is removed (`allo-font`, its licence file and its preload). Token names in `index.css` (`paper`, `ink`,
`marker`) are kept so pages keep working; `marker` is now a pale blue used only for text selection.

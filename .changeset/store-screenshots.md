---
"handset": minor
---

Make screenshots for the App Store and Google Play. `handset --store a.png b.png` (or **Recent Captures > Add to Store Set...**) opens the editor on a set: a caption on each shot, one look and one device frame across the set, and a preview at each store's exact size. The editor checks the set as you work (shot count, file size, caption length, readable text, enlargement, frames). Export writes RGB PNGs per store and size, and `handset --store-export store.json` does the same with no window. See `docs/store-screenshots.md`.

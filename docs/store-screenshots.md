# Store screenshots

Turn a few screenshots into a set ready for the App Store and Google Play. Each picture gets a caption, a
device frame and the same look, and is written at the exact size each store asks for. Your originals do
not change.

## Capture straight into a set

The quickest way: right-click the phone and choose **Store Screenshots > Capture into Store Set**. From
then on, each screenshot (Cmd+S, Ctrl+S on Windows and Linux, or the toolbar) is saved as the phone's bare
screen, with no frame and at the phone's own size, and added to the set as the next shot. The toast says
**ADDED AS SHOT 4**. Choose it again to stop.

- The set is the one you last opened in the editor, or `store/store.json` in your captures folder.
- On an Android phone it also turns on **Clean Status Bar**, and turns it off again when you stop.
- If the editor has the set open, the new shots appear in it within a second, and your own changes there are
  kept.
- **Store Screenshots > Open Store Set...** opens the editor on that set.
- From the command line: `handset --store-capture store.json` starts with screenshots going into that set.

## Clean status bar

**Store Screenshots > Clean Status Bar** uses Android's demo mode: the status bar shows 9:41, a full
battery, full Wi-Fi and signal, and no notification icons. Handset turns it off again when you choose it
again, when you disconnect and when you quit. If Handset is stopped by force while it is on, it is turned off
the next time Handset connects to that phone. An iPhone or iPad has no demo mode.

Scripts and agents can use it too: `handset ctl demo-mode on|off`, or the `phone_clean_status_bar` tool.

## Start a set from saved pictures

- **From the menu.** Right-click the phone, then choose **Recent Captures > (a screenshot) > Add to Store
  Set...**. The screenshot is added to `store.json` in its folder (a new set starts if there is none), and
  the editor opens on the set.
- **From the editor.** When you style a single screenshot, click **Add to a store screenshot set** under
  the Export button.
- **From the command line.**

  ```sh
  handset --store a.png b.png c.png   # start a set with these pictures
  handset --store store.json          # open a set again
  handset --store                     # choose pictures or a set
  handset --store-add d.png           # add a picture to the set in its folder
  ```

A set is saved as `store.json` beside the first picture (then `store-2.json`, and so on) after every
change. Paths in it are relative to the file, so you can move the folder.

Store sets take screenshots only. Recordings are refused.

## The editor in store mode

- **The preview** in the middle shows the selected shot large, at the shape of the store chosen above it.
  The switch lists only the stores you export for.
- **The strip** along the bottom shows every shot. Click a shot to select it, or drop more PNGs on the
  window. **Add** opens a file picker. A dot on a shot means it has a problem: amber for a warning, red
  for an error. Hover over the shot to read it. With many shots the strip scrolls.
- **Screenshot i of n** has the caption (a title and a smaller line) for the selected shot, buttons to
  move it left or right, and **Remove**.
- **Caption and phone** puts the caption above or below the phone. **Run off the edge** lets the phone
  go past the canvas edge, away from the caption (tilt is off while it does). **One background** spreads
  one background across the whole set, so the shots join side by side. **Frame** is the device frame drawn
  around each screen.
- **Export for**, above the Export button, chooses the stores and sizes to export.
- The background, shadow, corner radius, tilt and saved looks work as in the single-file editor (see
  [styling.md](styling.md)).

Cmd+Z (Ctrl+Z) undoes the last change to the set. While you type in a text field, shortcuts are off.

## Sizes

| Store | Target | Size (px) | Shots | Largest file |
|---|---|---|---|---|
| App Store | iPhone 6.9" | 1320 x 2868 | 1 to 10 | - |
| App Store | iPhone 6.5" | 1284 x 2778 | 1 to 10 | - |
| App Store | iPad 13" | 2064 x 2752 | 1 to 10 | - |
| Google Play | Phone | 1080 x 1920 | 2 to 8 | 8 MB |

These were checked against Apple's "Screenshot specifications" and Google's "Add preview assets" pages
on 8 December 2026. The stores change their rules, so compare again before you upload.

- Apple uses the 6.9" pictures in place of 6.5" ones, so 6.5" is needed only if you leave 6.9" out. An
  iPad set is needed only if the app runs on iPad.
- Google features an app only when it has at least four phone screenshots of 1080 px or more.

## Checks

The editor checks the set while you work and shows the result above the Export button. Click a problem
that names a shot to select that shot. The export does
the same checks again on the full-size pictures.

- **Errors** are things a store would reject: too few or too many shots, a file over the size limit, or
  a picture that cannot be opened.
- **Warnings** are things that would look poor or hold the listing back: fewer than four Play shots (too
  few to be featured), a caption longer than two lines, text that is hard to read
  on its background (contrast below 4.5:1), a screen enlarged more than 1.25 times, shots with and without
  their own frame in one set, and an Android frame in an App Store set (Apple expects the app running on
  iOS; mirror an iPhone with `--ios` for those).

## Export

Click **Export**. The pictures go into a folder named after the set, beside it:

```
store/
  app-store/iphone-6.9/01.png 02.png ...
  google-play/play-phone/01.png 02.png ...
```

Every file is an RGB PNG with no alpha channel, at the exact size of its target. An export replaces the
`01.png`, `02.png` ... from an earlier one and leaves other files in those folders alone.

To export with no window, for a script or CI:

```sh
handset --store-export store.json [--out <folder>]
```

It prints each file it wrote, then each issue as `error:` or `warning:` with its target. It exits with 1
when there are errors.

## Limits

- Captions in right-to-left scripts, Chinese, Japanese, Korean and Devanagari are not drawn correctly yet.
- Sets are pictures only: App Previews and Play promo videos are not covered.

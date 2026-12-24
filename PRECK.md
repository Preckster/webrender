# This repository is a fork of WebRender

This is **not the WebRender project**, and it is **not affiliated with it**. It
is a fork of [`servo/webrender`](https://github.com/servo/webrender), kept so
that the browser in
[`Preckster/project-sisu`](https://github.com/Preckster/project-sisu) can
depend on a version of WebRender that draws glyphs with Skrifa instead of
FreeType. If you want WebRender, use WebRender:
<https://github.com/servo/webrender>.

The reasons for having a fork, and how the browser depends on it, are in the
plan `docs/design/fonts-skrifa.md` (step 4 and question 1) in
`Preckster/project-sisu`.

## Licences

WebRender's licence applies here unchanged: the Mozilla Public License 2.0
(`LICENSE`, exactly as in WebRender). WebRender's authors keep the credit for
their work: the history of WebRender up to its release 0.70.1 is in this
repository as it was, and the commits that we took from Servo's branch keep
their authors. Our own changes in this repository are offered under the same
licence.

## Branches

- `preck-0.70` is the default branch. It starts at the commit
  `d399b904fdce7bab553fb6514204790155a7fb07` ("Bump version to 0.70.1", the tip
  of WebRender's branch `0.70`), with our commits on top. Its first state, up
  to the topic `fast-transform-serde`, was pushed when the repository was made;
  every later change comes in a pull request of this repository, merged with a
  merge commit.
- The branch only moves forward: no forced pushes and no deletion, so that
  every commit that the browser has pinned stays reachable.
- A new release of WebRender gets a new branch, for example `preck-0.71`, cut
  from that release. Each topic that is still needed is applied to it again.
  The old branch stays.
- `upstream-fontations` is a copy of Servo's branch `fontations` of
  `servo/webrender` as it was on 11 December 2026 (tip
  `786574021ae0ab85bdf157f11459e6077f688281`), kept so that the work that we
  took does not depend on that branch staying where it is. We do not change it.

## Rules for changes

- A change reaches `preck-*` only through a pull request in this repository,
  reviewed before it is merged. The pull request of the browser that moves the
  pin says which tests of the browser were run.
- **One topic per change.** A topic has a short name, and every commit of it
  starts its subject with that name in square brackets, for example
  `[fontations-update] Update the rasteriser to Skrifa 0.49`. Every commit is
  signed off (`git commit -s`).
- `git log --oneline d399b904f..preck-0.70` lists our changes, and
  `git diff d399b904f..preck-0.70` is the whole difference from WebRender
  0.70.1.
- Edits to WebRender's own files are kept small: no reformatting, no renaming,
  no moving. New code goes into new files where the change allows it.
- A commit that starts or ends a topic changes that topic's row below in the
  same commit.
- Nothing is opened, commented on or reacted to in any repository of the
  Servo or WebRender projects from here, and nothing is offered to them, unless
  the owner of this repository has decided so.

## Topics

States: *ours only* (nobody has been asked), *not offered*, *offered*, *taken
from upstream*, *dropped*.

| Topic | What it does | Why we need it | Servo's project on the same subject | State |
| --- | --- | --- | --- | --- |
| `github` | Removes WebRender's `.github` directory, with its workflows. | Workflows that arrive with another project's files would run here. | None. Ours by nature. | ours only; never offered |
| `preck` | Adds this file, and a notice at the top of `README.md` that points to it. | So that nobody mistakes this repository for WebRender. | None. Ours by nature. | ours only; never offered |
| `fontations` | The ten commits of Servo's branch `fontations` of `servo/webrender` (by Nico Burns), applied one by one on 0.70.1 with `git cherry-pick -x` (each message names its original commit): a glyph rasteriser `wr_glyph_rasterizer/src/platform/fontations/font.rs` behind a Cargo feature `fontations` (subpixel positions, hinting options, transforms, synthetic bold and slant, variations, embedded bitmaps `sbix`, `CBDT` and `EBDT`), and `FastTransform` moved from `webrender` to `webrender_api` (`webrender::FastTransform` is still there as a re-export). Unchanged except for the prefix on each subject. | WebRender 0.70.1 draws glyphs with FreeType only. This is the work that Servo's tracking issue 33482 lists as "Add `skrifa` backend to `wr_glyph_rasterizer`", and the starting point that the plan chose. | The branch is Servo's. It is not merged and has no pull request. | taken from upstream (unmerged) |
| `fontations-update` | Brings the rasteriser of `fontations` to the versions that the browser has: `skrifa` 0.44 to 0.49 and `vello_cpu` 0.1 to 0.2 (without its default features: the rasteriser draws filled paths only). Adds `FontContext::has_bitmap_strikes` to the rasteriser, which WebRender 0.70.1 asks of every backend and Servo's branch, cut from 0.70 before that, does not have. One line each in `wr_glyph_rasterizer/Cargo.toml`, and one function in `fontations/font.rs`. | The browser has Skrifa 0.49 (it reads every font with it) and `vello_cpu` 0.2 (it draws canvas text with it); a second copy of each only for WebRender would be built twice. | None; Servo's branch has not moved since 6 August 2026. | ours only; not offered |
| `fontations-linux` | Limits the rasteriser of `fontations` to Linux, except OpenHarmony (`target_os = "linux"`, not `target_env = "ohos"`), and makes it a choice: the feature `fontations` of `webrender` is off by default, so that the build is WebRender 0.70.1's unless it is asked for. On every other target the feature does nothing: Android, OpenHarmony and the BSDs keep FreeType, macOS and iOS Core Text, Windows DirectWrite, and the crates of the rasteriser are not built there (they are dependencies of that one target). Servo's branch replaced the FreeType rasteriser on every Unix, which on Android left two modules named `font` and on macOS and Windows would have left two as well. The cfg lines of `wr_glyph_rasterizer/src/lib.rs`, the dependencies in `wr_glyph_rasterizer/Cargo.toml` and one word in `webrender/Cargo.toml`. | The plan (`docs/design/fonts-skrifa.md` in `Preckster/project-sisu`) takes Linux first, as its step 3 did for the fonts, and our checks do not build Android, OpenHarmony or FreeBSD. | None. | ours only; not offered; its limit to Linux and its feature are replaced by `freetype-removal` |
| `fast-transform-serde` | `ScaleOffset` and `FastTransform`, which Servo's branch moved from `webrender` to `webrender_api`, derive `Serialize` and `Deserialize` always, as they did in `webrender` with its feature `serde`. In `webrender_api` they were behind its features `serialize` and `deserialize`, which the browser does not turn on, so the browser's display lists, which hold a `FastTransform`, did not build. Four lines in `webrender_api/src/fast_transform.rs`. | The browser serialises its display lists between threads (`components/shared/paint/display_list.rs`). | None; the move is Servo's branch's (`fontations`), and the fault is in it. | ours only; not offered |
| `fontations-light-hinting` | With the light hinting target, hints a font with TrueType outlines (`glyf`) with Skrifa's automatic hinter, as FreeType does, and no longer with the font's own instructions when it has any. Servo's branch left the choice to Skrifa's fallback rule, which picks the instructions for a font that has them. PostScript outlines (`CFF`) are hinted lightly by their own engine in both FreeType and Skrifa, and keep it. The choice of the engine in `hinting_options` of `fontations/font.rs`, and the outline format passed to it. | FreeType, which draws every glyph in the browser until now, hints with its automatic hinter whenever the target is light, so that text with the rasteriser of the branch matched it only with this: on the page of `preck/fonts-check` the x-height of 24 px text was a pixel lower without it, and the sum of the differences from FreeType's pixels eight times larger. | None. | ours only; not offered |
| `fontations-bold` | Synthetic bold keeps the left and bottom edges of the glyph, as FreeType's `FT_Outline_Embolden` does (it moves every point out by half the strength and then the whole outline by that half), where Servo's branch grew the glyph by half the strength on every side, which put the ink half a strength (size/96 px) to the left and below where FreeType puts it. One line in `fontations/font.rs`. | So that synthetic bold sits where it did with FreeType. | None. | ours only; not offered |
| `fontations-lcd` | Subpixel rendering (LCD) in the rasteriser of `fontations`, which Servo's branch turned off (it drew grey scale whatever WebRender asked). The glyph is drawn at three times the resolution along the stripes (vertically with `LCD_VERTICAL`), the coverage is filtered over five subpixels with the taps of FreeType's default and light LCD filters (none for `FontLCDFilter::None`; the legacy filter, which is not a five-tap one, gets the default, as FreeType's backend does when the library cannot give it), and each pixel takes its channels from three subpixels (swapped with `SUBPIXEL_BGR`), with the largest as alpha, as WebRender takes them from FreeType. The glyph box grows by a pixel across the stripes, as in FreeType's backend. Also what the FreeType backend does and the branch did not: `FontRenderMode::Mono` gives a pixel only where more than half is covered; the gamma and contrast of the font instance's platform options (`gamma`, `enhanced_contrast`) are applied to the pixels, with the colour prepared for it in `prepare_font`; and the glyph format is the one that the instance asks for (`TransformedAlpha` and `TransformedSubpixel` with `TRANSFORM_GLYPHS`). `fontations/font.rs` only. | The browser asks for subpixel rendering by default (`gfx_subpixel_text_antialiasing_enabled`), and FreeType gives it. Without it the text on every page of Linux would turn grey. | None. | ours only; not offered |
| `freetype-removal` | Removes FreeType from WebRender. The rasteriser of `fontations` draws on every Unix that is not Apple's (`cfg(all(unix, not(any(target_os = "macos", target_os = "ios"))))`: Linux, Android, OpenHarmony and the BSDs), where `fontations-linux` limited it to Linux, and its crates are dependencies of that target, so the Cargo feature `fontations` goes (in `webrender`, `wr_glyph_rasterizer` and `webrender_api`). The FreeType rasteriser (`wr_glyph_rasterizer/src/platform/unix/font.rs`), the dependencies `freetype` (and with it `freetype-sys`) and `libc` of `wr_glyph_rasterizer`, and the features `static_freetype` and `dynamic_freetype` go; `static_freetype` was the default of `webrender`, which is how FreeType was still in the browser's build with the rasteriser of `fontations` turned on. One line of `webrender/src/lib.rs` (its documentation said that WebRender depends on FreeType), the `cfg` lines of `wr_glyph_rasterizer/src/lib.rs`, the three `Cargo.toml` files and `wrench/Cargo.toml`. The names in the API that come from FreeType (`FontLCDFilter`, `FORCE_AUTOHINT` and the like) stay: they are the API's. Not built by us for Android, OpenHarmony or FreeBSD (see the plan, section 6). | The plan (`docs/design/fonts-skrifa.md` in `Preckster/project-sisu`, step 6 and 7): FreeType is gone from the browser's tree and its build, and the licence page no longer carries its notice. | None. | ours only; not offered |
| `sticky-pipeline` | Mozilla's change for its bug 2094614 (CVE-2026-147117), applied with `git cherry-pick -x` from the branch `upstream` of `servo/webrender`: a sticky frame gets the pipeline of the display list that is being built, as scroll frames and reference frames do, and not the one written in its own id. Three lines in `webrender/src/scene_building.rs`. Ours: the test `webrender/src/sticky_pipeline_tests.rs`, and its line in `webrender/src/lib.rs`. | WebRender 0.70.1 was cut before the change, and so was the branch `0.71`. The other change of Mozilla's advisory of 8 December 2026 in this repository's files, bug 2092767 (CVE-2026-147047), is in `swgl`, which the browser does not build; it is not taken. | Merged by Mozilla on 25 November 2026. Drop the topic when the release that we stand on has it. | taken from upstream |
| `esr153-december` | Eight changes of Mozilla's from its branch `esr153`, 5 to 18 December 2026, each in a commit of its own with its author and its message: the cache of the bound framebuffer forgets a framebuffer that is deleted (bug 2097439); copies in the texture cache are drawn with the default render state (2100342); the planes of a video that is composited on its own are all of one kind of texture (2094815); the slices of a nine-patch border stay inside the image (2102065); an image mask is drawn only from an ordinary 2D texture (2095168); textures of 16 bit alpha are not compacted (2095564); the repeat shader samples inside the image (2102064); a pattern that would be repeated more than 65,536 times is not drawn (2093228). They are the versions of `esr153`, which fit 0.70.1; those of `main` (the branch `upstream` of `servo/webrender`) stand on later work and do not. The new reference pictures of `wrench` for 2102064 are left out: they belong to another state of the renderer, and we do not run `wrench`. Ours: the tests `webrender/src/esr153_december_tests.rs`, `clip_mask_kind_tests.rs` and `composite_plane_kind_tests.rs`, and their lines in `lib.rs`, `clip.rs` and `composite.rs`. | WebRender 0.70.1 was cut before them. The other nine changes in Mozilla's folder in those days are not taken; the pull request says why for each. | Merged by Mozilla in December 2026. Drop the topic when the release that we stand on has them. | taken from upstream |
| `missing-font` | Text whose font has been deleted is left out of the frame, where WebRender stopped its drawing thread (`assert!(self.has_font(..))`). One `if` in `wr_glyph_rasterizer/src/rasterizer.rs` (no glyphs are asked for) and one in `webrender/src/resource_cache.rs` (none are drawn from the cache, whose entries were then not requested for the frame). Ours: the test `webrender/src/missing_font_tests.rs`, and its line in `webrender/src/lib.rs`. | The browser deletes the fonts of a page that ends while a built scene can still name them ([project-sisu issue 969](https://github.com/Preckster/project-sisu/issues/969)). | None. | ours only; not offered |
| `color-glyphs-windows` | On Windows, a glyph with colour layers (`COLR` version 0 and `CPAL`) is drawn in colour: the rasteriser asks DirectWrite for the coverage of each layer's outline and lays them on each other (`GlyphFormat::ColorBitmap`). What one glyph may ask for is bounded (1,024 layers, a box of 1,024 pixels a side, 16 such boxes of layer pixels together); above that, or if DirectWrite refuses a layer, the outline is drawn. Layers are drawn only for a font instance with `EMBEDDED_BITMAPS`, which keeps the real colour of the text, for the layers in that colour. On a font with these tables the flag otherwise only keeps rotations and skews with the shader. A bitmap or colour glyph is rasterised once, not once for each subpixel offset (`rasterizer.rs`, every system). The reading of the tables and the laying are in the new file `wr_glyph_rasterizer/src/color_layers.rs`, with tests that run on Linux and Windows; the calls are in `platform/windows/font.rs`; Skrifa, which the browser has already, reads the tables. Not drawn in colour: layers of `COLR` version 1 (gradients) that have no version 0 form. | Emoji of Segoe UI Emoji were drawn as black outlines ([project-sisu issue 1273](https://github.com/preck-dev/project-sisu/issues/1273)). Firefox splits such glyphs into layers before WebRender sees them; the browser does not. | None. | ours only; not offered |
| `unopenable-font` | A native font whose file cannot be opened or mapped is a font without glyphs, with one line in the log, where the rasteriser of `fontations` panicked (`unwrap()`). `wr_glyph_rasterizer/src/platform/fontations/font.rs`. Ours: the test `wr_glyph_rasterizer/tests/unopenable_font.rs`. | The file of an installed font can go after the browser has looked for it, and the panic was in the browser's first process ([project-sisu issue 1272](https://github.com/preck-dev/project-sisu/issues/1272)). | None. | ours only; not offered |

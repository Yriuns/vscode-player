# vscode-player

[English](README.md) | [简体中文](README.zh-CN.md)

Turn VS Code into a video player.

Not a webview. Not a canvas. Just a normal editor tab full of generated source code, animated frame by frame, with syntax highlighting doing the coloring.

vscode-player takes an image or video and turns it into:

- `.vscode-player` text shaped with ASCII-like glyphs
- a VS Code theme that colors semantic token types
- an optional VS Code extension that plays generated frames inside the editor

## Demo

![vscode-player generated demo](assets/demo.gif)

This GIF was captured from actual VS Code playback of generated `.vscode-player` frames, then trimmed and cropped for the README.

## Wait, VS Code Can Play Videos?

Kind of. That is the joke.

ASCII art draws with characters. vscode-player draws with editor highlighting. Each frame is a source file; each color is a semantic token type; playback is the extension replacing editor text and occasionally changing the theme.

There is one practical catch: VS Code colors token types, not individual token strings. `8888;`, `7777;`, and `1234;` must share one color if they are identified as the same token type. The default generator now uses the custom `vscode-player` language so glyph shapes can draw lines and texture while colors come from extension-provided semantic token types.

What it can do:

- emits `.vscode-player` text using variable-width glyph fragments
- generates a VS Code theme for the syntax categories used by those fragments
- supports video-to-code output with adaptive VS Code theme keyframes
- retargets video frames so generated tokens match the theme that VS Code will actually apply during playback

## Status

This is an experimental art/tooling project. It is useful, but the rendering model is still approximate because editor font rendering, glyph coverage, token classification, and theme updates all affect the final image.

## Requirements

| Dependency | Required for |
|------------|--------------|
| Rust/Cargo 1.81+ | Building and running `vsp` |
| VS Code 1.80+ | Editor playback through the local extension |
| `ffmpeg` and `ffprobe` | Video frame extraction and audio extraction |
| `ffplay` | Optional audio playback in VS Code |
| Node.js / `npx` | Packaging the VS Code extension with `@vscode/vsce` |
| `rsvg-convert` | Optional fidelity scoring with `vsp score` |

Install Rust with [rustup](https://rustup.rs/) if you do not already have Cargo.

Install system tools on macOS:

```sh
brew install ffmpeg librsvg node
```

Install system tools on Ubuntu/Debian:

```sh
sudo apt-get update
sudo apt-get install -y ffmpeg librsvg2-bin nodejs npm
```

Fetch and build Rust dependencies:

```sh
cargo fetch
cargo build --release
```

Run generator checks:

```sh
cargo check
cargo fmt --check
```

Show command-line options:

```sh
./target/release/vsp generate --help
./target/release/vsp generate-video --help
./target/release/vsp recompute-themes --help
./target/release/vsp score --help
```

## Quick Start

### Generate a Video

```sh
cargo build --release
./target/release/vsp generate-video --video path/to/video.mp4 --source-fps 24 --playback-fps 24 --cols 130
```

For a fast test, try a small sample first.

Video output:

```text
dist/video/
  manifest.json
  audio.mka
  frames/
    000000/
      vscode-player.vscode-player
      vscode-player.semantic.bin
      vscode-player.svg
      vscode-player-theme.json
      palette.txt
    000001/
      vscode-player.vscode-player
      vscode-player.semantic.bin
      vscode-player.svg
      vscode-player-theme.json
      palette.txt
```

Video generation skips per-frame `vscode-player.html` previews by default because playback uses `.vscode-player` plus semantic tokens and scoring uses `vscode-player.svg`. If the source has an audio track, generation also writes `audio.mka` or `audio.m4a` and records it in `manifest.json`; pass `--audio 0` to skip audio extraction.

`--source-fps` controls how densely the source video is sampled. `--playback-fps` records the intended playback rate in `manifest.json`; the VS Code player can override it with `vscodePlayer.fps` up to 60 FPS. Audio sync is intended for matching `--source-fps` and `--playback-fps`.

### Play in VS Code

The playback extension is an unpacked local extension in `extensions/vscode-player`.

Install it into VS Code stable through a VSIX package:

```sh
cd extensions/vscode-player
npx --yes @vscode/vsce package --out /tmp/vscode-player.vsix --allow-missing-repository
code --install-extension /tmp/vscode-player.vsix --force
```

On macOS, if `code` is not on `PATH`, use:

```sh
"/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code" --install-extension /tmp/vscode-player.vsix --force
```

Then in VS Code:

1. Run `Developer: Reload Window`.
2. Run `vscode-player: Select Frames Directory`.
3. Select the generated `dist/video` directory.
4. Run `vscode-player: Play`.
5. Use `vscode-player: Pause`, `Seek`, or `Stop` as needed.

## Fidelity Scoring

`vsp score` measures how closely generated frames reproduce the source video. It reads `manifest.json`, extracts matching source frames with `ffmpeg`, renders generated SVG frames with `rsvg-convert`, then writes the same output files used by earlier scorer versions:

- `score_report.json`: per-frame metrics plus aggregate statistics.
- `score_comparison.png`: sampled original/generated frame pairs with a score bar.

Run scoring for one or more generated video directories under `dist/`:

```sh
./target/release/vsp score 格局
./target/release/vsp score 格局 举手之劳
./target/release/vsp score --all --samples 200
```

Useful flags:

- `--samples N`: sample evenly across the video. By default every frame is scored.
- `--no-report`: skip writing `score_report.json`.
- `--no-comparison`: skip writing `score_comparison.png`.
- `--compare-picks N`: number of sampled frames shown in the comparison image. `0` means all scored frames.

## VS Code Player Notes

`Seek` accepts a frame number, seconds like `3.5s`, or percent like `50%`. Playback does not loop automatically. When playback reaches the end, or when you run `Stop`, the extension restores previous color settings automatically.

When `manifest.json` contains an `audio` entry, `Play` starts `ffplay` with the generated audio file and the current frame timestamp. `Pause`, `Stop`, and `Seek` stop audio; resuming playback restarts it from the current frame. Set `vscodePlayer.playAudio` to `false` to disable this, or set `vscodePlayer.ffplayPath` if `ffplay` is not on `PATH`.

The player uses a custom `vscode-player` language with an empty TextMate grammar plus an extension-provided semantic tokens provider. VS Code TextMate grammars are regex-based, so the player avoids that path during playback. Generated frames include precomputed semantic token data; older outputs fall back to a linear JavaScript scan.

`vscodePlayer.hidePlainTextDuringFrameUpdate` is enabled by default. It temporarily makes the editor fallback foreground match the frame background until semantic token colors are applied. Precomputed semantic tokens shorten that interval; if VS Code still delays applying colors, disabling this setting trades black frames for brief plain-text flashes.

The player preloads frame text by default (`vscodePlayer.preloadFrames`) and keeps the manifest timeline in real time by skipping late frames (`vscodePlayer.skipLateFrames`). This avoids turning slow frame rendering into slow-motion playback.

The extension also contributes language-specific editor defaults for `[vscode-player]`: `editor.fontSize: 8`, `editor.lineHeight: 8`, no minimap, no line numbers. These settings only apply to player documents, so the Command Palette and normal code files keep your regular VS Code font size.

VS Code clamps `editor.fontSize` to at least `6`. For `editor.lineHeight`, values below `8` are treated as font-size multipliers, not pixels, so use `8` or larger when tuning the player.

If you want a different player scale, override only the language-specific settings:

```json
{
  "[vscode-player]": {
    "editor.fontSize": 8,
    "editor.lineHeight": 8
  }
}
```

## Tuning

General options:

- `--mode original|matrix`: `original` tries to reproduce the source frame; `matrix` converts source luminance and edges into dark green code rain with bright green/white highlights.
- `--cols`: generated text columns. Higher means more detail and slower generation/playback.
- `--syntax-colors`: syntax categories to use, up to 64. Default is `64`.
- `--palette`: internal candidate colors before assignment to syntax categories. Default is `80`.
- `--html 0` or `--no-html`: skip the browser HTML preview. Video generation passes this internally.
- `--dither 0` or `--no-dither`: disables error diffusion.
- `--row-dither`: optional same-row correction pass. Default is `0` because the first-pass dynamic program is usually better on full videos.
- `--glyph-alpha-gain`: atlas glyph alpha gain. Default is `0.8`.
- `--atlas-patch-weight`: controls how strongly the high-resolution glyph mask affects token selection. Default is `1`.
- `--atlas-cache` / `--no-atlas-cache`: cache rasterized atlas glyph masks on disk. Enabled by default, which avoids re-rasterizing the same tokens for every video frame worker.
- `--atlas-cell-w`, `--atlas-cell-h`: atlas sub-cell resolution. Defaults are `2` and `3`.
- `--color-sample-limit`: foreground sample limit for palette clustering. Default is `4096`.

Video options:

- `--workers`: parallel frame workers. Default is `min(4, CPU cores - 1)`.
- `--max-frames`: cap frames for tests.
- `--audio 0`: skip extracting the source audio track.
- `--theme-threshold`: higher values change adaptive themes less often.
- `--theme-min-interval`: minimum frame gap between ordinary theme switches. Default is `sourceFps * 4`.
- `--theme-confirm-frames`: consecutive frames used to confirm a theme switch.
- `--theme-hard-threshold`: larger threshold for abrupt cuts.
- `--theme-background-threshold`: editor-background distance that confirms an adaptive theme switch.
- `--theme-background-hard-threshold`: editor-background distance for faster hard cuts.

Recompute theme keyframes without regenerating all frames:

```sh
./target/release/vsp recompute-themes --outdir dist/video --theme-threshold 55 --theme-min-interval 18
```

## Repository Layout

```text
.
  assets/
    demo.gif
  src/
    main.rs
  extensions/
    vscode-player/
  AGENTS.md
  CONTRIBUTING.md
  CONTRIBUTING.zh-CN.md
  LICENSE
  README.md
  README.zh-CN.md
```

Generated output lives in `dist/` and is not committed. Local videos, screenshots, and other large media files are ignored.

## Development

Run generator checks:

```sh
cargo check
cargo fmt --check
```

If you change the playback extension, also run:

```sh
node --check extensions/vscode-player/extension.js
```

When changing token categories, update these together:

- `syntax_categories` in `src/main.rs`
- `extensions/vscode-player/syntaxes/vscode-player.tmLanguage.json`
- theme/category matching in `src/main.rs`
- README/README.zh-CN/AGENTS docs if behavior changes

See [CONTRIBUTING.md](CONTRIBUTING.md), [CONTRIBUTING.zh-CN.md](CONTRIBUTING.zh-CN.md), and [AGENTS.md](AGENTS.md) for more implementation notes.

## Attribution

This project is MIT-licensed — use it for anything. If you make a public video using vscode-player, a credit is appreciated.

```
Made with vscode-player: https://github.com/Yriuns/vscode-player
```

## License

MIT. See [LICENSE](LICENSE).

# AGENTS.md

This project generates `.vscode-player` text plus VS Code token colors so the syntax-highlighted editor approximates an image or video frame.

## Core Files

- `src/main.rs`: generator CLI. Outputs code, preview HTML/SVG/PNG, palette, VS Code themes, video frame manifests, adaptive theme keyframes, retargeted playback frames, and fidelity scores.
- `extensions/vscode-player/`: unpacked VS Code extension for playback.
- `dist/`: generated output. It is safe to overwrite when running generators.

## Important Constraints

VS Code colors syntax scopes, not individual token strings. `8888;`, `7777;`, and `1234;` are all numbers and must render with the same foreground color. Do not implement a preview that assigns different colors to identical syntax categories unless it is explicitly labeled as a non-VS-Code approximation.

User-facing documentation is bilingual. If behavior, commands, file names, or setup steps change, update both `README.md` and `README.zh-CN.md`; update both contributing guides when contributor workflow changes.

Generated text must remain valid enough for the intended `vscode-player` grammar. The generator uses variable-width glyph fragments so character shape can help draw lines and texture. If you add token categories, update all of these together:

- `syntax_categories` in `src/main.rs`
- `extensions/vscode-player/syntaxes/vscode-player.tmLanguage.json`
- theme/category mapping in `src/main.rs`
- a quick generated output smoke test

The custom VS Code language `vscode-player` is intentional. Do not switch playback back to JavaScript grammar; full JS retokenization causes visible partial-highlight flashes.

Do not solve player scaling by changing global `editor.fontSize`. The extension contributes `[vscode-player]` language-specific editor defaults in `extensions/vscode-player/package.json`; keep scaling scoped to that language so Command Palette and normal code files remain readable. VS Code clamps `editor.fontSize` to at least `6`; `editor.lineHeight` values below `8` are interpreted as font-size multipliers, so use pixel line heights of `8` or larger.

Video generation must stay two-pass:

1. Generate candidate code/theme per frame and compute `themeKeyframes`.
2. Retarget every frame's code using the final `themeFrame` theme input.

This prevents adaptive playback from applying keyframe theme A to code that was selected for per-frame theme B.

## Common Commands

Install dependencies:

```sh
cargo fetch
cargo build --release
```

`ffmpeg` is required for video generation. `ffplay` is required only for VS Code audio playback.

Generate single image:

```sh
./target/release/vsp generate --input /absolute/path/to/image.png
```

Generate video:

```sh
./target/release/vsp generate-video --video /absolute/path/to/input.mp4 --source-fps 24 --playback-fps 24 --cols 36
```

Use a small smoke test before expensive full runs:

```sh
./target/release/vsp generate-video --video /absolute/path/to/input.mp4 --outdir dist/test-video --source-fps 24 --playback-fps 24 --max-frames 12 --cols 36 --workers 4
```

Recompute only theme keyframes:

```sh
./target/release/vsp recompute-themes --outdir dist/video --theme-threshold 55 --theme-min-interval 18
```

Generator checks:

```sh
cargo check
cargo fmt --check
```

## Generator Options

Single frame and video:

- `--cols`: horizontal cell count. Higher improves detail and slows generation/playback.
- `--syntax-colors`: number of syntax categories to use, up to the available categories in `src/main.rs`.
- `--palette`: internal candidate color count before assignment to syntax categories.
- `--dither 0`: disables color error diffusion.
- `--glyph-alpha-gain`: atlas glyph alpha gain. Video defaults to `0.8`.
- `--atlas-patch-weight`: high-resolution atlas patch cost weight. Video defaults to `1`.
- `--atlas-cell-w`, `--atlas-cell-h`: sub-cell resolution for the atlas glyph renderer. Defaults are `2` and `3`.
- `--color-sample-limit`: candidate foreground sample limit for palette clustering. Default is `4096`.
- `--row-dither`: optional same-row correction pass. Default is `0`.

Video only:

- `--video`: required input video path.
- `--outdir`: output dir, default `dist/video`.
- `--source-fps`: extraction rate from the source video.
- `--playback-fps`: intended playback rate written to manifest.
- `--max-frames`: cap for testing.
- `--audio 0`: skip extracting the source audio track.
- `--workers`: parallel Rust worker count. Default is `min(4, CPU cores - 1)`.
- `--theme-threshold`, `--theme-min-interval`, `--theme-confirm-frames`, `--theme-hard-threshold`: adaptive theme keyframe tuning.
- `--theme-background-threshold`, `--theme-background-hard-threshold`: background-sensitive adaptive theme tuning.

## VS Code Player

The extension is unpacked at `extensions/vscode-player/`.

Install/sync to VS Code stable:

```sh
cd extensions/vscode-player
npx --yes @vscode/vsce package --out /tmp/vscode-player.vsix --allow-missing-repository
code --install-extension /tmp/vscode-player.vsix --force
```

Manual copying into `~/.vscode/extensions` can be skipped by VS Code when `.obsolete` marks a local version as removed. Prefer VSIX installation. On this Mac, use `"/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code"` if `code` is not on `PATH`.

After changing extension files, install the VSIX and run `Developer: Reload Window` in VS Code. If commands do not appear, check `extensions/vscode-player/package.json` activation events, extension version, and `~/.vscode/extensions/.obsolete`.

If extension JavaScript changes, run:

```sh
node --check extensions/vscode-player/extension.js
```

Commands exposed by the extension:

- `vscode-player: Select Frames Directory`
- `vscode-player: Play`
- `vscode-player: Pause`
- `vscode-player: Seek`
- `vscode-player: Stop`
- `vscode-player: Open Test vscode-player Document`

Playback does not loop. `Pause` keeps the current frame; `Stop` resets frame index to the beginning and restores previous color settings. Reaching the end also restores previous color settings. `Seek` accepts a frame number, seconds like `3.5s`, or percent like `50%`.

If `manifest.json` contains `audio`, `Play` starts `ffplay` from the current frame timestamp. `Pause`, `Stop`, `Seek`, and deactivation stop the audio process. Deactivation also restores previous color settings when playback settings were applied. Audio sync is intended for matching `--source-fps` and `--playback-fps`; mismatched values are approximate. Use `vscodePlayer.playAudio` to disable audio or `vscodePlayer.ffplayPath` to point at a non-default `ffplay`.

Theme modes:

- `adaptive`: default. Uses offline `themeKeyframes`.
- `fixed`: uses first frame theme once.
- `perFrame`: slow; updates VS Code color customizations every frame.

## Fidelity Scoring

`vsp score` measures how closely generated frames reproduce the source video. It requires `rsvg-convert` and `ffmpeg`.

Run scoring for one or more videos:

```sh
./target/release/vsp score 格局
./target/release/vsp score 格局 举手之劳 鸡你太美
./target/release/vsp score --all --samples 200
```

Each video directory under `dist/` must contain a `manifest.json` produced by the generator. The scorer reads `sourceFps` from the manifest and extracts matching frames from the source video at that rate, so the comparison is frame-aligned by timestamp.

Metrics computed per sampled frame:

| Metric | Weight | Method |
|--------|-------:|--------|
| Color | 20 % | CIE Lab colour distance + Lab histograms + saturated-region preservation |
| Luminance | 15 % | Grayscale histogram + mean/contrast similarity + local brightness difference |
| Structure (SSIM) | 40 % | Multi-scale windowed SSIM on the grayscale image |
| Edge | 25 % | Sobel edge-position F1 + edge-magnitude correlation + histogram similarity |

The aggregate **overall score** is `mean(per-frame total) × (0.8 + 0.2 × stability)`, where stability penalises high frame-to-frame variance and a large proportion of low-scoring frames.

Outputs written into the video's `dist/<name>/` directory:

- `score_report.json`: per-frame breakdown plus aggregate statistics.
- `score_comparison.png`: sampled frames shown side-by-side (original left, generated right) with a colour-coded score bar.

Key flags:

- `--samples N`: number of frames to sample, evenly distributed across the video. By default the scorer scores every frame.
- `--no-report`: skip writing `score_report.json`.
- `--no-comparison`: skip writing `score_comparison.png`.
- `--compare-picks N`: number of sampled frames shown in the comparison image. `0` means all scored frames.

SVG frames are rendered with `rsvg-convert` in a thread pool (8 workers). Original frames are extracted in one `ffmpeg` call using a `select` filter. Both steps run before the scoring loop.

## Performance Notes

Frame generation is CPU-heavy. Do not blindly set `WORKERS` to all cores; it can make each worker much slower. Start with `WORKERS=4`, then raise only if the machine remains responsive.

If generation appears stuck, inspect processes first:

```sh
ps -o pid,ppid,stat,etime,%cpu,%mem,command -ax | rg 'target/release/vsp|cargo run|ffmpeg'
find dist/video/frames -mindepth 1 -maxdepth 1 -type d 2>/dev/null | wc -l
```

Long-running `vsp` processes at high CPU usually mean CPU-bound work, not deadlock. A previous bug existed in palette-center initialization; preserve the forced-add/progress behavior if modifying clustering.

## Visual Quality Notes

The key challenge is matching VS Code's actual rendering model. The generated preview should be treated as a close approximation, but the final target is VS Code rendering with the custom `vscode-player` language.

For color quality:

- Prefer changes that improve category-to-token matching under real syntax scopes.
- Preserve dark, white/light, and dominant saturated colors as distinct categories.
- Be careful when changing background estimation: token colors are visually blended with the editor background through glyph coverage.
- If adaptive themes are used, verify a frame's `palette.txt` includes `themeInput frames/.../vscode-player-theme.json`; this confirms retargeting happened.

For 12s checks on `格局.mp4`, frame index is approximately:

```text
12 * SOURCE_FPS = 288 when SOURCE_FPS=24
```

## Cleanup

Temporary test outputs like `dist/test-video` and `dist/test-frame*` may be deleted after verification. Do not delete source videos or screenshots unless the user asks.

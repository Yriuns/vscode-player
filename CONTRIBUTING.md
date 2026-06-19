# Contributing

[English](CONTRIBUTING.md) | [简体中文](CONTRIBUTING.zh-CN.md)

Thanks for helping improve vscode-player.

## Local Setup

```sh
cargo fetch
cargo check
cargo fmt --check
```

For video features, install `ffmpeg` and make sure both `ffmpeg` and `ffprobe` are available on `PATH`.

## Development Workflow

Use small inputs before running full video jobs:

```sh
cargo run --release -- generate-video --video /absolute/path/to/input.mp4 --outdir dist/test-video --source-fps 12 --playback-fps 12 --max-frames 12 --cols 36
```

Run generator checks before sending a change:

```sh
cargo check
cargo fmt --check
```

If you change the playback extension, also run:

```sh
node --check extensions/vscode-player/extension.js
```

Generated files under `dist/`, local videos, screenshots, and `node_modules/` are intentionally ignored.

## Design Constraints

VS Code applies colors by syntax scope, not by individual token text. A generated preview must not pretend that two number tokens can have different colors in VS Code.

The generator is implemented in `src/main.rs`. When changing generated token categories, update the Rust generator, the custom TextMate grammar, and the theme mapping together.

Video generation is intentionally two-pass:

1. Estimate frame themes and compute adaptive theme keyframes.
2. Retarget every frame's code against the theme that the player will actually apply.

Do not remove this unless replacing it with another mechanism that keeps generated tokens and playback themes aligned.

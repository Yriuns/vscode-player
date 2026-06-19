# 贡献指南

[English](CONTRIBUTING.md) | [简体中文](CONTRIBUTING.zh-CN.md)

感谢你帮助改进 vscode-player。

## 本地环境

```sh
cargo fetch
cargo check
cargo fmt --check
```

如果要处理视频，请安装 `ffmpeg`，并确保 `ffmpeg` 和 `ffprobe` 都在 `PATH` 中。

## 开发流程

在跑完整视频前，先用小样本验证：

```sh
cargo run --release -- generate-video --video /absolute/path/to/input.mp4 --outdir dist/test-video --source-fps 12 --playback-fps 12 --max-frames 12 --cols 36
```

提交前运行生成器检查：

```sh
cargo check
cargo fmt --check
```

如果修改播放器扩展，再额外运行：

```sh
node --check extensions/vscode-player/extension.js
```

`dist/` 下的生成文件、本地视频、截图和 `node_modules/` 都会被忽略，不应提交。

## 设计约束

VS Code 按语法 scope 上色，而不是按具体 token 文本上色。预览或生成逻辑不能假装两个 number token 在 VS Code 中可以显示成不同颜色。

生成器由 `src/main.rs` 实现。如果修改生成 token 的类别，需要同时更新：

- Rust 生成器里的 token/category 定义
- 自定义 TextMate grammar
- theme scope 映射

视频生成必须保持两阶段：

1. 估算每帧 theme，并计算 adaptive theme keyframes。
2. 按播放器实际会应用的 theme，重新为每帧选择 token。

除非你用新的机制保证“生成 token”和“播放时应用的 theme”仍然对齐，否则不要移除第二阶段。

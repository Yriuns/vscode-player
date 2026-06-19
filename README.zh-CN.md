# vscode-player

[English](README.md) | [简体中文](README.zh-CN.md)

把 VS Code 变成播放器。

不是 webview，不是 canvas，也不是在编辑器里嵌网页。就是一个普通的代码编辑 tab，里面是一屏屏生成出来的源码，靠编辑器高亮上色，然后逐帧播放。

vscode-player 会把图片或视频变成：

- 用 ASCII-like 字符勾勒的 `.vscode-player` 文本
- 一套给 semantic token 类型上色的 VS Code theme
- VS Code 扩展，用来在编辑器里播放这些代码帧

## Demo

![vscode-player 生成效果示例](assets/demo.gif)

这张 GIF 来自 VS Code 实际播放生成 `.vscode-player` 帧的录屏

## 等等，VS Code 还能当播放器？

差不多。这就是这个项目的乐子。

ASCII art 用字符作画，vscode-player 用编辑器高亮作画。每一帧都是一份源码，每一种颜色都来自一个 semantic token 类型；播放过程就是扩展不断替换编辑器文本，并在必要时切换 theme。

真正麻烦的地方是：VS Code 按高亮 token 类型上色，而不是按每个具体 token 文本上色。因此使用了自定义 `vscode-player` 语言，让字符形状负责线条和纹理，颜色来自扩展提供的 semantic token 类型。

它能做这些事：

- 输出使用变量宽度字符片段的 `.vscode-player` 文本
- 为这些语法类别生成 VS Code theme
- 支持视频转代码，并通过自适应 VS Code theme keyframe 播放

## 当前状态

这是一个实验性的艺术/工具项目。它已经可用，但最终效果仍然是近似的，因为编辑器字体渲染、字形覆盖率、token 分类和 theme 切换都会影响画面。

## 环境要求

| 依赖 | 用途 |
|------|------|
| Rust/Cargo 1.81+ | 构建和运行 `vsp` |
| VS Code 1.80+ | 通过本地扩展在编辑器内播放 |
| `ffmpeg` 和 `ffprobe` | 抽取视频帧和音频 |
| `ffplay` | 音频播放 |
| Node.js / `npx` | 用 `@vscode/vsce` 打包 VS Code 扩展 |
| `rsvg-convert` | 可选的 `vsp score` 保真度评分 |

如果本机还没有 Cargo，先通过 [rustup](https://rustup.rs/) 安装 Rust。

macOS 安装系统工具：

```sh
brew install ffmpeg librsvg node
```

Ubuntu/Debian 安装系统工具：

```sh
sudo apt-get update
sudo apt-get install -y ffmpeg librsvg2-bin nodejs npm
```

拉取并构建 Rust 依赖：

```sh
cargo fetch
cargo build --release
```

运行生成器检查：

```sh
cargo check
cargo fmt --check
```

查看命令行参数：

```sh
./target/release/vsp generate --help
./target/release/vsp generate-video --help
./target/release/vsp recompute-themes --help
./target/release/vsp score --help
```

## 快速开始

### 生成视频

```sh
cargo build --release
./target/release/vsp generate-video --video path/to/video.mp4 --source-fps 24 --playback-fps 24 --cols 130
```

默认在 `dist/video` 输出如下结构：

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

`--source-fps` 控制从原视频抽帧的密度。`--playback-fps` 会写入 `manifest.json`，表示建议播放帧率；VS Code 播放器仍可通过 `vscodePlayer.fps` 覆盖，最高 60 FPS。音频同步按 `--source-fps` 和 `--playback-fps` 相同的情况设计。

### 在 VS Code 中播放视频

播放器扩展是一个本地 unpacked extension，位于 `extensions/vscode-player`。

通过 VSIX 安装到 VS Code stable：

```sh
cd extensions/vscode-player
npx --yes @vscode/vsce package --out /tmp/vscode-player.vsix --allow-missing-repository
code --install-extension /tmp/vscode-player.vsix --force
```

如果 macOS 上 `code` 不在 `PATH`，可以用：

```sh
"/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code" --install-extension /tmp/vscode-player.vsix --force
```

然后在 VS Code 中：

1. 执行 `Developer: Reload Window`。
2. 执行 `vscode-player: Select Frames Directory`。
3. 选择生成出来的 `dist/video` 目录。
4. 执行 `vscode-player: Play`。
5. 需要时使用 `vscode-player: Pause`、`Seek` 或 `Stop`。

## 保真度评分

`vsp score` 用来衡量生成帧和源视频帧的接近程度。它读取 `manifest.json`，用 `ffmpeg` 抽取对应源视频帧，用 `rsvg-convert` 渲染生成的 SVG 帧，然后写出和旧版评分器相同位置的输出：

- `score_report.json`：逐帧指标和汇总统计。
- `score_comparison.png`：采样帧的原图/生成图对比，并带分数条。

对 `dist/` 下的一个或多个生成视频目录评分：

```sh
./target/release/vsp score 格局
./target/release/vsp score 格局 举手之劳
./target/release/vsp score --all --samples 200
```

常用参数：

- `--samples N`：均匀采样 N 帧。默认评分全部帧。
- `--no-report`：不写 `score_report.json`。
- `--no-comparison`：不写 `score_comparison.png`。
- `--compare-picks N`：对比图展示的采样帧数。`0` 表示展示全部已评分帧。

## VS Code 播放器说明

`Seek` 支持输入帧号、秒数如 `3.5s`，或百分比如 `50%`。播放到最后一帧后不会自动循环。自然播放结束或执行 `Stop` 时，扩展会自动恢复之前的颜色设置。

当 `manifest.json` 包含 `audio` 字段时，`Play` 会用 `ffplay` 从当前帧对应的时间点播放生成出的音频文件。`Pause`、`Stop` 和 `Seek` 会停止音频；继续播放时会从当前帧重新启动音频。可以把 `vscodePlayer.playAudio` 设为 `false` 禁用音频；如果 `ffplay` 不在 `PATH`，可以设置 `vscodePlayer.ffplayPath`。

播放器使用自定义语言 `vscode-player`，TextMate grammar 为空，实际高亮由扩展提供的 semantic tokens provider 完成。VS Code 的 TextMate grammar 本质是正则匹配，所以播放时避开这条路径。生成出的帧会附带预计算 semantic token 数据；旧产物没有这个文件时，扩展才退回到 JavaScript 线性扫描。

`vscodePlayer.hidePlainTextDuringFrameUpdate` 默认开启。它会临时把 editor fallback foreground 设成当前帧背景色，直到 semantic token 颜色应用完成。预计算 token 会缩短这个间隔；如果 VS Code 仍然延迟应用颜色，关闭这个配置就是用短暂纯文本闪烁换掉黑屏帧。

播放器默认会预加载帧文本（`vscodePlayer.preloadFrames`），并在渲染跟不上 manifest FPS 时跳过落后的帧（`vscodePlayer.skipLateFrames`）。这样慢渲染不会把整段视频变成慢动作。

扩展还会给 `[vscode-player]` 这个语言贡献一组默认编辑器设置：`editor.fontSize: 8`、`editor.lineHeight: 8`、关闭 minimap、关闭行号。这些设置只影响播放器文档，不会影响 Command Palette，也不会影响你平时写代码的字号。

VS Code 会把 `editor.fontSize` 限制到最小 `6`。另外，`editor.lineHeight` 小于 `8` 时会被当作字号倍数，而不是像素值，所以调整播放器尺寸时要用 `8` 或更大的行高。

如果想调整播放器画面大小，只覆盖这个语言的设置即可：

```json
{
  "[vscode-player]": {
    "editor.fontSize": 8,
    "editor.lineHeight": 8
  }
}
```

## 参数调优

通用参数：

- `--mode original|matrix`：`original` 尽量还原源帧；`matrix` 会把源帧亮度和边缘转换成深绿色代码雨，并加入亮绿/近白高光。
- `--cols`：生成文件的正文文本列数。越大细节越多，但生成和播放越慢。
- `--syntax-colors`：使用的语法类别数量，最多 64。默认 `64`。
- `--palette`：语法类别分配前内部抽取的候选颜色数量，默认 `80`。
- `--html 0` 或 `--no-html`：跳过浏览器 HTML 预览。视频生成会在内部传入这个参数。
- `--dither 0` 或 `--no-dither`：关闭误差扩散 dithering。
- `--row-dither`：可选的同一行二次修正，默认 `0`，因为完整视频上通常第一阶段动态规划更稳。
- `--glyph-alpha-gain`：atlas glyph alpha 强度，默认 `0.8`。
- `--atlas-patch-weight`：控制高分辨率字形 mask 对选 token 的影响，默认 `1`。
- `--atlas-cache` / `--no-atlas-cache`：在磁盘缓存已栅格化的 atlas glyph mask。默认开启，避免每个视频帧 worker 反复栅格化同一批 token。
- `--atlas-cell-w`、`--atlas-cell-h`：atlas 子 cell 分辨率，默认分别是 `2` 和 `3`。
- `--color-sample-limit`：调色板聚类使用的前景采样上限，默认 `4096`。

视频参数：

- `--workers`：并行帧生成 worker 数，默认 `min(4, CPU cores - 1)`。
- `--max-frames`：测试时限制帧数。
- `--audio 0`：跳过源视频音轨抽取。
- `--theme-threshold`：越大，adaptive theme 切换越少。
- `--theme-min-interval`：普通 theme 切换的最小帧间隔，默认 `sourceFps * 4`。
- `--theme-confirm-frames`：确认 theme 切换需要连续观察的帧数。
- `--theme-hard-threshold`：用于硬切镜头的更高阈值。
- `--theme-background-threshold`：确认 adaptive theme 切换的 editor background 距离阈值。
- `--theme-background-hard-threshold`：用于更快硬切的 editor background 距离阈值。

只重算 theme keyframes，不重新生成全部帧：

```sh
./target/release/vsp recompute-themes --outdir dist/video --theme-threshold 55 --theme-min-interval 18
```

## 仓库结构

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

生成结果位于 `dist/`，不会提交到仓库。本地视频、截图和其他大文件也会被忽略。

## 开发

运行生成器检查：

```sh
cargo check
cargo fmt --check
```

如果修改播放器扩展，再额外运行：

```sh
node --check extensions/vscode-player/extension.js
```

如果修改 token 类别，需要同步更新：

- `src/main.rs` 里的 `syntax_categories`
- `extensions/vscode-player/syntaxes/vscode-player.tmLanguage.json`
- `src/main.rs` 里的 theme/category 匹配逻辑
- 行为变化对应的 README/README.zh-CN/AGENTS 文档

更多实现约束见 [CONTRIBUTING.zh-CN.md](CONTRIBUTING.zh-CN.md) 和 [AGENTS.md](AGENTS.md)。

## 署名

本项目使用 MIT 协议，你可以自由使用。如果你用 vscode-player 做了公开视频，欢迎注明来源。

```
视频使用 vscode-player 生成：https://github.com/Yriuns/vscode-player
```

## 许可证

MIT。见 [LICENSE](LICENSE)。

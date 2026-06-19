const fs = require("node:fs/promises");
const path = require("node:path");
const { spawn } = require("node:child_process");
const vscode = require("vscode");

let timer = null;
let playing = false;
let frameIndex = 0;
let busy = false;
let editor = null;
let manifest = null;
let manifestDir = null;
let frameCodeCache = new Map();
let frameSemanticTokenCache = new Map();
let activeSemanticTokensByDocument = new Map();
let preloadPromise = null;
let semanticTokensProviderDisposable = null;
const semanticTokensChangedEmitter = new vscode.EventEmitter();
let storedOriginalSettings = false;
let appliedThemeFrame = undefined;
let audioProcess = null;
let audioWarningShown = false;
let audioFpsWarningShown = false;
let extensionContext = null;
const MAX_PLAYBACK_FPS = 60;
const FRAME_TOKEN_CACHE_LIMIT = 48;
const SEMANTIC_TOKEN_COUNT = 64;
const ORIGINAL_SETTINGS_ACTIVE_KEY = "vscodePlayer.originalSettingsActive";
const SEMANTIC_TOKEN_TYPES = Array.from({ length: SEMANTIC_TOKEN_COUNT }, (_, index) => `vscodePlayer${index}`);
const SEMANTIC_TOKEN_LEGEND = new vscode.SemanticTokensLegend(SEMANTIC_TOKEN_TYPES, []);
const BLOCK_CHARS = new Set([... "█▓▒░▀▄▌▐"]);
const BLOCK_PREFIX_TYPES = new Map([
  ["", 0],
  ["\"", 1],
  ["#", 2],
  ["/", 3],
  ["-", 4],
  ["x", 5],
  ["+", 6],
  ["(", 7],
  ["A", 8],
  ["a", 9],
  [":", 10],
  ["T", 11],
  ["!", 12],
  ["$", 13],
  ["b", 14],
  ["j", 15],
  ["B", 16],
  ["M", 17],
  ["S", 18],
  ["q", 19],
]);
[
  "C", "D", "E", "G", "H", "K", "L", "N", "O", "P", "Q", "R", "U", "V", "W", "X", "Y", "Z", "c", "d",
  "F", "I", "J", "l", "e", "g", "h", "i", "o", "u", "w", "y", "z", "0", "1", "2", "3", "4", "5", "6",
  "7", "8", "9", "?",
].forEach((prefix, index) => {
  BLOCK_PREFIX_TYPES.set(prefix, index + 20);
});

async function readJson(file) {
  return JSON.parse(await fs.readFile(file, "utf8"));
}

async function selectFrames(context) {
  const selection = await vscode.window.showOpenDialog({
    canSelectFiles: false,
    canSelectFolders: true,
    canSelectMany: false,
    title: "Select generated dist/video directory",
  });
  if (!selection?.[0]) return undefined;

  const dir = selection[0].fsPath;
  await loadManifest(dir);
  await context.globalState.update("vscodePlayer.framesDir", dir);
  vscode.window.showInformationMessage(`vscode-player loaded ${manifest.frameCount} frames.`);
  return dir;
}

async function loadManifest(dir) {
  stopAudio();
  const manifestPath = path.join(dir, "manifest.json");
  manifest = await readJson(manifestPath);
  manifestDir = dir;
  frameIndex = 0;
  appliedThemeFrame = undefined;
  editor = null;
  frameCodeCache = new Map();
  frameSemanticTokenCache = new Map();
  activeSemanticTokensByDocument = new Map();
  preloadPromise = null;
  audioWarningShown = false;
  audioFpsWarningShown = false;
}

async function ensureManifest(context) {
  if (manifest) return;
  const saved = context.globalState.get("vscodePlayer.framesDir");
  if (saved) {
    try {
      await loadManifest(saved);
      return;
    } catch {
      await context.globalState.update("vscodePlayer.framesDir", undefined);
    }
  }
  await selectFrames(context);
}

async function rememberOriginalSettings(context) {
  if (storedOriginalSettings) return;
  const config = vscode.workspace.getConfiguration();
  await context.globalState.update("vscodePlayer.originalTokenColorCustomizations", config.get("editor.tokenColorCustomizations"));
  await context.globalState.update("vscodePlayer.originalSemanticTokenColorCustomizations", config.get("editor.semanticTokenColorCustomizations"));
  await context.globalState.update("vscodePlayer.originalWorkbenchColorCustomizations", config.get("workbench.colorCustomizations"));
  await context.globalState.update("vscodePlayer.originalSemanticHighlighting", config.get("editor.semanticHighlighting.enabled"));
  await context.globalState.update(ORIGINAL_SETTINGS_ACTIVE_KEY, true);
  storedOriginalSettings = true;
}

function semanticTokenColorCustomizations(theme) {
  const rules = {};
  for (let index = 0; index < SEMANTIC_TOKEN_TYPES.length; index += 1) {
    const foreground = theme.semanticTokenColors?.[SEMANTIC_TOKEN_TYPES[index]]
      || theme.tokenColors?.[index]?.settings?.foreground;
    if (foreground) rules[SEMANTIC_TOKEN_TYPES[index]] = foreground;
  }
  return {
    enabled: true,
    rules,
  };
}

async function applyFrameTheme(theme, options = {}) {
  const config = vscode.workspace.getConfiguration();
  const background = theme.colors?.["editor.background"];
  const colorCustomizations = {
    "editor.background": background,
    "editor.foreground": options.hidePlainText ? background : theme.colors?.["editor.foreground"],
  };

  await config.update("editor.semanticHighlighting.enabled", true, vscode.ConfigurationTarget.Global);
  await config.update("editor.semanticTokenColorCustomizations", semanticTokenColorCustomizations(theme), vscode.ConfigurationTarget.Global);
  await config.update("workbench.colorCustomizations", colorCustomizations, vscode.ConfigurationTarget.Global);
}

async function ensureEditor(initialCode) {
  if (editor && !editor.document.isClosed) return editor;
  const doc = await vscode.workspace.openTextDocument({
    content: initialCode,
    language: "vscode-player",
  });
  editor = await vscode.window.showTextDocument(doc, {
    preview: false,
    viewColumn: vscode.ViewColumn.One,
  });
  return editor;
}

function frameCodePath(index) {
  const frame = manifest.frames[index];
  const frameDir = path.join(manifestDir, frame.dir);
  return frame.code ? path.join(manifestDir, frame.code) : path.join(frameDir, "vscode-player.js");
}

function frameSemanticTokensPath(index) {
  const frame = manifest.frames[index];
  const frameDir = path.join(manifestDir, frame.dir);
  return frame.semanticTokens
    ? path.join(manifestDir, frame.semanticTokens)
    : path.join(frameDir, "vscode-player.semantic.bin");
}

async function readFrameCode(index) {
  const cached = frameCodeCache.get(index);
  if (cached !== undefined) return cached;
  const code = await fs.readFile(frameCodePath(index), "utf8");
  frameCodeCache.set(index, code);
  return code;
}

function preloadFrameCodes() {
  if (preloadPromise || !manifest) return preloadPromise;
  preloadPromise = (async () => {
    let next = 0;
    const workerCount = Math.min(8, manifest.frames.length);
    await Promise.all(Array.from({ length: workerCount }, async () => {
      while (next < manifest.frames.length) {
        const index = next;
        next += 1;
        if (!frameCodeCache.has(index)) {
          try {
            const code = await fs.readFile(frameCodePath(index), "utf8");
            frameCodeCache.set(index, code);
          } catch {
            // Playback can still load this frame on demand and report any real error.
          }
        }
        if (!frameSemanticTokenCache.has(index)) {
          try {
            await readFrameSemanticTokens(index);
          } catch {
            // Missing precomputed tokens fall back to on-demand document scanning.
          }
        }
      }
    }));
  })();
  return preloadPromise;
}

function pushSemanticTokensForLine(builder, lineIndex, text) {
  if (lineIndex === 0 && text.startsWith("/* ")) {
    builder.push(lineIndex, 0, text.length, 2, 0);
    return;
  }

  for (let column = 0; column < text.length;) {
    const char = text[column];
    if (char === " ") {
      column += 1;
      continue;
    }

    if (BLOCK_CHARS.has(char)) {
      let end = column + 1;
      while (end < text.length && BLOCK_CHARS.has(text[end])) end += 1;
      builder.push(lineIndex, column, end - column, 0, 0);
      column = end;
      continue;
    }

    const next = text[column + 1];
    const tokenType = BLOCK_CHARS.has(next) ? BLOCK_PREFIX_TYPES.get(char) : undefined;
    if (tokenType !== undefined) {
      let end = column + 2;
      while (end < text.length && BLOCK_CHARS.has(text[end])) end += 1;
      builder.push(lineIndex, column, end - column, tokenType, 0);
      column = end;
      continue;
    }

    column += 1;
  }
}

function buildSemanticTokensFromText(text) {
  const builder = new vscode.SemanticTokensBuilder(SEMANTIC_TOKEN_LEGEND);
  const lines = text.split(/\r?\n/);
  if (lines[lines.length - 1] === "") lines.pop();
  for (let lineIndex = 0; lineIndex < lines.length; lineIndex += 1) {
    pushSemanticTokensForLine(builder, lineIndex, lines[lineIndex]);
  }
  return builder.build();
}

function buildSemanticTokensFromDocument(document) {
  const builder = new vscode.SemanticTokensBuilder(SEMANTIC_TOKEN_LEGEND);
  for (let lineIndex = 0; lineIndex < document.lineCount; lineIndex += 1) {
    pushSemanticTokensForLine(builder, lineIndex, document.lineAt(lineIndex).text);
  }
  return builder.build();
}

function cachedFrameSemanticTokens(index) {
  const cached = frameSemanticTokenCache.get(index);
  if (cached) {
    frameSemanticTokenCache.delete(index);
    frameSemanticTokenCache.set(index, cached);
    return cached;
  }
  return undefined;
}

function cacheFrameSemanticTokens(index, tokens) {
  frameSemanticTokenCache.delete(index);
  frameSemanticTokenCache.set(index, tokens);
  while (frameSemanticTokenCache.size > FRAME_TOKEN_CACHE_LIMIT) {
    const oldest = frameSemanticTokenCache.keys().next().value;
    frameSemanticTokenCache.delete(oldest);
  }
  return tokens;
}

function frameSemanticTokens(index, code) {
  return cachedFrameSemanticTokens(index)
    || cacheFrameSemanticTokens(index, buildSemanticTokensFromText(code));
}

async function readFrameSemanticTokens(index) {
  const cached = cachedFrameSemanticTokens(index);
  if (cached) return cached;

  try {
    const buffer = await fs.readFile(frameSemanticTokensPath(index));
    if (buffer.byteLength > 0 && buffer.byteLength % 4 === 0) {
      const data = new Uint32Array(buffer.byteLength / 4);
      for (let offset = 0; offset < buffer.byteLength; offset += 4) {
        data[offset / 4] = buffer.readUInt32LE(offset);
      }
      return cacheFrameSemanticTokens(index, new vscode.SemanticTokens(data));
    }
  } catch {
    // Older generated frame directories do not include precomputed tokens.
  }

  const code = await readFrameCode(index);
  return frameSemanticTokens(index, code);
}

async function replaceDocumentText(textEditor, content) {
  const doc = textEditor.document;
  const fullRange = new vscode.Range(
    doc.positionAt(0),
    doc.positionAt(doc.getText().length),
  );
  await textEditor.edit((edit) => {
    edit.replace(fullRange, content);
  }, {
    undoStopBefore: false,
    undoStopAfter: false,
  });
}

async function showFrameByEditing(index) {
  const [code, tokens] = await Promise.all([
    readFrameCode(index),
    readFrameSemanticTokens(index),
  ]);
  const textEditor = await ensureEditor(code);
  const uri = textEditor.document.uri.toString();
  activeSemanticTokensByDocument.set(uri, {
    version: textEditor.document.version + 1,
    tokens,
  });
  await replaceDocumentText(textEditor, code);
  activeSemanticTokensByDocument.set(uri, {
    version: textEditor.document.version,
    tokens,
  });
  semanticTokensChangedEmitter.fire();
}

function themeForFrame(index) {
  let current = manifest.themeKeyframes?.[0] || {
    frame: 0,
    theme: manifest.frames[0].theme,
  };
  for (const keyframe of manifest.themeKeyframes || []) {
    if (keyframe.frame > index) break;
    current = keyframe;
  }
  return current;
}

function themeDecision(index) {
  const keyframe = themeForFrame(index);
  return {
    applyTheme: appliedThemeFrame !== keyframe.frame,
    themeFrame: keyframe.frame,
    themePath: keyframe.theme,
  };
}

function playbackOptions() {
  const config = vscode.workspace.getConfiguration();
  const configuredFps = config.get("vscodePlayer.fps", 0);
  const manifestFps = manifest.playbackFps || manifest.fps || 6;
  const fps = Math.max(1, Math.min(MAX_PLAYBACK_FPS, Number(configuredFps) || manifestFps));
  const hidePlainText = config.get("vscodePlayer.hidePlainTextDuringFrameUpdate", true);
  const preloadFrames = config.get("vscodePlayer.preloadFrames", true);
  const skipLateFrames = config.get("vscodePlayer.skipLateFrames", true);
  const playAudio = config.get("vscodePlayer.playAudio", true);
  const ffplayPath = config.get("vscodePlayer.ffplayPath", "/opt/homebrew/bin/ffplay");
  return {
    fps,
    intervalMs: Math.round(1000 / fps),
    hidePlainText,
    preloadFrames,
    skipLateFrames,
    playAudio,
    ffplayPath,
  };
}

async function renderFrame(context, index, options) {
  frameIndex = Math.max(0, Math.min(index, manifest.frames.length - 1));
  const decision = themeDecision(frameIndex);

  await rememberOriginalSettings(context);
  if (decision.applyTheme) {
    const theme = await readJson(path.join(manifestDir, decision.themePath));
    await applyFrameTheme(theme, {
      hidePlainText: options.hidePlainText,
    });
  }

  await showFrameByEditing(frameIndex);

  if (decision.applyTheme) appliedThemeFrame = decision.themeFrame;
}

function clearPlaybackTimer() {
  if (timer) {
    clearTimeout(timer);
    timer = null;
  }
}

function audioPath() {
  if (!manifest?.audio) return undefined;
  return path.isAbsolute(manifest.audio) ? manifest.audio : path.join(manifestDir, manifest.audio);
}

function audioSecondsForFrame(index) {
  const fps = Number(manifest?.sourceFps) || Number(manifest?.playbackFps) || Number(manifest?.fps) || 6;
  return Math.max(0, index) / Math.max(1, fps);
}

function stopAudio() {
  if (!audioProcess) return;
  const processToStop = audioProcess;
  audioProcess = null;
  processToStop.kill();
}

function warnIfAudioMayDrift(options) {
  if (audioFpsWarningShown || !manifest?.audio) return;
  const sourceFps = Number(manifest.sourceFps) || options.fps;
  if (Math.abs(sourceFps - options.fps) <= 0.001) return;
  audioFpsWarningShown = true;
  vscode.window.showWarningMessage(
    `vscode-player audio sync is approximate because sourceFps (${sourceFps}) differs from playback FPS (${options.fps}).`,
  );
}

function startAudio(index, options) {
  stopAudio();
  if (!options.playAudio) return;
  const file = audioPath();
  if (!file) return;

  warnIfAudioMayDrift(options);
  const processToPlay = spawn(options.ffplayPath || "ffplay", [
    "-nodisp",
    "-vn",
    "-autoexit",
    "-loglevel",
    "error",
    "-ss",
    audioSecondsForFrame(index).toFixed(3),
    file,
  ], {
    stdio: "ignore",
  });
  audioProcess = processToPlay;

  processToPlay.once("error", (error) => {
    if (audioProcess === processToPlay) audioProcess = null;
    if (!audioWarningShown) {
      audioWarningShown = true;
      vscode.window.showWarningMessage(`vscode-player audio disabled: ${error.message} ${options.ffplayPath}`);
    }
  });
  processToPlay.once("exit", (code, signal) => {
    if (audioProcess === processToPlay) audioProcess = null;
    if (code && !signal && playing && !audioWarningShown) {
      audioWarningShown = true;
      vscode.window.showWarningMessage(`vscode-player audio stopped: ffplay exited with code ${code}.`);
    }
  });
}

async function play(context) {
  await ensureManifest(context);
  if (!manifest) return;
  clearPlaybackTimer();
  stopAudio();

  const options = playbackOptions();
  const { fps, intervalMs } = options;
  if (frameIndex >= manifest.frames.length - 1) frameIndex = 0;

  playing = true;
  if (options.preloadFrames) void preloadFrameCodes();
  try {
    await renderFrame(context, frameIndex, options);
    startAudio(frameIndex, options);
  } catch (error) {
    vscode.window.showErrorMessage(`vscode-player stopped: ${error.message}`);
    await finishPlayback(context, { restoreColors: true });
    return;
  }

  const startFrame = frameIndex;
  const startTime = Date.now();

  const scheduleNext = (delay = intervalMs) => {
    timer = setTimeout(tick, delay);
  };

  const tick = async () => {
    if (!playing || busy) return;
    busy = true;
    try {
      const elapsed = Date.now() - startTime;
      const timeTarget = startFrame + Math.floor(elapsed / intervalMs);
      const targetIndex = options.skipLateFrames
        ? Math.max(frameIndex + 1, timeTarget)
        : frameIndex + 1;

      if (targetIndex >= manifest.frames.length) {
        const restored = await finishPlayback(context, { restoreColors: true });
        vscode.window.showInformationMessage(
          restored
            ? "vscode-player reached the end and restored previous color settings."
            : "vscode-player reached the end.",
        );
        return;
      }
      await renderFrame(context, targetIndex, options);
    } catch (error) {
      vscode.window.showErrorMessage(`vscode-player stopped: ${error.message}`);
      await finishPlayback(context, { restoreColors: true });
    } finally {
      busy = false;
      if (playing) {
        const nextDue = startTime + (frameIndex + 1 - startFrame) * intervalMs;
        scheduleNext(options.skipLateFrames ? Math.max(0, nextDue - Date.now()) : intervalMs);
      }
    }
  };

  scheduleNext();

  vscode.window.showInformationMessage(`vscode-player playing ${manifest.frames.length} frames at ${fps} FPS.`);
}

function pause() {
  playing = false;
  clearPlaybackTimer();
  stopAudio();
}

function stop(options = {}) {
  pause();
  if (options.reset) frameIndex = 0;
}

async function finishPlayback(context, options = {}) {
  stop({ reset: options.reset });
  if (options.restoreColors) return restoreColors(context);
  return false;
}

function parseSeekInput(input) {
  const text = input.trim().toLowerCase();
  if (!text) return undefined;

  if (text.endsWith("%")) {
    const percent = Number(text.slice(0, -1));
    if (!Number.isFinite(percent)) return undefined;
    return Math.round((manifest.frames.length - 1) * Math.max(0, Math.min(100, percent)) / 100);
  }

  if (text.endsWith("s")) {
    const seconds = Number(text.slice(0, -1));
    if (!Number.isFinite(seconds)) return undefined;
    const fps = manifest.playbackFps || manifest.fps || 6;
    return Math.round(seconds * fps);
  }

  const frame = Number(text);
  if (!Number.isFinite(frame)) return undefined;
  return Math.round(frame);
}

async function seek(context) {
  await ensureManifest(context);
  if (!manifest) return;

  pause();
  const fps = manifest.playbackFps || manifest.fps || 6;
  const duration = ((manifest.frames.length - 1) / fps).toFixed(2);
  const input = await vscode.window.showInputBox({
    title: "Seek vscode-player Frame",
    prompt: `Enter frame index, seconds like 3.5s, or percent like 50%. Range: 0-${manifest.frames.length - 1}, duration ${duration}s.`,
    value: String(frameIndex),
  });
  if (input === undefined) return;

  const target = parseSeekInput(input);
  if (target === undefined) {
    vscode.window.showErrorMessage("vscode-player seek value must be a frame number, seconds like 3.5s, or percent like 50%.");
    return;
  }

  try {
    await renderFrame(context, target, playbackOptions());
    vscode.window.showInformationMessage(`vscode-player frame ${frameIndex + 1}/${manifest.frames.length}.`);
  } catch (error) {
    vscode.window.showErrorMessage(`vscode-player seek failed: ${error.message}`);
    await finishPlayback(context, { restoreColors: true });
  }
}

async function restoreColors(context) {
  if (!context) return false;
  const hasOriginalSettings = storedOriginalSettings || context.globalState.get(ORIGINAL_SETTINGS_ACTIVE_KEY);
  if (!hasOriginalSettings) {
    appliedThemeFrame = undefined;
    return false;
  }

  const config = vscode.workspace.getConfiguration();
  await config.update(
    "editor.tokenColorCustomizations",
    context.globalState.get("vscodePlayer.originalTokenColorCustomizations"),
    vscode.ConfigurationTarget.Global,
  );
  await config.update(
    "editor.semanticTokenColorCustomizations",
    context.globalState.get("vscodePlayer.originalSemanticTokenColorCustomizations"),
    vscode.ConfigurationTarget.Global,
  );
  await config.update(
    "workbench.colorCustomizations",
    context.globalState.get("vscodePlayer.originalWorkbenchColorCustomizations"),
    vscode.ConfigurationTarget.Global,
  );
  await config.update(
    "editor.semanticHighlighting.enabled",
    context.globalState.get("vscodePlayer.originalSemanticHighlighting"),
    vscode.ConfigurationTarget.Global,
  );
  storedOriginalSettings = false;
  appliedThemeFrame = undefined;
  await context.globalState.update(ORIGINAL_SETTINGS_ACTIVE_KEY, false);
  return true;
}

function activate(context) {
  extensionContext = context;
  semanticTokensProviderDisposable = vscode.languages.registerDocumentSemanticTokensProvider(
    { language: "vscode-player" },
    {
      onDidChangeSemanticTokens: semanticTokensChangedEmitter.event,
      provideDocumentSemanticTokens(document) {
        const cached = activeSemanticTokensByDocument.get(document.uri.toString());
        if (cached?.version === document.version) return cached.tokens;
        return buildSemanticTokensFromDocument(document);
      },
    },
    SEMANTIC_TOKEN_LEGEND,
  );

  context.subscriptions.push(
    semanticTokensChangedEmitter,
    semanticTokensProviderDisposable,
    vscode.commands.registerCommand("vscodePlayer.selectFrames", () => selectFrames(context)),
    vscode.commands.registerCommand("vscodePlayer.play", () => play(context)),
    vscode.commands.registerCommand("vscodePlayer.pause", () => {
      pause();
      vscode.window.showInformationMessage(`vscode-player paused at frame ${frameIndex + 1}.`);
    }),
    vscode.commands.registerCommand("vscodePlayer.stop", async () => {
      const restored = await finishPlayback(context, { reset: true, restoreColors: true });
      vscode.window.showInformationMessage(
        restored
          ? "vscode-player stopped and restored previous color settings."
          : "vscode-player stopped.",
      );
    }),
    vscode.commands.registerCommand("vscodePlayer.seek", () => seek(context)),
    vscode.commands.registerCommand("vscodePlayer.openTestDocument", async () => {
      const doc = await vscode.workspace.openTextDocument({
        content: "0123456789 #%%@@@ ///||| ---___ xmwnuvr +=*<> ()[]{} AHKNYZ aceos ::;; TILFJ !? $^~\n",
        language: "vscode-player",
      });
      await vscode.window.showTextDocument(doc, {
        preview: false,
        viewColumn: vscode.ViewColumn.One,
      });
      vscode.window.showInformationMessage(`Opened test document as language: ${doc.languageId}`);
    }),
  );
}

async function deactivate() {
  await finishPlayback(extensionContext, { restoreColors: true });
}

module.exports = {
  activate,
  deactivate,
};

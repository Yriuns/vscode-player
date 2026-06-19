use anyhow::{anyhow, bail, Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use image::{imageops::FilterType, DynamicImage, GenericImageView, ImageFormat, RgbImage};
use rayon::prelude::*;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
use std::time::{SystemTime, UNIX_EPOCH};

const CHAR_ASPECT: f64 = 0.60;
const EDITOR_FONT_SIZE: f64 = 8.0;
const EDITOR_LINE_HEIGHT: f64 = 8.0;
const LINE_HEIGHT: f64 = EDITOR_LINE_HEIGHT / EDITOR_FONT_SIZE;
const FONT_WEIGHT: u32 = 760;
const CODE_FILE_NAME: &str = "vscode-player.vscode-player";
fn atlas_cache_dir() -> PathBuf {
    std::env::temp_dir().join("vscode-player-rust-atlas-cache-v1")
}
const BLOCK_SHADES: [&str; 8] = ["█", "▓", "▒", "░", "▀", "▄", "▌", "▐"];
const HEADER: &str = "/* vscode-player generated from the source image. */";
const MATRIX_BACKGROUND: [f64; 3] = [0.0, 8.0, 3.0];

#[derive(Parser)]
#[command(
    name = "vsp",
    version,
    about = "Generate vscode-player image/video outputs."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Generate(GenerateArgs),
    GenerateVideo(VideoArgs),
    RecomputeThemes(RecomputeArgs),
    Score(ScoreArgs),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum RenderMode {
    Original,
    Matrix,
}

impl RenderMode {
    fn as_str(self) -> &'static str {
        match self {
            RenderMode::Original => "original",
            RenderMode::Matrix => "matrix",
        }
    }
}

#[derive(Parser, Clone)]
struct GenerateArgs {
    #[arg(long)]
    input: PathBuf,
    #[arg(long, default_value = "dist")]
    outdir: PathBuf,
    #[arg(long, value_enum, default_value = "original")]
    mode: RenderMode,
    #[arg(long)]
    theme_input: Option<PathBuf>,
    #[arg(long)]
    theme_input_label: Option<String>,
    #[arg(long, default_value_t = 128)]
    cols: usize,
    #[arg(long, default_value_t = 64)]
    syntax_colors: usize,
    #[arg(long, default_value = "1")]
    dither: String,
    #[arg(long, default_value = "1")]
    html: String,
    #[arg(long, default_value = "1")]
    preview: String,
    #[arg(long, default_value = "1")]
    extension: String,
    #[arg(long, default_value = "0")]
    theme_only: String,
    #[arg(long, default_value_t = 4096)]
    color_sample_limit: usize,
    #[arg(long, default_value_t = 0.0)]
    row_dither: f64,
    #[arg(long, default_value_t = 0.8)]
    glyph_alpha_gain: f64,
    #[arg(long, default_value = "1")]
    atlas_cache: String,
    #[arg(long, default_value_t = 1.0)]
    atlas_patch_weight: f64,
    #[arg(long, default_value_t = 2)]
    atlas_cell_w: usize,
    #[arg(long, default_value_t = 3)]
    atlas_cell_h: usize,
    #[arg(long, default_value_t = 80)]
    palette: usize,
}

#[derive(Parser, Clone)]
struct VideoArgs {
    #[arg(long)]
    video: PathBuf,
    #[arg(long, default_value = "dist/video")]
    outdir: PathBuf,
    #[arg(long, value_enum, default_value = "original")]
    mode: RenderMode,
    #[arg(long, alias = "fps", default_value_t = 6.0)]
    source_fps: f64,
    #[arg(long)]
    playback_fps: Option<f64>,
    #[arg(long, default_value = "1")]
    audio: String,
    #[arg(long, default_value_t = 0)]
    max_frames: usize,
    #[arg(long, default_value_t = 128)]
    cols: usize,
    #[arg(long, default_value_t = 64)]
    syntax_colors: usize,
    #[arg(long, default_value_t = 80)]
    palette: usize,
    #[arg(long, default_value = "1")]
    dither: String,
    #[arg(long, default_value_t = 0.8)]
    glyph_alpha_gain: f64,
    #[arg(long, default_value = "1")]
    atlas_cache: String,
    #[arg(long, default_value_t = 1.0)]
    atlas_patch_weight: f64,
    #[arg(long, default_value_t = 2)]
    atlas_cell_w: usize,
    #[arg(long, default_value_t = 3)]
    atlas_cell_h: usize,
    #[arg(long, default_value_t = 42.0)]
    theme_threshold: f64,
    #[arg(long)]
    theme_min_interval: Option<usize>,
    #[arg(long)]
    theme_confirm_frames: Option<usize>,
    #[arg(long)]
    theme_hard_threshold: Option<f64>,
    #[arg(long)]
    theme_background_threshold: Option<f64>,
    #[arg(long)]
    theme_background_hard_threshold: Option<f64>,
    #[arg(long)]
    workers: Option<usize>,
}

#[derive(Parser, Clone)]
struct RecomputeArgs {
    #[arg(long, default_value = "dist/video")]
    outdir: PathBuf,
    #[arg(long, default_value_t = 42.0)]
    theme_threshold: f64,
    #[arg(long)]
    theme_min_interval: Option<usize>,
    #[arg(long)]
    theme_confirm_frames: Option<usize>,
    #[arg(long)]
    theme_hard_threshold: Option<f64>,
    #[arg(long)]
    theme_background_threshold: Option<f64>,
    #[arg(long)]
    theme_background_hard_threshold: Option<f64>,
}

#[derive(Parser, Clone)]
struct ScoreArgs {
    #[arg(value_name = "NAME")]
    names: Vec<String>,
    #[arg(long)]
    all: bool,
    #[arg(long)]
    samples: Option<usize>,
    #[arg(long)]
    no_report: bool,
    #[arg(long)]
    no_comparison: bool,
    #[arg(long, default_value_t = 20)]
    compare_picks: usize,
    #[arg(long, default_value = "dist")]
    dist: PathBuf,
    #[arg(long, default_value_t = 8)]
    workers: usize,
}

#[derive(Clone)]
struct Options {
    cols: usize,
    syntax_colors: usize,
    palette_size: usize,
    mode: RenderMode,
    use_dither: bool,
    write_html: bool,
    write_preview: bool,
    write_extension: bool,
    theme_only: bool,
    quiet: bool,
    color_sample_limit: usize,
    row_dither: f64,
    glyph_alpha_gain: f64,
    use_atlas_cache: bool,
    atlas_patch_weight: f64,
    atlas_cell_w: usize,
    atlas_cell_h: usize,
}

#[derive(Clone)]
struct Category {
    id: String,
    label: String,
    scope: String,
    prefix: String,
}

#[derive(Clone, Copy, Debug, Default)]
struct Lab {
    l: f64,
    a: f64,
    b: f64,
}

#[derive(Clone)]
struct ColorRecord {
    rgb: [f64; 3],
    lab: Lab,
    luma: f64,
    chroma: f64,
    weight: f64,
}

#[derive(Clone)]
struct Atlas {
    alphas: Vec<f64>,
    ink: f64,
    mask: Vec<f64>,
    mask_width: usize,
    mask_height: usize,
}

#[derive(Clone)]
struct Entry {
    token: String,
    category: Option<usize>,
    category_id: String,
    alpha: f64,
    ink: f64,
    width: usize,
    direction: &'static str,
    direction_code: u8,
    predicted: [f64; 3],
    predicted_chars: Vec<[f64; 3]>,
    predicted_char_labs: Vec<Lab>,
    mask_width: usize,
    mask_height: usize,
    predicted_mask_labs: Vec<Lab>,
}

#[derive(Clone)]
struct Cell {
    entry: usize,
}

#[derive(Clone)]
struct FrameRecord {
    index: usize,
    raw_frame: Option<String>,
    frame_name: Option<String>,
    dir: String,
    code: String,
    semantic_tokens: String,
    theme: String,
    palette: String,
    theme_frame: usize,
}

#[derive(Clone)]
struct Keyframe {
    frame: usize,
    theme: String,
}

#[derive(Clone)]
struct RenderResult {
    theme: Value,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Generate(args) => generate_command(args),
        Commands::GenerateVideo(args) => generate_video_command(args),
        Commands::RecomputeThemes(args) => recompute_themes_command(args),
        Commands::Score(args) => score_command(args),
    }
}

fn bool_option(value: &str) -> bool {
    !matches!(
        value.to_ascii_lowercase().as_str(),
        "0" | "false" | "no" | "off"
    )
}

fn options_from_generate(args: &GenerateArgs) -> Options {
    Options {
        cols: args.cols,
        syntax_colors: args.syntax_colors,
        palette_size: args.palette,
        mode: args.mode,
        use_dither: bool_option(&args.dither),
        write_html: bool_option(&args.html),
        write_preview: bool_option(&args.preview),
        write_extension: bool_option(&args.extension),
        theme_only: bool_option(&args.theme_only),
        quiet: false,
        color_sample_limit: args.color_sample_limit,
        row_dither: args.row_dither,
        glyph_alpha_gain: args.glyph_alpha_gain,
        use_atlas_cache: bool_option(&args.atlas_cache),
        atlas_patch_weight: args.atlas_patch_weight.clamp(0.0, 1.0),
        atlas_cell_w: args.atlas_cell_w.max(1),
        atlas_cell_h: args.atlas_cell_h.max(1),
    }
}

fn options_from_video(args: &VideoArgs) -> Options {
    Options {
        cols: args.cols,
        syntax_colors: args.syntax_colors,
        palette_size: args.palette,
        mode: args.mode,
        use_dither: bool_option(&args.dither),
        write_html: false,
        write_preview: false,
        write_extension: false,
        theme_only: false,
        quiet: true,
        color_sample_limit: 4096,
        row_dither: 0.0,
        glyph_alpha_gain: args.glyph_alpha_gain,
        use_atlas_cache: bool_option(&args.atlas_cache),
        atlas_patch_weight: args.atlas_patch_weight.clamp(0.0, 1.0),
        atlas_cell_w: args.atlas_cell_w.max(1),
        atlas_cell_h: args.atlas_cell_h.max(1),
    }
}

fn generate_command(args: GenerateArgs) -> Result<()> {
    let options = options_from_generate(&args);
    let categories = syntax_categories(options.syntax_colors);
    let atlas = precompute_atlas(&categories, &options)?;
    let theme_input = match &args.theme_input {
        Some(path) => Some(read_json(path)?),
        None => None,
    };
    fs::create_dir_all(&args.outdir)?;
    generate_frame(
        &args.input,
        &args.outdir,
        &options,
        &categories,
        &atlas,
        theme_input.as_ref(),
        args.theme_input_label
            .as_deref()
            .or_else(|| args.theme_input.as_ref().and_then(|p| p.to_str())),
    )?;
    Ok(())
}

fn generate_video_command(args: VideoArgs) -> Result<()> {
    let source_fps = args.source_fps;
    let playback_fps = args.playback_fps.unwrap_or(source_fps);
    let options = options_from_video(&args);
    let categories = syntax_categories(options.syntax_colors);
    let atlas = precompute_atlas(&categories, &options)?;
    let workers = args.workers.unwrap_or_else(|| (num_cpus::get() + 4).max(1));
    rayon::ThreadPoolBuilder::new()
        .num_threads(workers)
        .build_global()
        .ok();

    let out_dir = args.outdir;
    let raw_frames_dir = out_dir.join("_raw_frames");
    let frames_dir = out_dir.join("frames");
    let _ = fs::remove_dir_all(&out_dir);
    fs::create_dir_all(&raw_frames_dir)?;
    fs::create_dir_all(&frames_dir)?;
    let audio = if bool_option(&args.audio) {
        extract_audio(&args.video, &out_dir)?
    } else {
        None
    };

    let mut vf = format!("fps={source_fps}");
    if args.max_frames > 0 {
        vf.push_str(&format!(",select=lte(n\\,{})", args.max_frames - 1));
    }
    run_cmd(
        "ffmpeg",
        &[
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-i",
            path_str(&args.video)?,
            "-vf",
            &vf,
            path_str(&raw_frames_dir.join("frame_%06d.png"))?,
        ],
    )?;

    let mut raw_frames = fs::read_dir(&raw_frames_dir)?
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            name.ends_with(".png").then_some(name)
        })
        .collect::<Vec<_>>();
    raw_frames.sort();

    let mut frame_records = raw_frames
        .iter()
        .enumerate()
        .map(|(i, raw)| {
            let frame_name = format!("{i:06}");
            FrameRecord {
                index: i,
                raw_frame: Some(raw.clone()),
                frame_name: Some(frame_name.clone()),
                dir: format!("frames/{frame_name}"),
                code: format!("frames/{frame_name}/{CODE_FILE_NAME}"),
                semantic_tokens: format!("frames/{frame_name}/vscode-player.semantic.bin"),
                theme: format!("frames/{frame_name}/vscode-player-theme.json"),
                palette: format!("frames/{frame_name}/palette.txt"),
                theme_frame: 0,
            }
        })
        .collect::<Vec<_>>();

    let candidate_themes =
        run_frame_pool("Preparing frame themes", &frame_records, workers, |frame| {
            let raw = raw_frames_dir.join(frame.raw_frame.as_ref().unwrap());
            let frame_out = frames_dir.join(frame.frame_name.as_ref().unwrap());
            fs::create_dir_all(&frame_out)?;
            let mut local_options = options.clone();
            local_options.theme_only = true;
            generate_frame(
                &raw,
                &frame_out,
                &local_options,
                &categories,
                &atlas,
                None,
                None,
            )
            .map(|result| result.theme)
        })?;

    let vectors = candidate_themes
        .iter()
        .map(theme_vector)
        .collect::<Vec<_>>();
    let theme_keyframes = compute_theme_keyframes(
        &mut frame_records,
        &vectors,
        ThemeOptions {
            threshold: args.theme_threshold,
            min_interval: args
                .theme_min_interval
                .unwrap_or_else(|| (source_fps * 4.0).round().max(1.0) as usize),
            confirm_frames: args
                .theme_confirm_frames
                .unwrap_or_else(|| (source_fps * 0.5).round().max(2.0) as usize),
            hard_threshold: args
                .theme_hard_threshold
                .unwrap_or(args.theme_threshold * 2.2),
            background_threshold: args
                .theme_background_threshold
                .unwrap_or(args.theme_threshold * 0.9),
            background_hard_threshold: args
                .theme_background_hard_threshold
                .unwrap_or(args.theme_threshold * 1.6),
        },
    );

    let mut segment_themes = HashMap::new();
    for (index, keyframe) in theme_keyframes.iter().enumerate() {
        let segment_theme = if options.mode == RenderMode::Matrix {
            candidate_themes
                .get(keyframe.frame)
                .cloned()
                .context("matrix keyframe theme missing")?
        } else {
            synthesize_segment_theme(
                &candidate_themes,
                &frame_records,
                keyframe,
                theme_keyframes.get(index + 1),
            )?
        };
        segment_themes.insert(keyframe.frame, segment_theme.clone());
        let theme_path = out_dir.join(&keyframe.theme);
        fs::write(
            theme_path,
            format!("{}\n", serde_json::to_string_pretty(&segment_theme)?),
        )?;
    }

    run_frame_pool("Retargeting frames", &frame_records, workers, |frame| {
        let raw = raw_frames_dir.join(frame.raw_frame.as_ref().unwrap());
        let frame_out = frames_dir.join(frame.frame_name.as_ref().unwrap());
        let theme = segment_themes
            .get(&frame.theme_frame)
            .ok_or_else(|| anyhow!("missing segment theme {}", frame.theme_frame))?;
        let label = frame_records[frame.theme_frame].theme.as_str();
        generate_frame(
            &raw,
            &frame_out,
            &options,
            &categories,
            &atlas,
            Some(theme),
            Some(label),
        )
        .map(|result| result.theme)
    })?;

    for frame in &mut frame_records {
        frame.raw_frame = None;
        frame.frame_name = None;
    }

    let manifest_frames = frame_records
        .iter()
        .map(frame_record_json)
        .collect::<Vec<_>>();
    let manifest_keyframes = theme_keyframes
        .iter()
        .map(|kf| json!({ "frame": kf.frame, "theme": kf.theme }))
        .collect::<Vec<_>>();
    let source_path = args
        .video
        .canonicalize()
        .unwrap_or_else(|_| args.video.clone());
    let mut manifest = json!({
        "source": source_path.to_string_lossy(),
        "sourceFps": source_fps,
        "playbackFps": playback_fps,
        "fps": playback_fps,
        "mode": options.mode.as_str(),
        "frameCount": frame_records.len(),
        "cols": options.cols,
        "syntaxColors": options.syntax_colors,
        "glyphAlphaGain": options.glyph_alpha_gain,
        "atlasPatchWeight": options.atlas_patch_weight,
        "atlasCellW": options.atlas_cell_w,
        "atlasCellH": options.atlas_cell_h,
        "themeThreshold": args.theme_threshold,
        "themeMinInterval": args.theme_min_interval.unwrap_or_else(|| (source_fps * 4.0).round().max(1.0) as usize),
        "themeConfirmFrames": args.theme_confirm_frames.unwrap_or_else(|| (source_fps * 0.5).round().max(2.0) as usize),
        "themeHardThreshold": args.theme_hard_threshold.unwrap_or(args.theme_threshold * 2.2),
        "themeBackgroundThreshold": args.theme_background_threshold.unwrap_or(args.theme_threshold * 0.9),
        "themeBackgroundHardThreshold": args.theme_background_hard_threshold.unwrap_or(args.theme_threshold * 1.6),
        "themeKeyframes": manifest_keyframes,
        "frames": manifest_frames,
    });
    if let Some(audio) = audio {
        manifest["audio"] = Value::String(audio);
        manifest["audioExtractedFrom"] = Value::String("source".to_string());
    }
    fs::write(
        out_dir.join("manifest.json"),
        format!("{}\n", serde_json::to_string_pretty(&manifest)?),
    )?;
    let _ = fs::remove_dir_all(&raw_frames_dir);

    println!("Wrote {}", out_dir.join("manifest.json").display());
    println!("Frames: {}", frame_records.len());
    println!("Theme keyframes: {}", theme_keyframes.len());
    Ok(())
}

fn extract_audio(video: &Path, out_dir: &Path) -> Result<Option<String>> {
    if !source_has_audio(video) {
        return Ok(None);
    }

    let copy_rel = "audio.mka";
    let copy_path = out_dir.join(copy_rel);
    let copy_status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-i",
            path_str(video)?,
            "-map",
            "0:a:0?",
            "-vn",
            "-c:a",
            "copy",
            path_str(&copy_path)?,
        ])
        .status()
        .with_context(|| format!("extract audio from {}", video.display()))?;
    if copy_status.success() && file_nonempty(&copy_path) {
        return Ok(Some(copy_rel.to_string()));
    }
    let _ = fs::remove_file(&copy_path);

    let encoded_rel = "audio.m4a";
    let encoded_path = out_dir.join(encoded_rel);
    let encoded_status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-i",
            path_str(video)?,
            "-map",
            "0:a:0?",
            "-vn",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            path_str(&encoded_path)?,
        ])
        .status()
        .with_context(|| format!("encode audio from {}", video.display()))?;
    if encoded_status.success() && file_nonempty(&encoded_path) {
        return Ok(Some(encoded_rel.to_string()));
    }
    let _ = fs::remove_file(&encoded_path);
    Ok(None)
}

fn source_has_audio(video: &Path) -> bool {
    let Ok(output) = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=index",
            "-of",
            "csv=p=0",
            path_str(video).unwrap_or_default(),
        ])
        .output()
    else {
        return true;
    };
    output.status.success() && !String::from_utf8_lossy(&output.stdout).trim().is_empty()
}

fn file_nonempty(path: &Path) -> bool {
    fs::metadata(path)
        .map(|metadata| metadata.len() > 0)
        .unwrap_or(false)
}

fn recompute_themes_command(args: RecomputeArgs) -> Result<()> {
    let manifest_path = args.outdir.join("manifest.json");
    let mut manifest = read_json(&manifest_path)?;
    let source_fps = manifest
        .get("sourceFps")
        .and_then(Value::as_f64)
        .or_else(|| manifest.get("fps").and_then(Value::as_f64))
        .unwrap_or(24.0);
    let frames_json = manifest
        .get("frames")
        .and_then(Value::as_array)
        .context("manifest frames missing")?;
    let mut frame_records = frames_json
        .iter()
        .enumerate()
        .map(|(index, value)| FrameRecord {
            index,
            raw_frame: None,
            frame_name: None,
            dir: value
                .get("dir")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            code: value
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            semantic_tokens: value
                .get("semanticTokens")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            theme: value
                .get("theme")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            palette: value
                .get("palette")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            theme_frame: 0,
        })
        .collect::<Vec<_>>();
    let vectors = frame_records
        .iter()
        .map(|frame| read_json(args.outdir.join(&frame.theme)).map(|theme| theme_vector(&theme)))
        .collect::<Result<Vec<_>>>()?;
    let keyframes = compute_theme_keyframes(
        &mut frame_records,
        &vectors,
        ThemeOptions {
            threshold: args.theme_threshold,
            min_interval: args
                .theme_min_interval
                .unwrap_or_else(|| (source_fps * 4.0).round().max(1.0) as usize),
            confirm_frames: args
                .theme_confirm_frames
                .unwrap_or_else(|| (source_fps * 0.5).round().max(2.0) as usize),
            hard_threshold: args
                .theme_hard_threshold
                .unwrap_or(args.theme_threshold * 2.2),
            background_threshold: args
                .theme_background_threshold
                .unwrap_or(args.theme_threshold * 0.9),
            background_hard_threshold: args
                .theme_background_hard_threshold
                .unwrap_or(args.theme_threshold * 1.6),
        },
    );
    manifest["themeKeyframes"] = Value::Array(
        keyframes
            .iter()
            .map(|kf| {
                json!({
                    "frame": kf.frame,
                    "theme": kf.theme,
                })
            })
            .collect(),
    );
    manifest["frames"] = Value::Array(frame_records.iter().map(frame_record_json).collect());
    fs::write(
        &manifest_path,
        format!("{}\n", serde_json::to_string_pretty(&manifest)?),
    )?;
    println!("Wrote {}", manifest_path.display());
    println!("Theme keyframes: {}", keyframes.len());
    Ok(())
}

fn generate_frame(
    input: &Path,
    out_dir: &Path,
    options: &Options,
    categories: &[Category],
    atlas: &HashMap<String, Atlas>,
    forced_theme: Option<&Value>,
    theme_input_label: Option<&str>,
) -> Result<RenderResult> {
    fs::create_dir_all(out_dir)?;
    let image = image::open(input).with_context(|| format!("read image {}", input.display()))?;
    let (image_w, image_h) = image.dimensions();
    let text_cols = options.cols.max(1);
    let sample_cols = text_cols;
    let rows = ((image_h as f64 / image_w as f64) * text_cols as f64 * CHAR_ASPECT / LINE_HEIGHT)
        .round()
        .max(1.0) as usize;
    let raw = resize_rgb(&image, sample_cols, rows);
    let edges = edge_map(&raw, sample_cols, rows);
    let directions = edge_direction_map(&raw, sample_cols, rows);
    let background = forced_theme
        .and_then(|theme| {
            theme
                .pointer("/colors/editor.background")
                .and_then(Value::as_str)
        })
        .map(hex_to_rgb)
        .unwrap_or_else(|| default_background(options.mode));
    let frame_phase = frame_phase_from_path(input);
    let targets = match options.mode {
        RenderMode::Original => target_colors(&raw, sample_cols, rows, background, &edges),
        RenderMode::Matrix => {
            matrix_target_colors(&raw, sample_cols, rows, background, &edges, frame_phase)
        }
    };
    let category_colors = if let Some(theme) = forced_theme {
        category_colors_from_theme(theme, categories)
    } else if options.mode == RenderMode::Matrix {
        matrix_category_colors(categories)
    } else {
        let foreground_targets =
            palette_targets(&raw, sample_cols, rows, background, &edges, &targets);
        let palette = clustered_palette(
            &foreground_targets,
            categories.len().max(options.palette_size),
            20,
            options.color_sample_limit,
        );
        category_color_order(&palette, categories)
    };
    let theme = render_vscode_theme(categories, &category_colors, background);

    if options.theme_only {
        fs::write(
            out_dir.join("palette.txt"),
            format!(
                "{}\n",
                render_palette_text(
                    options,
                    categories,
                    &category_colors,
                    background,
                    None,
                    theme_input_label
                )
            ),
        )?;
        fs::write(
            out_dir.join("vscode-player-theme.json"),
            format!("{}\n", serde_json::to_string_pretty(&theme)?),
        )?;
        if !options.quiet {
            println!(
                "Wrote {}",
                out_dir.join("vscode-player-theme.json").display()
            );
            println!("Background: {}", rgb_to_hex(background));
            println!("Syntax categories: {}", categories.len());
        }
        return Ok(RenderResult { theme });
    }

    let detail_width = sample_cols * options.atlas_cell_w;
    let detail_height = rows * options.atlas_cell_h;
    let detail_raw = resize_rgb(&image, detail_width, detail_height);
    let detail_edges = edge_map(&detail_raw, detail_width, detail_height);
    let detail_targets = match options.mode {
        RenderMode::Original => target_colors(
            &detail_raw,
            detail_width,
            detail_height,
            background,
            &detail_edges,
        ),
        RenderMode::Matrix => matrix_target_colors(
            &detail_raw,
            detail_width,
            detail_height,
            background,
            &detail_edges,
            frame_phase,
        ),
    };
    let detail_labs = detail_targets
        .iter()
        .map(|rgb| rgb_to_lab(clipped(*rgb)))
        .collect::<Vec<_>>();
    let detail_stride = detail_width;
    let entries = build_syntax_entries(options, categories, &category_colors, background, atlas)?;

    let mut grid = Vec::with_capacity(rows);
    let mut work_targets = targets.clone();
    for y in 0..rows {
        let start = y * sample_cols;
        let row_targets = work_targets[start..start + sample_cols].to_vec();
        let row_edges = edges[start..start + sample_cols].to_vec();
        let row_directions = directions[start..start + sample_cols].to_vec();
        let (row, predicted) = nearest_shape_row(
            options,
            &row_targets,
            &row_edges,
            &row_directions,
            &entries,
            &detail_labs,
            detail_stride,
            y * options.atlas_cell_h * detail_stride,
        );
        grid.push(row);
        if options.use_dither && y + 1 < rows {
            for x in 0..sample_cols {
                let error = [
                    row_targets[x][0] - predicted[x][0],
                    row_targets[x][1] - predicted[x][1],
                    row_targets[x][2] - predicted[x][2],
                ];
                for (dx, factor) in [(-1isize, 4.0 / 16.0), (0, 8.0 / 16.0), (1, 4.0 / 16.0)] {
                    let nx = x as isize + dx;
                    if nx < 0 || nx >= sample_cols as isize {
                        continue;
                    }
                    let next = &mut work_targets[(y + 1) * sample_cols + nx as usize];
                    next[0] += error[0] * factor;
                    next[1] += error[1] * factor;
                    next[2] += error[2] * factor;
                }
            }
        }
    }

    let svg = render_svg(options, &grid, &entries, &category_colors, background);
    let code = emit_code(&grid, &entries);
    let semantic_tokens = semantic_token_buffer(categories, &grid, &entries);
    let palette_text = render_palette_text(
        options,
        categories,
        &category_colors,
        background,
        Some(&entries),
        theme_input_label,
    );
    fs::write(out_dir.join(CODE_FILE_NAME), code)?;
    fs::write(out_dir.join("vscode-player.semantic.bin"), semantic_tokens)?;
    if options.write_html {
        let metadata = format!(
            "{} | {} cols x {} rows | {} syntax categories | mode {} | bg {} | rust block atlas | atlasPatch {} | dither {} | rowDither {} | alpha gain {}",
            input.file_name().and_then(|s| s.to_str()).unwrap_or("input"),
            text_cols,
            rows,
            categories.len(),
            options.mode.as_str(),
            rgb_to_hex(background),
            options.atlas_patch_weight,
            if options.use_dither { "on" } else { "off" },
            options.row_dither,
            options.glyph_alpha_gain,
        );
        fs::write(
            out_dir.join("vscode-player.html"),
            render_html(
                categories,
                &grid,
                &entries,
                &category_colors,
                background,
                &metadata,
            ),
        )?;
    }
    fs::write(out_dir.join("vscode-player.svg"), &svg)?;
    if options.write_preview {
        render_svg_to_png_file(&svg, &out_dir.join("preview.png"))?;
    }
    fs::write(out_dir.join("palette.txt"), format!("{palette_text}\n"))?;
    fs::write(
        out_dir.join("vscode-player-theme.json"),
        format!("{}\n", serde_json::to_string_pretty(&theme)?),
    )?;
    if options.write_extension {
        write_theme_extension(out_dir, &theme)?;
    }
    if options.write_html && !options.quiet {
        println!("Wrote {}", out_dir.join("vscode-player.html").display());
    }
    if !options.quiet {
        println!("Wrote {}", out_dir.join(CODE_FILE_NAME).display());
        println!("Background: {}", rgb_to_hex(background));
        println!("Syntax categories: {}", categories.len());
    }
    Ok(RenderResult { theme })
}

fn syntax_categories(count: usize) -> Vec<Category> {
    let base = [
        (
            "number",
            "number",
            "constant.numeric, constant.language.numeric",
            "",
        ),
        (
            "string",
            "string",
            "string, punctuation.definition.string",
            "\"",
        ),
        (
            "comment",
            "comment",
            "comment, punctuation.definition.comment",
            "#",
        ),
        (
            "regexp",
            "regexp",
            "string.regexp, constant.other.character-class.regexp",
            "/",
        ),
        (
            "keyword",
            "keyword",
            "keyword, constant.language, variable.language",
            "-",
        ),
        (
            "identifier",
            "identifier",
            "variable, variable.other.readwrite, entity.name.function",
            "x",
        ),
        (
            "operator",
            "operator",
            "keyword.operator, storage.type, storage.modifier",
            "+",
        ),
        (
            "punctuation",
            "punctuation",
            "punctuation, meta.brace, meta.delimiter",
            "(",
        ),
        (
            "className",
            "class",
            "entity.name.type, entity.name.class, support.class",
            "A",
        ),
        (
            "functionName",
            "function",
            "entity.name.function, support.function",
            "a",
        ),
        (
            "property",
            "property",
            "variable.other.property, support.variable.property",
            ":",
        ),
        ("typeName", "type", "support.type, storage.type", "T"),
        (
            "constant",
            "constant",
            "constant.language, support.constant",
            "!",
        ),
        (
            "decorator",
            "decorator",
            "meta.decorator, entity.name.tag",
            "$",
        ),
        (
            "labelName",
            "label",
            "entity.name.label, variable.parameter",
            "b",
        ),
        (
            "namespaceName",
            "namespace",
            "entity.name.namespace, support.module",
            "j",
        ),
        ("tagName", "tag", "entity.name.tag, meta.tag", "B"),
        ("markup", "markup", "markup.heading, markup.bold", "M"),
        (
            "supportVariable",
            "support variable",
            "support.variable, variable.other.constant",
            "S",
        ),
        (
            "invalid",
            "invalid",
            "invalid.illegal, invalid.deprecated",
            "q",
        ),
    ];
    let extra = [
        "C", "D", "E", "G", "H", "K", "L", "N", "O", "P", "Q", "R", "U", "V", "W", "X", "Y", "Z",
        "c", "d", "F", "I", "J", "l", "e", "g", "h", "i", "o", "u", "w", "y", "z", "0", "1", "2",
        "3", "4", "5", "6", "7", "8", "9", "?",
    ];
    let mut out = base
        .iter()
        .map(|(id, label, scope, prefix)| Category {
            id: (*id).to_string(),
            label: (*label).to_string(),
            scope: (*scope).to_string(),
            prefix: (*prefix).to_string(),
        })
        .collect::<Vec<_>>();
    for (i, prefix) in extra.iter().enumerate() {
        out.push(Category {
            id: format!("extra{i}"),
            label: format!("extra {}", i + 1),
            scope: format!("vscode-player.extra{}", i + 1),
            prefix: (*prefix).to_string(),
        });
    }
    out.truncate(count);
    out
}

fn tokens_for_category(category: &Category) -> Vec<String> {
    BLOCK_SHADES
        .iter()
        .map(|shade| format!("{}{}", category.prefix, shade))
        .collect()
}

fn precompute_atlas(categories: &[Category], options: &Options) -> Result<HashMap<String, Atlas>> {
    let mut tokens = HashSet::new();
    for blank in [" ", "  ", "   "] {
        tokens.insert(blank.to_string());
    }
    for category in categories {
        for token in tokens_for_category(category) {
            tokens.insert(token);
        }
    }
    let mut out = HashMap::new();
    for token in tokens {
        out.insert(token.clone(), token_atlas(&token, options)?);
    }
    Ok(out)
}

fn token_atlas(token: &str, options: &Options) -> Result<Atlas> {
    let token_len = token.chars().count().max(1);
    if token.trim().is_empty() {
        return Ok(Atlas {
            alphas: vec![0.0; token_len],
            ink: 0.0,
            mask: vec![0.0; token_len * options.atlas_cell_w * options.atlas_cell_h],
            mask_width: token_len * options.atlas_cell_w,
            mask_height: options.atlas_cell_h,
        });
    }
    let key = atlas_cache_key(token, options);
    let path = atlas_cache_dir().join(format!("{key}.json"));
    if options.use_atlas_cache {
        if let Ok(value) = read_json(&path) {
            if let Some(atlas) = atlas_from_json(&value) {
                return Ok(atlas);
            }
        }
    }
    let font_size = 32.0;
    let width = (token_len as f64 * font_size * CHAR_ASPECT).ceil().max(1.0) as usize;
    let height = (font_size * LINE_HEIGHT).ceil().max(1.0) as usize;
    let baseline = (font_size * 1.02).round();
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">\n\
<rect width=\"100%\" height=\"100%\" fill=\"transparent\"/>\n\
<text x=\"0\" y=\"{baseline}\" xml:space=\"preserve\" font-family=\"SFMono-Regular, Consolas, Liberation Mono, Menlo, monospace\" font-size=\"{font_size}\" font-weight=\"{FONT_WEIGHT}\" fill=\"#fff\">{}</text>\n\
</svg>",
        escape_xml_attribute(token),
    );
    let png = render_svg_to_png_bytes(&svg)?;
    let image = image::load_from_memory_with_format(&png, ImageFormat::Png)?.to_rgba8();
    let (img_w, img_h) = image.dimensions();
    let slot_width = img_w as f64 / token_len as f64;
    let mut alphas = Vec::with_capacity(token_len);
    for slot in 0..token_len {
        let x0 = (slot as f64 * slot_width).floor() as u32;
        let x1 = (((slot + 1) as f64 * slot_width).floor() as u32)
            .max(x0 + 1)
            .min(img_w);
        let mut sum = 0.0;
        let mut count: f64 = 0.0;
        for y in 0..img_h {
            for x in x0..x1 {
                sum += image.get_pixel(x, y)[3] as f64 / 255.0;
                count += 1.0;
            }
        }
        alphas.push((sum / count.max(1.0) * options.glyph_alpha_gain).clamp(0.0, 0.98));
    }
    let grid_w = token_len * options.atlas_cell_w;
    let grid_h = options.atlas_cell_h;
    let mut mask = Vec::with_capacity(grid_w * grid_h);
    for gy in 0..grid_h {
        let y0 = ((gy as f64 / grid_h as f64) * img_h as f64).floor() as u32;
        let y1 = ((((gy + 1) as f64 / grid_h as f64) * img_h as f64).floor() as u32)
            .max(y0 + 1)
            .min(img_h);
        for gx in 0..grid_w {
            let x0 = ((gx as f64 / grid_w as f64) * img_w as f64).floor() as u32;
            let x1 = ((((gx + 1) as f64 / grid_w as f64) * img_w as f64).floor() as u32)
                .max(x0 + 1)
                .min(img_w);
            let mut sum = 0.0;
            let mut count: f64 = 0.0;
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += image.get_pixel(x, y)[3] as f64 / 255.0;
                    count += 1.0;
                }
            }
            mask.push((sum / count.max(1.0) * options.glyph_alpha_gain).clamp(0.0, 0.98));
        }
    }
    let ink = alphas.iter().sum::<f64>() / alphas.len().max(1) as f64;
    let atlas = Atlas {
        alphas,
        ink,
        mask,
        mask_width: grid_w,
        mask_height: grid_h,
    };
    if options.use_atlas_cache {
        let _ = fs::create_dir_all(atlas_cache_dir());
        let value = json!({
            "alphas": atlas.alphas,
            "ink": atlas.ink,
            "mask": atlas.mask,
            "maskWidth": atlas.mask_width,
            "maskHeight": atlas.mask_height,
        });
        let _ = fs::write(path, serde_json::to_string(&value)?);
    }
    Ok(atlas)
}

fn atlas_cache_key(token: &str, options: &Options) -> String {
    let json = format!(
        "{{\"token\":{},\"charAspect\":{},\"lineHeight\":{},\"fontWeight\":{},\"glyphAlphaGain\":{},\"atlasCellW\":{},\"atlasCellH\":{}}}",
        serde_json::to_string(token).unwrap(),
        trim_float(CHAR_ASPECT),
        trim_float(LINE_HEIGHT),
        FONT_WEIGHT,
        trim_float(options.glyph_alpha_gain),
        options.atlas_cell_w,
        options.atlas_cell_h,
    );
    let mut hasher = Sha1::new();
    hasher.update(json.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn atlas_from_json(value: &Value) -> Option<Atlas> {
    let alphas = value
        .get("alphas")?
        .as_array()?
        .iter()
        .map(Value::as_f64)
        .collect::<Option<Vec<_>>>()?;
    let mask = value
        .get("mask")?
        .as_array()?
        .iter()
        .map(Value::as_f64)
        .collect::<Option<Vec<_>>>()?;
    let ink = value.get("ink")?.as_f64()?;
    let mask_width = value.get("maskWidth")?.as_u64()? as usize;
    let mask_height = value.get("maskHeight")?.as_u64()? as usize;
    Some(Atlas {
        alphas,
        ink,
        mask,
        mask_width,
        mask_height,
    })
}

fn trim_float(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        let text = format!("{value}");
        text
    }
}

fn render_svg_to_png_bytes(svg: &str) -> Result<Vec<u8>> {
    let mut child = Command::new("rsvg-convert")
        .arg("-f")
        .arg("png")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("spawn rsvg-convert")?;
    child
        .stdin
        .as_mut()
        .context("rsvg-convert stdin")?
        .write_all(svg.as_bytes())?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!(
            "rsvg-convert failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(output.stdout)
}

fn render_svg_to_png_file(svg: &str, out: &Path) -> Result<()> {
    let png = render_svg_to_png_bytes(svg)?;
    fs::write(out, png)?;
    Ok(())
}

fn resize_rgb(image: &DynamicImage, width: usize, height: usize) -> Vec<u8> {
    let rgb = image.to_rgb8();
    let resized: RgbImage =
        image::imageops::resize(&rgb, width as u32, height as u32, FilterType::Lanczos3);
    resized.into_raw()
}

fn build_syntax_entries(
    options: &Options,
    categories: &[Category],
    category_colors: &[[f64; 3]],
    background: [f64; 3],
    atlas_map: &HashMap<String, Atlas>,
) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    let mut add_entry = |token: String,
                         category: Option<usize>,
                         category_id: String,
                         foreground: Option<[f64; 3]>,
                         atlas: Atlas| {
        let predicted_chars = atlas
            .alphas
            .iter()
            .map(|alpha| foreground.map_or(background, |fg| blend(background, fg, *alpha)))
            .collect::<Vec<_>>();
        let predicted = average_rgb(&predicted_chars);
        let direction = token_direction(&token);
        let predicted_mask_labs = atlas
            .mask
            .iter()
            .map(|alpha| {
                rgb_to_lab(foreground.map_or(background, |fg| blend(background, fg, *alpha)))
            })
            .collect::<Vec<_>>();
        let alpha = atlas.alphas.iter().sum::<f64>() / atlas.alphas.len().max(1) as f64;
        entries.push(Entry {
            token,
            category,
            category_id,
            alpha,
            ink: atlas.ink,
            width: atlas.alphas.len().max(1),
            direction,
            direction_code: direction_code(direction),
            predicted,
            predicted_chars: predicted_chars.clone(),
            predicted_char_labs: predicted_chars.iter().map(|rgb| rgb_to_lab(*rgb)).collect(),
            mask_width: atlas.mask_width,
            mask_height: atlas.mask_height,
            predicted_mask_labs,
        });
    };
    for token in [" ", "  ", "   "] {
        let atlas = atlas_map.get(token).cloned().unwrap_or(Atlas {
            alphas: vec![0.0; token.chars().count()],
            ink: 0.0,
            mask: vec![0.0; token.chars().count() * options.atlas_cell_w * options.atlas_cell_h],
            mask_width: token.chars().count() * options.atlas_cell_w,
            mask_height: options.atlas_cell_h,
        });
        add_entry(token.to_string(), None, "blank".to_string(), None, atlas);
    }
    for (category_index, category) in categories.iter().enumerate() {
        let foreground = category_colors
            .get(category_index)
            .copied()
            .unwrap_or([80.0, 80.0, 80.0]);
        for token in tokens_for_category(category) {
            let atlas = atlas_map
                .get(&token)
                .cloned()
                .with_context(|| format!("missing atlas for {token:?}"))?;
            add_entry(
                token,
                Some(category_index),
                category.id.clone(),
                Some(foreground),
                atlas,
            );
        }
    }
    Ok(entries)
}

fn nearest_shape_row(
    options: &Options,
    targets: &[[f64; 3]],
    target_edges: &[f64],
    target_directions: &[u8],
    entries: &[Entry],
    detail_labs: &[Lab],
    detail_stride: usize,
    detail_base: usize,
) -> (Vec<Cell>, Vec<[f64; 3]>) {
    let first = dp_solve_row(
        options,
        targets,
        target_edges,
        target_directions,
        entries,
        detail_labs,
        detail_stride,
        detail_base,
    );
    if !options.use_dither || !options.row_dither.is_finite() || options.row_dither <= 0.0 {
        return first;
    }
    let mut corrected = targets.iter().map(|rgb| clipped(*rgb)).collect::<Vec<_>>();
    for x in 0..corrected.len().saturating_sub(1) {
        let target = clipped(targets[x]);
        let predicted = first.1.get(x).copied().unwrap_or(target);
        corrected[x + 1][0] += (target[0] - predicted[0]) * options.row_dither;
        corrected[x + 1][1] += (target[1] - predicted[1]) * options.row_dither;
        corrected[x + 1][2] += (target[2] - predicted[2]) * options.row_dither;
    }
    dp_solve_row(
        options,
        &corrected,
        target_edges,
        target_directions,
        entries,
        detail_labs,
        detail_stride,
        detail_base,
    )
}

fn dp_solve_row(
    options: &Options,
    row_targets: &[[f64; 3]],
    target_edges: &[f64],
    target_directions: &[u8],
    entries: &[Entry],
    detail_labs: &[Lab],
    detail_stride: usize,
    detail_base: usize,
) -> (Vec<Cell>, Vec<[f64; 3]>) {
    let n = row_targets.len();
    let clamped = row_targets
        .iter()
        .map(|rgb| clipped(*rgb))
        .collect::<Vec<_>>();
    let target_labs = clamped
        .iter()
        .map(|rgb| rgb_to_lab(*rgb))
        .collect::<Vec<_>>();
    let target_inks = clamped
        .iter()
        .map(|rgb| ((255.0 - luma(*rgb)) / 255.0).clamp(0.0, 1.0))
        .collect::<Vec<_>>();
    let mut costs = vec![f64::INFINITY; n + 1];
    let mut prev = vec![usize::MAX; n + 1];
    let mut prev_entry = vec![usize::MAX; n + 1];
    costs[0] = 0.0;
    for x in 0..n {
        if !costs[x].is_finite() {
            continue;
        }
        for (entry_index, entry) in entries.iter().enumerate() {
            let next = x + entry.width;
            if next > n {
                continue;
            }
            let cost = costs[x]
                + shape_fragment_cost(
                    options,
                    entry,
                    &target_labs,
                    target_edges,
                    target_directions,
                    &target_inks,
                    x,
                    detail_labs,
                    detail_stride,
                    detail_base,
                );
            if cost < costs[next] {
                costs[next] = cost;
                prev[next] = x;
                prev_entry[next] = entry_index;
            }
        }
    }
    let mut row_rev = Vec::new();
    let mut predicted = vec![entries[0].predicted; n];
    let mut cursor = n;
    while cursor > 0 {
        let entry_index = prev_entry[cursor];
        if entry_index == usize::MAX || prev[cursor] == usize::MAX {
            row_rev.push(Cell { entry: 0 });
            cursor = cursor.saturating_sub(entries[0].width.max(1));
            continue;
        }
        let entry = &entries[entry_index];
        let previous = prev[cursor];
        row_rev.push(Cell { entry: entry_index });
        for x in previous..cursor {
            predicted[x] = entry.predicted_chars[x - previous];
        }
        cursor = previous;
    }
    row_rev.reverse();
    (row_rev, predicted)
}

fn shape_fragment_cost(
    options: &Options,
    entry: &Entry,
    target_labs: &[Lab],
    target_edges: &[f64],
    target_directions: &[u8],
    target_inks: &[f64],
    x: usize,
    detail_labs: &[Lab],
    detail_stride: usize,
    detail_base: usize,
) -> f64 {
    let mut cost = 0.0;
    for i in 0..entry.width {
        cost += lab_distance(entry.predicted_char_labs[i], target_labs[x + i]);
    }
    cost /= entry.width as f64;
    if !entry.predicted_mask_labs.is_empty() && !detail_labs.is_empty() && detail_stride > 0 {
        let mut patch_cost = 0.0;
        let mut used = 0.0;
        for gy in 0..entry.mask_height {
            for gx in 0..entry.mask_width {
                let dx = x * options.atlas_cell_w + gx;
                let target_index = detail_base + gy * detail_stride + dx;
                let predicted_index = gy * entry.mask_width + gx;
                if let (Some(target), Some(predicted)) = (
                    detail_labs.get(target_index),
                    entry.predicted_mask_labs.get(predicted_index),
                ) {
                    patch_cost += lab_distance(*predicted, *target);
                    used += 1.0;
                }
            }
        }
        if used > 0.0 {
            let average_patch = patch_cost / used;
            cost = cost * (1.0 - options.atlas_patch_weight)
                + average_patch * options.atlas_patch_weight;
        }
    }
    let target_ink = (0..entry.width).map(|i| target_inks[x + i]).sum::<f64>() / entry.width as f64;
    cost += (entry.ink - target_ink).abs() * 8.0;
    cost += direction_cost(entry, target_directions, target_edges, x);
    cost += entry.width.saturating_sub(1) as f64 * 0.2;
    cost
}

fn direction_cost(entry: &Entry, target_directions: &[u8], target_edges: &[f64], x: usize) -> f64 {
    if entry.direction_code == 0 {
        return 0.0;
    }
    let mut cost = 0.0;
    for i in 0..entry.width {
        let edge = *target_edges.get(x + i).unwrap_or(&0.0);
        if edge < 0.2 {
            continue;
        }
        let target = *target_directions.get(x + i).unwrap_or(&0);
        if target == 0 {
            continue;
        }
        cost += if target == entry.direction_code {
            -edge * 5.5
        } else {
            edge * 4.5
        };
    }
    cost / entry.width as f64
}

fn edge_map(raw: &[u8], width: usize, height: usize) -> Vec<f64> {
    let mut lum = vec![0.0; width * height];
    for i in 0..width * height {
        lum[i] = raw[i * 3] as f64 * 0.2126
            + raw[i * 3 + 1] as f64 * 0.7152
            + raw[i * 3 + 2] as f64 * 0.0722;
    }
    let mut edges = vec![0.0; width * height];
    for y in 0..height {
        for x in 0..width {
            let at = |xx: isize, yy: isize| -> f64 {
                let cx = xx.clamp(0, width as isize - 1) as usize;
                let cy = yy.clamp(0, height as isize - 1) as usize;
                lum[cy * width + cx]
            };
            let x = x as isize;
            let y = y as isize;
            let gx = -at(x - 1, y - 1) + at(x + 1, y - 1) - 2.0 * at(x - 1, y) + 2.0 * at(x + 1, y)
                - at(x - 1, y + 1)
                + at(x + 1, y + 1);
            let gy = -at(x - 1, y - 1) - 2.0 * at(x, y - 1) - at(x + 1, y - 1)
                + at(x - 1, y + 1)
                + 2.0 * at(x, y + 1)
                + at(x + 1, y + 1);
            edges[y as usize * width + x as usize] = (gx.hypot(gy) / 220.0).clamp(0.0, 1.0);
        }
    }
    edges
}

fn edge_direction_map(raw: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut lum = vec![0.0; width * height];
    for i in 0..width * height {
        lum[i] = raw[i * 3] as f64 * 0.2126
            + raw[i * 3 + 1] as f64 * 0.7152
            + raw[i * 3 + 2] as f64 * 0.0722;
    }
    let mut directions = vec![0u8; width * height];
    for y in 0..height {
        for x in 0..width {
            let at = |xx: isize, yy: isize| -> f64 {
                let cx = xx.clamp(0, width as isize - 1) as usize;
                let cy = yy.clamp(0, height as isize - 1) as usize;
                lum[cy * width + cx]
            };
            let x = x as isize;
            let y = y as isize;
            let gx = -at(x - 1, y - 1) + at(x + 1, y - 1) - 2.0 * at(x - 1, y) + 2.0 * at(x + 1, y)
                - at(x - 1, y + 1)
                + at(x + 1, y + 1);
            let gy = -at(x - 1, y - 1) - 2.0 * at(x, y - 1) - at(x + 1, y - 1)
                + at(x - 1, y + 1)
                + 2.0 * at(x, y + 1)
                + at(x + 1, y + 1);
            let ax = gx.abs();
            let ay = gy.abs();
            directions[y as usize * width + x as usize] = if ax > ay * 1.75 {
                2
            } else if ay > ax * 1.75 {
                1
            } else if gx * gy > 0.0 {
                3
            } else if gx * gy < 0.0 {
                4
            } else {
                0
            };
        }
    }
    directions
}

fn default_background(mode: RenderMode) -> [f64; 3] {
    match mode {
        RenderMode::Original => [0.0, 0.0, 0.0],
        RenderMode::Matrix => MATRIX_BACKGROUND,
    }
}

fn frame_phase_from_path(input: &Path) -> u64 {
    let Some(stem) = input.file_stem().and_then(|value| value.to_str()) else {
        return 0;
    };
    let digits = stem
        .chars()
        .rev()
        .take_while(|ch| ch.is_ascii_digit())
        .collect::<Vec<_>>();
    if digits.is_empty() {
        return 0;
    }
    digits
        .into_iter()
        .rev()
        .collect::<String>()
        .parse::<u64>()
        .unwrap_or(0)
}

fn matrix_target_colors(
    raw: &[u8],
    width: usize,
    height: usize,
    background: [f64; 3],
    edges: &[f64],
    frame_phase: u64,
) -> Vec<[f64; 3]> {
    let mut targets = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            let source = [
                raw[index * 3] as f64,
                raw[index * 3 + 1] as f64,
                raw[index * 3 + 2] as f64,
            ];
            let source_luma = (luma(source) / 255.0).clamp(0.0, 1.0);
            let source_signal = ((source_luma - 0.025) / 0.975).clamp(0.0, 1.0).powf(1.28);
            let edge = edges.get(index).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let (trail, head, column) = matrix_rain_signal(x, y, height, frame_phase);
            let gate_noise = matrix_cell_noise(x, y, frame_phase / 2, 0x77e3_5a31);
            let glyph_gate =
                if gate_noise < 0.16 + source_signal * 0.48 + edge * 0.34 + trail * 0.24 {
                    1.0
                } else {
                    0.34
                };
            let sparkle = if matrix_cell_noise(x, y, frame_phase / 5, 0x91c4_23ab) > 0.988 {
                0.12 + edge * 0.22 + source_signal * 0.12
            } else {
                0.0
            };
            let structure = source_signal * 0.72 + edge.powf(0.82) * 0.46;
            let rain = trail * (0.12 + source_signal * 0.62 + edge * 0.52)
                + head * (0.42 + source_signal * 0.52);
            let ambient_code = column * glyph_gate * 0.035 + trail * glyph_gate * 0.075;
            let highlight = ((source_luma - 0.78) / 0.22).clamp(0.0, 1.0) * 0.22;
            let intensity = (ambient_code + structure + rain + sparkle + highlight)
                * (0.86 + glyph_gate * 0.18);
            targets.push(matrix_color(background, intensity, head));
        }
    }
    targets
}

fn matrix_rain_signal(x: usize, y: usize, height: usize, frame_phase: u64) -> (f64, f64, f64) {
    let height_f = height.max(1) as f64;
    let column_key = (x as u64)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .wrapping_add(0x4cf5_ad43_2745_937f);
    let column = 0.24 + matrix_hash_unit(column_key) * 0.76;
    let speed = 0.32 + matrix_hash_unit(column_key ^ 0x632b_e59b_d9b4_e019) * 1.45;
    let trail_len = (height_f
        * (0.16 + matrix_hash_unit(column_key ^ 0x94d0_49bb_1331_11eb) * 0.30))
        .clamp(4.0, 28.0);
    let gap = height_f * (0.18 + matrix_hash_unit(column_key ^ 0xd1b5_4a32_d192_ed03) * 0.70) + 6.0;
    let cycle = height_f + trail_len + gap;
    let offset = matrix_hash_unit(column_key ^ 0x853c_49e6_748f_ea9b) * cycle;
    let head_y = ((frame_phase as f64 * speed + offset) % cycle) - trail_len;
    let distance = head_y - y as f64;
    let trail = if distance >= 0.0 && distance <= trail_len {
        (1.0 - distance / trail_len).powf(1.65) * column
    } else {
        0.0
    };
    let head = (1.0 - (y as f64 - head_y).abs() / 1.25)
        .clamp(0.0, 1.0)
        .powf(1.4)
        * column;
    (trail, head, column)
}

fn matrix_color(background: [f64; 3], intensity: f64, head: f64) -> [f64; 3] {
    let t = intensity.clamp(0.0, 1.18);
    let solid = t.min(1.0);
    let green = [
        2.0 + 92.0 * solid.powf(1.7) + head * 46.0,
        22.0 + 220.0 * solid.powf(0.86) + head * 36.0,
        8.0 + 128.0 * solid.powf(1.32) + head * 68.0,
    ];
    let white_mix = ((t - 0.84) / 0.34).clamp(0.0, 1.0).max(head * 0.48);
    let foreground = mix_rgb(green, [222.0, 255.0, 232.0], white_mix * 0.62);
    clipped(mix_rgb(background, foreground, solid))
}

fn matrix_cell_noise(x: usize, y: usize, frame_phase: u64, salt: u64) -> f64 {
    matrix_hash_unit(
        (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ (y as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9)
            ^ frame_phase.wrapping_mul(0x94d0_49bb_1331_11eb)
            ^ salt,
    )
}

fn matrix_hash_unit(value: u64) -> f64 {
    let hash = matrix_hash(value);
    ((hash >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
}

fn matrix_hash(mut value: u64) -> u64 {
    value ^= value >> 30;
    value = value.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value ^= value >> 27;
    value = value.wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

fn target_colors(
    raw: &[u8],
    width: usize,
    height: usize,
    background: [f64; 3],
    edges: &[f64],
) -> Vec<[f64; 3]> {
    let mut targets = Vec::with_capacity(width * height);
    let bg_lum = luma(background);
    for index in 0..width * height {
        let source = [
            raw[index * 3] as f64,
            raw[index * 3 + 1] as f64,
            raw[index * 3 + 2] as f64,
        ];
        let edge = edges[index];
        let lum = luma(source);
        let c = chroma(source);
        let bg_distance = rgb_distance(source, background);
        if bg_distance < 18.0 && edge < 0.08 {
            targets.push(background);
            continue;
        }
        let dark = ((122.0 - lum) / 118.0).clamp(0.0, 1.0);
        let old_dark = ((210.0 - lum) / 150.0).clamp(0.0, 1.0);
        let old_contrast = 1.08 + old_dark * 0.52 + edge * 0.35;
        let old_saturation = 1.2 + old_dark * 0.28 + edge * 0.2;
        let mut out = [0.0; 3];
        for channel in 0..3 {
            let saturated = lum + (source[channel] - lum) * old_saturation;
            out[channel] = background[channel] + (saturated - background[channel]) * old_contrast;
        }
        let skin = skin_likelihood(source);
        let cool = cool_highlight_likelihood(source);
        let neutral = neutral_highlight_likelihood(source);
        if old_dark > 0.55 && c < 48.0 && skin < 0.22 && cool < 0.1 {
            out[0] *= 0.45;
            out[1] *= 0.45;
            out[2] *= 0.45;
        }
        let subject_lift = dark
            * (skin * 0.62 + edge * 0.18 + ((bg_distance - 42.0) / 95.0).clamp(0.0, 1.0) * 0.12);
        let dark_scene_lift = if bg_lum < 58.0 {
            ((58.0 - bg_lum) / 58.0).clamp(0.0, 1.0)
                * dark
                * (skin * 0.24 + (edge - 0.22).max(0.0) * 0.18)
        } else {
            0.0
        };
        if subject_lift + dark_scene_lift > 0.02 {
            let target_lum = lum
                + (24.0 + skin * 38.0 + edge * 22.0)
                    * (subject_lift + dark_scene_lift).clamp(0.0, 1.0);
            out = mix_rgb(
                out,
                scale_luma(source, target_lum.min(255.0)),
                (subject_lift + dark_scene_lift).clamp(0.0, 0.65),
            );
        }
        if skin > 0.35 {
            out = mix_rgb(out, [224.0, 154.0, 118.0], skin * 0.13);
        }
        if neutral > 0.0 {
            out = mix_rgb(out, [246.0, 249.0, 252.0], neutral * 0.34);
        }
        if cool > 0.0 {
            out = mix_rgb(out, [185.0, 228.0, 255.0], cool * 0.36);
        }
        targets.push(clipped(out));
    }
    targets
}

fn palette_targets(
    raw: &[u8],
    width: usize,
    height: usize,
    background: [f64; 3],
    edges: &[f64],
    targets: &[[f64; 3]],
) -> Vec<[f64; 3]> {
    let mut points = Vec::new();
    let background_lab = rgb_to_lab(background);
    let add = |points: &mut Vec<[f64; 3]>, rgb: [f64; 3], repeats: usize| {
        let clipped_rgb = clipped(rgb);
        for _ in 0..repeats {
            points.push(clipped_rgb);
        }
    };
    for index in 0..width * height {
        let source = [
            raw[index * 3] as f64,
            raw[index * 3 + 1] as f64,
            raw[index * 3 + 2] as f64,
        ];
        let target = targets[index];
        let edge = edges[index];
        let distance = lab_distance(rgb_to_lab(target), background_lab);
        if distance <= 36.0 && edge < 0.1 {
            continue;
        }
        let skin = skin_likelihood(source);
        let cool = cool_highlight_likelihood(source);
        let neutral = neutral_highlight_likelihood(source);
        let dark_subject = luma(source) < 96.0 && (edge > 0.18 || distance > 58.0);
        let alpha = if neutral > 0.0 || cool > 0.0 {
            0.86
        } else if skin > 0.0 {
            0.82
        } else if dark_subject {
            0.74
        } else {
            0.78
        };
        let foreground = foreground_for_rendered_target(target, background, alpha);
        let mut repeats = 1;
        if edge > 0.24 {
            repeats += 1;
        }
        if skin > 0.28 {
            repeats += 3;
        }
        if cool > 0.2 || neutral > 0.2 {
            repeats += 4;
        }
        if dark_subject {
            repeats += 2;
        }
        add(&mut points, foreground, repeats);
    }
    for (rgb, repeats) in [
        ([8.0, 8.0, 10.0], 12),
        ([24.0, 24.0, 28.0], 8),
        ([246.0, 249.0, 252.0], 10),
        ([190.0, 230.0, 255.0], 10),
        ([226.0, 154.0, 112.0], 9),
        ([174.0, 105.0, 72.0], 7),
        ([34.0, 168.0, 224.0], 6),
        ([228.0, 78.0, 68.0], 4),
        ([238.0, 178.0, 42.0], 4),
    ] {
        add(&mut points, rgb, repeats);
    }
    if points.is_empty() {
        targets.to_vec()
    } else {
        points
    }
}

fn clustered_palette(
    points: &[[f64; 3]],
    count: usize,
    iterations: usize,
    sample_limit: usize,
) -> Vec<ColorRecord> {
    if points.is_empty() {
        return vec![color_record([0.0, 0.0, 0.0], 1.0)];
    }
    let sampled = sample_colors(points, sample_limit);
    let records = sampled
        .iter()
        .map(|rgb| (*rgb, rgb_to_lab(*rgb)))
        .collect::<Vec<_>>();
    let mut centers = initialize_centers(&sampled, count);
    let mut weights = vec![0.0; centers.len()];
    for _ in 0..iterations {
        let mut sums = vec![[0.0; 4]; centers.len()];
        let center_labs = centers
            .iter()
            .map(|rgb| rgb_to_lab(*rgb))
            .collect::<Vec<_>>();
        for (rgb, lab) in &records {
            let mut best = 0;
            let mut best_distance = f64::INFINITY;
            for (i, center_lab) in center_labs.iter().enumerate() {
                let distance = lab_distance(*lab, *center_lab);
                if distance < best_distance {
                    best_distance = distance;
                    best = i;
                }
            }
            sums[best][0] += rgb[0];
            sums[best][1] += rgb[1];
            sums[best][2] += rgb[2];
            sums[best][3] += 1.0;
        }
        weights = sums.iter().map(|sum| sum[3]).collect();
        for (i, sum) in sums.iter().enumerate() {
            if sum[3] > 0.0 {
                centers[i] = [sum[0] / sum[3], sum[1] / sum[3], sum[2] / sum[3]];
            }
        }
    }
    centers
        .into_iter()
        .enumerate()
        .map(|(i, rgb)| color_record(rgb, weights.get(i).copied().unwrap_or(0.0)))
        .collect()
}

fn initialize_centers(points: &[[f64; 3]], count: usize) -> Vec<[f64; 3]> {
    let records = points
        .iter()
        .map(|rgb| color_record(*rgb, 0.0))
        .collect::<Vec<_>>();
    let mut sorted_luma = records.clone();
    sorted_luma.sort_by(|a, b| a.luma.partial_cmp(&b.luma).unwrap_or(Ordering::Equal));
    let mut sorted_chroma = records.clone();
    sorted_chroma.sort_by(|a, b| b.chroma.partial_cmp(&a.chroma).unwrap_or(Ordering::Equal));
    let mut centers: Vec<ColorRecord> = Vec::new();
    let add = |centers: &mut Vec<ColorRecord>,
               record: Option<ColorRecord>,
               min_distance: f64,
               force: bool|
     -> bool {
        let Some(record) = record else { return false };
        if !force
            && centers
                .iter()
                .any(|center| lab_distance(center.lab, record.lab) < min_distance)
        {
            return false;
        }
        centers.push(record);
        true
    };
    let len = sorted_luma.len();
    add(&mut centers, sorted_luma.first().cloned(), 80.0, true);
    add(&mut centers, sorted_luma.get(len / 4).cloned(), 80.0, false);
    add(&mut centers, sorted_luma.get(len / 2).cloned(), 80.0, false);
    add(
        &mut centers,
        sorted_luma.get(len * 3 / 4).cloned(),
        80.0,
        false,
    );
    add(&mut centers, sorted_luma.last().cloned(), 80.0, false);
    for record in sorted_chroma.into_iter().take(32.min(len)) {
        add(&mut centers, Some(record), 80.0, false);
    }
    while centers.len() < count && centers.len() < records.len() {
        let mut best = None;
        let mut best_distance = -1.0;
        for record in &records {
            let nearest = centers
                .iter()
                .map(|center| lab_distance(record.lab, center.lab))
                .fold(f64::INFINITY, f64::min);
            let score = nearest + record.chroma * 0.25;
            if score > best_distance {
                best_distance = score;
                best = Some(record.clone());
            }
        }
        if best_distance < 1.0 {
            break;
        }
        let min_distance = 8.0_f64.max(80.0 * (1.0 - centers.len() as f64 / count.max(1) as f64));
        if !add(&mut centers, best.clone(), min_distance, false) {
            add(&mut centers, best, min_distance, true);
        }
    }
    while centers.len() < count {
        let denom = (count - 1).max(1);
        let idx = ((centers.len() as f64 / denom as f64) * (sorted_luma.len() - 1) as f64).floor()
            as usize;
        add(&mut centers, sorted_luma.get(idx).cloned(), 0.0, true);
    }
    centers
        .into_iter()
        .take(count)
        .map(|record| record.rgb)
        .collect()
}

fn matrix_category_colors(categories: &[Category]) -> Vec<[f64; 3]> {
    let ramp = [
        0.14, 0.20, 0.27, 0.34, 0.42, 0.50, 0.58, 0.66, 0.74, 0.82, 0.91, 1.02,
    ];
    categories
        .iter()
        .enumerate()
        .map(|(index, category)| {
            let level = match category.id.as_str() {
                "number" => 0.30,
                "string" => 0.90,
                "comment" => 0.18,
                "regexp" => 0.78,
                "keyword" => 0.46,
                "identifier" => 0.58,
                "operator" => 0.70,
                "punctuation" => 0.34,
                "className" => 0.86,
                "functionName" => 1.03,
                "property" => 0.52,
                "typeName" => 0.62,
                "constant" => 0.74,
                "decorator" => 0.96,
                "labelName" => 0.42,
                "namespaceName" => 0.48,
                "tagName" => 0.68,
                "markup" => 0.99,
                "supportVariable" => 0.82,
                "invalid" => 1.06,
                _ => ramp[(index * 7 + 3) % ramp.len()],
            };
            let head = if level >= 0.9 { 0.32 } else { 0.0 };
            matrix_color(MATRIX_BACKGROUND, level, head)
        })
        .collect()
}

fn category_color_order(palette: &[ColorRecord], categories: &[Category]) -> Vec<[f64; 3]> {
    let colors = palette.to_vec();
    let mut sorted_indices = (0..colors.len()).collect::<Vec<_>>();
    sorted_indices.sort_by(|a, b| {
        colors[*a]
            .luma
            .partial_cmp(&colors[*b].luma)
            .unwrap_or(Ordering::Equal)
    });
    let max_weight = colors.iter().map(|entry| entry.weight).fold(1.0, f64::max);
    let mut used = HashSet::<usize>::new();
    let mut category_colors = vec![None::<[f64; 3]>; categories.len()];
    let category_index = categories
        .iter()
        .enumerate()
        .map(|(index, category)| (category.id.as_str(), index))
        .collect::<HashMap<_, _>>();
    let has = |id: &str| category_index.contains_key(id);
    let pick = |candidate_indices: &[usize],
                score: &dyn Fn(&ColorRecord) -> f64,
                used: &mut HashSet<usize>|
     -> usize {
        let available = candidate_indices
            .iter()
            .copied()
            .filter(|index| !used.contains(index))
            .collect::<Vec<_>>();
        let pool = if available.is_empty() {
            candidate_indices.to_vec()
        } else {
            available
        };
        let mut best_index = pool.first().copied().unwrap_or(0);
        let mut best_score = f64::NEG_INFINITY;
        for index in pool {
            let entry = &colors[index];
            let value = score(entry);
            if value > best_score {
                best_score = value;
                best_index = index;
            }
        }
        used.insert(best_index);
        best_index
    };
    let important = |entry: &ColorRecord| important_color_score(entry, max_weight);
    let color_temperature =
        |entry: &ColorRecord| entry.rgb[2] + entry.rgb[1] * 0.45 - entry.rgb[0] * 0.85;
    let skin_score =
        |entry: &ColorRecord| skin_likelihood(entry.rgb) * 240.0 + important(entry) * 0.18;
    let cool_score = |entry: &ColorRecord| {
        cool_highlight_likelihood(entry.rgb) * 260.0
            + neutral_highlight_likelihood(entry.rgb) * 150.0
            + entry.luma * 0.95
            + color_temperature(entry) * 0.28
            - (entry.rgb[0] - entry.rgb[2]).max(0.0) * 0.6
    };
    let neutral_score = |entry: &ColorRecord| {
        neutral_highlight_likelihood(entry.rgb) * 230.0 + entry.luma * 0.8 - entry.chroma * 0.45
    };
    let all_indices = (0..colors.len()).collect::<Vec<_>>();
    if has("number") {
        let dark = pick(
            &sorted_indices,
            &|entry| {
                (255.0 - entry.luma) * 1.4 + (entry.weight / max_weight) * 70.0
                    - entry.chroma * 0.15
            },
            &mut used,
        );
        if let Some(index) = category_index.get("number").copied() {
            category_colors[index] = colors.get(dark).map(|entry| entry.rgb);
            used.insert(dark);
        }
    }
    for (id, scorer) in [
        ("className", &cool_score as &dyn Fn(&ColorRecord) -> f64),
        ("functionName", &skin_score),
        ("string", &neutral_score),
        ("markup", &cool_score),
        ("supportVariable", &neutral_score),
    ] {
        if has(id) {
            let color_index = pick(&all_indices, scorer, &mut used);
            if let Some(index) = category_index.get(id).copied() {
                category_colors[index] = colors.get(color_index).map(|entry| entry.rgb);
                used.insert(color_index);
            }
        }
    }
    if has("identifier") {
        let vivid = pick(
            &all_indices,
            &|entry| important(entry) + (entry.rgb[0] - entry.rgb[2]).max(0.0) * 0.35,
            &mut used,
        );
        if let Some(index) = category_index.get("identifier").copied() {
            category_colors[index] = colors.get(vivid).map(|entry| entry.rgb);
            used.insert(vivid);
        }
    }
    let preferred = [
        "operator",
        "comment",
        "keyword",
        "constant",
        "typeName",
        "decorator",
        "property",
        "punctuation",
        "regexp",
        "labelName",
        "namespaceName",
        "tagName",
        "invalid",
    ];
    let mut order = preferred.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    for category in categories {
        if !order.contains(&category.id) {
            order.push(category.id.clone());
        }
    }
    for id in order {
        let Some(&category_pos) = category_index.get(id.as_str()) else {
            continue;
        };
        if category_colors[category_pos].is_some() {
            continue;
        }
        let category = &categories[category_pos];
        let max_alpha = tokens_for_category(category)
            .iter()
            .map(|token| token_alpha(token))
            .fold(0.0, f64::max);
        let preferred_luma = if id == "punctuation" {
            205.0
        } else {
            120.0 + (1.0 - max_alpha) * 110.0
        };
        let existing = category_colors
            .iter()
            .flatten()
            .copied()
            .collect::<Vec<_>>();
        let color_index = pick(
            &all_indices,
            &|candidate| {
                let distance = if existing.is_empty() {
                    0.0
                } else {
                    existing
                        .iter()
                        .map(|rgb| lab_distance(candidate.lab, rgb_to_lab(*rgb)))
                        .fold(f64::INFINITY, f64::min)
                };
                let luma_fit = 255.0 - (candidate.luma - preferred_luma).abs();
                important(candidate) + distance * 0.08 + luma_fit * 0.35
            },
            &mut used,
        );
        if let Some(index) = category_index.get(id.as_str()).copied() {
            category_colors[index] = colors.get(color_index).map(|entry| entry.rgb);
            used.insert(color_index);
        }
    }
    if has("comment") {
        let mut colorful_indices = (0..colors.len()).collect::<Vec<_>>();
        colorful_indices.sort_by(|a, b| {
            colors[*b]
                .chroma
                .partial_cmp(&colors[*a].chroma)
                .unwrap_or(Ordering::Equal)
        });
        if let Some(cyan) = colorful_indices.into_iter().find(|index| {
            let entry = &colors[*index];
            entry.chroma > 45.0
                && entry.weight / max_weight > 0.03
                && entry.rgb[2] >= entry.rgb[0]
                && entry.rgb[1] >= entry.rgb[0]
        }) {
            if let Some(index) = category_index.get("comment").copied() {
                category_colors[index] = Some(colors[cyan].rgb);
            }
        }
    }
    if has("regexp") {
        let mut cool_indices = (0..colors.len()).collect::<Vec<_>>();
        cool_indices.sort_by(|a, b| {
            cool_score(&colors[*b])
                .partial_cmp(&cool_score(&colors[*a]))
                .unwrap_or(Ordering::Equal)
        });
        if let Some(entry_index) = cool_indices.first().copied() {
            if cool_score(&colors[entry_index]) > 210.0 {
                if let Some(index) = category_index.get("regexp").copied() {
                    category_colors[index] = Some(colors[entry_index].rgb);
                }
            }
        }
    }
    categories
        .iter()
        .enumerate()
        .map(|(i, _category)| {
            category_colors[i].unwrap_or_else(|| {
                let position = if categories.len() == 1 {
                    0.0
                } else {
                    i as f64 / (categories.len() - 1) as f64
                };
                let idx = (position * (sorted_indices.len() - 1) as f64).round() as usize;
                sorted_indices
                    .get(idx)
                    .and_then(|color_index| colors.get(*color_index))
                    .map(|entry| entry.rgb)
                    .unwrap_or([80.0, 80.0, 80.0])
            })
        })
        .collect()
}

fn category_colors_from_theme(theme: &Value, categories: &[Category]) -> Vec<[f64; 3]> {
    categories
        .iter()
        .map(|category| {
            let exact = format!("vscode-player {}", category.label);
            let rule = theme
                .get("tokenColors")
                .and_then(Value::as_array)
                .and_then(|rules| {
                    rules
                        .iter()
                        .find(|rule| {
                            rule.get("name").and_then(Value::as_str) == Some(exact.as_str())
                        })
                        .or_else(|| {
                            rules
                                .iter()
                                .find(|rule| scope_matches(rule.get("scope"), category))
                        })
                });
            rule.and_then(|rule| rule.pointer("/settings/foreground").and_then(Value::as_str))
                .map(hex_to_rgb)
                .unwrap_or([80.0, 80.0, 80.0])
        })
        .collect()
}

fn scope_matches(scope: Option<&Value>, category: &Category) -> bool {
    let rule_scopes = match scope {
        Some(Value::Array(values)) => values
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .collect::<Vec<_>>(),
        Some(Value::String(text)) => text.split(',').map(str::trim).collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    category
        .scope
        .split(',')
        .map(str::trim)
        .any(|scope| rule_scopes.contains(&scope))
}

fn render_vscode_theme(
    categories: &[Category],
    category_colors: &[[f64; 3]],
    background: [f64; 3],
) -> Value {
    let token_colors = categories.iter().enumerate().map(|(index, category)| {
        json!({
            "name": format!("vscode-player {}", category.label),
            "scope": category.scope.split(", ").collect::<Vec<_>>(),
            "settings": { "foreground": rgb_to_hex(category_colors.get(index).copied().unwrap_or([80.0, 80.0, 80.0])) },
        })
    }).collect::<Vec<_>>();
    let mut semantic = Map::new();
    for (index, _) in categories.iter().enumerate() {
        semantic.insert(
            format!("vscodePlayer{index}"),
            Value::String(rgb_to_hex(
                category_colors
                    .get(index)
                    .copied()
                    .unwrap_or([80.0, 80.0, 80.0]),
            )),
        );
    }
    json!({
        "name": "vscode-player generated",
        "type": "light",
        "semanticHighlighting": false,
        "colors": {
            "editor.background": rgb_to_hex(background),
            "editor.foreground": rgb_to_hex(categories.iter().position(|c| c.id == "identifier").and_then(|i| category_colors.get(i).copied()).unwrap_or([40.0, 40.0, 40.0])),
        },
        "tokenColors": token_colors,
        "semanticTokenColors": semantic,
    })
}

fn render_palette_text(
    options: &Options,
    categories: &[Category],
    category_colors: &[[f64; 3]],
    background: [f64; 3],
    entries: Option<&[Entry]>,
    theme_input_label: Option<&str>,
) -> String {
    let mut lines = vec![
        "pipeline rust-block-atlas".to_string(),
        format!("mode {}", options.mode.as_str()),
        format!("cols {}", options.cols),
        format!("textCols {}", options.cols),
        format!("background {}", rgb_to_hex(background)),
        format!("glyphAlphaGain {}", options.glyph_alpha_gain),
        format!("atlasPatchWeight {}", options.atlas_patch_weight),
    ];
    if let Some(label) = theme_input_label {
        lines.push(format!("themeInput {label}"));
    }
    for (i, category) in categories.iter().enumerate() {
        lines.push(format!(
            "{:<12} {} scope={}",
            category.id,
            rgb_to_hex(
                category_colors
                    .get(i)
                    .copied()
                    .unwrap_or([80.0, 80.0, 80.0])
            ),
            category.scope
        ));
    }
    lines.push(String::new());
    lines.push("tokens by syntax category".to_string());
    for category in categories {
        lines.push(format!("[{}]", category.id));
        lines.push(format!("  prefix={}", category.prefix));
        for token in tokens_for_category(category) {
            let entry = entries.and_then(|entries| {
                entries
                    .iter()
                    .find(|entry| entry.category_id == category.id && entry.token == token)
            });
            let alpha = entry
                .map(|entry| entry.alpha)
                .unwrap_or_else(|| token_alpha(&token));
            let ink = entry
                .map(|entry| entry.ink)
                .unwrap_or_else(|| token_ink(&token));
            let direction = entry
                .map(|entry| entry.direction)
                .unwrap_or_else(|| token_direction(&token));
            lines.push(format!(
                "  {:<8} alpha={:.2} ink={:.2} direction={}",
                serde_json::to_string(&token).unwrap(),
                alpha,
                ink,
                direction
            ));
        }
    }
    lines.join("\n")
}

fn render_svg(
    options: &Options,
    grid: &[Vec<Cell>],
    entries: &[Entry],
    category_colors: &[[f64; 3]],
    background: [f64; 3],
) -> String {
    let width = (options.cols as f64 * EDITOR_FONT_SIZE * CHAR_ASPECT).ceil() as usize;
    let height = (grid.len() as f64 * EDITOR_FONT_SIZE * LINE_HEIGHT).ceil() as usize;
    let mut rows = String::new();
    for (row_index, row) in grid.iter().enumerate() {
        let mut chunks = String::new();
        for chunk in row_chunks(row, entries) {
            let fill = match chunk.category {
                Some(category) => rgb_to_hex(
                    category_colors
                        .get(category)
                        .copied()
                        .unwrap_or([80.0, 80.0, 80.0]),
                ),
                None => rgb_to_hex(background),
            };
            chunks.push_str(&format!(
                "<tspan fill=\"{fill}\">{}</tspan>",
                escape_html(&chunk.text)
            ));
        }
        let y = (row_index + 1) as f64 * EDITOR_FONT_SIZE * LINE_HEIGHT;
        rows.push_str(&format!("<text x=\"0\" y=\"{y:.2}\">{chunks}</text>\n"));
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">\n\
<rect width=\"100%\" height=\"100%\" fill=\"{}\"/>\n\
<g xml:space=\"preserve\" font-family=\"SFMono-Regular, Consolas, Liberation Mono, Menlo, monospace\" font-size=\"{}\" font-weight=\"{}\">\n{}\
</g>\n</svg>\n",
        rgb_to_hex(background),
        EDITOR_FONT_SIZE,
        FONT_WEIGHT,
        rows,
    )
}

fn render_html(
    categories: &[Category],
    grid: &[Vec<Cell>],
    entries: &[Entry],
    category_colors: &[[f64; 3]],
    background: [f64; 3],
    metadata: &str,
) -> String {
    let css = categories
        .iter()
        .enumerate()
        .map(|(i, category)| {
            format!(
                ".{}{{color:{}}}",
                category.id,
                rgb_to_hex(
                    category_colors
                        .get(i)
                        .copied()
                        .unwrap_or([80.0, 80.0, 80.0])
                )
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let code = grid
        .iter()
        .map(|row| {
            let mut out = String::new();
            for chunk in row_chunks(row, entries) {
                if let Some(category) = chunk.category {
                    out.push_str(&format!(
                        "<span class=\"{}\">{}</span>",
                        categories[category].id,
                        escape_html(&chunk.text)
                    ));
                } else {
                    out.push_str(&escape_html(&chunk.text));
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>vscode-player</title>\n<style>\n  :root {{ color-scheme: dark; }}\n  body {{ margin: 0; background: #101116; color: #f8f8f2; font-family: ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, \"Segoe UI\", sans-serif; }}\n  main {{ min-height: 100vh; display: grid; grid-template-rows: auto 1fr; }}\n  header {{ display: flex; gap: 20px; align-items: baseline; padding: 16px 20px; border-bottom: 1px solid #2c2f3a; background: #171821; }}\n  h1 {{ margin: 0; font-size: 15px; font-weight: 650; letter-spacing: 0; }}\n  .meta {{ color: #a8adbd; font-size: 12px; }}\n  .stage {{ overflow: auto; padding: 18px; }}\n  .art {{ margin: 0; width: max-content; min-width: 100%; background: {}; font-family: \"SFMono-Regular\", Consolas, \"Liberation Mono\", Menlo, monospace; font-size: 3.2px; line-height: {}; font-weight: {}; font-variant-ligatures: none; tab-size: 4; }}\n  .art code {{ display: block; }}\n{}\n</style>\n</head>\n<body>\n<main>\n  <header><h1>vscode-player</h1><div class=\"meta\">{}</div></header>\n  <div class=\"stage\"><pre class=\"art\"><code>{}</code></pre></div>\n</main>\n</body>\n</html>\n",
        rgb_to_hex(background),
        LINE_HEIGHT,
        FONT_WEIGHT,
        css,
        escape_html(metadata),
        code,
    )
}

#[derive(Clone)]
struct Chunk {
    category: Option<usize>,
    text: String,
}

fn row_chunks(row: &[Cell], entries: &[Entry]) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    let mut active: Option<usize> = None;
    let mut text = String::new();
    let flush = |chunks: &mut Vec<Chunk>, active: &mut Option<usize>, text: &mut String| {
        if !text.is_empty() {
            chunks.push(Chunk {
                category: *active,
                text: std::mem::take(text),
            });
            *active = None;
        }
    };
    for cell in row {
        let entry = &entries[cell.entry];
        let category = if entry.alpha == 0.0 {
            None
        } else {
            entry.category
        };
        if category != active {
            flush(&mut chunks, &mut active, &mut text);
        }
        active = category;
        if entry.alpha == 0.0 {
            text.push_str(&" ".repeat(entry.width));
        } else {
            text.push_str(&entry.token);
        }
    }
    flush(&mut chunks, &mut active, &mut text);
    chunks
}

fn emit_code(grid: &[Vec<Cell>], entries: &[Entry]) -> String {
    let mut lines = vec![HEADER.to_string()];
    for row in grid {
        let mut line = String::new();
        for cell in row {
            line.push_str(&entries[cell.entry].token);
        }
        lines.push(line);
    }
    format!("{}\n", lines.join("\n"))
}

fn semantic_token_buffer(
    categories: &[Category],
    grid: &[Vec<Cell>],
    entries: &[Entry],
) -> Vec<u8> {
    let mut data = Vec::<u32>::new();
    let mut state_line = 0usize;
    let mut state_start = 0usize;
    let comment_index = categories
        .iter()
        .position(|category| category.id == "comment")
        .unwrap_or(0);
    push_semantic_token(
        &mut data,
        &mut state_line,
        &mut state_start,
        0,
        0,
        HEADER.chars().count(),
        comment_index,
    );
    for (row_index, row) in grid.iter().enumerate() {
        let mut column = 0usize;
        for chunk in row_chunks(row, entries) {
            if let Some(category) = chunk.category {
                push_semantic_token(
                    &mut data,
                    &mut state_line,
                    &mut state_start,
                    row_index + 1,
                    column,
                    chunk.text.chars().count(),
                    category,
                );
            }
            column += chunk.text.chars().count();
        }
    }
    let mut bytes = Vec::with_capacity(data.len() * 4);
    for value in data {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn push_semantic_token(
    data: &mut Vec<u32>,
    state_line: &mut usize,
    state_start: &mut usize,
    line: usize,
    start: usize,
    length: usize,
    token_type: usize,
) {
    if length == 0 {
        return;
    }
    let delta_line = line - *state_line;
    let delta_start = if delta_line == 0 {
        start - *state_start
    } else {
        start
    };
    data.push(delta_line as u32);
    data.push(delta_start as u32);
    data.push(length as u32);
    data.push(token_type as u32);
    data.push(0);
    *state_line = line;
    *state_start = start;
}

fn write_theme_extension(out_dir: &Path, theme: &Value) -> Result<()> {
    let extension_dir = out_dir.join("vscode-player-theme");
    fs::create_dir_all(extension_dir.join("themes"))?;
    fs::write(
        extension_dir.join("package.json"),
        format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "name": "vscode-player-theme",
                "displayName": "vscode-player generated theme",
                "description": "Generated syntax-category color theme for vscode-player previews.",
                "version": "0.0.1",
                "publisher": "local",
                "engines": { "vscode": "^1.80.0" },
                "categories": ["Themes"],
                "contributes": {
                    "themes": [{
                        "label": "vscode-player generated",
                        "uiTheme": "vs",
                        "path": "./themes/vscode-player-color-theme.json",
                    }]
                }
            }))?
        ),
    )?;
    fs::write(
        extension_dir.join("themes/vscode-player-color-theme.json"),
        format!("{}\n", serde_json::to_string_pretty(theme)?),
    )?;
    println!("Wrote {}", extension_dir.display());
    Ok(())
}

fn frame_record_json(frame: &FrameRecord) -> Value {
    json!({
        "index": frame.index,
        "dir": frame.dir,
        "code": frame.code,
        "semanticTokens": frame.semantic_tokens,
        "theme": frame.theme,
        "palette": frame.palette,
        "themeFrame": frame.theme_frame,
    })
}

fn run_frame_pool<F>(
    label: &str,
    records: &[FrameRecord],
    worker_count: usize,
    worker: F,
) -> Result<Vec<Value>>
where
    F: Fn(&FrameRecord) -> Result<Value> + Sync,
{
    let completed = AtomicUsize::new(0);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(worker_count.max(1))
        .build()
        .context("build rayon worker pool")?;
    let mut results = pool.install(|| {
        records
            .par_iter()
            .map(|frame| {
                let result = worker(frame);
                let done = completed.fetch_add(1, AtomicOrdering::SeqCst) + 1;
                print!(
                    "{label} {done}/{} ({worker_count} workers)\r",
                    records.len()
                );
                let _ = std::io::stdout().flush();
                result
            })
            .collect::<Result<Vec<_>>>()
    })?;
    println!();
    if results.len() != records.len() {
        bail!("worker result count mismatch");
    }
    Ok(std::mem::take(&mut results))
}

#[derive(Clone, Copy)]
struct ThemeOptions {
    threshold: f64,
    min_interval: usize,
    confirm_frames: usize,
    hard_threshold: f64,
    background_threshold: f64,
    background_hard_threshold: f64,
}

fn theme_vector(theme: &Value) -> Vec<f64> {
    let mut colors = Vec::new();
    colors.push(
        theme
            .pointer("/colors/editor.background")
            .and_then(Value::as_str)
            .unwrap_or("#ffffff")
            .to_string(),
    );
    if let Some(rules) = theme.get("tokenColors").and_then(Value::as_array) {
        for rule in rules {
            colors.push(
                rule.pointer("/settings/foreground")
                    .and_then(Value::as_str)
                    .unwrap_or("#000000")
                    .to_string(),
            );
        }
    }
    colors
        .into_iter()
        .flat_map(|hex| hex_to_rgb(hex).into_iter())
        .collect()
}

fn vector_distance(a: &[f64], b: &[f64]) -> f64 {
    let length = a.len().min(b.len()).max(1);
    let total = (0..length)
        .map(|i| {
            let delta = a[i] - b[i];
            delta * delta
        })
        .sum::<f64>();
    (total / length as f64).sqrt()
}

fn rgb_distance_from_vector(a: &[f64], b: &[f64], offset: usize) -> f64 {
    let dr = a.get(offset).copied().unwrap_or(0.0) - b.get(offset).copied().unwrap_or(0.0);
    let dg = a.get(offset + 1).copied().unwrap_or(0.0) - b.get(offset + 1).copied().unwrap_or(0.0);
    let db = a.get(offset + 2).copied().unwrap_or(0.0) - b.get(offset + 2).copied().unwrap_or(0.0);
    ((dr * dr + dg * dg + db * db) / 3.0).sqrt()
}

fn mean_vector(vectors: &[Vec<f64>], start: usize, count: usize) -> Vec<f64> {
    let end = (start + count).min(vectors.len());
    let length = vectors.get(start).map(Vec::len).unwrap_or(0);
    let mut out = vec![0.0; length];
    let mut used = 0.0;
    for vector in vectors.iter().take(end).skip(start) {
        for (j, value) in vector.iter().enumerate().take(length) {
            out[j] += value;
        }
        used += 1.0;
    }
    if used == 0.0 {
        return vectors.get(start).cloned().unwrap_or_default();
    }
    out.iter_mut().for_each(|value| *value /= used);
    out
}

fn compute_theme_keyframes(
    frame_records: &mut [FrameRecord],
    vectors: &[Vec<f64>],
    options: ThemeOptions,
) -> Vec<Keyframe> {
    let mut keyframes = Vec::new();
    if frame_records.is_empty() || vectors.is_empty() {
        return keyframes;
    }
    let mut current_theme_frame = 0usize;
    let mut current_vector = vectors[0].clone();
    keyframes.push(Keyframe {
        frame: 0,
        theme: frame_records[0].theme.clone(),
    });
    frame_records[0].theme_frame = 0;
    for i in 1..frame_records.len() {
        let since_last = i - current_theme_frame;
        let distance = vector_distance(&vectors[i], &current_vector);
        let background_distance = rgb_distance_from_vector(&vectors[i], &current_vector, 0);
        let confirmed = mean_vector(vectors, i, options.confirm_frames);
        let confirmed_distance = vector_distance(&confirmed, &current_vector);
        let confirmed_background_distance =
            rgb_distance_from_vector(&confirmed, &current_vector, 0);
        let enough_gap = since_last >= options.min_interval;
        let hard_cut =
            distance >= options.hard_threshold && since_last >= (options.min_interval / 3).max(1);
        let background_hard_cut = background_distance >= options.background_hard_threshold
            && since_last >= (options.min_interval / 6).min(3).max(1);
        let confirmed_cut = enough_gap && confirmed_distance >= options.threshold;
        let background_confirmed_cut =
            enough_gap && confirmed_background_distance >= options.background_threshold;
        if hard_cut || background_hard_cut || confirmed_cut || background_confirmed_cut {
            current_theme_frame = i;
            current_vector = vectors[i].clone();
            keyframes.push(Keyframe {
                frame: i,
                theme: frame_records[i].theme.clone(),
            });
        }
        frame_records[i].theme_frame = current_theme_frame;
    }
    keyframes
}

fn synthesize_segment_theme(
    candidate_themes: &[Value],
    frame_records: &[FrameRecord],
    keyframe: &Keyframe,
    next: Option<&Keyframe>,
) -> Result<Value> {
    let start = keyframe.frame;
    let end = next.map(|kf| kf.frame).unwrap_or(frame_records.len());
    let mut base_theme = candidate_themes
        .get(start)
        .cloned()
        .context("base theme missing")?;
    let rules = base_theme
        .get("tokenColors")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut bucket_index: HashMap<String, usize> = HashMap::new();
    let mut candidates = Vec::<ColorRecord>::new();
    let mut add_candidate = |rgb: [f64; 3], weight: f64| {
        let hex = rgb_to_hex(rgb);
        if let Some(index) = bucket_index.get(&hex).copied() {
            candidates[index].weight += weight;
            return;
        }
        bucket_index.insert(hex.clone(), candidates.len());
        candidates.push(color_record(hex_to_rgb(hex), weight));
    };
    for frame_index in start..end {
        let theme = &candidate_themes[frame_index];
        if let Some(token_colors) = theme.get("tokenColors").and_then(Value::as_array) {
            for (rule_index, rule) in token_colors.iter().enumerate() {
                let rgb = rule
                    .pointer("/settings/foreground")
                    .and_then(Value::as_str)
                    .map(hex_to_rgb)
                    .unwrap_or([0.0, 0.0, 0.0]);
                let role = role_from_rule(rule, rule_index);
                let mut weight = if frame_index == start { 4.0 } else { 1.0 };
                if role == "function" {
                    weight += if skin_likelihood(rgb) > 0.2 { 5.0 } else { 1.0 };
                }
                if role == "class" || role == "regexp" {
                    weight += if cool_highlight_likelihood(rgb) > 0.2 {
                        5.0
                    } else {
                        1.0
                    };
                }
                if role == "string" {
                    weight += if neutral_highlight_likelihood(rgb) > 0.2 {
                        4.0
                    } else {
                        1.0
                    };
                }
                if role == "number" {
                    weight += if luma(rgb) < 55.0 { 3.0 } else { 0.0 };
                }
                add_candidate(rgb, weight);
            }
        }
    }
    for (rgb, weight) in [
        ([8.0, 8.0, 10.0], 10.0),
        ([246.0, 249.0, 252.0], 8.0),
        ([190.0, 230.0, 255.0], 8.0),
        ([226.0, 154.0, 112.0], 7.0),
        ([174.0, 105.0, 72.0], 5.0),
    ] {
        add_candidate(rgb, weight);
    }
    let mut used = Vec::<[f64; 3]>::new();
    let mut assigned = HashMap::<String, [f64; 3]>::new();
    let has_role = |role: &str| {
        rules
            .iter()
            .enumerate()
            .any(|(i, rule)| role_from_rule(rule, i) == role)
    };
    let assign = |role: &str,
                  scorer: &dyn Fn(&ColorRecord) -> f64,
                  assigned: &mut HashMap<String, [f64; 3]>,
                  used: &mut Vec<[f64; 3]>| {
        if has_role(role) {
            assigned.insert(
                role.to_string(),
                pick_segment_color(&candidates, used, scorer),
            );
        }
    };
    assign(
        "number",
        &|entry| (255.0 - entry.luma) * 1.5 + entry.weight * 16.0 - entry.chroma * 0.2,
        &mut assigned,
        &mut used,
    );
    assign(
        "class",
        &|entry| {
            cool_highlight_likelihood(entry.rgb) * 280.0
                + neutral_highlight_likelihood(entry.rgb) * 120.0
                + entry.luma * 0.8
                + color_temperature(entry) * 0.35
        },
        &mut assigned,
        &mut used,
    );
    assign(
        "function",
        &|entry| skin_likelihood(entry.rgb) * 300.0 + color_importance(entry) * 0.4,
        &mut assigned,
        &mut used,
    );
    assign(
        "string",
        &|entry| {
            neutral_highlight_likelihood(entry.rgb) * 260.0 + entry.luma * 0.7 - entry.chroma * 0.35
        },
        &mut assigned,
        &mut used,
    );
    assign(
        "markup",
        &|entry| {
            cool_highlight_likelihood(entry.rgb) * 250.0
                + neutral_highlight_likelihood(entry.rgb) * 180.0
                + entry.luma * 0.75
                + color_temperature(entry) * 0.28
        },
        &mut assigned,
        &mut used,
    );
    assign(
        "support variable",
        &|entry| {
            neutral_highlight_likelihood(entry.rgb) * 230.0
                + cool_highlight_likelihood(entry.rgb) * 160.0
                + entry.luma * 0.72
                - entry.chroma * 0.18
        },
        &mut assigned,
        &mut used,
    );
    assign(
        "identifier",
        &|entry| color_importance(entry) + (entry.rgb[0] - entry.rgb[2]).max(0.0) * 0.25,
        &mut assigned,
        &mut used,
    );
    assign(
        "comment",
        &|entry| {
            cool_highlight_likelihood(entry.rgb) * 170.0
                + entry.chroma * 1.1
                + color_temperature(entry) * 0.2
        },
        &mut assigned,
        &mut used,
    );
    assign(
        "operator",
        &|entry| color_importance(entry) + (entry.rgb[0] - entry.rgb[1]).max(0.0) * 0.32,
        &mut assigned,
        &mut used,
    );
    for (index, rule) in rules.iter().enumerate() {
        let role = role_from_rule(rule, index);
        if !assigned.contains_key(&role) {
            assigned.insert(
                role.clone(),
                pick_segment_color(&candidates, &mut used, &|entry| color_importance(entry)),
            );
        }
    }
    let token_colors = rules
        .iter()
        .enumerate()
        .map(|(index, rule)| {
            let mut rule = rule.clone();
            let role = role_from_rule(&rule, index);
            let rgb = assigned
                .get(&role)
                .copied()
                .or_else(|| {
                    rule.pointer("/settings/foreground")
                        .and_then(Value::as_str)
                        .map(hex_to_rgb)
                })
                .unwrap_or([80.0, 80.0, 80.0]);
            if !rule.get("settings").map(Value::is_object).unwrap_or(false) {
                rule["settings"] = json!({});
            }
            rule["settings"]["foreground"] = Value::String(rgb_to_hex(rgb));
            rule
        })
        .collect::<Vec<_>>();
    base_theme["tokenColors"] = Value::Array(token_colors);
    Ok(base_theme)
}

fn pick_segment_color(
    candidates: &[ColorRecord],
    used: &mut Vec<[f64; 3]>,
    scorer: &dyn Fn(&ColorRecord) -> f64,
) -> [f64; 3] {
    let viable = candidates
        .iter()
        .filter(|entry| used.iter().all(|rgb| rgb_distance(*rgb, entry.rgb) > 18.0))
        .collect::<Vec<_>>();
    let pool = if viable.is_empty() {
        candidates.iter().collect::<Vec<_>>()
    } else {
        viable
    };
    let mut best = pool[0];
    let mut best_score = f64::NEG_INFINITY;
    for entry in pool {
        let distance_bonus = if used.is_empty() {
            0.0
        } else {
            used.iter()
                .map(|rgb| rgb_distance(*rgb, entry.rgb))
                .fold(f64::INFINITY, f64::min)
                * 0.12
        };
        let value = scorer(entry) + distance_bonus;
        if value > best_score {
            best_score = value;
            best = entry;
        }
    }
    used.push(best.rgb);
    best.rgb
}

fn role_from_rule(rule: &Value, index: usize) -> String {
    rule.get("name")
        .and_then(Value::as_str)
        .map(|name| name.replace("vscode-player ", ""))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| format!("slot{index}"))
}

fn run_cmd(command: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(command)
        .args(args)
        .status()
        .with_context(|| format!("spawn {command}"))?;
    if !status.success() {
        bail!("{command} exited with {status}");
    }
    Ok(())
}

fn path_str(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| anyhow!("non UTF-8 path {}", path.display()))
}

const SCORE_W_COLOR: f64 = 0.20;
const SCORE_W_LUMINANCE: f64 = 0.15;
const SCORE_W_SSIM: f64 = 0.40;
const SCORE_W_EDGE: f64 = 0.25;

#[derive(Clone)]
struct ScoreFrameMetrics {
    frame: usize,
    color: f64,
    luminance: f64,
    ssim: f64,
    edge: f64,
    total: f64,
}

#[derive(Clone)]
struct ScoreTemporal {
    frame_delta_std: f64,
    low_score_ratio: f64,
    stability: f64,
}

#[derive(Clone)]
struct ScoreAggregate {
    total_mean: f64,
    total_std: f64,
    total_min: f64,
    total_max: f64,
    color_mean: f64,
    luminance_mean: f64,
    ssim_mean: f64,
    edge_mean: f64,
    temporal: ScoreTemporal,
    overall: f64,
}

struct TempWorkDir {
    path: PathBuf,
}

impl TempWorkDir {
    fn new(prefix: &str) -> Result<Self> {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let path = std::env::temp_dir().join(format!("{prefix}_{}_{}", std::process::id(), millis));
        fs::create_dir_all(&path).with_context(|| format!("create temp dir {}", path.display()))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempWorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn score_command(args: ScoreArgs) -> Result<()> {
    let names = if args.all {
        find_all_score_names(&args.dist)?
    } else {
        args.names.clone()
    };
    if names.is_empty() {
        bail!("no videos selected; pass names under dist/ or use --all");
    }

    let mut reports = Vec::new();
    let mut errors = Vec::new();
    for name in &names {
        match score_video(&args, name) {
            Ok(report) => reports.push(report),
            Err(err) => {
                eprintln!("\n  x {name}: {err:#}");
                errors.push(name.clone());
            }
        }
    }

    if reports.len() > 1 {
        print_score_summary_table(&reports);
    }
    if reports.is_empty() && !errors.is_empty() {
        bail!("scoring failed for all selected videos");
    }
    Ok(())
}

fn find_all_score_names(dist: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    if !dist.exists() {
        return Ok(names);
    }
    for entry in fs::read_dir(dist).with_context(|| format!("read {}", dist.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() && path.join("manifest.json").exists() {
            if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                names.push(name.to_string());
            }
        }
    }
    names.sort();
    Ok(names)
}

fn score_video(args: &ScoreArgs, name: &str) -> Result<Value> {
    let input_path = PathBuf::from(name);
    let video_dir = if input_path.join("manifest.json").exists() {
        input_path
    } else {
        args.dist.join(name)
    };
    let manifest_path = video_dir.join("manifest.json");
    if !manifest_path.exists() {
        bail!("missing manifest: {}", manifest_path.display());
    }

    let manifest = read_json(&manifest_path)?;
    let source_fps = manifest
        .get("sourceFps")
        .or_else(|| manifest.get("fps"))
        .and_then(Value::as_f64)
        .unwrap_or(24.0);
    let frame_count = manifest
        .get("frameCount")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    if frame_count == 0 {
        bail!("manifest has no frames: {}", manifest_path.display());
    }
    if matches!(args.samples, Some(0)) {
        bail!("--samples must be greater than 0");
    }

    let source_path = resolve_score_source(&manifest, &args.dist)?;
    let label = video_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(name)
        .to_string();
    let sample_label = args
        .samples
        .map(|n| n.to_string())
        .unwrap_or_else(|| "all".to_string());

    println!();
    println!("============================================================");
    println!("  {label}");
    println!("  source    : {}", source_path.display());
    println!("  frames    : {frame_count}  samples: {sample_label}");
    println!("  source FPS: {source_fps}");
    println!("============================================================");

    let sample_indices = score_sample_indices(frame_count, args.samples);
    let frame_dirs = score_frame_dirs(&video_dir, &sample_indices)?;
    let actual_indices = frame_dirs.iter().map(|(idx, _)| *idx).collect::<Vec<_>>();
    if actual_indices.is_empty() {
        bail!(
            "no generated frame directories found in {}",
            video_dir.join("frames").display()
        );
    }
    println!("  sampled generated frames: {}", actual_indices.len());

    let tmp = TempWorkDir::new("vsp_score")?;

    print!("  [1/3] extracting source frames ...");
    std::io::stdout().flush().ok();
    let orig_map =
        extract_score_original_frames(&source_path, source_fps, &actual_indices, tmp.path())?;
    println!(" ok {}", orig_map.len());

    print!("  [2/3] rendering generated SVG frames ...");
    std::io::stdout().flush().ok();
    let gen_map = render_score_svg_frames(&frame_dirs, tmp.path(), args.workers)?;
    println!(" ok {}", gen_map.len());

    let common = actual_indices
        .iter()
        .copied()
        .filter(|idx| orig_map.contains_key(idx) && gen_map.contains_key(idx))
        .collect::<Vec<_>>();
    if common.is_empty() {
        bail!("no common frames between extracted source frames and rendered generated frames");
    }

    println!("  [3/3] scoring frames ({}) ...", common.len());
    let compare_pick = score_compare_picks(&common, args.compare_picks);
    let mut per_frame = Vec::new();
    let mut comparison_pairs: Vec<(RgbImage, RgbImage, ScoreFrameMetrics)> = Vec::new();

    for (done, frame_idx) in common.iter().enumerate() {
        let orig = load_score_image(orig_map.get(frame_idx).unwrap())?;
        let gen = load_score_image(gen_map.get(frame_idx).unwrap())?;
        let gen = resize_score_image(&gen, orig.width(), orig.height());
        let metrics = score_frame(&orig, &gen, *frame_idx);
        if compare_pick.contains(frame_idx) {
            comparison_pairs.push((orig.clone(), gen.clone(), metrics.clone()));
        }
        per_frame.push(metrics);
        let done = done + 1;
        if done % 10 == 0 || done == common.len() {
            println!("       {done}/{}", common.len());
        }
    }

    if !args.no_comparison && !comparison_pairs.is_empty() {
        let out_path = video_dir.join("score_comparison.png");
        make_score_comparison_image(&comparison_pairs, &out_path)
            .with_context(|| format!("write {}", out_path.display()))?;
        println!("  comparison: {}", out_path.display());
    }

    let aggregate = score_aggregate(&per_frame);
    let report = score_report_json(
        &label,
        &source_path,
        frame_count,
        source_fps,
        &per_frame,
        &aggregate,
    );

    if !args.no_report {
        let report_path = video_dir.join("score_report.json");
        fs::write(
            &report_path,
            format!("{}\n", serde_json::to_string_pretty(&report)?),
        )
        .with_context(|| format!("write {}", report_path.display()))?;
        println!("  report    : {}", report_path.display());
    }

    print_score_report_summary(&label, &aggregate);
    Ok(report)
}

fn resolve_score_source(manifest: &Value, dist: &Path) -> Result<PathBuf> {
    let source = manifest
        .get("source")
        .and_then(Value::as_str)
        .context("manifest source missing")?;
    let path = PathBuf::from(source);
    if path.exists() {
        return Ok(path);
    }
    let alt = dist.join(path.file_name().unwrap_or_default());
    if alt.exists() {
        return Ok(alt);
    }
    bail!("source video not found: {source}");
}

fn score_sample_indices(frame_count: usize, samples: Option<usize>) -> Vec<usize> {
    match samples {
        None => (0..frame_count).collect(),
        Some(n) if n >= frame_count => (0..frame_count).collect(),
        Some(1) => vec![0],
        Some(n) => {
            let step = (frame_count - 1) as f64 / (n - 1) as f64;
            let mut out = (0..n)
                .map(|i| ((i as f64 * step).round() as usize).min(frame_count - 1))
                .collect::<Vec<_>>();
            out.sort_unstable();
            out.dedup();
            out
        }
    }
}

fn score_frame_dirs(video_dir: &Path, sample_indices: &[usize]) -> Result<Vec<(usize, PathBuf)>> {
    let wanted = sample_indices.iter().copied().collect::<HashSet<_>>();
    let frames_dir = video_dir.join("frames");
    let mut dirs = Vec::new();
    for entry in
        fs::read_dir(&frames_dir).with_context(|| format!("read {}", frames_dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(idx) = name.parse::<usize>() else {
            continue;
        };
        if wanted.contains(&idx) {
            dirs.push((idx, path));
        }
    }
    dirs.sort_by_key(|(idx, _)| *idx);
    Ok(dirs)
}

fn frame_select_expression(frame_indices: &[usize]) -> String {
    let mut sorted = frame_indices.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut compact: Vec<(usize, usize)> = Vec::new();
    for idx in sorted {
        if let Some((_, end)) = compact.last_mut() {
            if idx == *end + 1 {
                *end = idx;
                continue;
            }
        }
        compact.push((idx, idx));
    }

    compact
        .iter()
        .map(|(start, end)| {
            if start == end {
                format!("eq(n\\,{start})")
            } else {
                format!("between(n\\,{start}\\,{end})")
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

fn extract_score_original_frames(
    video_path: &Path,
    fps: f64,
    frame_indices: &[usize],
    tmp_dir: &Path,
) -> Result<HashMap<usize, PathBuf>> {
    if frame_indices.is_empty() {
        return Ok(HashMap::new());
    }
    let select_expr = frame_select_expression(frame_indices);
    let out_pattern = tmp_dir.join("orig_%06d.png");
    let filter = format!("fps={fps},select='{select_expr}',setpts=N/TB");
    let output = Command::new("ffmpeg")
        .arg("-y")
        .arg("-i")
        .arg(video_path)
        .arg("-vf")
        .arg(filter)
        .arg("-vsync")
        .arg("vfr")
        .arg("-start_number")
        .arg("0")
        .arg(&out_pattern)
        .output()
        .with_context(|| "spawn ffmpeg for source frame extraction")?;
    if !output.status.success() {
        bail!(
            "ffmpeg failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let mut pngs = fs::read_dir(tmp_dir)?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|name| name.starts_with("orig_") && name.ends_with(".png"))
        })
        .collect::<Vec<_>>();
    pngs.sort();

    let mut sorted_indices = frame_indices.to_vec();
    sorted_indices.sort_unstable();
    sorted_indices.dedup();
    let mut mapping = HashMap::new();
    for (idx, frame_idx) in sorted_indices.iter().copied().enumerate() {
        if let Some(path) = pngs.get(idx) {
            mapping.insert(frame_idx, path.clone());
        }
    }
    if mapping.len() != sorted_indices.len() {
        bail!(
            "ffmpeg extracted {}/{} requested frames",
            mapping.len(),
            sorted_indices.len()
        );
    }
    Ok(mapping)
}

fn render_score_svg_frames(
    frame_dirs: &[(usize, PathBuf)],
    tmp_dir: &Path,
    workers: usize,
) -> Result<HashMap<usize, PathBuf>> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(workers.max(1))
        .build()?;
    let rendered: Result<Vec<(usize, PathBuf)>> = pool.install(|| {
        frame_dirs
            .par_iter()
            .map(|(frame_idx, frame_dir)| {
                let svg = frame_dir.join("vscode-player.svg");
                if !svg.exists() {
                    bail!("missing SVG: {}", svg.display());
                }
                let out_png = tmp_dir.join(format!("gen_{frame_idx:06}.png"));
                let output = Command::new("rsvg-convert")
                    .arg(&svg)
                    .arg("-o")
                    .arg(&out_png)
                    .output()
                    .with_context(|| "spawn rsvg-convert")?;
                if !output.status.success() {
                    bail!(
                        "rsvg-convert failed for {}:\n{}",
                        svg.display(),
                        String::from_utf8_lossy(&output.stderr)
                    );
                }
                Ok((*frame_idx, out_png))
            })
            .collect()
    });
    Ok(rendered?.into_iter().collect())
}

fn score_compare_picks(common: &[usize], compare_picks: usize) -> HashSet<usize> {
    if common.is_empty() {
        return HashSet::new();
    }
    let n = if compare_picks == 0 {
        common.len()
    } else {
        compare_picks.min(common.len())
    };
    if n == 1 {
        return HashSet::from([common[0]]);
    }
    (0..n)
        .map(|i| common[(i * (common.len() - 1) + (n - 1) / 2) / (n - 1)])
        .collect()
}

fn load_score_image(path: &Path) -> Result<RgbImage> {
    Ok(image::open(path)
        .with_context(|| format!("open image {}", path.display()))?
        .to_rgb8())
}

fn resize_score_image(img: &RgbImage, width: u32, height: u32) -> RgbImage {
    if img.width() == width && img.height() == height {
        return img.clone();
    }
    image::imageops::resize(img, width, height, FilterType::Lanczos3)
}

fn resize_score_long_edge(img: &RgbImage, max_edge: u32) -> RgbImage {
    let long_edge = img.width().max(img.height());
    if long_edge <= max_edge {
        return img.clone();
    }
    let scale = max_edge as f64 / long_edge as f64;
    let width = ((img.width() as f64 * scale).round() as u32).max(1);
    let height = ((img.height() as f64 * scale).round() as u32).max(1);
    resize_score_image(img, width, height)
}

fn score_frame(orig: &RgbImage, gen: &RgbImage, frame: usize) -> ScoreFrameMetrics {
    let color = color_histogram_similarity(orig, gen);
    let luminance = luminance_similarity(orig, gen);
    let ssim = ssim_similarity(orig, gen);
    let edge = edge_similarity(orig, gen);
    let total = SCORE_W_COLOR * color
        + SCORE_W_LUMINANCE * luminance
        + SCORE_W_SSIM * ssim
        + SCORE_W_EDGE * edge;
    ScoreFrameMetrics {
        frame,
        color: round4(color),
        luminance: round4(luminance),
        ssim: round4(ssim),
        edge: round4(edge),
        total: round4(total),
    }
}

fn color_histogram_similarity(a: &RgbImage, b: &RgbImage) -> f64 {
    let small_a = resize_score_long_edge(a, 256);
    let small_b = resize_score_image(
        &resize_score_long_edge(b, 256),
        small_a.width(),
        small_a.height(),
    );
    let lab_a = rgb_image_to_lab(&small_a);
    let lab_b = rgb_image_to_lab(&small_b);
    let delta = lab_a
        .iter()
        .zip(lab_b.iter())
        .map(|(la, lb)| score_lab_delta(*la, *lb))
        .collect::<Vec<_>>();

    let mean_score = (-mean(&delta) / 28.0).exp();
    let p90_score = (-percentile(&delta, 90.0) / 45.0).exp();

    let mut hist_scores = Vec::new();
    for (channel, min, max) in [(0, 0.0, 100.0), (1, -128.0, 128.0), (2, -128.0, 128.0)] {
        let values_a = lab_channel_values(&lab_a, channel);
        let values_b = lab_channel_values(&lab_b, channel);
        hist_scores.push(bhattacharyya(
            &histogram(&values_a, 32, min, max),
            &histogram(&values_b, 32, min, max),
        ));
    }
    let hist_score = mean(&hist_scores);

    let chroma_values = lab_a
        .iter()
        .map(|lab| (lab.a * lab.a + lab.b * lab.b).sqrt())
        .collect::<Vec<_>>();
    let threshold = 18.0_f64.max(percentile(&chroma_values, 88.0));
    let mut saturated_delta = Vec::new();
    for (idx, chroma_value) in chroma_values.iter().enumerate() {
        if *chroma_value >= threshold {
            saturated_delta.push(delta[idx]);
        }
    }
    let min_count = 12_usize.max((chroma_values.len() as f64 * 0.01) as usize);
    let saturated_score = if saturated_delta.len() >= min_count {
        (-mean(&saturated_delta) / 36.0).exp()
    } else {
        hist_score
    };

    0.40 * mean_score + 0.20 * p90_score + 0.20 * hist_score + 0.20 * saturated_score
}

fn luminance_similarity(a: &RgbImage, b: &RgbImage) -> f64 {
    let small_a = resize_score_long_edge(a, 256);
    let small_b = resize_score_image(
        &resize_score_long_edge(b, 256),
        small_a.width(),
        small_a.height(),
    );
    let ga = gray_values(&small_a);
    let gb = gray_values(&small_b);

    let hist_sim = bhattacharyya(&histogram(&ga, 64, 0.0, 1.0), &histogram(&gb, 64, 0.0, 1.0));
    let mean_diff = (mean(&ga) - mean(&gb)).abs();
    let mean_sim = (1.0 - mean_diff * 2.0).max(0.0);
    let contrast_diff = (stddev(&ga) - stddev(&gb)).abs();
    let contrast_sim = (1.0 - contrast_diff * 3.0).max(0.0);
    let local = ga
        .iter()
        .zip(gb.iter())
        .map(|(x, y)| (x - y).abs())
        .collect::<Vec<_>>();
    let local_sim = (-mean(&local) * 3.2).exp();

    0.42 * hist_sim + 0.20 * mean_sim + 0.18 * contrast_sim + 0.20 * local_sim
}

fn ssim_similarity(a: &RgbImage, b: &RgbImage) -> f64 {
    let small_a = resize_score_long_edge(a, 320);
    let small_b = resize_score_image(
        &resize_score_long_edge(b, 320),
        small_a.width(),
        small_a.height(),
    );
    let mut scores = Vec::new();
    let mut weights = Vec::new();
    for (scale, weight, win) in [
        (1.0, 0.55, 8usize),
        (0.5, 0.30, 8usize),
        (0.25, 0.15, 6usize),
    ] {
        let (sa, sb) = if scale == 1.0 {
            (small_a.clone(), small_b.clone())
        } else {
            let width = ((small_a.width() as f64 * scale).round() as u32).max(1);
            let height = ((small_a.height() as f64 * scale).round() as u32).max(1);
            (
                resize_score_image(&small_a, width, height),
                resize_score_image(&small_b, width, height),
            )
        };
        if sa.width().min(sa.height()) < win as u32 {
            continue;
        }
        let raw = ssim_window(
            &gray_values(&sa),
            &gray_values(&sb),
            sa.width() as usize,
            sa.height() as usize,
            win,
        );
        scores.push((raw + 1.0) / 2.0);
        weights.push(weight);
    }
    weighted_average(&scores, &weights)
}

fn edge_similarity(a: &RgbImage, b: &RgbImage) -> f64 {
    let small_a = resize_score_long_edge(a, 320);
    let small_b = resize_score_image(
        &resize_score_long_edge(b, 320),
        small_a.width(),
        small_a.height(),
    );
    let ma = sobel_magnitude(&small_a);
    let mb = sobel_magnitude(&small_b);
    let ta = 0.08_f64.max(percentile(&ma, 82.0));
    let tb = 0.08_f64.max(percentile(&mb, 82.0));

    let mut inter = 0.0;
    let mut ea_sum = 0.0;
    let mut eb_sum = 0.0;
    for (a_edge, b_edge) in ma.iter().map(|v| *v >= ta).zip(mb.iter().map(|v| *v >= tb)) {
        if a_edge {
            ea_sum += 1.0;
        }
        if b_edge {
            eb_sum += 1.0;
        }
        if a_edge && b_edge {
            inter += 1.0;
        }
    }
    let precision = inter / (eb_sum + 1e-9);
    let recall = inter / (ea_sum + 1e-9);
    let f1 = 2.0 * precision * recall / (precision + recall + 1e-9);

    let ma_mean = mean(&ma);
    let mb_mean = mean(&mb);
    let mut dot = 0.0;
    let mut na = 0.0;
    let mut nb = 0.0;
    for (av, bv) in ma.iter().zip(mb.iter()) {
        let ac = av - ma_mean;
        let bc = bv - mb_mean;
        dot += ac * bc;
        na += ac * ac;
        nb += bc * bc;
    }
    let corr = (dot / ((na.sqrt() * nb.sqrt()) + 1e-9)).clamp(-1.0, 1.0);
    let corr = ((corr + 1.0) / 2.0).clamp(0.0, 1.0);
    let hist = bhattacharyya(&histogram(&ma, 64, 0.0, 1.0), &histogram(&mb, 64, 0.0, 1.0));
    0.45 * f1 + 0.35 * corr + 0.20 * hist
}

fn rgb_image_to_lab(img: &RgbImage) -> Vec<Lab> {
    img.pixels()
        .map(|pixel| rgb_to_lab([pixel[0] as f64, pixel[1] as f64, pixel[2] as f64]))
        .collect()
}

fn lab_channel_values(values: &[Lab], channel: usize) -> Vec<f64> {
    values
        .iter()
        .map(|lab| match channel {
            0 => lab.l,
            1 => lab.a,
            _ => lab.b,
        })
        .collect()
}

fn score_lab_delta(a: Lab, b: Lab) -> f64 {
    ((a.l - b.l).powi(2) + (a.a - b.a).powi(2) + (a.b - b.b).powi(2)).sqrt()
}

fn gray_values(img: &RgbImage) -> Vec<f64> {
    img.pixels()
        .map(|pixel| {
            (0.2126 * pixel[0] as f64 + 0.7152 * pixel[1] as f64 + 0.0722 * pixel[2] as f64) / 255.0
        })
        .collect()
}

fn ssim_window(x: &[f64], y: &[f64], width: usize, height: usize, win: usize) -> f64 {
    let c1 = 0.01_f64.powi(2);
    let c2 = 0.03_f64.powi(2);
    let mut values = Vec::new();
    let mut row = 0;
    while row + win <= height {
        let mut col = 0;
        while col + win <= width {
            let mut xs = Vec::with_capacity(win * win);
            let mut ys = Vec::with_capacity(win * win);
            for yy in row..row + win {
                let offset = yy * width;
                for xx in col..col + win {
                    xs.push(x[offset + xx]);
                    ys.push(y[offset + xx]);
                }
            }
            let mx = mean(&xs);
            let my = mean(&ys);
            let vx = variance(&xs);
            let vy = variance(&ys);
            let cxy = xs
                .iter()
                .zip(ys.iter())
                .map(|(a, b)| (a - mx) * (b - my))
                .sum::<f64>()
                / xs.len() as f64;
            let num = (2.0 * mx * my + c1) * (2.0 * cxy + c2);
            let den = (mx.powi(2) + my.powi(2) + c1) * (vx + vy + c2);
            values.push(if den != 0.0 { num / den } else { 0.0 });
            col += win;
        }
        row += win;
    }
    mean(&values)
}

fn sobel_magnitude(img: &RgbImage) -> Vec<f64> {
    let width = img.width() as usize;
    let height = img.height() as usize;
    let gray = gray_values(img);
    let sobel_x = [[-1.0, 0.0, 1.0], [-2.0, 0.0, 2.0], [-1.0, 0.0, 1.0]];
    let sobel_y = [[-1.0, -2.0, -1.0], [0.0, 0.0, 0.0], [1.0, 2.0, 1.0]];
    let mut out = vec![0.0; width * height];
    let mut max_value = 0.0_f64;
    for y in 0..height {
        for x in 0..width {
            let mut sx = 0.0;
            let mut sy = 0.0;
            for ky in 0..3 {
                for kx in 0..3 {
                    let yy = (y as isize + ky as isize - 1).clamp(0, height as isize - 1) as usize;
                    let xx = (x as isize + kx as isize - 1).clamp(0, width as isize - 1) as usize;
                    let value = gray[yy * width + xx];
                    sx += sobel_x[ky][kx] * value;
                    sy += sobel_y[ky][kx] * value;
                }
            }
            let mag = (sx * sx + sy * sy).sqrt();
            out[y * width + x] = mag;
            max_value = max_value.max(mag);
        }
    }
    if max_value > 0.0 {
        for value in &mut out {
            *value /= max_value + 1e-9;
        }
    }
    out
}

fn histogram(values: &[f64], bins: usize, min: f64, max: f64) -> Vec<f64> {
    let mut hist = vec![0.0; bins];
    if values.is_empty() || bins == 0 || max <= min {
        return hist;
    }
    let scale = bins as f64 / (max - min);
    for value in values {
        let mut idx = ((*value - min) * scale).floor() as isize;
        if idx < 0 {
            idx = 0;
        }
        if idx >= bins as isize {
            idx = bins as isize - 1;
        }
        hist[idx as usize] += 1.0;
    }
    hist
}

fn bhattacharyya(a_hist: &[f64], b_hist: &[f64]) -> f64 {
    let a_sum = a_hist.iter().sum::<f64>() + 1e-9;
    let b_sum = b_hist.iter().sum::<f64>() + 1e-9;
    a_hist
        .iter()
        .zip(b_hist.iter())
        .map(|(a, b)| ((a / a_sum) * (b / b_sum)).sqrt())
        .sum()
}

fn percentile(values: &[f64], pct: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
    let pos = (pct / 100.0).clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi {
        sorted[lo]
    } else {
        let t = pos - lo as f64;
        sorted[lo] * (1.0 - t) + sorted[hi] * t
    }
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

fn variance(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let avg = mean(values);
    values.iter().map(|v| (v - avg).powi(2)).sum::<f64>() / values.len() as f64
}

fn stddev(values: &[f64]) -> f64 {
    variance(values).sqrt()
}

fn weighted_average(values: &[f64], weights: &[f64]) -> f64 {
    let total_weight = weights.iter().sum::<f64>();
    if values.is_empty() || total_weight == 0.0 {
        return 0.0;
    }
    values
        .iter()
        .zip(weights.iter())
        .map(|(value, weight)| value * weight)
        .sum::<f64>()
        / total_weight
}

fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

fn score_aggregate(per_frame: &[ScoreFrameMetrics]) -> ScoreAggregate {
    let totals = per_frame.iter().map(|m| m.total).collect::<Vec<_>>();
    let colors = per_frame.iter().map(|m| m.color).collect::<Vec<_>>();
    let lums = per_frame.iter().map(|m| m.luminance).collect::<Vec<_>>();
    let ssims = per_frame.iter().map(|m| m.ssim).collect::<Vec<_>>();
    let edges = per_frame.iter().map(|m| m.edge).collect::<Vec<_>>();
    let temporal = temporal_consistency(&totals);
    let total_mean = round4(mean(&totals));
    let overall = round4(total_mean * (0.8 + 0.2 * temporal.stability));
    ScoreAggregate {
        total_mean,
        total_std: round4(stddev(&totals)),
        total_min: round4(totals.iter().copied().fold(f64::INFINITY, f64::min)),
        total_max: round4(totals.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
        color_mean: round4(mean(&colors)),
        luminance_mean: round4(mean(&lums)),
        ssim_mean: round4(mean(&ssims)),
        edge_mean: round4(mean(&edges)),
        temporal,
        overall,
    }
}

fn temporal_consistency(scores: &[f64]) -> ScoreTemporal {
    if scores.len() < 2 {
        return ScoreTemporal {
            frame_delta_std: 0.0,
            low_score_ratio: 0.0,
            stability: 1.0,
        };
    }
    let deltas = scores
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .collect::<Vec<_>>();
    let delta_std = stddev(&deltas);
    let low_ratio =
        scores.iter().filter(|score| **score < 0.5).count() as f64 / scores.len() as f64;
    let stability = ((1.0 - delta_std * 3.0).max(0.0) * (1.0 - low_ratio)).max(0.0);
    ScoreTemporal {
        frame_delta_std: round4(delta_std),
        low_score_ratio: round4(low_ratio),
        stability: round4(stability),
    }
}

fn score_report_json(
    name: &str,
    source_path: &Path,
    frame_count: usize,
    source_fps: f64,
    per_frame: &[ScoreFrameMetrics],
    aggregate: &ScoreAggregate,
) -> Value {
    json!({
        "name": name,
        "source": source_path.to_string_lossy(),
        "frame_count": frame_count,
        "sampled": per_frame.len(),
        "source_fps": source_fps,
        "weights": {
            "color": SCORE_W_COLOR,
            "luminance": SCORE_W_LUMINANCE,
            "ssim": SCORE_W_SSIM,
            "edge": SCORE_W_EDGE,
        },
        "aggregate": score_aggregate_json(aggregate),
        "per_frame": per_frame.iter().map(score_frame_metrics_json).collect::<Vec<_>>(),
    })
}

fn score_aggregate_json(aggregate: &ScoreAggregate) -> Value {
    json!({
        "total_mean": aggregate.total_mean,
        "total_std": aggregate.total_std,
        "total_min": aggregate.total_min,
        "total_max": aggregate.total_max,
        "color_mean": aggregate.color_mean,
        "luminance_mean": aggregate.luminance_mean,
        "ssim_mean": aggregate.ssim_mean,
        "edge_mean": aggregate.edge_mean,
        "temporal": {
            "frame_delta_std": aggregate.temporal.frame_delta_std,
            "low_score_ratio": aggregate.temporal.low_score_ratio,
            "stability": aggregate.temporal.stability,
        },
        "overall": aggregate.overall,
    })
}

fn score_frame_metrics_json(metrics: &ScoreFrameMetrics) -> Value {
    json!({
        "color": metrics.color,
        "luminance": metrics.luminance,
        "ssim": metrics.ssim,
        "edge": metrics.edge,
        "total": metrics.total,
        "frame": metrics.frame,
    })
}

fn make_score_comparison_image(
    pairs: &[(RgbImage, RgbImage, ScoreFrameMetrics)],
    out_path: &Path,
) -> Result<()> {
    let thumb_w = 240u32;
    let thumb_h = 180u32;
    let margin = 6u32;
    let label_h = 18u32;
    let cols = if pairs.len() <= 10 {
        pairs.len().min(5).max(1) as u32
    } else if pairs.len() <= 30 {
        5
    } else {
        pairs.len().min(8) as u32
    };
    let rows = (pairs.len() as u32 + cols - 1) / cols;
    let cell_w = thumb_w * 2 + margin * 3;
    let cell_h = thumb_h + label_h + margin * 2;
    let width = cell_w * cols + margin;
    let height = cell_h * rows + margin;
    let mut canvas = RgbImage::from_pixel(width, height, image::Rgb([20, 20, 20]));

    for (pair_idx, (orig, gen, metrics)) in pairs.iter().enumerate() {
        let col = pair_idx as u32 % cols;
        let row = pair_idx as u32 / cols;
        let ox = margin + col * cell_w;
        let oy = margin + row * cell_h;
        let orig_thumb = resize_score_image(orig, thumb_w, thumb_h);
        let gen_thumb = resize_score_image(gen, thumb_w, thumb_h);
        image::imageops::replace(
            &mut canvas,
            &orig_thumb,
            (ox + margin) as i64,
            (oy + label_h) as i64,
        );
        image::imageops::replace(
            &mut canvas,
            &gen_thumb,
            (ox + margin * 2 + thumb_w) as i64,
            (oy + label_h) as i64,
        );

        let bar_w = thumb_w * 2 + margin;
        fill_rect(
            &mut canvas,
            ox + margin,
            oy + label_h - 5,
            bar_w,
            3,
            [50, 50, 50],
        );
        let score_w = ((bar_w as f64 * metrics.total.clamp(0.0, 1.0)).round() as u32).max(2);
        let color = if metrics.total >= 0.7 {
            [60, 200, 80]
        } else if metrics.total >= 0.5 {
            [200, 180, 40]
        } else {
            [220, 60, 60]
        };
        fill_rect(
            &mut canvas,
            ox + margin,
            oy + label_h - 5,
            score_w,
            3,
            color,
        );
        fill_rect(
            &mut canvas,
            ox + margin + thumb_w + margin / 2,
            oy + label_h,
            1,
            thumb_h,
            [80, 80, 80],
        );
    }

    canvas.save(out_path)?;
    Ok(())
}

fn fill_rect(img: &mut RgbImage, x: u32, y: u32, width: u32, height: u32, color: [u8; 3]) {
    let max_x = (x + width).min(img.width());
    let max_y = (y + height).min(img.height());
    for yy in y..max_y {
        for xx in x..max_x {
            img.put_pixel(xx, yy, image::Rgb(color));
        }
    }
}

fn print_score_report_summary(name: &str, aggregate: &ScoreAggregate) {
    println!();
    println!("  {name}");
    println!("  overall   : {:>6.2}%", aggregate.overall * 100.0);
    println!(
        "  mean      : {:>6.2}% +/- {:.3}",
        aggregate.total_mean * 100.0,
        aggregate.total_std
    );
    println!(
        "  min / max : {:>6.2}% / {:>6.2}%",
        aggregate.total_min * 100.0,
        aggregate.total_max * 100.0
    );
    println!("  color     : {:>6.2}%", aggregate.color_mean * 100.0);
    println!("  luminance : {:>6.2}%", aggregate.luminance_mean * 100.0);
    println!("  ssim      : {:>6.2}%", aggregate.ssim_mean * 100.0);
    println!("  edge      : {:>6.2}%", aggregate.edge_mean * 100.0);
    println!(
        "  stability : {:>6.2}%",
        aggregate.temporal.stability * 100.0
    );
}

fn print_score_summary_table(reports: &[Value]) {
    println!();
    println!("========================================================================");
    println!("  video           overall   color   luminance   ssim    edge   stability");
    println!("------------------------------------------------------------------------");
    for report in reports {
        let name = report.get("name").and_then(Value::as_str).unwrap_or("");
        let aggregate = report.get("aggregate").unwrap_or(&Value::Null);
        let temporal = aggregate.get("temporal").unwrap_or(&Value::Null);
        println!(
            "  {:<14} {:>6.2}% {:>6.2}% {:>9.2}% {:>6.2}% {:>6.2}% {:>8.2}%",
            name,
            aggregate
                .get("overall")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                * 100.0,
            aggregate
                .get("color_mean")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                * 100.0,
            aggregate
                .get("luminance_mean")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                * 100.0,
            aggregate
                .get("ssim_mean")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                * 100.0,
            aggregate
                .get("edge_mean")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                * 100.0,
            temporal
                .get("stability")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                * 100.0,
        );
    }
    println!("========================================================================");
}

fn read_json<P: AsRef<Path>>(path: P) -> Result<Value> {
    let text = fs::read_to_string(path.as_ref())
        .with_context(|| format!("read json {}", path.as_ref().display()))?;
    Ok(serde_json::from_str(&text)?)
}

fn sample_colors(points: &[[f64; 3]], limit: usize) -> Vec<[f64; 3]> {
    if limit == 0 || points.len() <= limit {
        return points.to_vec();
    }
    let stride = points.len() as f64 / limit as f64;
    (0..limit)
        .map(|i| points[(i as f64 * stride).floor() as usize])
        .collect()
}

fn color_record(rgb: [f64; 3], weight: f64) -> ColorRecord {
    ColorRecord {
        rgb,
        lab: rgb_to_lab(rgb),
        luma: luma(rgb),
        chroma: chroma(rgb),
        weight,
    }
}

fn important_color_score(entry: &ColorRecord, max_weight: f64) -> f64 {
    let weight_score = if max_weight > 0.0 {
        entry.weight / max_weight
    } else {
        0.0
    };
    let midtone = 1.0 - (entry.luma - 128.0).abs() / 128.0;
    weight_score * 160.0 + entry.chroma * 1.2 + midtone.max(0.0) * 24.0
}

fn color_temperature(entry: &ColorRecord) -> f64 {
    entry.rgb[2] + entry.rgb[1] * 0.45 - entry.rgb[0] * 0.85
}

fn color_importance(entry: &ColorRecord) -> f64 {
    entry.weight * 18.0
        + entry.chroma * 0.9
        + skin_likelihood(entry.rgb) * 180.0
        + cool_highlight_likelihood(entry.rgb) * 180.0
        + neutral_highlight_likelihood(entry.rgb) * 130.0
        + (1.0 - (entry.luma - 128.0).abs() / 128.0).max(0.0) * 28.0
}

fn foreground_for_rendered_target(target: [f64; 3], background: [f64; 3], alpha: f64) -> [f64; 3] {
    clipped([
        background[0] + (target[0] - background[0]) / alpha,
        background[1] + (target[1] - background[1]) / alpha,
        background[2] + (target[2] - background[2]) / alpha,
    ])
}

fn luma(rgb: [f64; 3]) -> f64 {
    rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722
}

fn chroma(rgb: [f64; 3]) -> f64 {
    rgb[0].max(rgb[1]).max(rgb[2]) - rgb[0].min(rgb[1]).min(rgb[2])
}

fn rgb_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn skin_likelihood(rgb: [f64; 3]) -> f64 {
    let (r, g, b) = (rgb[0], rgb[1], rgb[2]);
    let lum = luma(rgb);
    let c = chroma(rgb);
    if lum < 38.0 || lum > 235.0 || c < 18.0 || r <= g || g <= b {
        return 0.0;
    }
    let rg = r / g.max(1.0);
    let gb = g / b.max(1.0);
    let rb = r - b;
    let warm = ((rg - 1.02) / 0.55).clamp(0.0, 1.0) * ((gb - 1.02) / 0.75).clamp(0.0, 1.0);
    let separation = (rb / 95.0).clamp(0.0, 1.0);
    let midtone = (1.0 - (lum - 132.0).abs() / 120.0).clamp(0.0, 1.0);
    ((warm * 0.55 + separation * 0.3 + midtone * 0.15) * (c / 80.0).clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

fn cool_highlight_likelihood(rgb: [f64; 3]) -> f64 {
    let lum = luma(rgb);
    if lum < 168.0 {
        return 0.0;
    }
    let coolness = ((rgb[2] + rgb[1] - rgb[0] * 1.55) / 180.0).clamp(0.0, 1.0);
    let brightness = ((lum - 168.0) / 80.0).clamp(0.0, 1.0);
    let low_warmth = 1.0 - ((rgb[0] - rgb[2]) / 80.0).clamp(0.0, 1.0);
    (brightness * (0.45 + coolness * 0.45 + low_warmth * 0.1)).clamp(0.0, 1.0)
}

fn neutral_highlight_likelihood(rgb: [f64; 3]) -> f64 {
    let lum = luma(rgb);
    if lum < 184.0 {
        return 0.0;
    }
    ((lum - 184.0) / 62.0).clamp(0.0, 1.0) * (1.0 - chroma(rgb) / 95.0).clamp(0.0, 1.0)
}

fn mix_rgb(a: [f64; 3], b: [f64; 3], amount: f64) -> [f64; 3] {
    [
        a[0] * (1.0 - amount) + b[0] * amount,
        a[1] * (1.0 - amount) + b[1] * amount,
        a[2] * (1.0 - amount) + b[2] * amount,
    ]
}

fn scale_luma(rgb: [f64; 3], target_luma: f64) -> [f64; 3] {
    let ratio = target_luma / luma(rgb).max(1.0);
    [rgb[0] * ratio, rgb[1] * ratio, rgb[2] * ratio]
}

fn clipped(rgb: [f64; 3]) -> [f64; 3] {
    [
        rgb[0].clamp(0.0, 255.0),
        rgb[1].clamp(0.0, 255.0),
        rgb[2].clamp(0.0, 255.0),
    ]
}

fn blend(background: [f64; 3], foreground: [f64; 3], alpha: f64) -> [f64; 3] {
    [
        background[0] * (1.0 - alpha) + foreground[0] * alpha,
        background[1] * (1.0 - alpha) + foreground[1] * alpha,
        background[2] * (1.0 - alpha) + foreground[2] * alpha,
    ]
}

fn average_rgb(values: &[[f64; 3]]) -> [f64; 3] {
    if values.is_empty() {
        return [0.0, 0.0, 0.0];
    }
    let mut out = [0.0; 3];
    for rgb in values {
        out[0] += rgb[0];
        out[1] += rgb[1];
        out[2] += rgb[2];
    }
    [
        out[0] / values.len() as f64,
        out[1] / values.len() as f64,
        out[2] / values.len() as f64,
    ]
}

fn srgb_to_linear(value: f64) -> f64 {
    let c = value / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn rgb_to_lab(rgb: [f64; 3]) -> Lab {
    let rr = srgb_to_linear(rgb[0]);
    let gg = srgb_to_linear(rgb[1]);
    let bb = srgb_to_linear(rgb[2]);
    let mut x = rr * 0.4124 + gg * 0.3576 + bb * 0.1805;
    let y = rr * 0.2126 + gg * 0.7152 + bb * 0.0722;
    let mut z = rr * 0.0193 + gg * 0.1192 + bb * 0.9505;
    x /= 0.95047;
    z /= 1.08883;
    let f = |t: f64| {
        if t > 0.008856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    let fx = f(x);
    let fy = f(y);
    let fz = f(z);
    Lab {
        l: 116.0 * fy - 16.0,
        a: 500.0 * (fx - fy),
        b: 200.0 * (fy - fz),
    }
}

fn lab_distance(a: Lab, b: Lab) -> f64 {
    let dl = a.l - b.l;
    let da = a.a - b.a;
    let db = a.b - b.b;
    dl * dl * 1.45 + da * da + db * db
}

fn rgb_to_hex(rgb: [f64; 3]) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        rgb[0].round().clamp(0.0, 255.0) as u8,
        rgb[1].round().clamp(0.0, 255.0) as u8,
        rgb[2].round().clamp(0.0, 255.0) as u8,
    )
}

fn hex_to_rgb<S: AsRef<str>>(hex: S) -> [f64; 3] {
    let clean = hex.as_ref().trim().trim_start_matches('#');
    if clean.len() != 6 {
        return [0.0, 0.0, 0.0];
    }
    [
        u8::from_str_radix(&clean[0..2], 16).unwrap_or(0) as f64,
        u8::from_str_radix(&clean[2..4], 16).unwrap_or(0) as f64,
        u8::from_str_radix(&clean[4..6], 16).unwrap_or(0) as f64,
    ]
}

fn glyph_weight(ch: char) -> f64 {
    if ch == ' ' {
        return 0.0;
    }
    if "█▌▐▀▄".contains(ch) {
        return 1.08;
    }
    if "▓".contains(ch) {
        return 0.86;
    }
    if "▒".contains(ch) {
        return 0.58;
    }
    if "░".contains(ch) {
        return 0.32;
    }
    if "MW@#%&8".contains(ch) {
        return 1.05;
    }
    if "024679".contains(ch) {
        return 0.82;
    }
    if "il1'`.;".contains(ch) {
        return 0.28;
    }
    if "\"/:".contains(ch) {
        return 0.42;
    }
    if "()[]{}".contains(ch) {
        return 0.36;
    }
    0.65
}

fn glyph_direction(ch: char) -> &'static str {
    if "▀▄".contains(ch) {
        return "horizontal";
    }
    if "▌▐".contains(ch) {
        return "vertical";
    }
    if "-_=".contains(ch) {
        return "horizontal";
    }
    if "|ITlJ[]{}()".contains(ch) {
        return "vertical";
    }
    if "/<KNYZ7".contains(ch) {
        return "slash";
    }
    if "\\>A4".contains(ch) {
        return "backslash";
    }
    "neutral"
}

fn token_direction(token: &str) -> &'static str {
    let mut counts: Vec<(&'static str, usize)> = Vec::new();
    for ch in token.chars() {
        let direction = glyph_direction(ch);
        if direction != "neutral" {
            if let Some((_, count)) = counts
                .iter_mut()
                .find(|(existing, _)| *existing == direction)
            {
                *count += 1;
            } else {
                counts.push((direction, 1));
            }
        }
    }
    let mut best = "neutral";
    let mut best_count = 0usize;
    for (direction, count) in counts {
        if count > best_count {
            best = direction;
            best_count = count;
        }
    }
    if best_count as f64 / token.chars().count().max(1) as f64 >= 0.45 {
        best
    } else {
        "neutral"
    }
}

fn direction_code(direction: &str) -> u8 {
    match direction {
        "horizontal" => 1,
        "vertical" => 2,
        "slash" => 3,
        "backslash" => 4,
        _ => 0,
    }
}

fn token_ink(token: &str) -> f64 {
    token.chars().map(glyph_weight).sum::<f64>() / token.chars().count().max(1) as f64
}

fn token_alpha(token: &str) -> f64 {
    token
        .chars()
        .map(|ch| {
            if ch == ' ' {
                0.0
            } else {
                (0.12 + glyph_weight(ch) * 0.86).clamp(0.05, 0.98)
            }
        })
        .sum::<f64>()
        / token.chars().count().max(1) as f64
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_xml_attribute(text: &str) -> String {
    escape_html(text).replace('"', "&quot;")
}

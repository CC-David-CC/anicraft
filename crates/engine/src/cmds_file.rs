//! File, edit-history and document commands.

use crate::left_out::LeftOut;
use crate::params::*;
use crate::{CommandSpec, EngineError, Result, Session, format};
use anicraft_doc::publish::{VideoContainer, VideoEncoding, VideoProfile};
use anicraft_doc::{Document, MAX_STAGE_EDGE, Stage, sample};
use anicraft_render::{View, render};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

pub fn specs() -> Vec<CommandSpec> {
    let mut v = vec![
        CommandSpec { id: "file.new", label: "New", menu: "File", shortcut: Some("Ctrl+N"), params: "{width?, height?, fps?}", mutates: false, run: new_doc },
        CommandSpec { id: "file.new_sample", label: "New from Sample", menu: "File", shortcut: None, params: "{which?: demo (default) | interactive (a menu with a Play button, for Test Movie) | arm (three parented layers, ADR 0113)}", mutates: false, run: new_sample },
        CommandSpec { id: "file.open", label: "Open…", menu: "File", shortcut: Some("Ctrl+O"), params: "{path (.anicraft; an Animate .fla, .xfl or XFL folder; a Lottie .json or dotLottie .lottie animation, opened as a new unsaved document → {report, left_out, layers, motion_tweens}), unsaved? (opens it as unsaved work: a restored copy), untitled? (with no file name, so Save asks for one)}", mutates: false, run: open },
        CommandSpec { id: "file.save", label: "Save", menu: "File", shortcut: Some("Ctrl+S"), params: "{path?, confirm?}", mutates: false, run: save },
        CommandSpec {
            id: "file.save_as",
            label: "Save As…",
            menu: "File",
            shortcut: Some("Ctrl+Shift+S"),
            params: "{path, confirm?}",
            mutates: false,
            run: |s, p| {
                str_req(p, "path")?;
                save(s, p)
            },
        },
        CommandSpec { id: "file.export_png", label: "Export Frame as PNG…", menu: "File/Export", shortcut: None, params: "{path, frame? (in the current scene), scale?, background? (default true: the stage colour; false: transparent)}", mutates: false, run: export_png },
        CommandSpec {
            id: "file.import",
            label: "Import to Stage…",
            menu: "File/Import",
            shortcut: Some("Ctrl+R"),
            params: "{path (.svg, .png, .jpg, .bmp, .webp, .gif, .psd; or a .wav, .ogg or .mp3 sound: onto a new layer at the playhead), x?, y? (top-left on the stage; default: centred), cx?, cy? (centred on that point instead), layer? (new (default) | active: a one-layer drawing goes into the active layer's keyframe at the playhead), match_stage?: false (SVG only: set the stage to the SVG size rounded up to whole pixels, and place it at the origin unless coordinates are given)}",
            mutates: true,
            run: import_to_stage,
        },
        CommandSpec { id: "file.export_svg", label: "Export Frame as SVG…", menu: "File/Export", shortcut: None, params: "{path, frame? (in the current scene), confirm?}", mutates: false, run: export_svg },
        CommandSpec {
            id: "file.export_video",
            label: "Export Video…",
            menu: "File/Export",
            shortcut: None,
            params: "{path (.mp4, .m4v, .mov or .webm), from?, to? (movie frames), scale?, audio? (default true: the movie's sounds, AAC in MP4, Opus in WebM), crf? (quality, lower is better: 0 to 51 for MP4, default 14; 0 to 63 for WebM, default 30), max_bitrate? (kbit/s, 50 to 200000: the video stream's limit, sound not counted; MP4 keeps to it over a 2 s buffer, and the built-in encoder also aims for it, so simple animation can come out bigger than without; WebM aims to stay under it and hard content can go above), keyframe_interval? (the most frames between keyframes, 1 to 3600; default for a built-in MP4: 2 seconds' worth), h264_profile? (MP4 only: baseline | main | high (default) | high422 | high444), pixel_format? (yuv420p (default) | yuv422p | yuv444p), ffmpeg? (path of an ffmpeg to encode with), confirm?} → {written, frames, bytes, width, height, fps, audio, encoder: built-in | ffmpeg, encoding (the settings used)}. MP4, M4V and MOV are made by the built-in H.264 and AAC encoders and need nothing installed. ffmpeg makes them only when the ffmpeg parameter names one, when the video is larger or faster than the built-in encoder takes at its quality, or for what the built-in encoder lacks: crf 0, crf with max_bitrate, the high422 and high444 profiles, and yuv422p or yuv444p; its own default crf for MP4 is 18. No video frame can be larger than 16777216 pixels (4096x4096), nor an MP4 side longer than 16384. WebM is always made by ffmpeg: the one given, else ANICRAFT_FFMPEG, else ffmpeg on the PATH",
            mutates: false,
            run: export_video,
        },
        CommandSpec {
            id: "file.export_sprite_sheet",
            label: "Export Sprite Sheet…",
            menu: "File/Export",
            shortcut: None,
            params: "{path (.png; the frame map goes beside it as .json), from?, to? (movie frames), scale?, columns?, padding?, background?, confirm?}",
            mutates: false,
            run: export_sprite_sheet,
        },
        CommandSpec {
            id: "file.export_png_sequence",
            label: "Export PNG Sequence…",
            menu: "File/Export",
            shortcut: None,
            params: "{dir, from?, to? (movie frames: every scene in order), scale?, background? (default true: the stage colour; false: transparent)}",
            mutates: false,
            run: export_sequence,
        },
        CommandSpec {
            id: "file.export_svg_sequence",
            label: "Export SVG Sequence…",
            menu: "File/Export",
            shortcut: None,
            params: "{dir, from?, to? (movie frames: every scene in order), confirm?} → one frame_00001.svg per frame (vectors, gradients and masks kept)",
            mutates: false,
            run: export_svg_sequence,
        },
        CommandSpec {
            id: "file.export_gif",
            label: "Export Animated GIF…",
            menu: "File/Export",
            shortcut: None,
            params: "{path, from?, to? (movie frames: every scene in order), scale?, loop?, confirm?}",
            mutates: false,
            run: export_gif,
        },
        CommandSpec {
            id: "file.export_apng",
            label: "Export Animated PNG…",
            menu: "File/Export",
            shortcut: None,
            params: "{path (.png or .apng), from?, to? (movie frames: every scene in order), scale?, loop? (true (default): forever; false: once; or how many times it plays), background? (default false: transparent), confirm?}",
            mutates: false,
            run: |s, p| crate::anim::export(s, p, crate::anim::Kind::Apng),
        },
        CommandSpec {
            id: "file.export_webp",
            label: "Export Animated WebP…",
            menu: "File/Export",
            shortcut: None,
            params: "{path (.webp; lossless), from?, to? (movie frames: every scene in order), scale?, loop? (true (default): forever; false: once; or how many times it plays), background? (default false: transparent), confirm?}",
            mutates: false,
            run: |s, p| crate::anim::export(s, p, crate::anim::Kind::Webp),
        },
        CommandSpec {
            id: "file.export_lottie",
            label: "Export Lottie Animation…",
            menu: "File/Export",
            shortcut: None,
            params: "{path, from?, to? (movie frames: every scene in order), background? (default false: transparent), confirm?}",
            mutates: false,
            run: export_lottie,
        },
        CommandSpec {
            id: "file.export_html",
            label: "Export HTML Canvas…",
            menu: "File/Export",
            shortcut: None,
            params: "{path (.html: one self-contained page), title? (default: the file name), sound? (default true: embed the movie's sounds), fit? (default true: scale to the browser window), confirm?}",
            mutates: false,
            run: export_html,
        },
        CommandSpec { id: "edit.undo", label: "Undo", menu: "Edit", shortcut: Some("Ctrl+Z"), params: "{}", mutates: false, run: |s, _| s.undo() },
        CommandSpec { id: "edit.redo", label: "Redo", menu: "Edit", shortcut: Some("Ctrl+Y"), params: "{}", mutates: false, run: |s, _| s.redo() },
        CommandSpec {
            id: "doc.set_stage",
            label: "Document Settings",
            menu: "Modify",
            shortcut: Some("Ctrl+J"),
            params: "{width?, height?, fps?, background?: \"#rrggbb\"}",
            mutates: true,
            run: set_stage,
        },
        CommandSpec { id: "doc.info", label: "Document Info", menu: "", shortcut: None, params: "{}", mutates: false, run: |s, _| Ok(s.info()) },
    ];
    // In the File menu as in Animate: New from Template under New, Save as Template under
    // Save As (ADR 0065).
    for t in crate::cmds_template::specs() {
        let after = match t.id {
            "file.new_from_template" => "file.new_sample",
            "file.save_as_template" => "file.save_as",
            _ => "doc.info",
        };
        let at = v.iter().position(|c| c.id == after).map_or(v.len(), |i| i + 1);
        v.insert(at, t);
    }
    v
}

fn stage_edge(p: &Value, key: &str, default: u32) -> Result<u32> {
    match opt_u32(p, key)? {
        None => Ok(default),
        Some(v) if (1..=MAX_STAGE_EDGE).contains(&v) => Ok(v),
        Some(_) => Err(EngineError::Param(format!("param '{key}' must be between 1 and {MAX_STAGE_EDGE}"))),
    }
}

fn fps(p: &Value, default: f32) -> Result<f32> {
    match opt_f32(p, "fps")? {
        None => Ok(default),
        Some(f) if (1.0..=240.0).contains(&f) => Ok(f),
        Some(_) => Err(EngineError::Param("param 'fps' must be between 1 and 240".into())),
    }
}

fn new_doc(s: &mut Session, p: &Value) -> Result<Value> {
    let d = Stage::default();
    let mut doc = Document::default();
    doc.stage.width = stage_edge(p, "width", d.width)?;
    doc.stage.height = stage_edge(p, "height", d.height)?;
    doc.stage.fps = fps(p, d.fps)?;
    s.replace_document(doc, None);
    Ok(s.info())
}

fn new_sample(s: &mut Session, p: &Value) -> Result<Value> {
    let doc = match opt_str(p, "which")? {
        None | Some("demo") => sample::demo(),
        Some("interactive") => sample::interactive(),
        Some("arm") => sample::arm(),
        Some(other) => return Err(EngineError::Param(format!("unknown sample '{other}' (demo, interactive or arm)"))),
    };
    s.replace_document(doc, None);
    Ok(json!({"frames": s.frame_count()}))
}

/// Where an untitled document came from (ADR 0009), settled when it was imported, so a later
/// change on disk (a package's files moved or removed) never changes what it is called or where
/// Save suggests keeping it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    /// What was opened: the `.fla`, the `.xfl` or the XFL folder. Its name names the document.
    pub source: PathBuf,
    /// The Animate document itself: the XFL folder, whether it or the `.xfl` in it was opened,
    /// or the `.fla`. Two imports of the same package are the same document.
    pub package: PathBuf,
    /// Where Save first suggests keeping it: an `.anicraft` of the same name beside the
    /// package, so `walk.fla` suggests `walk.anicraft` in its folder, and an XFL folder's goes
    /// beside the folder, never inside it.
    pub save_as: PathBuf,
}

impl Import {
    /// The import of `source`, as the disk has it now.
    pub fn of(source: &std::path::Path) -> Import {
        let package = import_package(source);
        // "." or "walk/sub/.." has no name of its own: resolve it, or the suggestion would land
        // inside the package as "animation.anicraft".
        let package = match package.file_name() {
            Some(_) => package,
            None => crate::vfs::canonicalize(&package).unwrap_or(package),
        };
        // A folder's whole name ("walk.v2" stays "walk.v2"); a file's without its extension.
        let name = if crate::vfs::is_dir(&package) { package.file_name() } else { package.file_stem() };
        let name = name.map_or_else(|| "animation".to_string(), |n| n.to_string_lossy().into_owned());
        let save_as = package.with_file_name(format!("{name}.anicraft"));
        Import { source: source.to_path_buf(), package, save_as }
    }
}

/// The Animate document `path` opens: the XFL folder for the `.xfl` file in one, else `path`
/// itself (a `.fla`, an XFL folder, or any other file).
pub fn import_package(path: &std::path::Path) -> PathBuf {
    // A folder named "x.xfl" is a package of its own, not part of the one around it.
    let xfl_file = crate::vfs::is_file(path)
        && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("xfl"))
        && path.parent().is_some_and(|d| crate::vfs::is_file(&d.join("DOMDocument.xml")));
    match path.parent() {
        // A bare "walk.xfl" is in the current folder: "." resolves, an empty path doesn't.
        Some(folder) if xfl_file && folder.as_os_str().is_empty() => PathBuf::from("."),
        Some(folder) if xfl_file => folder.to_path_buf(),
        _ => path.to_path_buf(),
    }
}

/// Whether `path` is an Animate document: a `.fla` archive, an `.xfl` file or an XFL folder.
pub fn is_animate(path: &std::path::Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    matches!(ext.as_deref(), Some("fla" | "xfl")) || (crate::vfs::is_dir(path) && crate::vfs::is_file(&path.join("DOMDocument.xml")))
}

pub(crate) fn open(s: &mut Session, p: &Value) -> Result<Value> {
    let path = PathBuf::from(str_req(p, "path")?);
    let unsaved = opt_bool(p, "unsaved")?.unwrap_or(false);
    let untitled = opt_bool(p, "untitled")?.unwrap_or(false);
    if is_animate(&path) {
        // Imported, not adopted: the document has no file name, so Save asks for a new
        // .anicraft name and never writes over the Animate file. It is still called by the
        // Animate file's name, and Save suggests one beside it (ADR 0009).
        let fla = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("fla")) && crate::vfs::is_file(&path);
        // (document, report JSON fields) — the XFL and legacy-FLA importers share the
        // report's shape, so the open path surfaces both alike.
        type ImportedDoc = (anicraft_doc::Document, String, serde_json::Value, serde_json::Value, serde_json::Value, serde_json::Value, serde_json::Value);
        let imported: Result<ImportedDoc> = if fla {
            // Through `vfs`, so an archive the browser handed over opens too (ADR 0036). The
            // size is checked before reading, and the read stops past the limit, so a file
            // that grows in between is refused too.
            let max = anicraft_xfl::MAX_FLA_BYTES;
            let data = if crate::vfs::len(&path)? > max { None } else { Some(crate::vfs::read_bounded(&path, max)?).filter(|d| d.len() as u64 <= max) };
            match data {
                None => Err(EngineError::Format(format!("{} is too large to open", path.display()))),
                // The Flash 8–CS4 era compound binary (ADR 0120).
                Some(data) if anicraft_fla::is_legacy(&data) => anicraft_fla::import(&data)
                    .map(|(d, r)| (d, r.summary(), json!(r.skipped), json!(r.kept), json!(r.runs), json!(r.missing_fonts), json!(r.names)))
                    .map_err(|e| EngineError::Format(format!("{}: {e}", path.display()))),
                Some(data) => anicraft_xfl::import_fla(&data)
                    .map(|(d, r)| (d, r.summary(), json!(r.skipped), json!(r.kept), json!(r.runs), json!(r.missing_fonts), json!(r.names)))
                    .map_err(|e| EngineError::Format(format!("{}: {e}", path.display()))),
            }
        } else if crate::vfs::in_memory() {
            Err(EngineError::Param("an XFL document is a folder, which a web browser can't hand over: open the .fla instead".into()))
        } else {
            // The XFL reader opens the folder's files itself (ADR 0124).
            crate::access::check(&path, crate::access::Access::Read)?;
            anicraft_xfl::import_path(&path)
                .map(|(d, r)| (d, r.summary(), json!(r.skipped), json!(r.kept), json!(r.runs), json!(r.missing_fonts), json!(r.names)))
                .map_err(|e| EngineError::Format(format!("{}: {e}", path.display())))
        };
        let (mut doc, summary, skipped, kept, runs, missing_fonts, named) = imported?;
        // Raw artwork arrives one shape per style: each keyframe's becomes one merged drawing,
        // as it was in Animate (ADR 0042).
        let merged = crate::merge::merge_document(&mut doc);
        s.replace_document(doc, None);
        s.imported = Some(Import::of(&path));
        // Open Recent reopens the Animate file (ADR 0059).
        s.recent.add(&path);
        // `imported` and `save_as` come with the session's info.
        let mut info = s.info();
        info["report"] = json!(summary);
        info["skipped"] = skipped;
        info["kept"] = kept;
        info["runs"] = runs;
        info["missing_fonts"] = missing_fonts;
        // The sounds and videos that didn't come across, by name and why (ADR 0086).
        info["named"] = named;
        info["merged_keyframes"] = json!(merged);
        return Ok(info);
    }
    if is_lottie(&path) {
        return open_lottie(s, &path);
    }
    let (doc, fingerprint) = format::load_fingerprinted(&path)?;
    s.replace_document(doc, (!untitled).then(|| path.clone()));
    // What the file held when it was read: a Save refuses once it has changed on disk.
    s.disk_state = (!untitled).then_some(format::DiskState::Present(fingerprint));
    if unsaved {
        s.mark_unsaved();
    } else if !untitled {
        s.recent.add(&path);
    }
    Ok(s.info())
}

/// Whether `path` names a Lottie animation: a `.lottie` (dotLottie) archive, or a `.json` file
/// that holds one (ADR 0146). A `.json` is Lottie when its top level has `layers` and no
/// `format` (a native .anicraft file's envelope), wherever `layers` falls in the file.
pub(crate) fn is_lottie(path: &std::path::Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("lottie") => true,
        // Read up to the Lottie size limit, so the whole file is seen and a larger one is refused
        // by the Lottie reader with its own message.
        Some("json") => crate::vfs::read_bounded(path, anicraft_lottie::MAX_DOTLOTTIE_BYTES).is_ok_and(|bytes| lottie_shaped(&bytes)),
        _ => false,
    }
}

/// The shape of a `.json` file's bytes, from its top-level keys (a value is skipped, not built).
fn lottie_shaped(bytes: &[u8]) -> bool {
    match top_level_keys(bytes) {
        Some(keys) => keys.iter().any(|k| k == "layers") && !keys.iter().any(|k| k == "format"),
        // Not valid JSON, or cut short at the size limit: Lottie when it looks like one, so the
        // Lottie reader reports the damage. A native file always has its `format` key.
        None => contains(bytes, b"\"layers\"") && !contains(bytes, b"\"format\""),
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// The keys of a JSON object's top level, or `None` when the bytes are not one whole object.
fn top_level_keys(bytes: &[u8]) -> Option<Vec<String>> {
    struct Keys(Vec<String>);
    impl<'de> serde::Deserialize<'de> for Keys {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
            struct Object;
            impl<'de> serde::de::Visitor<'de> for Object {
                type Value = Keys;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("a JSON object")
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> std::result::Result<Keys, A::Error> {
                    let mut keys = Vec::new();
                    while let Some(key) = map.next_key::<String>()? {
                        keys.push(key);
                        map.next_value::<serde::de::IgnoredAny>()?;
                    }
                    Ok(Keys(keys))
                }
            }
            d.deserialize_map(Object)
        }
    }
    serde_json::from_slice::<Keys>(bytes).ok().map(|k| k.0)
}

/// Opens a Lottie or dotLottie animation as a new, unsaved document, as an Animate file is
/// opened: Save asks for a `.anicraft` name and never writes over the animation (ADR 0146).
fn open_lottie(s: &mut Session, path: &std::path::Path) -> Result<Value> {
    let max = anicraft_lottie::MAX_DOTLOTTIE_BYTES;
    if crate::vfs::len(path)? > max {
        return Err(EngineError::Format(format!("{} is too large to open", path.display())));
    }
    let data = crate::vfs::read_bounded(path, max)?;
    let (doc, report) = anicraft_lottie::import(&data).map_err(|e| EngineError::Format(format!("{}: {e}", path.display())))?;
    s.replace_document(doc, None);
    s.imported = Some(Import::of(path));
    s.recent.add(path);
    let mut info = s.info();
    info["report"] = json!(report.summary());
    info["left_out"] = json!(report.notes);
    info["layers"] = json!(report.layers);
    info["motion_tweens"] = json!(report.tweens);
    Ok(info)
}

fn save(s: &mut Session, p: &Value) -> Result<Value> {
    let path = match opt_str(p, "path")? {
        Some(x) => PathBuf::from(x),
        None => s.path.clone().ok_or_else(|| EngineError::Param("no file name yet: pass {\"path\": …}".into()))?,
    };
    // A file that changed on disk since this document was opened or last saved is not overwritten.
    // The common case is refused here, before anything is written; `save_expecting` checks again
    // just before the replace.
    let expected = match s.path.as_deref() {
        Some(known) if format::same_save_target(known, &path) => s.disk_state.clone(),
        _ => None,
    };
    if let Some(known) = &expected {
        format::check_unchanged(&path, known)?;
    }
    let written = format::save_expecting(&s.doc, &path, expected.as_ref())?;
    s.disk_state = Some(format::DiskState::Present(written));
    s.path = Some(path.clone());
    // Saved: the document is the .anicraft file now, not the import.
    s.imported = None;
    s.mark_saved();
    s.recent.add(&path);
    Ok(json!({"saved": path.display().to_string()}))
}

pub(crate) fn scale_param(p: &Value) -> Result<f32> {
    match opt_f32(p, "scale")? {
        None => Ok(1.0),
        Some(v) if v > 0.0 && v <= 8.0 => Ok(v),
        Some(_) => Err(EngineError::Param("param 'scale' must be in (0, 8]".into())),
    }
}

/// Renders movie frame `frame` (scenes in order) of `doc` to PNG bytes.
pub fn render_png(doc: &Document, frame: u32, scale: f32) -> Result<Vec<u8>> {
    render_png_noting(doc, frame, scale, true, &LeftOut::default())
}

/// [`render_png`], noting in `cut` a frame whose artwork was left out (ADR 0128), with the
/// stage colour behind the frame or (`background` false) nothing: a transparent PNG with real
/// alpha (#536).
pub fn render_png_noting(doc: &Document, frame: u32, scale: f32, background: bool, cut: &LeftOut) -> Result<Vec<u8>> {
    let dl = cut.evaluate(doc, frame);
    let mut view = View::stage(doc, scale);
    if !background {
        view.background = None;
    }
    let (pm, _) = render(&dl, &view)?;
    Ok(pm.encode_png()?)
}

/// The movie frame for `frame` of the current scene (0 is the scene's first frame). A frame past
/// the scene's end is an error, not the next scene's frame: every single-frame export shares this
/// rule (the movie-wide `from`/`to` ranges do not use it).
fn scene_frame(s: &Session, frame: u32) -> Result<u32> {
    if frame >= s.frame_count() {
        return Err(EngineError::Param(format!("frame {} is past the end (the timeline has {} frames)", u64::from(frame) + 1, s.frame_count())));
    }
    Ok(s.doc.scene_start(s.scene).saturating_add(frame))
}

fn export_png(s: &mut Session, p: &Value) -> Result<Value> {
    let path = PathBuf::from(str_req(p, "path")?);
    let frame = opt_u32(p, "frame")?.unwrap_or(s.frame);
    let movie_frame = scene_frame(s, frame)?;
    // `frame` is within the current scene; the renderer takes movie frames.
    let cut = LeftOut::default();
    let background = opt_bool(p, "background")?.unwrap_or(true);
    let bytes = render_png_noting(&s.doc, movie_frame, scale_param(p)?, background, &cut)?;
    crate::vfs::write_staged(&path, &bytes)?;
    Ok(cut.noted(json!({"written": path.display().to_string(), "bytes": bytes.len(), "frame": frame})))
}

/// Largest file Import to Stage reads.
pub(crate) const MAX_IMPORT_BYTES: u64 = 256 * 1024 * 1024;

/// Whether `path` names a raster image file AniCraft imports as a bitmap.
pub fn is_image(path: &std::path::Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    matches!(ext.as_deref(), Some("png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif"))
}

/// Import to Stage: the drawing's shapes and text become editable elements on a new layer
/// named after the file, in a keyframe at the playhead, selected, as one undo step. A drawing
/// with clip paths or masks becomes a folder named after the file, with mask layers over the
/// artwork they clip (ADR 0021). Centred on the stage unless `x`/`y` give its top-left corner.
pub(crate) fn import_to_stage(s: &mut Session, p: &Value) -> Result<Value> {
    let path = PathBuf::from(str_req(p, "path")?);
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let match_stage = opt_bool(p, "match_stage")?.unwrap_or(false);
    if match_stage && ext.as_deref() != Some("svg") {
        return Err(EngineError::Param("match_stage is only available for SVG drawings".into()));
    }
    if crate::cmds_sound::is_sound(&path) {
        return crate::cmds_sound::import_to_stage(s, &path);
    }
    if !matches!(ext.as_deref(), Some("svg" | "psd")) && !is_image(&path) {
        return Err(EngineError::Param("Import to Stage reads SVG drawings, PNG, JPEG, BMP, WebP, GIF or PSD images, and WAV, Ogg Vorbis or MP3 sounds".into()));
    }
    let onto_active = match opt_str(p, "layer")? {
        None | Some("new") => false,
        Some("active") => true,
        Some(other) => return Err(EngineError::Param(format!("param 'layer' must be new or active, not '{other}'"))),
    };
    // Inside a motion tween the active layer's keyframe is the tween's own key: a drawing put
    // onto it would not stay where it was placed. Only a drawing that lands on that keyframe (one
    // layer, nothing masked) is refused; a layered or masked drawing takes its folder instead.
    let in_tween = onto_active && inside_motion_tween(s);
    // A bitmap is always one unmasked layer, and reading it adds it to the document: refused here,
    // before anything changes.
    if in_tween && !matches!(ext.as_deref(), Some("svg" | "psd")) {
        return Err(inside_tween_refusal());
    }
    let size = crate::vfs::len(&path)?;
    if size > MAX_IMPORT_BYTES {
        return Err(EngineError::Format(format!("{} is too large to import", path.display())));
    }
    let bytes = crate::vfs::read(&path)?;
    struct StageLayer {
        name: Option<String>,
        visible: bool,
        mask: Option<anicraft_svg::ImportedMask>,
        elements: Vec<anicraft_svg::ImportedElement>,
    }
    // Reading a PSD adds its bitmaps and ids to the document as it goes: kept, so a refusal below
    // puts the document back as it was.
    let mut kept_doc: Option<Document> = None;
    let (width, height, mut layers, bitmap, report_summary, skipped, missing_fonts) = if ext.as_deref() == Some("svg") {
        let drawing = anicraft_svg::import(&bytes).map_err(|e| EngineError::Format(format!("{}: {e}", path.display())))?;
        if drawing.is_empty() {
            return Err(EngineError::State(format!("{} has no shapes AniCraft can import yet. {}", path.display(), drawing.report.summary())));
        }
        let summary = drawing.report.summary();
        let (w, h, rpt) = (drawing.width, drawing.height, drawing.report);
        let mapped: Vec<StageLayer> = drawing.layers.into_iter().map(|l| StageLayer { name: None, visible: true, mask: l.mask, elements: l.elements }).collect();
        (w, h, mapped, None, summary, rpt.skipped, rpt.missing_fonts)
    } else if ext.as_deref() == Some("psd") {
        kept_doc = in_tween.then(|| s.doc.clone());
        let psd = crate::psd::import(s, &path, &bytes)?;
        let summary = psd.report_summary();
        let mapped: Vec<StageLayer> = psd.layers.into_iter().map(|l| StageLayer { name: Some(l.name), visible: l.visible, mask: None, elements: vec![l.element] }).collect();
        let mut skipped = std::collections::BTreeMap::new();
        if psd.skipped > 0 {
            skipped.insert("layer".to_string(), psd.skipped);
        }
        (psd.width, psd.height, mapped, psd.last_bitmap, summary, skipped, std::collections::BTreeSet::new())
    } else {
        let drawing = import_image(s, &path, bytes)?;
        if drawing.is_empty() {
            return Err(EngineError::State(format!("{} has no shapes AniCraft can import yet. {}", path.display(), drawing.report.summary())));
        }
        let summary = drawing.report.summary();
        let (w, h, rpt) = (drawing.width, drawing.height, drawing.report);
        let mapped: Vec<StageLayer> = drawing.layers.into_iter().map(|l| StageLayer { name: None, visible: true, mask: l.mask, elements: l.elements }).collect();
        (w, h, mapped, s.doc.bitmaps.last().map(|b| b.id.0), summary, rpt.skipped, rpt.missing_fonts)
    };
    let mut stage = s.doc.stage;
    let (default_x, default_y) = if match_stage {
        stage.width = svg_stage_edge(width)?;
        stage.height = svg_stage_edge(height)?;
        (0.0, 0.0)
    } else {
        ((stage.width as f32 - width) * 0.5, (stage.height as f32 - height) * 0.5)
    };
    // `cx`/`cy` centre it on a point (a drop, ADR 0059); `x`/`y` give its top-left corner.
    let x = match opt_f32(p, "cx")? {
        Some(cx) => cx - width * 0.5,
        None => opt_f32(p, "x")?.unwrap_or(default_x),
    };
    let y = match opt_f32(p, "cy")? {
        Some(cy) => cy - height * 0.5,
        None => opt_f32(p, "y")?.unwrap_or(default_y),
    };
    if !(x.is_finite() && y.is_finite()) {
        return Err(EngineError::Param("'x' and 'y' must be numbers".into()));
    }
    let place = anicraft_geom::Affine::translate(x, y);
    let name: String = path.file_stem().map_or_else(|| "Imported".into(), |n| n.to_string_lossy().chars().take(128).collect());
    let frame = s.frame;
    let end = s.frame_count().max(frame + 1);
    let elements = |s: &mut Session, list: Vec<anicraft_svg::ImportedElement>| -> Vec<Arc<anicraft_doc::Element>> {
        list.into_iter()
            .map(|e| {
                let id = anicraft_doc::ElementId(s.doc.alloc_id());
                Arc::new(anicraft_doc::Element { id, name: e.name, transform: place.mul(&e.transform), color: anicraft_doc::ColorEffect::opacity(e.alpha), kind: e.kind })
            })
            .collect()
    };
    // Empty before the playhead, the drawing from the playhead to the end of the timeline.
    let keys = |els: Vec<Arc<anicraft_doc::Element>>| -> Vec<Arc<anicraft_doc::Keyframe>> {
        let mut key = anicraft_doc::Keyframe::new(frame, end - frame);
        key.elements = els;
        if frame == 0 { vec![Arc::new(key)] } else { vec![Arc::new(anicraft_doc::Keyframe::new(0, frame)), Arc::new(key)] }
    };
    let texts = layers.iter().flat_map(|l| l.elements.iter()).filter(|e| matches!(e.kind, anicraft_doc::ElementKind::Text(_))).count();
    let count: usize = layers.iter().map(|l| l.elements.len()).sum();
    let masks = layers.iter().filter(|l| l.mask.is_some()).count();
    if in_tween && layers.len() == 1 && masks == 0 {
        if let Some(doc) = kept_doc.take() {
            s.doc = doc;
        }
        return Err(inside_tween_refusal());
    }
    let (layer_id, ids, made, folder) = if onto_active && layers.len() == 1 && masks == 0 {
        // Onto the active layer's keyframe at the playhead, as a drop on the stage puts it.
        let popped = layers.pop();
        let l_visible = popped.as_ref().is_none_or(|l| l.visible);
        let l_name = popped.as_ref().and_then(|l| l.name.clone()).unwrap_or_else(|| name.clone());
        let els = elements(s, popped.map(|l| l.elements).unwrap_or_default());
        let els = if l_visible || els.is_empty() {
            els
        } else {
            // Preserve a hidden imported layer's visibility without hiding unrelated artwork
            // already on the active layer.
            let mut inner = anicraft_doc::Layer::new(anicraft_doc::LayerId(s.doc.alloc_id()), l_name.clone());
            inner.visible = false;
            let mut kf = anicraft_doc::Keyframe::new(0, 1);
            kf.elements = els;
            inner.keyframes = vec![Arc::new(kf)];
            vec![Arc::new(anicraft_doc::Element {
                id: anicraft_doc::ElementId(s.doc.alloc_id()),
                name: l_name,
                transform: anicraft_geom::Affine::IDENTITY,
                color: anicraft_doc::ColorEffect::default(),
                kind: anicraft_doc::ElementKind::Group { members: anicraft_doc::Timeline { layers: vec![Arc::new(inner)] } },
            })]
        };
        let ids: Vec<anicraft_doc::ElementId> = els.iter().map(|e| e.id).collect();
        s.editable_keyframe()?.elements.extend(els);
        (s.layer, ids, 0, None)
    } else if layers.len() == 1 && masks == 0 {
        let popped = layers.pop();
        let layer_name = popped
            .as_ref()
            .and_then(|l| l.name.as_deref())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(&name);
        crate::cmds_timeline::new_layer(s, &json!({"name": layer_name}))?;
        let l_visible = popped.as_ref().is_none_or(|l| l.visible);
        let els = elements(s, popped.map(|l| l.elements).unwrap_or_default());
        let ids: Vec<anicraft_doc::ElementId> = els.iter().map(|e| e.id).collect();
        let layer = s.layer_mut(None)?;
        layer.visible = l_visible;
        layer.keyframes = keys(els);
        layer.normalize();
        (layer.id, ids, 1, None)
    } else {
        // Clips and masks (ADR 0021): a folder named after the file holding, top first, each
        // run of artwork, with a mask layer over the runs that are masked.
        let made = layers.len() + masks + 1;
        let tl = s.timeline();
        if tl.layers.len() + made > 1000 {
            return Err(EngineError::State(format!("importing {} would make {made} layers; a timeline holds at most 1000", path.display())));
        }
        // Above the active layer, beside it; above its whole mask group when it is masked.
        let mut at = s.active_layer_index().unwrap_or(0);
        let mut parent = tl.layers.get(at).and_then(|l| l.parent);
        if let Some(m) = parent.and_then(|pid| tl.layer(pid)).filter(|m| m.kind == anicraft_doc::LayerKind::Mask) {
            parent = m.parent;
            at = tl.layers.iter().position(|l| l.id == m.id).unwrap_or(at);
        }
        let palette = [0x4fa3ff, 0xff6b4a, 0x66bb6a, 0xffd54a, 0xba68c8, 0x4dd0e1, 0xff8a65];
        let mut color = tl.layers.len();
        let mut new_layer = |s: &mut Session, name: String, kind: anicraft_doc::LayerKind, parent: Option<anicraft_doc::LayerId>| {
            let mut l = anicraft_doc::Layer::new(anicraft_doc::LayerId(s.doc.alloc_id()), name);
            l.kind = kind;
            l.parent = parent;
            color += 1;
            l.color = anicraft_doc::Rgba::hex(palette[color % palette.len()]);
            l
        };
        let mut folder = new_layer(s, name, anicraft_doc::LayerKind::Folder, parent);
        folder.keyframes.clear();
        let fid = folder.id;
        let mut stack = vec![folder];
        let mut top: Option<(anicraft_doc::LayerId, Vec<anicraft_doc::ElementId>)> = None;
        for (n, l) in layers.into_iter().enumerate().rev() {
            let mut inside = Some(fid);
            if let Some(mask) = l.mask {
                let label = if mask.name.is_empty() { "Mask".to_string() } else { mask.name.clone() };
                let mut ml = new_layer(s, label, anicraft_doc::LayerKind::Mask, Some(fid));
                // Mask layers are locked, as Animate keeps them: the mask shows, its edge hides.
                ml.locked = true;
                ml.mask_mode = mask.mode;
                ml.keyframes = keys(elements(s, mask.elements));
                inside = Some(ml.id);
                stack.push(ml);
            }
            let layer_name = l.name.unwrap_or_else(|| format!("Layer {}", n + 1));
            let mut cl = new_layer(s, layer_name, anicraft_doc::LayerKind::Normal, inside);
            cl.visible = l.visible;
            let els = elements(s, l.elements);
            if top.is_none() {
                top = Some((cl.id, els.iter().map(|e| e.id).collect()));
            }
            cl.keyframes = keys(els);
            stack.push(cl);
        }
        let tl = crate::editing::edited_mut(&mut s.doc, s.scene, &s.editing)?;
        for (k, l) in stack.into_iter().enumerate() {
            tl.layers.insert((at + k).min(tl.layers.len()), Arc::new(l));
        }
        tl.repair_masks();
        let (lid, ids) = top.unwrap_or((fid, Vec::new()));
        s.layer = lid;
        (lid, ids, made, Some(fid.0))
    };
    if match_stage {
        s.doc.stage = stage;
    }
    s.select_only(ids.iter().copied());
    Ok(json!({
        "layer": layer_id.0,
        "folder": folder,
        "layers": made,
        "masks": masks,
        "texts": texts,
        "elements": count,
        "bitmap": bitmap,
        "width": width,
        "height": height,
        "report": report_summary,
        "skipped": skipped,
        "missing_fonts": missing_fonts,
    }))
}

/// Whether the playhead is inside a motion tween on the active layer, past the tween's first key.
fn inside_motion_tween(s: &Session) -> bool {
    s.active_layer().and_then(|l| l.keyframe_at(s.frame)).is_some_and(|k| k.motion.is_some() && k.start != s.frame)
}

fn inside_tween_refusal() -> EngineError {
    EngineError::State("the playhead is inside a motion tween, which can't take a new drawing: move the playhead out of the tween, or import to a new layer".into())
}

/// A stage has whole-pixel edges. Round up so the imported drawing fits at its original scale.
fn svg_stage_edge(pixels: f32) -> Result<u32> {
    let edge = pixels.ceil();
    if (1.0..=MAX_STAGE_EDGE as f32).contains(&edge) {
        Ok(edge as u32)
    } else {
        Err(EngineError::Param(format!("the SVG size must fit a stage of up to {MAX_STAGE_EDGE} pixels per edge")))
    }
}

/// An SVG drawing read from `path` (size-checked), with at least one shape.
pub(crate) fn read_svg(path: &std::path::Path) -> Result<anicraft_svg::SvgImport> {
    if crate::vfs::len(path)? > MAX_IMPORT_BYTES {
        return Err(EngineError::Format(format!("{} is too large to import", path.display())));
    }
    let drawing = anicraft_svg::import(&crate::vfs::read(path)?).map_err(|e| EngineError::Format(format!("{}: {e}", path.display())))?;
    if drawing.is_empty() {
        return Err(EngineError::State(format!("{} has no shapes AniCraft can import yet. {}", path.display(), drawing.report.summary())));
    }
    Ok(drawing)
}

/// Whether a drawing fits on one layer (one run of artwork, nothing masked).
pub(crate) fn one_layer(d: &anicraft_svg::SvgImport) -> bool {
    d.layers.len() == 1 && d.layers.iter().all(|l| l.mask.is_none())
}

/// Import to Library with an SVG (ADR 0065): a graphic symbol named after the file (a free
/// name at the Library's top level) holding the drawing's shapes, its registration point at
/// the drawing's centre. Clips and masks keep their mask layers inside the symbol.
pub(crate) fn import_svg_symbol(s: &mut Session, path: &std::path::Path, name: Option<&str>) -> Result<Value> {
    use anicraft_doc::{Layer, LayerId, LayerKind, Symbol, SymbolId, SymbolKind, Timeline};
    let drawing = read_svg(path)?;
    let stem: String = path.file_stem().map_or_else(|| "Drawing".into(), |n| n.to_string_lossy().chars().take(128).collect());
    let name = s.doc.unique_name(None, name.map_or(stem.as_str(), str::trim));
    let place = anicraft_geom::Affine::translate(-drawing.width * 0.5, -drawing.height * 0.5);
    let elements = |s: &mut Session, list: Vec<anicraft_svg::ImportedElement>| -> Vec<Arc<anicraft_doc::Element>> {
        list.into_iter()
            .map(|e| Arc::new(anicraft_doc::Element { id: anicraft_doc::ElementId(s.doc.alloc_id()), name: e.name, transform: place.mul(&e.transform), color: anicraft_doc::ColorEffect::opacity(e.alpha), kind: e.kind }))
            .collect()
    };
    let one_key = |els: Vec<Arc<anicraft_doc::Element>>| {
        let mut k = anicraft_doc::Keyframe::new(0, 1);
        k.elements = els;
        vec![Arc::new(k)]
    };
    let count = drawing.elements().count();
    let (width, height, report) = (drawing.width, drawing.height, drawing.report);
    let runs = drawing.layers.len();
    // Top first: the drawing lists its runs in paint order (bottom first).
    let mut layers: Vec<Arc<Layer>> = Vec::new();
    for (n, l) in drawing.layers.into_iter().enumerate().rev() {
        let mut parent = None;
        if let Some(mask) = l.mask {
            let mut ml = Layer::new(LayerId(s.doc.alloc_id()), if mask.name.is_empty() { "Mask".to_string() } else { mask.name.clone() });
            ml.kind = LayerKind::Mask;
            ml.locked = true;
            ml.mask_mode = mask.mode;
            ml.keyframes = one_key(elements(s, mask.elements));
            parent = Some(ml.id);
            layers.push(Arc::new(ml));
        }
        let mut cl = Layer::new(LayerId(s.doc.alloc_id()), if runs == 1 { "Layer 1".to_string() } else { format!("Layer {}", n + 1) });
        cl.parent = parent;
        cl.keyframes = one_key(elements(s, l.elements));
        layers.push(Arc::new(cl));
    }
    let mut timeline = Timeline { layers };
    timeline.repair_masks();
    let id = SymbolId(s.doc.alloc_id());
    s.doc.library.push(Arc::new(Symbol { id, name: name.clone(), kind: SymbolKind::Graphic, linkage: None, scale_grid: None, scale_grid_kept: None, timeline }));
    Ok(json!({"symbol": id.0, "name": name, "elements": count, "layers": timeline_len(s, id), "width": width, "height": height, "report": report.summary(), "skipped": report.skipped}))
}

fn timeline_len(s: &Session, id: anicraft_doc::SymbolId) -> usize {
    s.doc.library.iter().find(|x| x.id == id).map_or(0, |x| x.timeline.layers.len())
}

/// A PNG, JPEG, BMP, WebP or GIF as a bitmap in the document, and the one shape that shows it:
/// a rectangle of the image's size filled with it. Non-PNG images are kept as PNG (lossless,
/// so nothing degrades; animated GIF and WebP keep their first frame).
fn import_image(s: &mut Session, path: &std::path::Path, bytes: Vec<u8>) -> Result<anicraft_svg::SvgImport> {
    let id = anicraft_doc::BitmapId(s.doc.alloc_id());
    let name: String = path.file_name().map_or_else(|| "image".into(), |n| n.to_string_lossy().chars().take(128).collect());
    let bitmap = anicraft_doc::Bitmap::from_image(id, name.clone(), bytes).map_err(|e| EngineError::Format(format!("{}: {e}", path.display())))?;
    let (w, h) = (bitmap.width as f32, bitmap.height as f32);
    s.doc.bitmaps.push(std::sync::Arc::new(bitmap));
    let shape = anicraft_doc::Shape {
        path: std::sync::Arc::new(anicraft_geom::Path::rect(0.0, 0.0, w, h)),
        fill: Some(anicraft_doc::Paint::Bitmap { bitmap: id, repeat: false, matrix: anicraft_geom::Affine::IDENTITY }),
        stroke: None,
        fill_rule: anicraft_geom::FillRule::NonZero,
        merge: false,
        warp: None, primitive: None,
    };
    Ok(anicraft_svg::SvgImport::single(w, h, vec![anicraft_svg::ImportedElement { name, transform: anicraft_geom::Affine::IDENTITY, alpha: 1.0, kind: anicraft_doc::ElementKind::Shape(shape) }]))
}

/// [`frame_svg_noting`] for a frame known to be whole: what tests compare a written file with.
#[cfg(test)]
pub fn frame_svg(doc: &Document, frame: u32) -> String {
    frame_svg_noting(doc, frame, &LeftOut::default())
}

/// Movie frame `frame` as a standalone SVG document (vectors, gradients and masks kept),
/// noting in `cut` a frame whose artwork was left out (ADR 0128).
pub fn frame_svg_noting(doc: &Document, frame: u32, cut: &LeftOut) -> String {
    anicraft_render::svg::to_svg(&cut.evaluate(doc, frame), &doc.stage)
}

fn export_svg(s: &mut Session, p: &Value) -> Result<Value> {
    let path = PathBuf::from(str_req(p, "path")?);
    let frame = opt_u32(p, "frame")?.unwrap_or(s.frame);
    let movie_frame = scene_frame(s, frame)?;
    let cut = LeftOut::default();
    let svg = frame_svg_noting(&s.doc, movie_frame, &cut);
    crate::vfs::write_staged(&path, svg.as_bytes())?;
    Ok(cut.noted(json!({"written": path.display().to_string(), "bytes": svg.len(), "frame": frame})))
}

/// The file sequence export `frame` (0-based, from the movie's first) writes into `dir`:
/// `frame_00001.png` for the first frame.
pub(crate) fn frame_file(dir: &std::path::Path, frame: u32, ext: &str) -> PathBuf {
    dir.join(format!("frame_{:05}.{ext}", frame + 1))
}

/// The files a sequence export of movie frames `from` to `to` writes into `dir`, with the
/// export's own limits: each end defaults to the movie's and is kept within it, and nothing is
/// written when `to` is before `from`. `frame_count` is the movie's.
pub(crate) fn sequence_files(dir: &std::path::Path, ext: &str, frame_count: u32, from: Option<u32>, to: Option<u32>) -> Vec<PathBuf> {
    let last = frame_count.saturating_sub(1);
    let from = from.unwrap_or(0).min(last);
    let to = to.unwrap_or(last).min(last);
    if to < from {
        return Vec::new();
    }
    (from..=to).map(|f| frame_file(dir, f, ext)).collect()
}

/// The sprite sheet's image and its frame map beside it (the same name, `.json`), from the
/// `path` param. The image must be a PNG, so the map's name can't be another file's, and the
/// two must be different files (a hard link to the image is refused).
pub(crate) fn sprite_sheet_files(path: &str) -> Result<[PathBuf; 2]> {
    let image = PathBuf::from(path);
    if !image.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
        return Err(EngineError::Param(format!("the sprite sheet image goes to a .png file, and its frame map beside it as .json: “{path}” is not a .png file")));
    }
    let map = image.with_extension("json");
    // The map is derived from the named image, so comparing the two is not gated on the
    // automation roots (the image itself was checked against them).
    let same = crate::vfs::identity_keys_own(&image).iter().any(|k| crate::vfs::identity_keys_own(&map).contains(k));
    if same || image.to_string_lossy().to_lowercase() == map.to_string_lossy().to_lowercase() {
        return Err(EngineError::Param(format!("the frame map would be {}, the sheet's own file: name the sheet another file", map.display())));
    }
    Ok([image, map])
}

/// Export Sprite Sheet: movie frames in a grid on one PNG (transparent unless `background`),
/// and beside it a JSON frame map in the common "JSON hash" layout (frame rectangles, sizes
/// and per-frame durations) that game engines and tools read.
fn export_sprite_sheet(s: &mut Session, p: &Value) -> Result<Value> {
    let [path, json_path] = sprite_sheet_files(str_req(p, "path")?)?;
    let last = s.doc.frame_count().saturating_sub(1);
    let from = opt_u32(p, "from")?.unwrap_or(0).min(last);
    let to = opt_u32(p, "to")?.unwrap_or(last).min(last);
    if to < from {
        return Err(EngineError::Param("'to' must not be before 'from'".into()));
    }
    let n = (to - from + 1) as usize;
    let scale = scale_param(p)?;
    let pad = opt_u32(p, "padding")?.unwrap_or(0).min(256);
    let cols = match opt_u32(p, "columns")? {
        Some(0) => return Err(EngineError::Param("param 'columns' must be at least 1".into())),
        Some(c) => (c as usize).min(n),
        None => (n as f64).sqrt().ceil() as usize,
    }
    .max(1);
    let rows = n.div_ceil(cols);
    let mut view = View::stage(&s.doc, scale);
    if !opt_bool(p, "background")?.unwrap_or(false) {
        view.background = None;
    }
    let (fw, fh) = (view.width, view.height);
    let sheet_w = u64::from(fw) * cols as u64 + u64::from(pad) * (cols as u64 - 1);
    let sheet_h = u64::from(fh) * rows as u64 + u64::from(pad) * (rows as u64 - 1);
    if sheet_w * sheet_h > anicraft_render::MAX_PIXELS || sheet_w > u64::from(u32::MAX) || sheet_h > u64::from(u32::MAX) {
        return Err(EngineError::Param(format!(
            "that sheet would be {sheet_w}×{sheet_h} px (the limit is {} pixels); lower 'scale' or the frame range",
            anicraft_render::MAX_PIXELS
        )));
    }
    // Frames render in parallel, then go onto the sheet in order.
    let doc = &s.doc;
    // A publish counts the frames, and stops between them when cancelled (ADR 0060).
    let job = s.job.as_deref();
    let cut = LeftOut::default();
    let frames: Vec<anicraft_render::Pixmap> = (from..=to)
        .into_par_iter()
        .map(|f| {
            let (pm, _) = render(&cut.evaluate(doc, f), &view)?;
            crate::publish::tick(job, 1)?;
            Ok(pm)
        })
        .collect::<Result<_>>()?;
    let mut sheet = anicraft_render::Pixmap::new(sheet_w as u32, sheet_h as u32)?;
    let stride = sheet_w as usize;
    // Every frame is kept: the sheet's own durations are in milliseconds, so nothing is resampled.
    let durations = frame_durations_ms(n, doc.stage.fps);
    let stem = path.file_stem().map_or_else(|| "frame".to_string(), |x| x.to_string_lossy().into_owned());
    let mut map = serde_json::Map::new();
    for (k, pm) in frames.iter().enumerate() {
        let (x, y) = ((k % cols) as u32 * (fw + pad), (k / cols) as u32 * (fh + pad));
        for row in 0..fh as usize {
            let src = pm.data.get(row * fw as usize..(row + 1) * fw as usize);
            let at = (y as usize + row) * stride + x as usize;
            if let (Some(src), Some(dst)) = (src, sheet.data.get_mut(at..at + fw as usize)) {
                dst.copy_from_slice(src);
            }
        }
        let ms = durations.get(k).copied().unwrap_or_default();
        map.insert(
            format!("{stem}_{:04}", from as usize + k + 1),
            json!({
                "frame": {"x": x, "y": y, "w": fw, "h": fh},
                "rotated": false,
                "trimmed": false,
                "spriteSourceSize": {"x": 0, "y": 0, "w": fw, "h": fh},
                "sourceSize": {"w": fw, "h": fh},
                "duration": ms,
            }),
        );
    }
    let png = sheet.encode_png()?;
    let image = path.file_name().map_or_else(String::new, |x| x.to_string_lossy().into_owned());
    let atlas = json!({
        "frames": map,
        "meta": {
            "app": "AniCraft",
            "version": env!("CARGO_PKG_VERSION"),
            "image": image,
            "format": "RGBA8888",
            "size": {"w": sheet_w, "h": sheet_h},
            "scale": scale.to_string(),
            "frameRate": doc.stage.fps,
        }
    });
    let text = serde_json::to_string_pretty(&atlas).map_err(|e| EngineError::Format(e.to_string()))?;
    // Both members are staged before either is put in place, so a failure leaves the old pair.
    let mut members = vec![
        crate::vfs::stage::<std::io::Error>(&path, |w| std::io::Write::write_all(w, &png))?,
        crate::vfs::stage::<std::io::Error>(&json_path, |w| std::io::Write::write_all(w, text.as_bytes()))?,
    ];
    crate::vfs::commit_all(&mut members)?;
    Ok(cut.noted(json!({"written": path.display().to_string(), "map": json_path.display().to_string(), "frames": n, "columns": cols, "rows": rows, "width": sheet_w, "height": sheet_h})))
}

/// The ffmpeg to run: `ffmpeg` param, else `ANICRAFT_FFMPEG`, else `ffmpeg` on the PATH.
pub(crate) fn ffmpeg_program(p: &Value) -> Result<std::ffi::OsString> {
    Ok(crate::video::program(opt_str(p, "ffmpeg")?))
}

/// The longest side either H.264 encoder takes, built-in or x264.
const MAX_H264_EDGE: u32 = 16_384;

/// Export Video. `.mp4`, `.m4v` and `.mov` are made by the built-in H.264 and AAC encoders
/// (ADR 0149); `.webm` (VP9) is made by the user's own ffmpeg, as is an MP4 when the caller
/// names one, or when the video or a setting is past what the built-in encoder does. Frames
/// render in parallel batches; odd sizes are padded to even, as 4:2:0 video needs.
fn export_video(s: &mut Session, p: &Value) -> Result<Value> {
    let program = ffmpeg_program(p)?;
    export_video_with(s, p, &program)
}

/// [`export_video`] with the ffmpeg to run, if one is needed.
pub(crate) fn export_video_with(s: &mut Session, p: &Value, program: &std::ffi::OsStr) -> Result<Value> {
    let path = PathBuf::from(str_req(p, "path")?);
    if crate::vfs::in_memory() {
        return Err(EngineError::State("video export isn't available in a web browser yet: export an animated GIF, a PNG sequence or an HTML page instead".into()));
    }
    // ffmpeg writes the file, not `vfs`: the automation roots are asked here (ADR 0124).
    let path = crate::access::for_program(&path, crate::access::Access::Write)?;
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    let container = VideoContainer::from_extension(&ext).ok_or_else(|| EngineError::Param("video goes to .mp4 or .webm".into()))?;
    // The encoder settings are checked before anything starts, so a refusal leaves no file (#752).
    let encoding = crate::video::encoding_params(p, VideoEncoding::default())?;
    if let Some(why) = encoding.problem(Some(container)) {
        return Err(EngineError::Param(why.message()));
    }
    let last = s.doc.frame_count().saturating_sub(1);
    let from = opt_u32(p, "from")?.unwrap_or(0).min(last);
    let to = opt_u32(p, "to")?.unwrap_or(last).min(last);
    if to < from {
        return Err(EngineError::Param("'to' must not be before 'from'".into()));
    }
    let view = View::stage(&s.doc, scale_param(p)?);
    let (w, h, fps) = (view.width, view.height, s.doc.stage.fps);
    // Past these no route makes the file: the renderer draws no larger frame, and neither H.264
    // encoder takes a longer side.
    if u64::from(w) * u64::from(h) > anicraft_render::MAX_PIXELS {
        return Err(EngineError::Param(format!("{}: lower 'scale'", anicraft_render::RenderError::TooLarge(w, h))));
    }
    if container == VideoContainer::Mp4 && w.max(h) > MAX_H264_EDGE {
        return Err(EngineError::Param(format!("a {w}×{h} MP4 is too large (an H.264 side is at most {MAX_H264_EDGE} pixels): lower 'scale'")));
    }
    let want_audio = opt_bool(p, "audio")?.unwrap_or(true) && anicraft_doc::sound::has_sounds(&s.doc);
    let named = opt_str(p, "ffmpeg")?.is_some_and(|f| !f.trim().is_empty());
    // The route is settled here, before anything renders: the built-in encoder's settings, or,
    // when an MP4 it can't make goes to ffmpeg, why.
    #[cfg(not(target_arch = "wasm32"))]
    let (built_in, why_ffmpeg) = match (container == VideoContainer::Mp4 && !named).then(|| crate::mp4::config(w, h, fps, &encoding)).transpose()? {
        Some(Ok(config)) => (Some(config), None),
        Some(Err(why)) => (None, Some(why)),
        None => (None, None),
    };
    #[cfg(target_arch = "wasm32")]
    let (built_in, why_ffmpeg): (Option<std::convert::Infallible>, Option<String>) = (None, None);
    // Write to a sibling temporary file with the same extension, then rename into place on
    // success, so a failure or cancel never destroys an existing output file.
    let tmp_name = format!(".anicraft-video-{}-{}.{ext}", std::process::id(), crate::vfs::random_suffix());
    let tmp = path.parent().map_or_else(|| PathBuf::from(&tmp_name), |d| d.join(&tmp_name));
    let tmp = crate::access::for_program(&tmp, crate::access::Access::Write)?;
    // Registered while it may exist, so an interrupted CLI removes it instead of leaving
    // the hidden file beside the output (#1097).
    let _tmp_registered = crate::temp_files::register(&tmp);
    let doc = &s.doc;
    let job = s.job.as_deref();
    let cut = LeftOut::default();
    let batches = (from..=to).step_by(8).map(|at| -> Result<Vec<Vec<u8>>> {
        (at..=to.min(at.saturating_add(7))).into_par_iter().map(|f| Ok(render(&cut.evaluate(doc, f), &view)?.0.to_rgba8())).collect()
    });
    // The result says which encoder ran and what it was told; null: its own choice.
    let (encoder, used) = match &built_in {
        #[cfg(not(target_arch = "wasm32"))]
        Some(config) => (
            "built-in",
            json!({
                "crf": encoding.max_bitrate.is_none().then(|| encoding.crf.unwrap_or(container.default_crf())),
                "max_bitrate": encoding.max_bitrate,
                "keyframe_interval": config.keyint,
                "h264_profile": encoding.h264_profile.unwrap_or(VideoProfile::High).key(),
                "pixel_format": anicraft_doc::publish::PixelFormat::Yuv420p.key(),
            }),
        ),
        _ => (
            "ffmpeg",
            json!({
                "crf": encoding.crf.unwrap_or(container.ffmpeg_crf()),
                "max_bitrate": encoding.max_bitrate,
                "keyframe_interval": encoding.keyframe_interval,
                "h264_profile": encoding.h264_profile.map(VideoProfile::key),
                "pixel_format": encoding.pixel_format.unwrap_or_default().key(),
            }),
        ),
    };
    let written = match built_in {
        #[cfg(not(target_arch = "wasm32"))]
        Some(config) => {
            let sound = want_audio.then(|| crate::cmds_sound::soundtrack(s, from, to, 48_000));
            crate::mp4::write(&tmp, config, ext == "mov", (w, h), sound, batches, job)
        }
        #[cfg(target_arch = "wasm32")]
        Some(never) => match never {},
        None => (|| {
            // Held from here until the encoder is registered, so the interruption sweep
            // cannot finish during the soundtrack write or the spawn and leave an encoder
            // it never knew about to create the hidden file (#1097).
            let starting = crate::temp_files::starting();
            let size = format!("{w}x{h}");
            let rate = format!("{fps}");
            // The soundtrack (when the movie has sounds) goes to ffmpeg as a WAV beside the frames.
            let track = if want_audio { Some(crate::cmds_sound::temp_track(s, from, to)?) } else { None };
            // MP4 colour is converted to BT.709, limited range (ADR 0149), in the pixel format
            // asked for. Sound is Opus in WebM (royalty-free), AAC in MP4.
            let (filter, audio_codec): (String, &[&str]) = match container {
                VideoContainer::WebM => ("pad=ceil(iw/2)*2:ceil(ih/2)*2".into(), &["-c:a", "libopus", "-b:a", "160k"]),
                VideoContainer::Mp4 => (
                    format!(
                        "pad=ceil(iw/2)*2:ceil(ih/2)*2,scale=out_color_matrix=bt709:out_range=tv,format={},setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709",
                        encoding.pixel_format.unwrap_or_default().key()
                    ),
                    &["-c:a", "aac", "-b:a", "192k"],
                ),
            };
            let codec = crate::video::encoder_args(container, &encoding);
            let mut args: Vec<&std::ffi::OsStr> = Vec::new();
            for a in ["-hide_banner", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &size, "-r", &rate, "-i", "-"] {
                args.push(a.as_ref());
            }
            match &track {
                Some(t) => {
                    args.extend(["-i".as_ref(), t.path.as_os_str()]);
                    args.extend(["-map", "0:v", "-map", "1:a"].map(std::ffi::OsStr::new));
                }
                None => args.push("-an".as_ref()),
            }
            args.extend(["-vf".as_ref(), std::ffi::OsStr::new(&filter)]);
            args.extend(codec.iter().map(std::ffi::OsStr::new));
            if track.is_some() {
                args.extend(audio_codec.iter().map(std::ffi::OsStr::new));
            }
            args.push(tmp.as_os_str());
            pipe_to_ffmpeg(program, &args, starting, batches, job, to - from + 1, |e| {
                const GUIDE: &str = "See the guide: Exporting and Publish › Video › Setting up ffmpeg.";
                EngineError::State(match &why_ffmpeg {
                    Some(why) => format!("{why}. (ffmpeg could make it, but could not be started: {e}.) {GUIDE}"),
                    None if named && container == VideoContainer::WebM => format!("the ffmpeg given in 'ffmpeg' could not be started ({e}). {GUIDE}"),
                    None if named => format!("the ffmpeg given in 'ffmpeg' could not be started ({e}). Leave 'ffmpeg' out to use the built-in MP4 encoder. {GUIDE}"),
                    None => format!("WebM video is made with ffmpeg, which could not be started ({e}). Install it from ffmpeg.org, or point ANICRAFT_FFMPEG at it, or export .mp4, which needs nothing installed. {GUIDE}"),
                })
            })
        })(),
    };
    // A cancel that came after the last frame still wins: the existing file stays.
    let written = written.and_then(|n| crate::publish::tick(job, 0).map(|()| n));
    // The rename is serialised with recording an interruption: whichever wins decides whether
    // the existing output is replaced (#1097).
    let written = match written.and_then(|n| if crate::temp_files::commit_rename(&tmp, &path)? { Ok(n) } else { Err(EngineError::Cancelled) }) {
        Ok(n) => n,
        Err(e) => {
            let _ = crate::vfs::remove_file(&tmp);
            return Err(e);
        }
    };
    let bytes = crate::vfs::len(&path).unwrap_or(0);
    Ok(cut.noted(json!({"written": path.display().to_string(), "frames": written, "bytes": bytes, "width": w, "height": h, "fps": fps, "audio": want_audio, "encoder": encoder, "encoding": used})))
}

/// Runs ffmpeg with `args`, feeding it `batches` of RGBA frames on its input; `total` frames make
/// a whole video. `starting` is dropped once ffmpeg is registered to stop with this process
/// (#1097). `unstartable` words the error when the program can't be started.
fn pipe_to_ffmpeg(
    program: &std::ffi::OsStr,
    args: &[&std::ffi::OsStr],
    starting: crate::temp_files::Starting,
    batches: impl Iterator<Item = Result<Vec<Vec<u8>>>>,
    job: Option<&crate::publish::Control>,
    total: u32,
    unstartable: impl FnOnce(std::io::Error) -> EngineError,
) -> Result<u32> {
    use std::io::Write;
    let mut command = std::process::Command::new(program);
    command
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    if crate::temp_files::interrupted() {
        return Err(EngineError::Cancelled);
    }
    let mut child = crate::video::spawn(&mut command).map_err(unstartable)?;
    // The encoder stops with us if the process is interrupted, so it cannot recreate
    // the temporary file after the sweep removes it (#1097).
    let encoder_registered = crate::temp_files::register_child(child.id());
    drop(starting);
    // Read ffmpeg's messages as they come, so a full pipe never stalls it.
    let mut err_pipe = child.stderr.take();
    let messages = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(e) = err_pipe.as_mut() {
            let _ = std::io::Read::read_to_string(e, &mut text);
        }
        text
    });
    let stdin = child.stdin.take();
    // The child is shared with a watcher that kills it once the job is cancelled. Without it a
    // cancel could not reach an encoder that has stopped reading (the frame write blocks on a
    // full pipe, and the batch loop never gets back to its check) or one that keeps running
    // after its input ends.
    let child = std::sync::Mutex::new(child);
    let finished = std::sync::atomic::AtomicBool::new(false);
    let (written, mut failure, status) = std::thread::scope(|scope| {
        scope.spawn(|| kill_when_cancelled(job, &child, &finished));
        let mut written = 0u32;
        let mut failure: Option<EngineError> = None;
        if let Some(mut stdin) = stdin {
            'batches: for batch in batches {
                let images = match batch {
                    Ok(v) => v,
                    Err(e) => {
                        failure = Some(e);
                        break;
                    }
                };
                let count = images.len() as u64;
                for img in images {
                    if stdin.write_all(&img).is_err() {
                        break 'batches; // ffmpeg stopped reading (or was killed): its message says why
                    }
                    written += 1;
                }
                if let Err(e) = crate::publish::tick(job, count) {
                    failure = Some(e);
                    break;
                }
            }
        }
        // Input closed: the encoder finishes and exits on its own, or the watcher kills it.
        // Through the guard, so the interruption sweep can never signal this encoder's process
        // number after it has been reaped (#1097).
        let status = wait_for_encoder(&encoder_registered, &child);
        finished.store(true, std::sync::atomic::Ordering::Relaxed);
        (written, failure, status)
    });
    let status = status?;
    let log = messages.join().unwrap_or_default();
    // A cancel that came after the last frame was sent still wins over ffmpeg's own result.
    if failure.is_none() && job.is_some_and(|j| j.cancelled()) {
        failure = Some(EngineError::Cancelled);
    }
    if let Some(e) = failure {
        return Err(e);
    }
    if !status.success() || written != total {
        let tail: Vec<&str> = log.lines().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(EngineError::Format(format!("ffmpeg could not make the video ({status}): {}", if tail.is_empty() { "no message".to_string() } else { tail.join(" | ") })));
    }
    Ok(written)
}

/// Kills the encoder once the job is cancelled, until `finished` is set. Checked every few
/// milliseconds: no busy spin, and a cancel reaches the encoder whatever the writer is doing.
fn kill_when_cancelled(job: Option<&crate::publish::Control>, child: &std::sync::Mutex<std::process::Child>, finished: &std::sync::atomic::AtomicBool) {
    let Some(job) = job else { return };
    while !finished.load(std::sync::atomic::Ordering::Relaxed) {
        if job.cancelled() {
            // After the encoder was reaped this is refused by std, so no other process is signalled.
            let _ = locked(child).kill();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

/// Waits for the encoder to exit. The child is locked for each look only, so the watcher can
/// still kill it meanwhile. A failed wait kills the encoder and reaps it.
fn wait_for_encoder(registered: &crate::temp_files::RegisteredChild, child: &std::sync::Mutex<std::process::Child>) -> std::io::Result<std::process::ExitStatus> {
    loop {
        let polled = registered.poll(&mut locked(child));
        match polled {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
            Err(e) => {
                let mut c = locked(child);
                let _ = c.kill();
                let _ = registered.wait(&mut c);
                return Err(e);
            }
        }
    }
}

fn locked(child: &std::sync::Mutex<std::process::Child>) -> std::sync::MutexGuard<'_, std::process::Child> {
    child.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn export_sequence(s: &mut Session, p: &Value) -> Result<Value> {
    let dir = PathBuf::from(str_req(p, "dir")?);
    // The whole movie: every scene in order.
    let last = s.doc.frame_count().saturating_sub(1);
    let from = opt_u32(p, "from")?.unwrap_or(0).min(last);
    let to = opt_u32(p, "to")?.unwrap_or(last).min(last);
    if to < from {
        return Err(EngineError::Param("'to' must not be before 'from'".into()));
    }
    let scale = scale_param(p)?;
    let background = opt_bool(p, "background")?.unwrap_or(true);
    crate::vfs::create_dir_all(&dir)?;
    // Frames are independent: render and encode them in parallel (each render is itself
    // row-parallel; rayon balances both levels), a batch at a time so memory stays bounded.
    // Output is identical to a serial export. Files are written here, on the command's thread,
    // where `vfs` knows whether they go to disk or to the browser (ADR 0036).
    let doc = &s.doc;
    let job = s.job.as_deref();
    let mut files = 0usize;
    let cut = LeftOut::default();
    let frames: Vec<u32> = (from..=to).collect();
    for batch in frames.chunks(64) {
        let pngs = batch.par_iter().map(|&f| render_png_noting(doc, f, scale, background, &cut)).collect::<Result<Vec<_>>>()?;
        for (f, png) in batch.iter().zip(pngs) {
            crate::vfs::write_staged(&dir.join(format!("frame_{:05}.png", f + 1)), &png)?;
            files += 1;
        }
        crate::publish::tick(job, batch.len() as u64)?;
    }
    Ok(cut.noted(json!({"frames": files, "dir": dir.display().to_string()})))
}

/// Export SVG Sequence (#504): every movie frame as its own SVG file, named like the PNG
/// sequence's (`frame_00001.svg`), so other programs read the animation as vectors. Each file
/// is what Export Frame as SVG writes for that frame.
fn export_svg_sequence(s: &mut Session, p: &Value) -> Result<Value> {
    let dir = PathBuf::from(str_req(p, "dir")?);
    let last = s.doc.frame_count().saturating_sub(1);
    let from = opt_u32(p, "from")?.unwrap_or(0).min(last);
    let to = opt_u32(p, "to")?.unwrap_or(last).min(last);
    if to < from {
        return Err(EngineError::Param("'to' must not be before 'from'".into()));
    }
    crate::vfs::create_dir_all(&dir)?;
    // Frames are independent: a small batch at a time in parallel, so the text held in memory
    // stays bounded, written here on the command's thread (ADR 0036).
    let doc = &s.doc;
    let job = s.job.as_deref();
    let (mut files, mut bytes) = (0usize, 0u64);
    let cut = LeftOut::default();
    let frames: Vec<u32> = (from..=to).collect();
    for batch in frames.chunks(16) {
        let svgs: Vec<String> = batch.par_iter().map(|&f| frame_svg_noting(doc, f, &cut)).collect();
        for (f, svg) in batch.iter().zip(svgs) {
            bytes = bytes.saturating_add(svg.len() as u64);
            crate::vfs::write_staged(&dir.join(format!("frame_{:05}.svg", f + 1)), svg.as_bytes())?;
            files += 1;
        }
        crate::publish::tick(job, batch.len() as u64)?;
    }
    Ok(cut.noted(json!({"frames": files, "bytes": bytes, "dir": dir.display().to_string()})))
}

/// Largest GIF we produce (frames × pixels), keeping memory and time bounded.
const MAX_GIF_PIXELS: u64 = 600 * 1280 * 720;

/// The frame rate a timing uses: a missing or nonsense one counts as 24.
fn timing_fps(fps: f32) -> f64 {
    f64::from(if fps.is_finite() && fps > 0.0 { fps } else { 24.0 })
}

/// Per-frame GIF delays in 1/100 s that add up to the exact running time (error carried forward),
/// never below 2 cs (browsers slow down shorter delays). Only right up to 50 fps, where every
/// frame's own delay is 2 cs or more: see [`gif_frames`].
pub fn gif_delays(frames: usize, fps: f32) -> Vec<u16> {
    let fps = timing_fps(fps);
    (0..frames)
        .map(|i| {
            let t0 = (i as f64 * 100.0 / fps).round();
            let t1 = ((i + 1) as f64 * 100.0 / fps).round();
            u16::try_from(((t1 - t0) as u64).max(2)).unwrap_or(u16::MAX)
        })
        .collect()
}

/// The frames a GIF shows, as (offset from its first movie frame, delay in 1/100 s), for `frames`
/// movie frames at `fps`. A GIF delay is a whole number of centiseconds and browsers slow down
/// delays under 2 cs, so a frame can't be shown for less. Up to 50 fps every frame is kept with
/// its own delay. Above 50 fps the GIF keeps fewer frames, each shown for 2 cs or more, and takes
/// each one from the movie at the moment its span starts: the motion keeps its pace, the first
/// frame is kept, and the running time stays within 1 cs of the movie's.
pub fn gif_frames(frames: usize, fps: f32) -> Vec<(usize, u16)> {
    if frames == 0 {
        return Vec::new();
    }
    let fps = timing_fps(fps);
    if fps <= 50.0 {
        return gif_delays(frames, fps as f32).into_iter().enumerate().collect();
    }
    // The whole running time in whole centiseconds (at least 2, one frame's minimum), split into
    // spans of at least 2 cs: as many as fit.
    let total = ((frames as f64) * 100.0 / fps).round().max(2.0) as u64;
    let shown = (total / 2).max(1);
    (0..shown)
        .map(|k| {
            let (start, end) = (k * total / shown, (k + 1) * total / shown);
            // The movie frame on screen when the span starts (the epsilon keeps an exact boundary).
            let movie = ((start as f64) * fps / 100.0 + 1e-9).floor() as usize;
            (movie.min(frames - 1), u16::try_from(end - start).unwrap_or(u16::MAX))
        })
        .collect()
}

/// Per-frame durations in whole milliseconds for a sprite sheet's frame map. Cumulative rounding
/// keeps the total at the running time within 1 ms at any rate, so no frame is dropped or held.
pub fn frame_durations_ms(frames: usize, fps: f32) -> Vec<u32> {
    let fps = timing_fps(fps);
    let at = |i: usize| ((i as f64) * 1000.0 / fps).round() as u64;
    (0..frames).map(|i| u32::try_from(at(i + 1) - at(i)).unwrap_or(u32::MAX)).collect()
}

/// The movie as a Lottie (JSON) animation, keyed with eases and equal to `evaluate` at every
/// frame (see `anicraft_render::lottie`, ADR 0089).
fn export_lottie(s: &mut Session, p: &Value) -> Result<Value> {
    let path = PathBuf::from(str_req(p, "path")?);
    let last = s.doc.frame_count().saturating_sub(1);
    let from = opt_u32(p, "from")?.unwrap_or(0).min(last);
    let to = opt_u32(p, "to")?.unwrap_or(last).min(last);
    if to < from {
        return Err(EngineError::Param("'to' must not be before 'from'".into()));
    }
    let background = opt_bool(p, "background")?.unwrap_or(false);
    let name: String = path.file_stem().map_or_else(|| "AniCraft".into(), |n| n.to_string_lossy().chars().take(128).collect());
    let out = anicraft_render::lottie::to_lottie(&s.doc, &name, from, to, background);
    crate::vfs::write_staged(&path, out.json.as_bytes())?;
    let summary = if out.report.is_empty() {
        String::new()
    } else {
        format!("Approximated or left out: {}.", out.report.iter().map(|(k, n)| format!("{k} on {n}")).collect::<Vec<_>>().join(", "))
    };
    Ok(json!({"written": path.display().to_string(), "frames": to - from + 1, "layers": out.layers, "bytes": out.json.len(), "report": summary, "notes": out.report}))
}

/// The movie as one web page that plays in a browser, buttons and frame actions included
/// (see `anicraft_render::html`, ADR 0028).
fn export_html(s: &mut Session, p: &Value) -> Result<Value> {
    let path = PathBuf::from(str_req(p, "path")?);
    let stem: String = path.file_stem().map_or_else(|| "AniCraft movie".into(), |n| n.to_string_lossy().chars().take(128).collect());
    let title = match opt_str(p, "title")? {
        Some(t) if t.chars().count() > 256 => return Err(EngineError::Param("param 'title' is at most 256 characters".into())),
        Some(t) if !t.trim().is_empty() => t.to_string(),
        _ => stem,
    };
    let started = web_time::Instant::now();
    // Glyph outlines for fields that embed characters (ADR 0107), where the fonts allow it.
    let embedded = crate::embed::embedded_faces(&s.doc);
    let opts = anicraft_render::html::HtmlOptions { title, sound: opt_bool(p, "sound")?.unwrap_or(true), fit: opt_bool(p, "fit")?.unwrap_or(true), fonts: embedded.faces };
    let mut out = anicraft_render::html::to_html(&s.doc, &opts).map_err(EngineError::Param)?;
    for (note, n) in embedded.notes {
        out.report.insert(note, n);
    }
    crate::vfs::write_staged(&path, out.html.as_bytes())?;
    let summary = if out.report.is_empty() {
        String::new()
    } else {
        format!("Approximated or left out: {}.", out.report.iter().map(|(k, n)| format!("{k} on {n}")).collect::<Vec<_>>().join(", "))
    };
    let st = out.stats;
    Ok(json!({
        "written": path.display().to_string(),
        "bytes": out.html.len(),
        "frames": s.doc.frame_count(),
        "scenes": s.doc.scenes.len(),
        "timelines": st.timelines,
        "stored_frames": st.contents,
        "paths": st.paths,
        "images": st.images,
        "sounds": st.sounds,
        "data_bytes": st.data_bytes,
        "code_bytes": st.code_bytes,
        "ms": started.elapsed().as_millis() as u64,
        "report": summary,
        "notes": out.report,
        "fonts": embedded.summary,
    }))
}

fn export_gif(s: &mut Session, p: &Value) -> Result<Value> {
    let path = PathBuf::from(str_req(p, "path")?);
    // The whole movie: every scene in order.
    let last = s.doc.frame_count().saturating_sub(1);
    let from = opt_u32(p, "from")?.unwrap_or(0).min(last);
    let to = opt_u32(p, "to")?.unwrap_or(last).min(last);
    if to < from {
        return Err(EngineError::Param("'to' must not be before 'from'".into()));
    }
    let scale = scale_param(p)?;
    let looping = opt_bool(p, "loop")?.unwrap_or(true);
    let view = View::stage(&s.doc, scale);
    let (w, h) = (u16::try_from(view.width), u16::try_from(view.height));
    let (Ok(w), Ok(h)) = (w, h) else { return Err(EngineError::Param("GIF frames are limited to 65535 px per side".into())) };
    let n = (to - from + 1) as usize;
    // Above 50 fps only the frames the GIF can show are rendered (see `gif_frames`).
    let picks = gif_frames(n, s.doc.stage.fps);
    let shown = picks.len() as u64;
    if shown * u64::from(w) * u64::from(h) > MAX_GIF_PIXELS {
        return Err(EngineError::Param(format!("that GIF would be too large ({shown} frames at {w}×{h}); lower 'scale' or the frame range")));
    }
    // Render and colour-quantize frames in parallel; encode in order.
    let doc = &s.doc;
    let job = s.job.as_deref();
    let cut = LeftOut::default();
    let frames: Vec<(craft_gif::write::PreparedFrame, u16)> = picks
        .into_par_iter()
        .map(|(offset, delay)| {
            let (pm, _) = render(&cut.evaluate(doc, from.saturating_add(offset as u32)), &view)?;
            let rgba = pm.to_rgba8();
            let frame = craft_gif::write::prepare_frame(u32::from(w), u32::from(h), rgba, 10)
                .map_err(|e| EngineError::Format(e.to_string()))?;
            crate::publish::tick(job, 1)?;
            Ok((frame, delay))
        })
        .collect::<Result<Vec<_>>>()?;
    // The frames not shown count toward a publish's progress too.
    crate::publish::tick(job, (n as u64).saturating_sub(shown))?;
    // Staged: an encoder failure part-way leaves the previous GIF whole.
    crate::vfs::stage::<EngineError>(&path, |out| {
        let opts = craft_gif::write::Options { loop_forever: looping, ..Default::default() };
        let mut enc = craft_gif::write::AnimationWriter::new(out, u32::from(w), u32::from(h), opts).map_err(|e| EngineError::Format(e.to_string()))?;
        for (fr, delay) in frames {
            enc.write_prepared_frame(fr, delay).map_err(|e| EngineError::Format(e.to_string()))?;
        }
        Ok(())
    })?
    .commit()?;
    let bytes = crate::vfs::len(&path)?;
    Ok(cut.noted(json!({"written": path.display().to_string(), "frames": shown, "movie_frames": n, "bytes": bytes, "width": w, "height": h})))
}

fn set_stage(s: &mut Session, p: &Value) -> Result<Value> {
    let cur = s.doc.stage;
    s.doc.stage.width = stage_edge(p, "width", cur.width)?;
    s.doc.stage.height = stage_edge(p, "height", cur.height)?;
    s.doc.stage.fps = fps(p, cur.fps)?;
    if let Some(c) = opt_color(p, "background")? {
        s.doc.stage.background = c;
    }
    Ok(json!({"width": s.doc.stage.width, "height": s.doc.stage.height, "fps": s.doc.stage.fps, "background": s.doc.stage.background.to_hex()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #504: one SVG per movie frame, each the same as Export Frame as SVG gives.
    #[test]
    fn svg_sequence_writes_each_frame_as_the_single_frame_export_does() {
        std::thread::spawn(|| {
            crate::vfs::use_memory();
            let mut s = Session::new(anicraft_doc::sample::demo());
            let info = s.info();
            let v = s.execute("file.export_svg_sequence", &json!({"dir": "seq", "from": 2, "to": 5})).unwrap();
            assert_eq!(v["frames"], 4);
            assert_eq!(v["dir"], "seq");
            let dir = std::path::Path::new("seq");
            let mut total = 0;
            for f in 2..=5u32 {
                let file = crate::vfs::read_to_string(&dir.join(format!("frame_{:05}.svg", f + 1))).unwrap();
                assert!(file.starts_with("<svg") || file.starts_with("<?xml"), "{}", &file[..file.len().min(40)]);
                assert_eq!(file, frame_svg(&s.doc, f), "frame {f}");
                total += file.len() as u64;
            }
            assert_eq!(v["bytes"], total);
            assert!(!crate::vfs::exists(&dir.join("frame_00002.svg")) && !crate::vfs::exists(&dir.join("frame_00007.svg")), "only the frames asked for");
            assert_ne!(frame_svg(&s.doc, 2), frame_svg(&s.doc, 5), "the sample moves, so the frames differ");
            assert_eq!(s.info(), info, "exporting changes nothing");
            // Past the end is the last frame; a backwards range is refused; frames already there ask.
            assert_eq!(s.execute("file.export_svg_sequence", &json!({"dir": "tail", "from": 4_000_000_000u32})).unwrap()["frames"], 1);
            assert!(s.execute("file.export_svg_sequence", &json!({"dir": "seq", "from": 5, "to": 2})).is_err());
            assert!(s.confirmation("file.export_svg_sequence", &json!({"dir": "seq"})).is_some_and(|c| c.irreversible));
            assert!(s.confirmation("file.export_svg_sequence", &json!({"dir": "elsewhere"})).is_none());
            assert!(s.confirmation("file.export_png_sequence", &json!({"dir": "seq"})).is_none(), "SVG frames are not PNG frames");
            assert!(matches!(s.execute("file.export_svg_sequence", &json!({"dir": "seq"})), Err(EngineError::NeedsConfirmation(_))));
            s.execute("file.export_svg_sequence", &json!({"dir": "seq", "confirm": true})).unwrap();
        })
        .join()
        .unwrap();
    }

    #[test]
    fn oversized_svg_frame_is_an_error_without_writing() {
        // Keep this test's memory-backed files off reused test worker threads.
        std::thread::spawn(|| {
            crate::vfs::use_memory();
            let mut s = Session::default();
            let info = s.info();
            let path = std::path::Path::new("frame.svg");
            crate::vfs::put(path, b"keep this file".to_vec()).unwrap();
            for (frame, shown) in [(u32::MAX, "4294967296"), (1, "2")] {
                let error = s.execute("file.export_svg", &json!({"path": "frame.svg", "frame": frame, "confirm": true})).unwrap_err();
                assert_eq!(error.to_string(), format!("frame {shown} is past the end (the timeline has 1 frames)"));
                assert_eq!(crate::vfs::read(path).unwrap(), b"keep this file");
                assert_eq!(s.info(), info);
            }
            s.execute("file.export_svg", &json!({"path": "frame.svg", "frame": 0, "confirm": true})).unwrap();
            assert!(crate::vfs::read_to_string(path).unwrap().contains("<svg"));
            assert_eq!(s.info(), info);
        })
        .join()
        .unwrap();
    }

    /// A single-frame export names a frame of the current scene: its last frame is written, and a
    /// frame past the scene's end is refused rather than drawn from the next scene (PNG and SVG).
    #[test]
    fn single_frame_exports_stop_at_the_scene_end() {
        std::thread::spawn(|| {
            crate::vfs::use_memory();
            let mut s = Session::new(sample::demo());
            s.execute("scene.new", &json!({})).unwrap();
            s.execute("scene.select", &json!({"scene": 0})).unwrap();
            let count = s.frame_count();
            assert!(count >= 2, "the demo scene has frames to test with");
            for (cmd, path) in [("file.export_png", "edge.png"), ("file.export_svg", "edge.svg")] {
                let err = s.execute(cmd, &json!({"path": path, "frame": count, "scale": 0.1})).unwrap_err();
                assert!(err.to_string().contains(&format!("the timeline has {count} frames")), "{cmd}: {err}");
                assert!(!crate::vfs::exists(std::path::Path::new(path)), "{cmd} wrote a file for a frame past the scene");
                s.execute(cmd, &json!({"path": path, "frame": count - 1, "scale": 0.1})).unwrap();
                assert!(crate::vfs::exists(std::path::Path::new(path)), "{cmd} refused the last frame");
            }
            // The last frame of the first scene is that scene's own picture.
            assert_eq!(crate::vfs::read(std::path::Path::new("edge.png")).unwrap(), render_png(&s.doc, count - 1, 0.1).unwrap());
        })
        .join()
        .unwrap();
    }

    /// A sprite sheet is a pair: when its frame map can't be put in place, the old sheet stays
    /// with the old map and no temporary file is left.
    #[test]
    fn a_sprite_sheet_whose_map_cannot_be_written_keeps_the_old_pair() {
        let dir = std::env::temp_dir().join(format!("anicraft-sheet-pair-{}-{}", std::process::id(), crate::vfs::random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let sheet = dir.join("ball.png");
        std::fs::write(&sheet, b"old sheet").unwrap();
        // The map's name is a folder, so the second member cannot be put in place.
        std::fs::create_dir(dir.join("ball.json")).unwrap();
        let mut s = Session::new(sample::demo());
        let p = json!({"path": sheet.display().to_string(), "to": 2, "scale": 0.1, "confirm": true});
        assert!(s.execute("file.export_sprite_sheet", &p).is_err());
        assert_eq!(std::fs::read(&sheet).unwrap(), b"old sheet", "the old sheet stays with the old map");
        let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, vec!["ball.json".to_string(), "ball.png".to_string()], "no temporary or backup file is left");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Timing above 50 fps: a GIF keeps its running time within a centisecond and shows each frame
    /// it keeps for 2 cs or more; a sprite sheet keeps its running time within a millisecond.
    #[test]
    fn gif_and_sheet_timing_keep_the_running_time_at_high_rates() {
        for fps in [24.0f32, 30.0, 50.0, 60.0, 120.0, 240.0] {
            for seconds in [1usize, 2] {
                let frames = fps as usize * seconds;
                let exact_cs = frames as f64 * 100.0 / f64::from(fps);
                let shown = gif_frames(frames, fps);
                let total: u32 = shown.iter().map(|&(_, d)| u32::from(d)).sum();
                assert!((f64::from(total) - exact_cs).abs() <= 1.0, "{fps} fps, {frames} frames: {total} cs for {exact_cs:.2} cs");
                assert!(shown.iter().all(|&(_, d)| d >= 2), "{fps} fps: every shown frame lasts 2 cs or more");
                assert_eq!(shown.first().map(|&(at, _)| at), Some(0), "{fps} fps: the first frame is kept");
                assert!(shown.windows(2).all(|w| w[0].0 < w[1].0), "{fps} fps: the frames come in order");
                assert!(shown.iter().all(|&(at, _)| at < frames), "{fps} fps: every frame kept is in the movie");
                if fps > 50.0 {
                    assert!(shown.len() < frames, "{fps} fps: the GIF keeps fewer frames than the movie has");
                }
                let exact_ms = frames as f64 * 1000.0 / f64::from(fps);
                let sheet: u32 = frame_durations_ms(frames, fps).iter().sum();
                assert!((f64::from(sheet) - exact_ms).abs() <= 1.0, "{fps} fps, {frames} frames: {sheet} ms for {exact_ms:.2} ms");
            }
        }
    }

    /// A Lottie whose `layers` come after the first megabyte still opens as Lottie, and a native
    /// document named `.json` still opens as a native document.
    #[test]
    fn lottie_is_recognised_by_structure_not_by_where_layers_fall() {
        let dir = std::env::temp_dir().join(format!("anicraft-lottie-shape-{}-{}", std::process::id(), crate::vfs::random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let shape = json!({"ty": "gr", "it": [
            {"ty": "el", "p": {"a": 0, "k": [0, 0]}, "s": {"a": 0, "k": [30, 30]}},
            {"ty": "fl", "c": {"a": 0, "k": [0, 0.5, 1, 1]}, "o": {"a": 0, "k": 100}},
            {"ty": "tr", "p": {"a": 0, "k": [0, 0]}}
        ]});
        let layers = json!([{"ty": 4, "nm": "Ball", "ind": 1, "ip": 0, "op": 30, "ks": {"p": {"a": 0, "k": [50, 50]}}, "shapes": [shape]}]);
        // A large asset first, so the animation's keys start past the first megabyte.
        let padding = "x".repeat(1_500_000);
        let late = format!(
            r#"{{"assets": [{{"id": "pad", "p": "{padding}"}}], "fr": 30, "ip": 0, "op": 30, "w": 200, "h": 100, "layers": {layers}}}"#
        );
        let late_file = dir.join("late.json");
        std::fs::write(&late_file, late).unwrap();
        let mut s = Session::new(anicraft_doc::Document::default());
        let info = s.execute("file.open", &json!({"path": late_file.display().to_string()})).unwrap();
        assert_eq!((s.doc.stage.width, s.doc.stage.height), (200, 100), "{info}");
        assert!(s.imported.is_some(), "opened as an imported animation");

        // A native document saved as `.json` still opens as one.
        let native = dir.join("native.json");
        let mut made = Session::new(sample::demo());
        made.execute("file.save", &json!({"path": native.display().to_string()})).unwrap();
        let mut back = Session::new(anicraft_doc::Document::default());
        back.execute("file.open", &json!({"path": native.display().to_string()})).unwrap();
        assert!(back.imported.is_none(), "a native document is not an import");

        // A broken Lottie reports itself as Lottie, not as a native document.
        let broken = dir.join("broken.json");
        std::fs::write(&broken, r#"{"fr": 30, "layers": [{"ty": 4"#).unwrap();
        let err = Session::new(anicraft_doc::Document::default()).execute("file.open", &json!({"path": broken.display().to_string()})).unwrap_err();
        assert!(err.to_string().contains("Lottie"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }
}

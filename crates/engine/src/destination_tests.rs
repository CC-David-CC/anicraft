//! Export destinations: an export never replaces the document it was made from (also through a
//! hard link), a sprite sheet is a PNG with its frame map beside it, and Publish names and asks
//! about the files it writes one by one.

use crate::publish::plan;
#[cfg(unix)]
use crate::publish::{Control, Publisher, Status};
use crate::{EngineError, Session};
use anicraft_doc::sample;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("anicraft-destination-{name}-{}-{}", std::process::id(), crate::vfs::random_suffix()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn text(p: &Path) -> String {
    p.display().to_string()
}

/// The demo, saved as `walk.anicraft` in a fresh folder.
fn saved(name: &str) -> (Session, PathBuf) {
    let dir = temp(name);
    let mut s = Session::new(sample::demo());
    s.execute("file.save", &json!({"path": text(&dir.join("walk.anicraft"))})).unwrap();
    (s, dir)
}

#[test]
fn an_export_never_replaces_the_document_it_was_made_from() {
    let (mut s, dir) = saved("itself");
    let doc = dir.join("walk.anicraft");
    let before = std::fs::read(&doc).unwrap();
    let err = s.execute("file.export_png", &json!({"path": text(&doc), "confirm": true})).unwrap_err();
    assert!(matches!(err, EngineError::State(_)) && err.to_string().contains("walk.anicraft"), "{err}");
    assert_eq!(std::fs::read(&doc).unwrap(), before, "the document is untouched");
    // Beside the document, the export is an ordinary one.
    s.execute("file.export_png", &json!({"path": text(&dir.join("walk.png")), "scale": 0.1})).unwrap();
    assert!(dir.join("walk.png").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_hard_link_to_the_document_is_the_document() {
    let (mut s, dir) = saved("hardlink");
    let doc = dir.join("walk.anicraft");
    let before = std::fs::read(&doc).unwrap();
    std::fs::hard_link(&doc, dir.join("preview.png")).unwrap();
    let err = s.execute("file.export_png", &json!({"path": text(&dir.join("preview.png")), "confirm": true})).unwrap_err();
    assert!(matches!(err, EngineError::State(_)), "{err}");
    assert_eq!(std::fs::read(&doc).unwrap(), before, "the document is untouched");
    s.execute("publish.settings_set", &json!({"format": "png", "enabled": true, "output": "preview.png"})).unwrap();
    // Publish refuses the whole run when a format would write the document...
    let err = s.execute("file.publish", &json!({"formats": ["png"]})).unwrap_err();
    assert!(matches!(err, EngineError::State(_)), "{err}");
    // ...and a Publisher run (as the desktop runs it) fails only that format.
    let formats = [anicraft_doc::publish::PublishFormat::Png, anicraft_doc::publish::PublishFormat::Svg];
    let steps = plan(&s.doc, Some(doc.as_path()), Some(&formats[..])).unwrap();
    let mut job = Publisher::new(s.doc.clone(), Some(doc.clone()), steps, Arc::new(Control::default()));
    job.run_all();
    assert_eq!((job.report().count(Status::Failed), job.report().count(Status::Published)), (1, 1), "{:?}", job.report());
    assert_eq!(std::fs::read(&doc).unwrap(), before, "still the document");
    assert!(dir.join("walk.svg").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_sprite_sheet_is_a_png_with_its_map_beside_it() {
    let (mut s, dir) = saved("sheet");
    let map = dir.join("sheet.json");
    std::fs::write(&map, b"keep").unwrap();
    // Named as the map, the sheet would replace its own frame map: refused before anything asks.
    let err = s.execute("file.export_sprite_sheet", &json!({"path": text(&map), "to": 2, "scale": 0.1})).unwrap_err();
    assert!(matches!(err, EngineError::Param(_)), "{err}");
    assert!(s.confirmation("file.export_sprite_sheet", &json!({"path": text(&map)})).is_none());
    assert_eq!(std::fs::read(&map).unwrap(), b"keep");
    assert!(!dir.join("sheet.png").exists());
    let err = s.execute("file.export_sprite_sheet", &json!({"path": text(&dir.join("sheet.gif")), "scale": 0.1})).unwrap_err();
    assert!(matches!(err, EngineError::Param(_)), "{err}");
    // A PNG works, and the map goes beside it.
    std::fs::remove_file(&map).unwrap();
    s.execute("file.export_sprite_sheet", &json!({"path": text(&dir.join("sheet.png")), "to": 2, "scale": 0.1})).unwrap();
    assert!(dir.join("sheet.png").is_file() && map.is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_sprite_sheet_cannot_be_a_hard_link_of_its_map() {
    let (mut s, dir) = saved("sheetlink");
    let map = dir.join("sheet.json");
    std::fs::write(&map, b"keep").unwrap();
    std::fs::hard_link(&map, dir.join("sheet.png")).unwrap();
    let err = s.execute("file.export_sprite_sheet", &json!({"path": text(&dir.join("sheet.png")), "to": 2, "scale": 0.1, "confirm": true})).unwrap_err();
    assert!(matches!(err, EngineError::Param(_)), "{err}");
    assert_eq!(std::fs::read(&map).unwrap(), b"keep");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_formats_cannot_write_one_frame_file() {
    let mut doc = sample::demo();
    let p = Arc::make_mut(&mut doc.publish);
    p.png_sequence.enabled = true;
    p.png_sequence.output = "frames".into();
    p.png.enabled = true;
    p.png.output = "frames/frame_00001.png".into();
    let at = Some(Path::new("walk.anicraft"));
    let err = plan(&doc, at, None).unwrap_err();
    assert!(err.contains("frame_00001.png") && err.contains("frames"), "{err}");
    Arc::make_mut(&mut doc.publish).png.output = "frames/other.png".into();
    assert!(plan(&doc, at, None).is_ok(), "a file beside the frames is not one of them");
}

#[test]
fn publish_names_and_asks_about_each_frame_it_writes() {
    let (mut s, dir) = saved("frames");
    s.execute("publish.settings_set", &json!({"format": "png_sequence", "enabled": true, "scale": 0.1, "to": 0, "output": "frames"})).unwrap();
    let v = s.execute("file.publish", &json!({"formats": ["png_sequence"]})).unwrap();
    let files = v["files"].as_array().unwrap();
    assert!(files.len() == 1 && files[0].as_str().is_some_and(|f| f.ends_with("frame_00001.png")), "each frame is listed: {v}");
    // A file in the folder this session did not write, and the range grows over it.
    std::fs::write(dir.join("frames").join("frame_00002.png"), b"theirs").unwrap();
    s.execute("publish.settings_set", &json!({"format": "png_sequence", "to": 1})).unwrap();
    let err = s.execute("file.publish", &json!({"formats": ["png_sequence"]})).unwrap_err();
    assert!(matches!(err, EngineError::NeedsConfirmation(_)) && err.to_string().contains("frame_00002.png"), "{err}");
    assert!(!err.to_string().contains("frame_00001.png"), "the frame this session wrote is not asked about: {err}");
    assert_eq!(std::fs::read(dir.join("frames").join("frame_00002.png")).unwrap(), b"theirs");
    s.execute("file.publish", &json!({"formats": ["png_sequence"], "confirm": true})).unwrap();
    assert_ne!(std::fs::read(dir.join("frames").join("frame_00002.png")).unwrap(), b"theirs");
    // Publishing the same range again asks about nothing: both frames are its own.
    s.execute("file.publish", &json!({"formats": ["png_sequence"]})).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_imported_documents_source_is_protected_too() {
    let dir = temp("imported");
    let source = dir.join("walk.fla");
    std::fs::write(&source, b"the fla").unwrap();
    let mut s = Session::new(sample::demo());
    s.imported = Some(crate::cmds_file::Import::of(&source));
    let err = s.execute("file.export_png", &json!({"path": text(&source), "confirm": true})).unwrap_err();
    assert!(matches!(err, EngineError::State(_)), "{err}");
    assert_eq!(std::fs::read(&source).unwrap(), b"the fla", "the imported source is untouched");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_export_destination_is_trimmed_before_it_is_checked() {
    let (mut s, dir) = saved("plugintrim");
    let doc = dir.join("walk.anicraft");
    let before = std::fs::read(&doc).unwrap();
    // The command dispatcher and the desktop's own planning both refuse the trimmed name.
    let p = json!({"format": "nope", "path": format!(" {} ", text(&doc)), "confirm": true});
    let err = s.execute("file.export_plugin", &p).unwrap_err();
    assert!(err.to_string().contains("never replaces the document"), "{err}");
    let err = crate::plugin_export::plan(&s, &p).unwrap_err();
    assert!(err.to_string().contains("never replaces the document"), "{err}");
    assert_eq!(std::fs::read(&doc).unwrap(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_document_outside_the_roots_is_still_not_an_export_destination() {
    let (mut s, dir) = saved("outsideroots");
    let doc = dir.join("walk.anicraft");
    let before = std::fs::read(&doc).unwrap();
    let (read, write) = (temp("outsideroots-read"), temp("outsideroots-write"));
    std::fs::hard_link(&doc, write.join("preview.png")).unwrap();
    let roots = std::sync::Arc::new(crate::access::Roots::new(std::slice::from_ref(&read), Some(&write)).unwrap());
    let _g = crate::access::confine(roots);
    let err = s.execute("file.export_png", &json!({"path": text(&write.join("preview.png")), "confirm": true})).unwrap_err();
    assert!(matches!(err, EngineError::State(_)), "{err}");
    assert_eq!(std::fs::read(&doc).unwrap(), before, "the document outside the roots is untouched");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&read);
    let _ = std::fs::remove_dir_all(&write);
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[test]
fn a_file_differing_only_in_case_is_another_file() {
    let (mut s, dir) = saved("case");
    let other = dir.join("WALK.anicraft");
    std::fs::write(&other, b"another document").unwrap();
    s.execute("file.export_png", &json!({"path": text(&other), "scale": 0.1, "confirm": true})).unwrap();
    assert_ne!(std::fs::read(&other).unwrap(), b"another document", "the confirmed export replaced that file");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn publish_clashes_cover_the_sequence_folder_and_skip_skipped_formats() {
    let mut doc = sample::demo();
    let p = Arc::make_mut(&mut doc.publish);
    p.png_sequence.enabled = true;
    p.png_sequence.output = "walk.png".into();
    p.png.enabled = true;
    p.png.output = "walk.png".into();
    assert!(plan(&doc, Some(Path::new("walk.anicraft")), None).is_err(), "the sequence folder can't be the PNG image");
    // A skipped format (no sounds) writes nothing: its output being a hard link of another
    // format's is no clash.
    let dir = temp("skippedclash");
    std::fs::write(dir.join("walk.html"), b"page").unwrap();
    #[cfg(unix)]
    std::fs::hard_link(dir.join("walk.html"), dir.join("walk.wav")).unwrap();
    let mut doc = sample::demo();
    let p = Arc::make_mut(&mut doc.publish);
    p.html.enabled = true;
    p.audio.enabled = true;
    assert!(plan(&doc, Some(&dir.join("walk.anicraft")), None).is_ok(), "the skipped audio format claims nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn publish_clashes_see_through_a_linked_folder() {
    let dir = temp("linkedfolder");
    std::fs::create_dir_all(dir.join("out")).unwrap();
    std::os::unix::fs::symlink(dir.join("out"), dir.join("web")).unwrap();
    let mut doc = sample::demo();
    let p = Arc::make_mut(&mut doc.publish);
    p.sprite_sheet.enabled = true;
    p.sprite_sheet.output = "web/{name}.png".into();
    p.png.enabled = true;
    p.png.output = "out/{name}.png".into();
    let err = plan(&doc, Some(&dir.join("walk.anicraft")), None).unwrap_err();
    assert!(err.contains("walk.png"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_hard_link_to_a_file_inside_an_xfl_package_is_the_document() {
    let dir = temp("xflpackage");
    let package = dir.join("walk");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("DOMDocument.xml"), b"<DOMDocument/>").unwrap();
    std::fs::hard_link(package.join("DOMDocument.xml"), dir.join("preview.png")).unwrap();
    let mut s = Session::new(sample::demo());
    s.imported = Some(crate::cmds_file::Import::of(&package));
    let err = s.execute("file.export_png", &json!({"path": text(&dir.join("preview.png")), "confirm": true})).unwrap_err();
    assert!(err.to_string().contains("never replaces the document"), "{err}");
    assert_eq!(std::fs::read(package.join("DOMDocument.xml")).unwrap(), b"<DOMDocument/>");
    let _ = std::fs::remove_dir_all(&dir);
}

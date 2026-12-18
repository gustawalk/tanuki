use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    collections::BTreeSet,
    io::{Cursor, Read, Write},
    path::Path,
    sync::Arc,
};

pub const MAX_ARCHIVE: usize = 64 * 1024 * 1024;
const MAX_SHEET: usize = 16 * 1024 * 1024;
const MAX_TOTAL: usize = 64 * 1024 * 1024;
const MAX_MANIFEST: usize = 16 * 1024;
pub const DEFAULT_ID: &str = "tanuki";

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Idle,
    Working,
    Attention,
    Tired,
    #[serde(alias = "idle-tired")]
    IdleTired,
    Sleep,
    #[serde(rename = "sleep-1", alias = "sleep_1")]
    SleepOne,
    #[serde(rename = "sleep-2", alias = "sleep_2")]
    SleepTwo,
    Happy,
    Petting,
    #[serde(rename = "play-1")]
    PlayOne,
    #[serde(rename = "play-2")]
    PlayTwo,
}

impl State {
    pub const ALL: [Self; 11] = [
        Self::Idle,
        Self::Working,
        Self::Attention,
        Self::Tired,
        Self::IdleTired,
        Self::Sleep,
        Self::SleepOne,
        Self::Happy,
        Self::Petting,
        Self::PlayOne,
        Self::PlayTwo,
    ];
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Sheet {
    file: String,
    frame_width: u32,
    frame_height: u32,
    frames: u32,
    frame_ms: u32,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    id: String,
    name: String,
    animations: BTreeMap<State, Sheet>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    phrases: BTreeMap<String, Vec<String>>,
}

#[derive(Clone)]
pub struct Animation {
    pub png: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub frame_ms: u32,
}

#[derive(Clone)]
pub struct Pet {
    pub id: String,
    pub name: String,
    pub phrases: BTreeMap<String, Vec<String>>,
    animations: BTreeMap<State, Animation>,
}

#[derive(Serialize)]
pub struct Preview {
    png: String,
    width: u32,
    height: u32,
    frames: u32,
    frame_ms: u32,
    fallback: bool,
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id.as_bytes()[0].is_ascii_lowercase()
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

fn flat_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
}

fn validate_png(bytes: &[u8], sheet: &Sheet) -> Result<(), String> {
    let decoder =
        png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: MAX_TOTAL });
    let mut reader = decoder.read_info().map_err(|err| err.to_string())?;
    let info = reader.info();
    if info.width != sheet.frame_width * sheet.frames
        || info.height != sheet.frame_height
        || info.animation_control.is_some()
    {
        return Err(format!(
            "{} has incorrect spritesheet dimensions or contains APNG frames",
            sheet.file
        ));
    }
    while reader.next_row().map_err(|err| err.to_string())?.is_some() {}
    reader.finish().map_err(|err| err.to_string())
}

impl Pet {
    pub fn from_archive(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_ARCHIVE {
            return Err("Pet archives must be at most 64 MiB".into());
        }
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|err| err.to_string())?;
        // Allow one extra sheet so packs with the retired sleep-2 still load.
        if !(2..=2 + State::ALL.len()).contains(&zip.len()) {
            return Err(
                "The archive has too many files or is missing its manifest or idle sheet".into(),
            );
        }
        let mut files = BTreeMap::new();
        let mut total = 0;
        for index in 0..zip.len() {
            let entry = zip.by_index(index).map_err(|err| err.to_string())?;
            let name = entry.name().to_owned();
            if entry.enclosed_name().is_none()
                || !entry.is_file()
                || !flat_name(&name)
                || entry
                    .unix_mode()
                    .is_some_and(|mode| !matches!(mode & 0o170000, 0 | 0o100000))
                || (name != "manifest.json" && !name.ends_with(".png"))
                || files.contains_key(&name)
            {
                return Err("The archive contains an unsafe or unsupported entry".into());
            }
            let limit = if name == "manifest.json" {
                MAX_MANIFEST
            } else {
                MAX_SHEET
            };
            if entry.size() > limit as u64 {
                return Err(format!("{name} exceeds its size limit"));
            }
            let mut data = Vec::with_capacity(entry.size() as usize + 1);
            entry
                .take(limit as u64 + 1)
                .read_to_end(&mut data)
                .map_err(|err| err.to_string())?;
            total += data.len();
            if data.len() > limit || total > MAX_TOTAL {
                return Err("The extracted files exceed their size limit".into());
            }
            files.insert(name, Arc::new(data));
        }
        let manifest: Manifest = serde_json::from_slice(
            &files
                .remove("manifest.json")
                .ok_or("Missing manifest.json")?,
        )
        .map_err(|err| err.to_string())?;
        if manifest.version != 1
            || !valid_id(&manifest.id)
            || manifest.name.trim().is_empty()
            || manifest.name.chars().count() > 80
            || manifest.name.chars().any(char::is_control)
            || !manifest.animations.contains_key(&State::Idle)
        {
            return Err(
                "Supply a v1 manifest with a valid ID, display name, and idle animation".into(),
            );
        }
        let phrases = manifest
            .phrases
            .into_iter()
            .filter_map(|(kind, lines)| {
                let lines: Vec<_> = lines
                    .into_iter()
                    .map(|line| line.trim().to_owned())
                    .filter(|line| {
                        !line.is_empty()
                            && line.chars().count() <= 120
                            && !line.chars().any(char::is_control)
                    })
                    .take(20)
                    .collect();
                matches!(kind.as_str(), "idle" | "interaction" | "working" | "thinking" | "completion" | "greeting" | "waiting" | "error")
                    .then_some((kind, lines))
            })
            .filter(|(_, lines)| !lines.is_empty())
            .collect();
        let mut animations = BTreeMap::new();
        let mut used = BTreeSet::new();
        for (state, sheet) in manifest.animations {
            if !(1..=1024).contains(&sheet.frame_width)
                || !(1..=1024).contains(&sheet.frame_height)
                || !(1..=64).contains(&sheet.frames)
                || sheet.frame_width * sheet.frames > 32768
                || sheet.frame_width * sheet.frames * sheet.frame_height > 33_554_432
                || !(16..=5000).contains(&sheet.frame_ms)
            {
                return Err(format!(
                    "Invalid frame size, count, or timing for {} (max 64 frames, 1024×1024 per frame, 32768 px sheet width, 33554432 px sheet area)",
                    sheet.file
                ));
            }
            let png = files
                .get(&sheet.file)
                .ok_or_else(|| format!("Missing {}", sheet.file))?;
            validate_png(png, &sheet)?;
            used.insert(sheet.file);
            if state == State::SleepTwo {
                continue;
            }
            animations.insert(
                state,
                Animation {
                    png: png.clone(),
                    width: sheet.frame_width,
                    height: sheet.frame_height,
                    frames: sheet.frames,
                    frame_ms: sheet.frame_ms,
                },
            );
        }
        if files.keys().any(|name| !used.contains(name)) {
            return Err("The archive contains an unused PNG".into());
        }
        Ok(Self {
            id: manifest.id,
            name: manifest.name,
            phrases,
            animations,
        })
    }

    pub fn has_animation(&self, state: State) -> bool {
        self.animations.contains_key(&state)
    }

    pub fn animation(&self, state: State) -> (&Animation, State) {
        if let Some(animation) = self.animations.get(&state) {
            (animation, state)
        } else {
            let base = match state {
                State::SleepOne => State::Sleep,
                State::PlayTwo => State::PlayOne,
                _ => State::Idle,
            };
            if let Some(animation) = self.animations.get(&base) {
                (animation, base)
            } else {
                (&self.animations[&State::Idle], State::Idle)
            }
        }
    }

    pub fn preview(&self, state: State) -> Preview {
        let (animation, actual) = self.animation(state);
        Preview {
            png: STANDARD.encode(animation.png.as_slice()),
            width: animation.width,
            height: animation.height,
            frames: animation.frames,
            frame_ms: animation.frame_ms,
            fallback: actual != state,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackDraft {
    id: String,
    name: String,
    animations: Vec<DraftSheet>,
    #[serde(default)]
    phrases: BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftSheet {
    state: State,
    frames: u32,
    frame_ms: u32,
    bytes: usize,
}

/// Build a pack from a length-prefixed UTF-8 header followed by its PNG files.
pub fn build_archive(payload: &[u8]) -> Result<Vec<u8>, String> {
    if payload.len() > MAX_ARCHIVE {
        return Err("The combined upload must be at most 64 MiB".into());
    }
    let (header, body) = payload
        .split_at_checked(4)
        .ok_or("Missing pet draft header")?;
    let header_len = u32::from_le_bytes(header.try_into().unwrap()) as usize;
    if header_len > MAX_MANIFEST {
        return Err("Pet draft metadata is too large".into());
    }
    let (header, mut pngs) = body
        .split_at_checked(header_len)
        .ok_or("Incomplete pet draft")?;
    let draft: PackDraft = serde_json::from_slice(header).map_err(|err| err.to_string())?;
    if !valid_id(&draft.id) || draft.id == DEFAULT_ID {
        return Err("Choose a unique ID starting with a lowercase letter. Use only lowercase letters, digits, and hyphens.".into());
    }
    if !(1..=State::ALL.len()).contains(&draft.animations.len())
        || !draft
            .animations
            .iter()
            .any(|sheet| sheet.state == State::Idle)
    {
        return Err(format!(
            "Attach an idle PNG and up to {} additional animations.",
            State::ALL.len() - 1
        ));
    }
    let mut manifest = Manifest {
        version: 1,
        id: draft.id,
        name: draft.name,
        animations: BTreeMap::new(),
        phrases: draft.phrases,
    };
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for draft in draft.animations {
        let (png, remaining) = pngs
            .split_at_checked(draft.bytes)
            .ok_or("A PNG upload is incomplete")?;
        pngs = remaining;
        if png.len() > MAX_SHEET {
            return Err("Each spritesheet must be at most 16 MiB".into());
        }
        let stem = match draft.state {
            State::Idle => "idle",
            State::Working => "working",
            State::Attention => "attention",
            State::Tired => "tired",
            State::IdleTired => "idle_tired",
            State::Sleep => "sleep",
            State::SleepOne => "sleep-1",
            State::SleepTwo => return Err("Sleep 2 is no longer supported.".into()),
            State::Happy => "happy",
            State::Petting => "petting",
            State::PlayOne => "play-1",
            State::PlayTwo => "play-2",
        };
        if !(1..=64).contains(&draft.frames) || !(16..=5000).contains(&draft.frame_ms) {
            return Err(format!("{stem} needs 1–64 frames and 16–5000 ms per frame"));
        }
        let decoder =
            png::Decoder::new_with_limits(Cursor::new(png), png::Limits { bytes: MAX_TOTAL });
        let reader = decoder
            .read_info()
            .map_err(|err| format!("{stem}: {err}"))?;
        let info = reader.info();
        let frame_width = info.width / draft.frames;
        if info.width % draft.frames != 0
            || info.width > 32768
            || u64::from(info.width) * u64::from(info.height) > 33_554_432
            || !(1..=1024).contains(&frame_width)
            || !(1..=1024).contains(&info.height)
        {
            return Err(format!(
                "{stem}: each frame must be 1–1024 × 1–1024 px, the sheet at most 32768 px wide, and at most 33554432 px total"
            ));
        }
        let file = format!("{stem}.png");
        let sheet = Sheet {
            file: file.clone(),
            frame_width,
            frame_height: info.height,
            frames: draft.frames,
            frame_ms: draft.frame_ms,
        };
        if manifest.animations.insert(draft.state, sheet).is_some() {
            return Err(format!("{stem} is attached more than once"));
        }
        zip.start_file(file, options)
            .map_err(|err| err.to_string())?;
        zip.write_all(png).map_err(|err| err.to_string())?;
    }
    if !pngs.is_empty() {
        return Err("Unexpected data after the PNG uploads".into());
    }
    zip.start_file("manifest.json", options)
        .map_err(|err| err.to_string())?;
    serde_json::to_writer(&mut zip, &manifest).map_err(|err| err.to_string())?;
    let bytes = zip.finish().map_err(|err| err.to_string())?.into_inner();
    if bytes.len() > MAX_ARCHIVE {
        return Err("Pet archives must be at most 64 MiB".into());
    }
    Ok(bytes)
}

pub fn replace_archive_id(bytes: &[u8], id: &str) -> Result<Vec<u8>, String> {
    if !valid_id(id) || id == DEFAULT_ID {
        return Err("Choose an installed custom pet to replace".into());
    }
    Pet::from_archive(bytes)?;
    let mut source = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|err| err.to_string())?;
    let mut result = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..source.len() {
        let mut entry = source.by_index(index).map_err(|err| err.to_string())?;
        result
            .start_file(
                entry.name(),
                zip::write::FileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )
            .map_err(|err| err.to_string())?;
        if entry.name() == "manifest.json" {
            let mut manifest: Manifest =
                serde_json::from_reader(entry).map_err(|err| err.to_string())?;
            manifest.id = id.into();
            serde_json::to_writer(&mut result, &manifest).map_err(|err| err.to_string())?;
        } else {
            std::io::copy(&mut entry, &mut result).map_err(|err| err.to_string())?;
        }
    }
    let bytes = result.finish().map_err(|err| err.to_string())?.into_inner();
    Pet::from_archive(&bytes)?;
    Ok(bytes)
}

pub fn read_archive(path: &Path) -> Result<Vec<u8>, String> {
    if !matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("pet" | "zip")
    ) {
        return Err("Choose a .pet or .zip archive".into());
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    if !path.metadata().map_err(|err| err.to_string())?.is_file() {
        return Err("Choose an ordinary archive file".into());
    }
    let file = options.open(path)
        .map_err(|err| err.to_string())?;
    if !file.metadata().map_err(|err| err.to_string())?.is_file() {
        return Err("Choose an ordinary archive file".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_ARCHIVE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| err.to_string())?;
    if bytes.len() > MAX_ARCHIVE {
        return Err("Pet archives must be at most 64 MiB".into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(manifest: serde_json::Value, entry: &str) -> Vec<u8> {
        let mut data = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(Cursor::new(&mut data));
            let options = zip::write::FileOptions::default();
            zip.start_file("manifest.json", options).unwrap();
            zip.write_all(manifest.to_string().as_bytes()).unwrap();
            let default = Pet::from_archive(include_bytes!("../../../assets/default.pet")).unwrap();
            zip.start_file(entry, options).unwrap();
            zip.write_all(&default.animation(State::Idle).0.png)
                .unwrap();
            zip.finish().unwrap();
        }
        data
    }

    fn archive_with_png(manifest: serde_json::Value, png: &[u8]) -> Vec<u8> {
        let mut data = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(Cursor::new(&mut data));
            let options = zip::write::FileOptions::default();
            zip.start_file("manifest.json", options).unwrap();
            zip.write_all(manifest.to_string().as_bytes()).unwrap();
            zip.start_file("idle.png", options).unwrap();
            zip.write_all(png).unwrap();
            zip.finish().unwrap();
        }
        data
    }

    fn one_pixel_frames(frames: u32) -> Vec<u8> {
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, frames, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&vec![0; frames as usize * 4])
                .unwrap();
        }
        png
    }

    #[test]
    fn replacement_keeps_installed_id_and_animation() {
        let source = include_bytes!("../../../assets/default.pet");
        let original = Pet::from_archive(source).unwrap();
        let replacement =
            Pet::from_archive(&replace_archive_id(source, "custom-pet").unwrap()).unwrap();
        assert_eq!(replacement.id, "custom-pet");
        assert_eq!(replacement.name, original.name);
        for state in State::ALL {
            assert_eq!(
                replacement.animation(state).0.png,
                original.animation(state).0.png
            );
        }
        assert!(replace_archive_id(source, DEFAULT_ID).is_err());
    }

    #[test]
    fn builds_a_valid_pack_from_an_uploaded_png() {
        let default = Pet::from_archive(include_bytes!("../../../assets/default.pet")).unwrap();
        let png = &default.animation(State::Idle).0.png;
        let draft = serde_json::json!({
            "id": "studio-pet", "name": "Studio Pet",
            "phrases": {
                "thinking": [" Considering it. ", "I’ll take a look.", ""],
                "completion": [" Fresh pawprints from {agent}. ", "", "{agent} finished its turn."],
                "greeting": ["Hello!"], "waiting": ["One moment."], "error": ["Something went wrong."],
            },
            "animations": [{"state": "idle", "frames": 6, "frame_ms": 180, "bytes": png.len()}]
        });
        let header = serde_json::to_vec(&draft).unwrap();
        let mut packet = (header.len() as u32).to_le_bytes().to_vec();
        packet.extend(header);
        packet.extend_from_slice(png);
        let pet = Pet::from_archive(&build_archive(&packet).unwrap()).unwrap();
        assert_eq!(pet.id, "studio-pet");
        assert_eq!(pet.phrases["thinking"], ["Considering it.", "I’ll take a look."]);
        assert_eq!(pet.phrases["completion"], ["Fresh pawprints from {agent}.", "{agent} finished its turn."]);
        assert_eq!(pet.phrases["greeting"], ["Hello!"]);
        assert_eq!(pet.phrases["waiting"], ["One moment."]);
        assert_eq!(pet.phrases["error"], ["Something went wrong."]);
        let idle = pet.animation(State::Idle).0;
        assert_eq!(
            (idle.width, idle.height, idle.frames, idle.frame_ms),
            (48, 40, 6, 180)
        );
        assert!(build_archive(&packet[..packet.len() - 1]).is_err());
    }

    #[test]
    fn frame_count_is_capped_at_64() {
        let manifest = serde_json::json!({
            "version": 1, "id": "frame-cap", "name": "Frame cap",
            "animations": {"idle": {"file": "idle.png", "frame_width": 1,
                "frame_height": 1, "frames": 64, "frame_ms": 200}}
        });
        assert!(
            Pet::from_archive(&archive_with_png(manifest.clone(), &one_pixel_frames(64))).is_ok()
        );
        let mut too_many = manifest;
        too_many["animations"]["idle"]["frames"] = 65.into();
        assert!(Pet::from_archive(&archive_with_png(too_many, &one_pixel_frames(65))).is_err());

        let draft = |frames: u32, png: &[u8]| {
            let header = serde_json::to_vec(&serde_json::json!({
                "id": "frame-cap", "name": "Frame cap",
                "animations": [{"state": "idle", "frames": frames,
                    "frame_ms": 200, "bytes": png.len()}]
            }))
            .unwrap();
            let mut packet = (header.len() as u32).to_le_bytes().to_vec();
            packet.extend(header);
            packet.extend_from_slice(png);
            packet
        };
        let png = one_pixel_frames(64);
        let built = build_archive(&draft(64, &png)).unwrap();
        assert!(Pet::from_archive(&built).is_ok());
        let png = one_pixel_frames(65);
        assert!(build_archive(&draft(65, &png)).is_err());
    }

    #[test]
    fn idle_only_falls_back_and_invalid_sheets_and_paths_are_rejected() {
        let mut manifest = serde_json::json!({
            "version": 1, "id": "test-pet", "name": "Test pet",
            "animations": {"idle": {"file": "idle.png", "frame_width": 48,
                "frame_height": 40, "frames": 6, "frame_ms": 200}}
        });
        let pet = Pet::from_archive(&archive(manifest.clone(), "idle.png")).unwrap();
        assert_eq!(pet.animation(State::Attention).1, State::Idle);
        assert!(!pet.phrases.contains_key("completion"));
        manifest["phrases"] = serde_json::json!({"completion": ["", "  "]});
        let pet = Pet::from_archive(&archive(manifest.clone(), "idle.png")).unwrap();
        assert!(!pet.phrases.contains_key("completion"));
        assert!(Pet::from_archive(&archive(manifest.clone(), "../idle.png")).is_err());
        manifest["animations"]["idle"]["frame_width"] = 31.into();
        assert!(Pet::from_archive(&archive(manifest, "idle.png")).is_err());
    }
}

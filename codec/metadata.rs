//! Read only declared file and image metadata. No pixel decoders or native probes.
use crate::{
    container, deflate,
    source::{self, ReadSeek},
    Format,
};
use std::{
    io::{self, BufRead, Cursor, Read, SeekFrom},
    path::Path,
};

pub(crate) const MAX_METADATA_BYTES: usize = 16 << 20;
const MAX_SECTION_BYTES: usize = 2 << 20;
const MAX_TOTAL_BYTES: usize = 8 << 20;
const MAX_SECTIONS: usize = 24;

/// One labelled value, such as `色彩：RGB 8 位` or `快门：1/125 s`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionKind {
    Prompt,
    Settings,
    Workflow,
    Text,
}

/// A titled block of multi-line text, such as a prompt or a workflow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub kind: SectionKind,
    pub label: String,
    pub text: String,
}

/// Everything the information panel shows about one source.
#[derive(Clone, Debug, Default)]
pub struct Info {
    /// Detected from content; `None` when the file is not a supported image.
    pub format: Option<Format>,
    /// Size of the file, or the uncompressed size of an archive member.
    pub bytes: u64,
    /// Format, colour layout, ICC profile and palette.
    pub details: Vec<Field>,
    pub exif: Vec<Field>,
    pub sections: Vec<Section>,
}

fn field(label: &str, value: impl Into<String>) -> Field {
    Field {
        label: label.into(),
        value: value.into(),
    }
}

/// Raw blocks shared by the viewer and export. Keep the original text chunks
/// and application segments for same-container copies.
#[derive(Default)]
pub(crate) struct Blocks {
    pub container: Option<Format>,
    pub icc: Option<Vec<u8>>,
    pub exif: Option<Vec<u8>>,
    pub passthrough: Vec<u8>,
    sample_format: Option<Field>,
    palette: Option<usize>,
}

pub(crate) fn blocks(path: &Path) -> Blocks {
    let format = source::sniff(path);
    if let Some(kind @ (Format::Png | Format::Jpeg | Format::WebP)) = format {
        if let Ok(blocks) = source::with_headers(path, |reader| {
            read_blocks(reader, kind).map_err(|err| err.to_string())
        }) {
            return blocks;
        }
    }
    Blocks {
        container: format,
        ..Default::default()
    }
}

pub fn read(path: &Path) -> Info {
    let blocks = blocks(path);
    let mut info = Info {
        format: blocks.container,
        bytes: source::stamp(path).map_or(0, |s| s.bytes),
        ..Info::default()
    };
    let Some(format) = info.format else {
        return info;
    };
    info.details.push(field("格式", format.name()));
    match format {
        Format::Tiff | Format::Raw => {
            // Offsets are relative to the file, including for a sparse TIFF.
            if let Ok(fields) =
                source::with_headers(path, |reader| exif(reader).map_err(|err| err.to_string()))
            {
                info.exif = fields.exif;
                info.sections = fields.sections;
            }
        }
        Format::Dwg => {
            if let Ok(Some(version)) = source::with_headers(path, |reader| {
                let mut header = [0; 6];
                reader
                    .read_exact(&mut header)
                    .map_err(|err| err.to_string())?;
                Ok(dwg_version(&header))
            }) {
                info.details
                    .push(field("版本", format!("AutoCAD {version}")));
            }
        }
        _ => info.add(blocks),
    }
    info
}

impl Info {
    fn add(&mut self, blocks: Blocks) {
        if let Some(description) = blocks.sample_format {
            self.details.push(description);
        }
        if let Some(colors) = blocks.palette {
            self.details.push(field("调色板", format!("{colors} 色")));
        }
        if let Some(name) = blocks.icc.as_deref().and_then(icc_description) {
            self.details.push(field("色彩配置", name));
        }
        if let Some(tiff) = blocks.exif {
            if let Ok(fields) = exif(&mut Cursor::new(tiff)) {
                self.exif = fields.exif;
                self.sections = fields.sections;
            }
        }
        if blocks.container == Some(Format::Png) {
            let mut remaining = MAX_TOTAL_BYTES;
            for chunk in container::png_body(&blocks.passthrough) {
                if self.sections.len() >= MAX_SECTIONS || remaining == 0 {
                    break;
                }
                if let Some((key, text)) = png_text(&chunk.kind, chunk.data, remaining) {
                    remaining = remaining.saturating_sub(text.len());
                    consider(&mut self.sections, &key, &text, true);
                }
            }
        }
    }
}

// Seek over pixel payloads even when metadata follows them. Bound the combined
// retained size and number of chunks independently of the file size.
fn read_blocks(reader: &mut dyn ReadSeek, format: Format) -> io::Result<Blocks> {
    let mut out = Blocks {
        container: Some(format),
        ..Default::default()
    };
    if format == Format::Jpeg {
        return read_jpeg(reader, out);
    }
    let png = format == Format::Png;
    let mut left = MAX_METADATA_BYTES;
    let mut indexed = false;
    let (mut at, end) = if png {
        (reader.seek(SeekFrom::Start(8))?, u64::MAX)
    } else {
        let mut header = [0; 12];
        reader.read_exact(&mut header)?;
        let [_, _, _, _, a, b, c, d, ..] = header;
        (12, u64::from(u32::from_le_bytes([a, b, c, d])) + 8)
    };
    let mut tried_icc = false;
    for _ in 0..65536 {
        if at + 8 > end {
            break;
        }
        let mut header = [0; 8];
        reader.read_exact(&mut header)?;
        let [a, b, c, d, e, f, g, h] = header;
        let (kind, len, tail) = if png {
            ([e, f, g, h], u32::from_be_bytes([a, b, c, d]) as usize, 4)
        } else {
            let len = u32::from_le_bytes([e, f, g, h]) as usize;
            ([a, b, c, d], len, len & 1)
        };
        at += 8 + (len + tail) as u64;
        if at > end || png && &kind == b"IEND" {
            break;
        }
        let wanted = if png {
            matches!(
                &kind,
                b"IHDR" | b"PLTE" | b"iCCP" | b"eXIf" | b"tEXt" | b"zTXt" | b"iTXt"
            )
        } else {
            matches!(&kind, b"ICCP" | b"EXIF")
        };
        if !wanted || len > left {
            reader.seek(SeekFrom::Start(at))?;
            continue;
        }
        left -= len;
        let mut data = vec![0; len];
        reader.read_exact(&mut data)?;
        let mut trailer = [0; 4];
        reader.read_exact(&mut trailer[..tail])?;
        // Only verify chunks we kept. Checking IDAT would require reading pixels.
        if png && deflate::crc32(&[&kind, &data]) != u32::from_be_bytes(trailer) {
            continue;
        }
        match &kind {
            b"IHDR" if len == 13 => {
                let layout = match (data[9], data[8]) {
                    (0, 1 | 2 | 4 | 8 | 16) => "灰度",
                    (2, 8 | 16) => "RGB",
                    (3, 1 | 2 | 4 | 8) => "索引",
                    (4, 8 | 16) => "灰度 + 透明",
                    (6, 8 | 16) => "RGBA",
                    _ => continue,
                };
                indexed = data[9] == 3;
                out.sample_format = Some(field("色彩", format!("{layout} {} 位", data[8])));
            }
            b"PLTE" if indexed && (3..=768).contains(&len) && len.is_multiple_of(3) => {
                out.palette = Some(len / 3)
            }
            b"eXIf" | b"EXIF" if out.exif.is_none() => {
                out.exif = Some(if data.starts_with(b"Exif\0\0") {
                    data[6..].to_vec()
                } else {
                    data
                })
            }
            b"ICCP" => out.icc = Some(data),
            b"iCCP" if !tried_icc => {
                tried_icc = true;
                if let Some((_, [0, body @ ..])) = split_nul(&data) {
                    out.icc = deflate::inflate_zlib(body, MAX_METADATA_BYTES).ok();
                }
            }
            b"tEXt" | b"zTXt" | b"iTXt" => {
                out.passthrough.extend(header);
                out.passthrough.extend(data);
                out.passthrough.extend(trailer);
            }
            _ => {}
        }
    }
    Ok(out)
}

fn read_jpeg(reader: &mut dyn ReadSeek, mut out: Blocks) -> io::Result<Blocks> {
    reader.seek(SeekFrom::Start(2))?;
    // A bounded header also limits runs of fill markers and repeated segments.
    let mut reader = reader.take(MAX_METADATA_BYTES as u64);
    let mut parts = std::collections::BTreeMap::new();
    let mut total = None;
    for _ in 0..65536 {
        if reader.fill_buf()?.is_empty() {
            break;
        }
        let Some((marker, len)) = container::jpeg_header(&mut reader)? else {
            break;
        };
        if len as u64 > reader.limit() {
            break;
        }
        let mut data = vec![0; len];
        reader.read_exact(&mut data)?;
        match marker {
            0xe1 if data.starts_with(b"Exif\0\0") => {
                out.exif.get_or_insert_with(|| data[6..].to_vec());
            }
            0xe2 if data.starts_with(b"ICC_PROFILE\0") => {
                if let [seq, count, bytes @ ..] = &data[12..] {
                    if *seq > 0 && seq <= count && *total.get_or_insert(*count) == *count {
                        parts.insert(*seq, bytes.to_vec());
                    }
                }
            }
            0xe2 if data.starts_with(b"MPF\0") => {}
            0xe1..=0xef | 0xfe => {
                out.passthrough.extend([0xff, marker]);
                out.passthrough.extend(((len + 2) as u16).to_be_bytes());
                out.passthrough.extend(data);
            }
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf
                if len >= 9
                    && (1..=16).contains(&data[0])
                    && len == 6 + 3 * usize::from(data[5]) =>
            {
                out.sample_format = Some(field("位深", format!("{} 位", data[0])));
            }
            _ => {}
        }
    }
    if total.map(usize::from) == Some(parts.len()) {
        out.icc = Some(parts.into_values().flatten().collect());
    }
    Ok(out)
}

fn split_nul(input: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut parts = input.splitn(2, |&b| b == 0);
    Some((parts.next()?, parts.next()?))
}

fn png_text(kind: &[u8; 4], data: &[u8], limit: usize) -> Option<(String, String)> {
    let (key, rest) = split_nul(data)?;
    if !(1..=79).contains(&key.len()) {
        return None;
    }
    let text = match (kind, rest) {
        (b"tEXt", text) => latin1_or_utf8(text),
        (b"zTXt", [0, body @ ..]) => latin1_or_utf8(&deflate::inflate_zlib(body, limit).ok()?),
        (b"iTXt", [flag @ 0..=1, 0, body @ ..]) => {
            let (_, body) = split_nul(body)?; // language
            let (_, body) = split_nul(body)?; // translated keyword
            if *flag == 1 {
                String::from_utf8(deflate::inflate_zlib(body, limit).ok()?).ok()?
            } else {
                std::str::from_utf8(body).ok()?.to_owned()
            }
        }
        _ => return None,
    };
    Some((latin1_or_utf8(key), text))
}

fn latin1_or_utf8(data: &[u8]) -> String {
    std::str::from_utf8(data)
        .map(str::to_owned)
        .unwrap_or_else(|_| data.iter().copied().map(char::from).collect())
}

fn trim_text(text: &str) -> &str {
    text.trim_matches(|c: char| c == '\0' || c.is_whitespace())
}

fn clamp_text(mut text: String) -> String {
    if text.len() > MAX_SECTION_BYTES {
        text.truncate(text.floor_char_boundary(MAX_SECTION_BYTES));
        text.push_str("\n…（内容过长，已截断）");
    }
    text
}

fn utf16(bytes: &[u8], little: bool) -> Option<String> {
    let (pairs, tail) = bytes.as_chunks::<2>();
    if !tail.is_empty() {
        return None;
    }
    let convert = if little {
        u16::from_le_bytes
    } else {
        u16::from_be_bytes
    };
    char::decode_utf16(pairs.iter().copied().map(convert))
        .collect::<Result<_, _>>()
        .ok()
}

fn decode_user_comment(bytes: &[u8], little: bool) -> Option<String> {
    if let Some(body) = bytes.strip_prefix(b"UNICODE\0") {
        return match body {
            [0xff, 0xfe, rest @ ..] => utf16(rest, true),
            [0xfe, 0xff, rest @ ..] => utf16(rest, false),
            _ => utf16(body, little),
        };
    }
    let body = bytes
        .strip_prefix(b"ASCII\0\0\0")
        .or_else(|| bytes.strip_prefix(&[0; 8]))?;
    std::str::from_utf8(body).ok().map(str::to_owned)
}

fn icc_description(profile: &[u8]) -> Option<String> {
    let be = |data: &[u8], at: usize| {
        Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
    };
    let entry = profile
        .get(132..)?
        .as_chunks::<12>()
        .0
        .iter()
        .take(be(profile, 128)?.min(256))
        .find(|e| &e[..4] == b"desc")?;
    let tag = profile.get(be(entry, 4)?..)?.get(..be(entry, 8)?)?;
    let text = match tag.get(..4)? {
        b"desc" => latin1_or_utf8(tag.get(12..)?.get(..be(tag, 8)?)?),
        b"mluc" if be(tag, 8)? > 0 && be(tag, 12)? == 12 => {
            utf16(tag.get(be(tag, 24)?..)?.get(..be(tag, 20)?)?, false)?
        }
        _ => return None,
    };
    let text = trim_text(&text);
    (!text.is_empty()).then(|| clamp_text(text.to_owned()))
}

// TIFF and embedded EXIF have the same two directories. Read only named
// entries, never pixel strips, thumbnails, maker notes or arbitrary IFD chains.
#[derive(Clone, Copy)]
struct Tiff {
    little: bool,
    root: u32,
}

impl Tiff {
    fn open(reader: &mut dyn ReadSeek) -> Option<Self> {
        let mut header = [0; 8];
        reader.read_exact(&mut header).ok()?;
        let little = match &header[..4] {
            b"II*\0" => true,
            b"MM\0*" => false,
            _ => return None,
        };
        let mut t = Self { little, root: 0 };
        t.root = t.long(&header[4..])?;
        (t.root >= 8).then_some(t)
    }

    fn short(self, b: &[u8]) -> Option<u16> {
        let pair = b.first_chunk::<2>()?;
        Some(if self.little {
            u16::from_le_bytes(*pair)
        } else {
            u16::from_be_bytes(*pair)
        })
    }

    fn long(self, b: &[u8]) -> Option<u32> {
        let word = b.first_chunk::<4>()?;
        Some(if self.little {
            u32::from_le_bytes(*word)
        } else {
            u32::from_be_bytes(*word)
        })
    }

    fn directory(self, reader: &mut dyn ReadSeek, at: u32) -> io::Result<Vec<u8>> {
        reader.seek(SeekFrom::Start(at.into()))?;
        let mut count = [0; 2];
        reader.read_exact(&mut count)?;
        let mut entries = vec![0; usize::from(self.short(&count).unwrap().min(4096)) * 12];
        reader.read_exact(&mut entries)?;
        Ok(entries)
    }

    fn number(self, data: &[u8], signed: bool) -> Option<f64> {
        let value = |n: u32| {
            if signed {
                f64::from(n as i32)
            } else {
                f64::from(n)
            }
        };
        let d = value(self.long(data.get(4..)?)?);
        (d != 0.0).then_some(value(self.long(data)?) / d)
    }
}

/// Location of a writable SHORT in IFD0. The encoder owns the actual update.
pub(crate) fn orientation_slot(data: &[u8]) -> Option<(usize, bool)> {
    let mut reader = Cursor::new(data);
    let t = Tiff::open(&mut reader)?;
    let entries = t.directory(&mut reader, t.root).ok()?;
    let i = entries.as_chunks::<12>().0.iter().position(|e| {
        t.short(e) == Some(0x112) && t.short(&e[2..]) == Some(3) && t.long(&e[4..]) == Some(1)
    })?;
    Some((t.root as usize + 2 + i * 12 + 8, t.little))
}

fn exif(reader: &mut dyn ReadSeek) -> io::Result<Info> {
    let mut info = Info::default();
    let Some(t) = Tiff::open(reader) else {
        return Ok(info);
    };
    let mut offset = t.root;
    let mut camera = [String::new(), String::new()];
    let mut budget = MAX_TOTAL_BYTES;
    for _ in 0..2 {
        let entries = match t.directory(reader, offset) {
            Ok(entries) => entries,
            Err(err) if offset != t.root && err.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(err) => return Err(err),
        };
        let mut next = None;
        for e in entries.as_chunks::<12>().0 {
            let (Some(tag), Some(kind), Some(count)) =
                (t.short(e), t.short(&e[2..]), t.long(&e[4..]))
            else {
                continue;
            };
            let len = match (tag, kind, count) {
                (0x8769, 4, 1) => {
                    next = t.long(&e[8..]);
                    continue;
                }
                (
                    0x10f | 0x110 | 0x131 | 0x13b | 0x8298 | 0x9003 | 0x9004 | 0xa434,
                    2,
                    1..=4096,
                ) => count as usize,
                (0x9286, 7, 8..) => count as usize,
                (0x112 | 0x8827 | 0x9209, 3, 1) => 2,
                (0x829a | 0x829d | 0x920a, 5, 1) | (0x9204, 10, 1) => 8,
                _ => continue,
            };
            if len > budget || len > MAX_SECTION_BYTES {
                continue;
            }
            budget -= len;
            let mut data;
            let bytes = if len <= 4 {
                &e[8..8 + len]
            } else {
                let Some(at) = t.long(&e[8..]) else { continue };
                reader.seek(SeekFrom::Start(at.into()))?;
                data = vec![0; len];
                if let Err(err) = reader.read_exact(&mut data) {
                    if err.kind() == io::ErrorKind::UnexpectedEof {
                        continue;
                    }
                    return Err(err);
                }
                &data
            };
            let ascii = || {
                trim_text(std::str::from_utf8(bytes).ok()?)
                    .split('\0')
                    .next()
                    .map(str::to_owned)
            };
            let number = || t.short(bytes).map(u32::from);
            let rational = || t.number(bytes, kind == 10);
            let (label, value) = match tag {
                0x10f | 0x110 => {
                    camera[usize::from(tag - 0x10f)] = ascii().unwrap_or_default();
                    continue;
                }
                0x131 => ("软件", ascii()),
                0x13b => ("作者", ascii()),
                0x8298 => ("版权", ascii()),
                0x9003 | 0x9004 => ("拍摄时间", ascii()),
                0xa434 => ("镜头", ascii()),
                0x112 => ("方向", number().map(orientation)),
                0x829a => ("快门", rational().filter(|v| *v > 0.0).map(exposure_time)),
                0x829d => (
                    "光圈",
                    rational()
                        .filter(|v| *v > 0.0)
                        .map(|v| format!("f/{}", decimal(v, 1))),
                ),
                0x8827 => ("ISO", number().filter(|v| *v > 0).map(|v| v.to_string())),
                0x920a => (
                    "焦距",
                    rational()
                        .filter(|v| *v > 0.0)
                        .map(|v| format!("{} mm", decimal(v, 1))),
                ),
                0x9209 => (
                    "闪光灯",
                    number().map(|v| if v & 1 == 1 { "闪光" } else { "未闪光" }.into()),
                ),
                0x9204 => ("曝光补偿", rational().map(|v| format!("{v:+.1} EV"))),
                0x9286 => {
                    if let Some(text) = decode_user_comment(bytes, t.little) {
                        consider(&mut info.sections, "UserComment", &text, false);
                    }
                    continue;
                }
                _ => continue,
            };
            if let Some(value) = value.filter(|s| !s.is_empty()) {
                if !info.exif.iter().any(|field| field.label == label) {
                    info.exif.push(field(label, value));
                }
            }
        }
        let Some(at) = next.filter(|&at| at >= 8 && at != offset) else {
            break;
        };
        offset = at;
    }
    let camera = camera.join(" ");
    if !camera.trim().is_empty() {
        info.exif.insert(0, field("相机", camera.trim()));
    }
    Ok(info)
}

fn decimal(value: f64, places: usize) -> String {
    format!("{value:.places$}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

fn exposure_time(value: f64) -> String {
    if value > 0.0 && value < 1.0 {
        let seconds = 1.0 / value;
        if (seconds - seconds.round()).abs() < 0.01 {
            return format!("1/{} s", seconds.round() as u32);
        }
    }
    format!("{} s", decimal(value, 2))
}

fn orientation(value: u32) -> String {
    match value {
        1 => "正常",
        2 => "水平镜像",
        3 => "旋转 180°",
        4 => "垂直镜像",
        5 => "顺时针 90° + 镜像",
        6 => "顺时针 90°",
        7 => "逆时针 90° + 镜像",
        8 => "逆时针 90°",
        _ => return String::new(),
    }
    .into()
}

/// AutoCAD release named by the file's version string.
fn dwg_version(data: &[u8]) -> Option<&'static str> {
    Some(match data.get(..6)? {
        b"AC1012" => "R13",
        b"AC1014" => "R14",
        b"AC1015" => "2000",
        b"AC1018" => "2004",
        b"AC1021" => "2007",
        b"AC1024" => "2010",
        b"AC1027" => "2013",
        b"AC1032" => "2018",
        _ => return None,
    })
}

fn consider(sections: &mut Vec<Section>, keyword: &str, text: &str, allow_free_text: bool) {
    if sections.len() >= MAX_SECTIONS {
        return;
    }
    let text = trim_text(text);
    if text.is_empty() {
        return;
    }
    let lower = keyword.trim().to_ascii_lowercase();
    let known = matches!(
        lower.as_str(),
        "parameters" | "prompt" | "workflow" | "comment" | "description" | "usercomment"
    );
    let webui = looks_like_webui(text);

    // Other text chunks (for example RunningHub's `AIGC`) may also contain
    // JSON, but they are not AI prompt/workflow metadata and must stay hidden.
    if !known && !webui {
        return;
    }

    if known && text.starts_with('{') && text.ends_with('}') {
        if let Some(json) = format_json(text) {
            let label = match lower.as_str() {
                "workflow" => "ComfyUI 工作流",
                "prompt" => "ComfyUI 提示词",
                "description" => "描述",
                "parameters" => "参数",
                _ => "注释",
            };
            push(sections, SectionKind::Workflow, label, &json);
            return;
        }
    }
    if webui {
        add_webui(sections, text);
        return;
    }
    if !allow_free_text || !known {
        return;
    }
    match lower.as_str() {
        "comment" => push(sections, SectionKind::Text, "注释", text),
        "description" => push(sections, SectionKind::Text, "描述", text),
        "prompt" | "parameters" => push(sections, SectionKind::Prompt, "提示词", text),
        _ => {}
    }
}

fn add_webui(sections: &mut Vec<Section>, text: &str) {
    let negative = text.find("Negative prompt:");
    let steps = text
        .rfind("\nSteps:")
        .map(|index| index + 1)
        .or_else(|| text.find("Steps:"));
    let positive_end = negative.or(steps).unwrap_or(text.len());
    let positive = text[..positive_end].trim();
    if !positive.is_empty() {
        push(sections, SectionKind::Prompt, "正向提示词", positive);
    }
    if let Some(index) = negative {
        let start = index + "Negative prompt:".len();
        let end = steps.filter(|value| *value >= start).unwrap_or(text.len());
        let negative_text = text[start..end].trim();
        if !negative_text.is_empty() {
            push(sections, SectionKind::Prompt, "负向提示词", negative_text);
        }
    }
    if let Some(index) = steps {
        let settings = text[index..].trim();
        if !settings.is_empty() {
            push(sections, SectionKind::Settings, "采样参数", settings);
        }
    }
}

fn looks_like_webui(text: &str) -> bool {
    text.contains("Steps:")
        && ["Negative prompt:", "Sampler:", "CFG scale:", "Model hash:"]
            .iter()
            .any(|key| text.contains(key))
}

fn format_json(text: &str) -> Option<String> {
    if text.len() > MAX_SECTION_BYTES {
        return None;
    }
    let object = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(text).ok()?;
    if object.is_empty() {
        return None;
    }
    serde_json::to_string_pretty(&object).ok()
}

fn push(sections: &mut Vec<Section>, kind: SectionKind, label: &str, text: &str) {
    if sections.len() >= MAX_SECTIONS {
        return;
    }
    let text = clamp_text(trim_text(text).to_owned());
    if text.is_empty() || sections.iter().any(|section| section.text == text) {
        return;
    }
    let total = sections
        .iter()
        .map(|section| section.text.len())
        .sum::<usize>();
    if total.saturating_add(text.len()) > MAX_TOTAL_BYTES {
        return;
    }
    sections.push(Section {
        kind,
        label: label.to_owned(),
        text,
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::{png_chunk as chunk, PNG_SIGNATURE};
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn png(chunks: &[Vec<u8>]) -> Vec<u8> {
        let mut result = PNG_SIGNATURE.to_vec();
        for chunk in chunks {
            result.extend_from_slice(chunk);
        }
        result.extend_from_slice(&chunk(b"IEND", &[]));
        result
    }

    fn parse(data: &[u8]) -> Info {
        let mut info = Info::default();
        info.add(read_blocks(&mut Cursor::new(data), Format::Png).unwrap());
        info
    }

    fn webui() -> &'static str {
        "a photo of a red fox\nNegative prompt: blurry, low quality\nSteps: 20, Sampler: Euler a, CFG scale: 7, Seed: 42"
    }

    #[test]
    fn reads_source_metadata_without_pixel_data() {
        // No IDAT chunk: the file has metadata but cannot render an image.
        let bytes = png(&[chunk(
            b"tEXt",
            format!("parameters\0{}", webui()).as_bytes(),
        )]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("metadata.png");
        std::fs::write(&path, &bytes).unwrap();
        let info = crate::info(&path);
        assert_eq!(info.format, Some(Format::Png));
        assert_eq!(info.bytes, bytes.len() as u64);
        assert_eq!(info.sections[0].text, "a photo of a red fox");
    }

    #[test]
    fn reads_webui_parameters_from_text_chunk() {
        let info = parse(&png(&[chunk(
            b"tEXt",
            format!("parameters\0{}", webui()).as_bytes(),
        )]));
        assert_eq!(info.sections.len(), 3);
        assert_eq!(info.sections[0].label, "正向提示词");
        assert_eq!(info.sections[0].text, "a photo of a red fox");
        assert_eq!(info.sections[1].label, "负向提示词");
        assert_eq!(info.sections[1].text, "blurry, low quality");
        assert_eq!(info.sections[2].label, "采样参数");
        assert!(info.sections[2].text.starts_with("Steps: 20"));
    }

    #[test]
    fn reads_compressed_workflow_from_ztxt() {
        let workflow = r#"{"3":{"class_type":"KSampler","inputs":{"seed":1}}}"#;
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(workflow.as_bytes()).unwrap();
        let compressed = encoder.finish().unwrap();
        let mut payload = b"workflow\0\0".to_vec();
        payload.extend_from_slice(&compressed);
        let info = parse(&png(&[chunk(b"zTXt", &payload)]));
        assert_eq!(info.sections.len(), 1);
        assert_eq!(info.sections[0].label, "ComfyUI 工作流");
        assert!(info.sections[0]
            .text
            .contains("\"class_type\": \"KSampler\""));
    }

    #[test]
    fn reads_itxt_utf8_prompt() {
        let workflow = r#"{"prompt":"一只猫"}"#;
        let mut payload = b"prompt\0\0\0\0\0".to_vec();
        payload.extend_from_slice(workflow.as_bytes());
        let info = parse(&png(&[chunk(b"iTXt", &payload)]));
        assert_eq!(info.sections.len(), 1);
        assert_eq!(info.sections[0].label, "ComfyUI 提示词");
        assert!(info.sections[0].text.contains("一只猫"));
    }

    #[test]
    fn decodes_utf16_user_comment_in_both_byte_orders() {
        let text = "A fox, 一只狐狸";
        let mut little = b"UNICODE\0".to_vec();
        for unit in text.encode_utf16() {
            little.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(
            decode_user_comment(&little, true).as_deref(),
            Some("A fox, 一只狐狸")
        );

        let mut big = b"UNICODE\0".to_vec();
        for unit in text.encode_utf16() {
            big.extend_from_slice(&unit.to_be_bytes());
        }
        assert_eq!(
            decode_user_comment(&big, false).as_deref(),
            Some("A fox, 一只狐狸")
        );
    }

    #[test]
    fn reads_tiff_user_comment() {
        // Minimal little-endian TIFF: IFD0 -> ExifIFD -> UserComment.
        let text = webui();
        let comment = {
            let mut bytes = b"ASCII\0\0\0".to_vec();
            bytes.extend_from_slice(text.as_bytes());
            bytes
        };
        let comment_offset = 8 + 2 + 12 + 4; // after IFD0
        let exif_ifd_offset = comment_offset + comment.len();
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes());
        // IFD0: one entry (ExifIFD pointer), next IFD = 0.
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x8769u16.to_le_bytes());
        tiff.extend_from_slice(&4u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&(exif_ifd_offset as u32).to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        tiff.extend_from_slice(&comment);
        // ExifIFD: one entry (UserComment), next IFD = 0.
        assert_eq!(tiff.len(), exif_ifd_offset);
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x9286u16.to_le_bytes());
        tiff.extend_from_slice(&7u16.to_le_bytes());
        tiff.extend_from_slice(&(comment.len() as u32).to_le_bytes());
        tiff.extend_from_slice(&(comment_offset as u32).to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());

        let info = parse(&png(&[chunk(b"eXIf", &tiff)]));
        assert_eq!(info.sections.len(), 3);
        assert_eq!(info.sections[0].text, "a photo of a red fox");
    }

    #[test]
    fn ignores_unrelated_metadata() {
        let info = parse(&png(&[chunk(b"tEXt", b"Software\0photo tool")]));
        assert!(info.sections.is_empty());
    }

    #[test]
    fn ignores_unrelated_json_chunk() {
        let mut payload = b"AIGC\0".to_vec();
        payload.extend_from_slice(br#"{"ContentProducer":"RunningHub"}"#);
        let info = parse(&png(&[chunk(b"tEXt", &payload)]));
        assert!(info.sections.is_empty());
    }

    #[test]
    fn omitted_fields_are_never_inferred_from_decoder_defaults_or_file_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake.jpg");
        std::fs::write(&path, b"invalid").unwrap();
        let unknown = read(&path);
        assert_eq!(unknown.format, None);
        assert!(unknown.details.is_empty());
        for (data, format) in [
            (b"\x97JB2\r\n\x1a\n".as_slice(), Format::Jbig2),
            (b"\xff\x0a", Format::JpegXl),
            (b"II*\0\x08\0\0\0", Format::Tiff),
        ] {
            std::fs::write(&path, data).unwrap();
            let info = read(&path);
            assert_eq!(info.details, [field("格式", format.name())]);
            assert!(info.exif.is_empty() && info.sections.is_empty());
        }
        let info = parse(&png(&[
            chunk(b"IHDR", &[0; 13]),
            chunk(b"iTXt", b"prompt\0\x02\0\0\0bad"),
        ]));
        assert!(info.details.is_empty() && info.sections.is_empty());
    }

    #[test]
    fn corrupt_or_unreadable_metadata_is_skipped_individually() {
        let mut broken = chunk(b"tEXt", b"parameters\0corrupt");
        *broken.last_mut().unwrap() ^= 1;
        let info = parse(&png(&[
            broken,
            chunk(b"tEXt", b"workflow\0{not json}"),
            chunk(b"tEXt", b"workflow\0{}"),
            chunk(b"tEXt", b"comment\0plain comment"),
        ]));
        assert_eq!(info.sections.len(), 1);
        assert_eq!(info.sections[0].label, "注释");
        assert_eq!(info.sections[0].text, "plain comment");
    }

    #[test]
    fn jpeg_precision_does_not_imply_a_colour_space() {
        let data = b"\xff\xd8\xff\xc0\0\x0b\x08\0\x01\0\x01\x01\x01\x11\0\xff\xd9";
        let mut info = Info::default();
        info.add(read_blocks(&mut Cursor::new(data), Format::Jpeg).unwrap());
        assert_eq!(info.details, [field("位深", "8 位")]);
    }

    #[test]
    fn metadata_after_a_large_pixel_block_is_found_by_seeking() {
        use std::io::Seek;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sparse.png");
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(PNG_SIGNATURE).unwrap();
        file.write_all(&chunk(b"IHDR", b"\0\0\0\x01\0\0\0\x01\x08\x03\0\0\0"))
            .unwrap();
        file.write_all(&chunk(b"PLTE", &[0, 0, 0, 255, 255, 255]))
            .unwrap();
        let size = 300u32 << 20;
        file.write_all(&size.to_be_bytes()).unwrap();
        file.write_all(b"IDAT").unwrap();
        file.seek(SeekFrom::Current(i64::from(size) + 4)).unwrap();
        file.write_all(&chunk(b"tEXt", b"parameters\0fox")).unwrap();
        file.write_all(&chunk(b"IEND", b"")).unwrap();
        drop(file);
        let info = read(&path);
        assert!(info.bytes > u64::from(size));
        assert!(info.details.contains(&field("色彩", "索引 8 位")));
        assert!(info.details.contains(&field("调色板", "2 色")));
        assert_eq!(info.sections[0].text, "fox");
    }

    #[test]
    fn missing_or_invalid_exif_entries_do_not_hide_valid_fields() {
        let mut bytes = b"II*\0\x08\0\0\0\x02\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0".to_vec();
        // Make points beyond the end of the TIFF.
        bytes.extend(b"\x0f\x01\x02\0\x06\0\0\0\xff\xff\xff\xff");
        let fields = exif(&mut Cursor::new(&bytes)).unwrap();
        assert_eq!(fields.exif, [field("方向", "顺时针 90°")]);
        assert_eq!(orientation_slot(&bytes), Some((18, true)));
        bytes[14] = 2; // a two-value tag cannot hold a single orientation
        assert_eq!(orientation_slot(&bytes), None);
        assert!(exif(&mut Cursor::new(&bytes)).unwrap().exif.is_empty());
        assert!(decode_user_comment(b"UNICODE\0\x01", true).is_none());
    }

    #[test]
    fn webp_reads_padded_chunks_and_stops_at_the_riff_boundary() {
        let mut bytes = b"RIFF\x1c\0\0\0WEBPVP8 \x01\0\0\0x\0EXIF\x05\0\0\0hello\0".to_vec();
        bytes.extend(b"ICCP\x02\0\0\0zz");
        let result = read_blocks(&mut Cursor::new(bytes), Format::WebP).unwrap();
        assert_eq!(result.exif.as_deref(), Some(b"hello".as_slice()));
        assert!(result.icc.is_none());
    }

    #[test]
    fn jpeg_reassembles_complete_icc_only_and_stops_before_scan_data() {
        let mut bytes = b"\xff\xd8\xff\xe2\0\x11ICC_PROFILE\0\x02\x02B".to_vec();
        let partial = read_blocks(&mut Cursor::new(&bytes), Format::Jpeg).unwrap();
        assert!(partial.icc.is_none());
        bytes.extend(b"\xff\xe2\0\x11ICC_PROFILE\0\x01\x02A\xff\xda\xff\xfe\0\x03x");
        let result = read_blocks(&mut Cursor::new(bytes), Format::Jpeg).unwrap();
        assert_eq!(result.icc.as_deref(), Some(b"AB".as_slice()));
        assert!(result.passthrough.is_empty());
    }
}

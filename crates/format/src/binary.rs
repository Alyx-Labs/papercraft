use std::io::{Read, Write};
use std::sync::Arc;

use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use papercraft_color::Color;
use papercraft_doc::{
    BufferAveraging, BufferPreprocessor, Document, EmbeddedCoverImage, EmbeddedImageTemplate,
    EmbeddedPdf, GeometricShape, InkStroke, MAX_CUSTOM_COVER_IMAGE_BYTES,
    MAX_CUSTOM_TEMPLATE_IMAGE_BYTES, MAX_DOCUMENT_IMAGE_TEMPLATE_BYTES,
    MAX_DOCUMENT_IMAGE_TEMPLATES, MAX_IMAGE_PNG_BYTES, MAX_IMAGE_SVG_BYTES, MAX_PAGE_IMAGES,
    MAX_PAGE_SHAPES, MAX_PAGE_TEXT_ITEMS, MAX_POLYGON_VERTICES, MAX_TAGS_PER_NOTEBOOK,
    MAX_TEXT_SIZE, MAX_TEXT_SPANS, MIN_TEXT_SIZE, MathEquation, NotebookCover, NotebookPage,
    PageImage, PageSpaceBand, PaperColor, PaperTemplate, PdfPageBackdrop, PenKind, PenSettings,
    Point, PressureCurve, QuantizedSample, ShapeKind, ShapeLineStyle, SmoothingConfig,
    StabilizerMode, StickyNoteStyle, StrokeId, StrokeSample, TextAlignment, TextFont, TextItem,
    TextSpan, normalize_page_spaces, sanitize_folder_path, sanitize_font_family_name,
    sanitize_notebook_id, sanitize_notebook_tags, sanitize_notebook_title, sanitize_template_id,
};

use crate::FormatError;

pub const BINARY_MAGIC: &[u8; 4] = b"PCFT";
pub const LEGACY_BINARY_MAGIC: &[u8; 4] = b"NCFT";
pub const BINARY_VERSION: u16 = 2;
const HEADER_LEN: usize = 8;

const MIN_DECOMPRESSED_BYTES_CAP: usize = 128 * 1024 * 1024;
const MAX_DECOMPRESSION_RATIO: usize = 64;
const MAX_PEN_PALETTE: usize = 65_535;
const MAX_STROKES_PER_PAGE: usize = 500_000;
const MAX_POINTS_PER_STROKE: usize = 200_000;
const MAX_CURVE_POINTS: usize = PressureCurve::MAX_POINTS;
const MAX_STRING_BYTES: usize = 65_535;

const SAMPLE_FLAG_FULL_PRESSURE: u8 = 1 << 0;
const SAMPLE_FLAG_CONST_PRESSURE: u8 = 1 << 1;
const SAMPLE_FLAG_HAS_TILT: u8 = 1 << 2;
const SAMPLE_FLAG_HAS_ROT: u8 = 1 << 3;
const SAMPLE_FLAG_HAS_TIME: u8 = 1 << 4;

fn write_cover(out: &mut Vec<u8>, v: NotebookCover) {
    match v {
        NotebookCover::ClassicNavy => out.push(0),
        NotebookCover::SageGreen => out.push(1),
        NotebookCover::Terracotta => out.push(2),
        NotebookCover::SlateGraphite => out.push(3),
        NotebookCover::WarmSand => out.push(4),
        NotebookCover::PlumStudio => out.push(5),
        NotebookCover::Custom { r, g, b } => {
            out.push(6);
            out.push(r);
            out.push(g);
            out.push(b);
        }
        NotebookCover::RisographArch => out.push(7),
        NotebookCover::SoftDusk => out.push(8),
        NotebookCover::BrutalistMonolith => out.push(9),
        NotebookCover::SunburstWaves => out.push(10),
        NotebookCover::BauhausBalance => out.push(11),
        NotebookCover::NordicAurora => out.push(12),
        NotebookCover::IsometricCubes => out.push(13),
        NotebookCover::CopperTopography => out.push(14),
        NotebookCover::GoldenCircuit => out.push(15),
        NotebookCover::BlueprintGrid => out.push(16),
        NotebookCover::OrbitalGeometry => out.push(17),
        NotebookCover::DraftingVellum => out.push(18),
        NotebookCover::BurgundyCorduroy => out.push(19),
        NotebookCover::SageCheck => out.push(20),
        NotebookCover::LinenGrid => out.push(21),
        NotebookCover::BotanicalFern => out.push(22),
        NotebookCover::TerrazzoStone => out.push(23),
        NotebookCover::WovenHerringbone => out.push(24),
        NotebookCover::NoCover => out.push(25),
        NotebookCover::Sunblast => out.push(26),
        NotebookCover::StudioClassicLabel => out.push(27),
        NotebookCover::StudioRibbonBand => out.push(28),
        NotebookCover::StudioArchivalIndex => out.push(29),
        NotebookCover::StudioCornerFrame => out.push(30),
        NotebookCover::StudioCompositionClassic => out.push(31),
        NotebookCover::StudioOvalCrest => out.push(32),
        NotebookCover::BindingSpiralWire => out.push(33),
        NotebookCover::BindingJapaneseStabBound => out.push(34),
        NotebookCover::BindingFieldNotesKraft => out.push(35),
        NotebookCover::BindingLeatherSnapBinder => out.push(36),
        NotebookCover::BindingDieCutTabbed => out.push(37),
        NotebookCover::SolsticeEclipse => out.push(38),
        NotebookCover::CalderMobile => out.push(39),
        NotebookCover::StainedGlass => out.push(40),
        NotebookCover::MonsteraTerracotta => out.push(41),
        NotebookCover::SynthwaveHorizon => out.push(42),
        NotebookCover::KyotoTorii => out.push(43),
        NotebookCover::LunarPhases => out.push(44),
        NotebookCover::SeigaihaIndigo => out.push(45),
        NotebookCover::ArtDecoGatsby => out.push(46),
        NotebookCover::KintsugiNoir => out.push(47),
        NotebookCover::MemphisConfetti => out.push(48),
    }
}

fn read_cover(r: &mut Reader<'_>) -> Result<NotebookCover, FormatError> {
    match r.read_u8()? {
        0 => Ok(NotebookCover::ClassicNavy),
        1 => Ok(NotebookCover::SageGreen),
        2 => Ok(NotebookCover::Terracotta),
        3 => Ok(NotebookCover::SlateGraphite),
        4 => Ok(NotebookCover::WarmSand),
        5 => Ok(NotebookCover::PlumStudio),
        6 => Ok(NotebookCover::Custom {
            r: r.read_u8()?,
            g: r.read_u8()?,
            b: r.read_u8()?,
        }),
        7 => Ok(NotebookCover::RisographArch),
        8 => Ok(NotebookCover::SoftDusk),
        9 => Ok(NotebookCover::BrutalistMonolith),
        10 => Ok(NotebookCover::SunburstWaves),
        11 => Ok(NotebookCover::BauhausBalance),
        12 => Ok(NotebookCover::NordicAurora),
        13 => Ok(NotebookCover::IsometricCubes),
        14 => Ok(NotebookCover::CopperTopography),
        15 => Ok(NotebookCover::GoldenCircuit),
        16 => Ok(NotebookCover::BlueprintGrid),
        17 => Ok(NotebookCover::OrbitalGeometry),
        18 => Ok(NotebookCover::DraftingVellum),
        19 => Ok(NotebookCover::BurgundyCorduroy),
        20 => Ok(NotebookCover::SageCheck),
        21 => Ok(NotebookCover::LinenGrid),
        22 => Ok(NotebookCover::BotanicalFern),
        23 => Ok(NotebookCover::TerrazzoStone),
        24 => Ok(NotebookCover::WovenHerringbone),
        25 => Ok(NotebookCover::NoCover),
        26 => Ok(NotebookCover::Sunblast),
        27 => Ok(NotebookCover::StudioClassicLabel),
        28 => Ok(NotebookCover::StudioRibbonBand),
        29 => Ok(NotebookCover::StudioArchivalIndex),
        30 => Ok(NotebookCover::StudioCornerFrame),
        31 => Ok(NotebookCover::StudioCompositionClassic),
        32 => Ok(NotebookCover::StudioOvalCrest),
        33 => Ok(NotebookCover::BindingSpiralWire),
        34 => Ok(NotebookCover::BindingJapaneseStabBound),
        35 => Ok(NotebookCover::BindingFieldNotesKraft),
        36 => Ok(NotebookCover::BindingLeatherSnapBinder),
        37 => Ok(NotebookCover::BindingDieCutTabbed),
        38 => Ok(NotebookCover::SolsticeEclipse),
        39 => Ok(NotebookCover::CalderMobile),
        40 => Ok(NotebookCover::StainedGlass),
        41 => Ok(NotebookCover::MonsteraTerracotta),
        42 => Ok(NotebookCover::SynthwaveHorizon),
        43 => Ok(NotebookCover::KyotoTorii),
        44 => Ok(NotebookCover::LunarPhases),
        45 => Ok(NotebookCover::SeigaihaIndigo),
        46 => Ok(NotebookCover::ArtDecoGatsby),
        47 => Ok(NotebookCover::KintsugiNoir),
        48 => Ok(NotebookCover::MemphisConfetti),
        other => Err(FormatError::BinaryCorrupt(format!(
            "unknown cover tag {other}"
        ))),
    }
}

fn template_to_u8(v: PaperTemplate) -> u8 {
    match v {
        PaperTemplate::Blank => 0,
        PaperTemplate::RuledNarrow => 1,
        PaperTemplate::RuledWide => 2,
        PaperTemplate::Grid => 3,
        PaperTemplate::Dotted => 4,
        PaperTemplate::Cornell => 5,
        PaperTemplate::Isometric => 6,
        PaperTemplate::MusicStaff => 7,
        PaperTemplate::WeeklyPlanner => 8,
        PaperTemplate::MonthlyPlanner => 9,
        PaperTemplate::Checklist => 10,
        PaperTemplate::RuledPlain => 11,
        PaperTemplate::EngineeringGrid => 12,
        PaperTemplate::CrossGrid => 13,
        PaperTemplate::MeetingNotes => 14,
        PaperTemplate::CornellGrid => 15,
        PaperTemplate::TwoColumn => 16,
        PaperTemplate::HandwritingGuide => 17,
        PaperTemplate::CharacterGrid => 18,
        PaperTemplate::DailyPlanner => 19,
        PaperTemplate::HabitTracker => 20,
        PaperTemplate::PriorityMatrix => 21,
        PaperTemplate::KanbanBoard => 22,
        PaperTemplate::HexGrid => 23,
        PaperTemplate::GuitarTab => 24,
        PaperTemplate::Storyboard => 25,
        PaperTemplate::CoordinateGrid => 26,
    }
}

fn u8_to_template(b: u8) -> Result<PaperTemplate, FormatError> {
    match b {
        0 => Ok(PaperTemplate::Blank),
        1 => Ok(PaperTemplate::RuledNarrow),
        2 => Ok(PaperTemplate::RuledWide),
        3 => Ok(PaperTemplate::Grid),
        4 => Ok(PaperTemplate::Dotted),
        5 => Ok(PaperTemplate::Cornell),
        6 => Ok(PaperTemplate::Isometric),
        7 => Ok(PaperTemplate::MusicStaff),
        8 => Ok(PaperTemplate::WeeklyPlanner),
        9 => Ok(PaperTemplate::MonthlyPlanner),
        10 => Ok(PaperTemplate::Checklist),
        11 => Ok(PaperTemplate::RuledPlain),
        12 => Ok(PaperTemplate::EngineeringGrid),
        13 => Ok(PaperTemplate::CrossGrid),
        14 => Ok(PaperTemplate::MeetingNotes),
        15 => Ok(PaperTemplate::CornellGrid),
        16 => Ok(PaperTemplate::TwoColumn),
        17 => Ok(PaperTemplate::HandwritingGuide),
        18 => Ok(PaperTemplate::CharacterGrid),
        19 => Ok(PaperTemplate::DailyPlanner),
        20 => Ok(PaperTemplate::HabitTracker),
        21 => Ok(PaperTemplate::PriorityMatrix),
        22 => Ok(PaperTemplate::KanbanBoard),
        23 => Ok(PaperTemplate::HexGrid),
        24 => Ok(PaperTemplate::GuitarTab),
        25 => Ok(PaperTemplate::Storyboard),
        26 => Ok(PaperTemplate::CoordinateGrid),
        other => Err(FormatError::BinaryCorrupt(format!(
            "unknown paper template tag {other}"
        ))),
    }
}

fn color_to_u8(v: PaperColor) -> u8 {
    match v {
        PaperColor::WarmCream => 0,
        PaperColor::PureWhite => 1,
        PaperColor::DarkSlate => 2,
        PaperColor::Sepia => 3,
        PaperColor::LightGray => 4,
        PaperColor::YellowPaper => 5,
        PaperColor::SageGreen => 6,
        PaperColor::MistBlue => 7,
        PaperColor::SoftRose => 8,
        PaperColor::WarmNight => 9,
        PaperColor::DeepNavy => 10,
        PaperColor::OledBlack => 11,
    }
}

fn u8_to_color(b: u8) -> Result<PaperColor, FormatError> {
    match b {
        0 => Ok(PaperColor::WarmCream),
        1 => Ok(PaperColor::PureWhite),
        2 => Ok(PaperColor::DarkSlate),
        3 => Ok(PaperColor::Sepia),
        4 => Ok(PaperColor::LightGray),
        5 => Ok(PaperColor::YellowPaper),
        6 => Ok(PaperColor::SageGreen),
        7 => Ok(PaperColor::MistBlue),
        8 => Ok(PaperColor::SoftRose),
        9 => Ok(PaperColor::WarmNight),
        10 => Ok(PaperColor::DeepNavy),
        11 => Ok(PaperColor::OledBlack),
        other => Err(FormatError::BinaryCorrupt(format!(
            "unknown paper color tag {other}"
        ))),
    }
}

fn pen_kind_to_u8(v: PenKind) -> u8 {
    match v {
        PenKind::FountainPen => 0,
        PenKind::BallPen => 1,
        PenKind::BrushPen => 2,
        PenKind::Highlighter => 3,
        PenKind::Pencil => 4,
    }
}

fn u8_to_pen_kind(b: u8) -> Result<PenKind, FormatError> {
    match b {
        0 => Ok(PenKind::FountainPen),
        1 => Ok(PenKind::BallPen),
        2 => Ok(PenKind::BrushPen),
        3 => Ok(PenKind::Highlighter),
        4 => Ok(PenKind::Pencil),
        other => Err(FormatError::BinaryCorrupt(format!(
            "unknown pen kind tag {other}"
        ))),
    }
}

fn stab_mode_to_u8(v: StabilizerMode) -> u8 {
    match v {
        StabilizerMode::None => 0,
        StabilizerMode::OneEuro => 1,
        StabilizerMode::PulledString => 2,
        StabilizerMode::ExponentialMovingAverage => 3,
        StabilizerMode::GaussianWindow => 4,
        StabilizerMode::CircularBuffer => 5,
        StabilizerMode::ModeledSpring => 6,
        StabilizerMode::CurvedBezier => 7,
        StabilizerMode::SimpleDirect => 8,
    }
}

fn u8_to_stab_mode(b: u8) -> Result<StabilizerMode, FormatError> {
    match b {
        0 => Ok(StabilizerMode::None),
        1 => Ok(StabilizerMode::OneEuro),
        2 => Ok(StabilizerMode::PulledString),
        3 => Ok(StabilizerMode::ExponentialMovingAverage),
        4 => Ok(StabilizerMode::GaussianWindow),
        5 => Ok(StabilizerMode::CircularBuffer),
        6 => Ok(StabilizerMode::ModeledSpring),
        7 => Ok(StabilizerMode::CurvedBezier),
        8 => Ok(StabilizerMode::SimpleDirect),
        other => Err(FormatError::BinaryCorrupt(format!(
            "unknown stabilizer mode tag {other}"
        ))),
    }
}

fn buf_avg_to_u8(v: BufferAveraging) -> u8 {
    match v {
        BufferAveraging::ArithmeticMean => 0,
        BufferAveraging::VelocityGaussian => 1,
        BufferAveraging::None => 2,
    }
}

fn u8_to_buf_avg(b: u8) -> Result<BufferAveraging, FormatError> {
    match b {
        0 => Ok(BufferAveraging::ArithmeticMean),
        1 => Ok(BufferAveraging::VelocityGaussian),
        2 => Ok(BufferAveraging::None),
        other => Err(FormatError::BinaryCorrupt(format!(
            "unknown buffer averaging tag {other}"
        ))),
    }
}

fn buf_pre_to_u8(v: BufferPreprocessor) -> u8 {
    match v {
        BufferPreprocessor::None => 0,
        BufferPreprocessor::Deadzone => 1,
        BufferPreprocessor::Inertia => 2,
    }
}

fn u8_to_buf_pre(b: u8) -> Result<BufferPreprocessor, FormatError> {
    match b {
        0 => Ok(BufferPreprocessor::None),
        1 => Ok(BufferPreprocessor::Deadzone),
        2 => Ok(BufferPreprocessor::Inertia),
        other => Err(FormatError::BinaryCorrupt(format!(
            "unknown buffer preprocessor tag {other}"
        ))),
    }
}

fn write_varint(out: &mut Vec<u8>, mut val: u64) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if val == 0 {
            break;
        }
    }
}

fn write_zigzag(out: &mut Vec<u8>, val: i64) {
    let encoded = ((val << 1) ^ (val >> 63)) as u64;
    write_varint(out, encoded);
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let mut end = bytes.len().min(MAX_STRING_BYTES);
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    let capped = &bytes[..end];
    write_varint(out, capped.len() as u64);
    out.extend_from_slice(capped);
}

const EXT_TAG_PAGE_OBJECTS: u8 = 1;
const EXT_TAG_TEXT_BOX_WIDTHS: u8 = 2;
const EXT_TAG_TEXT_LINKS: u8 = 3;
const EXT_TAG_PDF_BACKDROPS: u8 = 4;
const EXT_TAG_LIBRARY_META: u8 = 5;
const EXT_TAG_PAGE_EXTRAS_AND_TEMPLATES: u8 = 6;
const EXT_TAG_SHAPES_AND_RICH_TEXT: u8 = 7;
const EXT_TAG_DOCUMENT_IDENTITY: u8 = 8;
const EXT_TAG_ELEMENT_Z_ORDER: u8 = 9;
const EXT_TAG_ELEMENT_GROUPS: u8 = 10;
const EXT_TAG_IMAGE_SVGS: u8 = 11;
const EXT_TAG_IMAGE_MATH: u8 = 12;
const EXT_TAG_COVER_PAGE_AND_CUSTOM_COVER: u8 = 13;
const EXT_TAG_TEXT_STICKY_NOTES: u8 = 14;
const EXT_TAG_PAGE_SPACES: u8 = 15;
const EXT_TAG_TEXT_FONT_FAMILIES: u8 = 16;

fn write_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn write_f64(out: &mut Vec<u8>, v: f64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn text_font_to_u8(font: TextFont) -> u8 {
    match font {
        TextFont::Sans => 0,
        TextFont::Monospace => 1,
    }
}

fn u8_to_text_font(b: u8) -> Result<TextFont, FormatError> {
    match b {
        0 => Ok(TextFont::Sans),
        1 => Ok(TextFont::Monospace),
        other => Err(FormatError::BinaryCorrupt(format!(
            "unknown text font tag {other}"
        ))),
    }
}

fn shape_kind_to_u8(kind: ShapeKind) -> u8 {
    match kind {
        ShapeKind::Line => 0,
        ShapeKind::Rectangle => 1,
        ShapeKind::Ellipse => 2,
        ShapeKind::Triangle => 3,
        ShapeKind::Arrow => 4,
        ShapeKind::Polygon => 5,
    }
}

fn u8_to_shape_kind(b: u8) -> Result<ShapeKind, FormatError> {
    match b {
        0 => Ok(ShapeKind::Line),
        1 => Ok(ShapeKind::Rectangle),
        2 => Ok(ShapeKind::Ellipse),
        3 => Ok(ShapeKind::Triangle),
        4 => Ok(ShapeKind::Arrow),
        5 => Ok(ShapeKind::Polygon),
        other => Err(FormatError::BinaryCorrupt(format!(
            "unknown shape kind tag {other}"
        ))),
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read_u8(&mut self) -> Result<u8, FormatError> {
        let b =
            self.data.get(self.pos).copied().ok_or_else(|| {
                FormatError::BinaryCorrupt("unexpected end of stream".to_string())
            })?;
        self.pos += 1;
        Ok(b)
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], FormatError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| FormatError::BinaryCorrupt("length overflow".to_string()))?;
        let slice = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| FormatError::BinaryCorrupt("unexpected end of stream".to_string()))?;
        self.pos = end;
        Ok(slice)
    }

    fn read_u16(&mut self) -> Result<u16, FormatError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_f32(&mut self) -> Result<f32, FormatError> {
        let b = self.read_bytes(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_f64(&mut self) -> Result<f64, FormatError> {
        let b = self.read_bytes(8)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn has_remaining(&self) -> bool {
        self.pos < self.data.len()
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn read_varint(&mut self) -> Result<u64, FormatError> {
        let mut res = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.read_u8()?;
            let part = u64::from(b & 0x7F);
            if shift == 63 && part > 1 {
                return Err(FormatError::BinaryCorrupt("varint overflow".to_string()));
            }
            res |= part << shift;
            if (b & 0x80) == 0 {
                return Ok(res);
            }
        }
        Err(FormatError::BinaryCorrupt("malformed varint".to_string()))
    }

    fn read_varint_usize(&mut self, max: usize, label: &str) -> Result<usize, FormatError> {
        let raw = self.read_varint()?;
        let val = usize::try_from(raw)
            .map_err(|_| FormatError::BinaryCorrupt(format!("{label} count overflow")))?;
        if val > max {
            return Err(FormatError::BinaryCorrupt(format!(
                "{label} count {val} exceeds limit {max}"
            )));
        }
        Ok(val)
    }

    fn read_zigzag(&mut self) -> Result<i64, FormatError> {
        let raw = self.read_varint()?;
        Ok(((raw >> 1) as i64) ^ (-((raw & 1) as i64)))
    }

    fn read_str(&mut self) -> Result<String, FormatError> {
        let len = self.read_varint_usize(MAX_STRING_BYTES, "string")?;
        let bytes = self.read_bytes(len)?;
        std::str::from_utf8(bytes)
            .map(str::to_string)
            .map_err(|e| FormatError::BinaryCorrupt(format!("invalid UTF-8 string: {e}")))
    }
}

fn write_color_rgba(out: &mut Vec<u8>, c: Color) {
    write_f32(out, c.r);
    write_f32(out, c.g);
    write_f32(out, c.b);
    write_f32(out, c.a);
}

fn read_color_rgba(r: &mut Reader<'_>) -> Result<Color, FormatError> {
    Ok(Color {
        r: r.read_f32()?,
        g: r.read_f32()?,
        b: r.read_f32()?,
        a: r.read_f32()?,
    })
}

fn write_text_item(out: &mut Vec<u8>, item: &TextItem) {
    let clean = item.sanitized();
    write_str(out, &clean.text);
    write_f64(out, clean.x);
    write_f64(out, clean.y);
    write_f32(out, clean.size);
    write_f64(out, clean.angle_degrees);
    write_color_rgba(out, clean.color);
    out.push(text_font_to_u8(clean.font));
    write_f32(out, clean.line_spacing);
    write_f32(out, clean.letter_spacing);
}

fn read_text_item(r: &mut Reader<'_>) -> Result<TextItem, FormatError> {
    let text = r.read_str()?;
    let x = r.read_f64()?;
    let y = r.read_f64()?;
    let size = r.read_f32()?;
    let angle_degrees = r.read_f64()?;
    let color = read_color_rgba(r)?;
    let font = u8_to_text_font(r.read_u8()?)?;
    let line_spacing = r.read_f32()?;
    let letter_spacing = r.read_f32()?;
    Ok(TextItem {
        text,
        x,
        y,
        size,
        angle_degrees,
        color,
        font,
        line_spacing,
        letter_spacing,
        max_width: None,
        link_url: None,
        ..TextItem::default()
    }
    .sanitized())
}

fn write_shape_item(out: &mut Vec<u8>, shape: &GeometricShape) {
    let clean = shape.sanitized();
    out.push(shape_kind_to_u8(clean.kind));
    write_f64(out, clean.x1);
    write_f64(out, clean.y1);
    write_f64(out, clean.x2);
    write_f64(out, clean.y2);
    write_f64(out, clean.angle_degrees);
    write_f64(out, clean.curve);
    write_color_rgba(out, clean.color);
    write_f32(out, clean.width);
}

fn read_shape_item(r: &mut Reader<'_>) -> Result<GeometricShape, FormatError> {
    let kind = u8_to_shape_kind(r.read_u8()?)?;
    let x1 = r.read_f64()?;
    let y1 = r.read_f64()?;
    let x2 = r.read_f64()?;
    let y2 = r.read_f64()?;
    let angle_degrees = r.read_f64()?;
    let curve = r.read_f64()?;
    let color = read_color_rgba(r)?;
    let width = r.read_f32()?;
    Ok(GeometricShape {
        kind,
        x1,
        y1,
        x2,
        y2,
        angle_degrees,
        curve,
        color,
        width,
        ..GeometricShape::default()
    }
    .sanitized())
}

fn write_page_image(out: &mut Vec<u8>, image: &PageImage) -> Result<(), FormatError> {
    if image.png_bytes.len() > MAX_IMAGE_PNG_BYTES {
        return Err(FormatError::PayloadTooLarge {
            limit_bytes: MAX_IMAGE_PNG_BYTES,
        });
    }
    if image.svg_bytes.len() > MAX_IMAGE_SVG_BYTES {
        return Err(FormatError::PayloadTooLarge {
            limit_bytes: MAX_IMAGE_SVG_BYTES,
        });
    }
    let clean = image.sanitized();
    write_f64(out, clean.x);
    write_f64(out, clean.y);
    write_f64(out, clean.width);
    write_f64(out, clean.height);
    write_f64(out, clean.angle_degrees);
    write_varint(out, u64::from(clean.pixel_width));
    write_varint(out, u64::from(clean.pixel_height));
    let byte_len = clean.png_bytes.len().min(MAX_IMAGE_PNG_BYTES);
    write_varint(out, byte_len as u64);
    out.extend_from_slice(&clean.png_bytes[..byte_len]);
    Ok(())
}

fn read_page_image(r: &mut Reader<'_>) -> Result<Arc<PageImage>, FormatError> {
    let x = r.read_f64()?;
    let y = r.read_f64()?;
    let width = r.read_f64()?;
    let height = r.read_f64()?;
    let angle_degrees = r.read_f64()?;
    let pixel_width = u32::try_from(r.read_varint()?).unwrap_or(u32::MAX);
    let pixel_height = u32::try_from(r.read_varint()?).unwrap_or(u32::MAX);
    let png_len = r.read_varint_usize(MAX_IMAGE_PNG_BYTES, "image png")?;
    let png_bytes = r.read_bytes(png_len)?.to_vec();
    Ok(Arc::new(
        PageImage {
            x,
            y,
            width,
            height,
            angle_degrees,
            pixel_width,
            pixel_height,
            png_bytes: Arc::new(png_bytes),
            svg_bytes: Arc::new(Vec::new()),
            math: None,
            z_order: 0,
            group_id: 0,
        }
        .sanitized(),
    ))
}

fn write_page_extensions(
    out: &mut Vec<u8>,
    doc: &Document,
    pages: &ResolvedPagesRef<'_>,
) -> Result<(), FormatError> {
    let has_objects = pages
        .iter()
        .any(|p| !p.texts.is_empty() || !p.shapes.is_empty() || !p.images.is_empty());
    if has_objects {
        out.push(EXT_TAG_PAGE_OBJECTS);
        let mut has_custom_text_widths = false;
        for page in pages.iter() {
            let text_count = page.texts.len().min(MAX_PAGE_TEXT_ITEMS);
            write_varint(out, text_count as u64);
            for item in page.texts.iter().take(text_count) {
                write_text_item(out, item);
                if item.sanitized().max_width.is_some() {
                    has_custom_text_widths = true;
                }
            }

            let shape_count = page.shapes.len().min(MAX_PAGE_SHAPES);
            write_varint(out, shape_count as u64);
            for shape in page.shapes.iter().take(shape_count) {
                write_shape_item(out, shape);
            }

            let image_count = page.images.len().min(MAX_PAGE_IMAGES);
            write_varint(out, image_count as u64);
            for image in page.images.iter().take(image_count) {
                write_page_image(out, image)?;
            }
        }
        if has_custom_text_widths {
            out.push(EXT_TAG_TEXT_BOX_WIDTHS);
            for page in pages.iter() {
                let text_count = page.texts.len().min(MAX_PAGE_TEXT_ITEMS);
                let entries: Vec<(usize, f32)> = page
                    .texts
                    .iter()
                    .take(text_count)
                    .enumerate()
                    .filter_map(|(idx, item)| item.sanitized().max_width.map(|w| (idx, w)))
                    .collect();
                write_varint(out, entries.len() as u64);
                for (idx, width) in entries {
                    write_varint(out, idx as u64);
                    write_f32(out, width);
                }
            }
        }
        write_text_links_extension(out, pages);
        write_shapes_and_rich_text_extension(out, pages);
        write_text_font_families_extension(out, pages);
        write_image_svgs_extension(out, pages);
        write_image_math_extension(out, pages);
    }
    write_pdf_backdrops_extension(out, &doc.pdf_documents, pages);
    write_library_meta_extension(out, doc);
    write_page_extras_extension(out, &doc.image_templates, pages)?;
    write_document_identity_extension(out, doc);
    write_element_z_order_extension(out, pages);
    write_element_groups_extension(out, pages);
    write_cover_page_and_custom_cover_extension(out, doc, pages)?;
    write_text_sticky_notes_extension(out, pages);
    write_page_spaces_extension(out, pages);
    Ok(())
}

fn write_page_spaces_extension(out: &mut Vec<u8>, pages: &ResolvedPagesRef<'_>) {
    let any_spaces = pages.iter().any(|page| !page.page_spaces.is_empty());
    if !any_spaces {
        return;
    }
    out.push(EXT_TAG_PAGE_SPACES);
    for page in pages.iter() {
        let clean = normalize_page_spaces(&page.page_spaces, page.height);
        write_varint(out, clean.len() as u64);
        for band in clean {
            write_f64(out, band.y);
            write_f64(out, band.height);
            write_color_rgba(out, band.color);
        }
    }
}

fn read_page_spaces_extension(
    r: &mut Reader<'_>,
    pages: &mut [NotebookPage],
) -> Result<(), FormatError> {
    for page in pages.iter_mut() {
        let count = r.read_varint_usize(papercraft_doc::MAX_PAGE_SPACES_PER_PAGE, "page space")?;
        let mut spaces = Vec::with_capacity(count);
        for _ in 0..count {
            let y = r.read_f64()?;
            let height = r.read_f64()?;
            let color = read_color_rgba(r)?;
            spaces.push(PageSpaceBand { y, height, color });
        }
        page.page_spaces = normalize_page_spaces(&spaces, page.height);
    }
    Ok(())
}

fn write_text_sticky_notes_extension(out: &mut Vec<u8>, pages: &ResolvedPagesRef<'_>) {
    let has_sticky = pages.iter().any(|page| {
        page.texts
            .iter()
            .take(MAX_PAGE_TEXT_ITEMS)
            .any(|item| item.sticky_note.is_some())
    });
    if !has_sticky {
        return;
    }
    out.push(EXT_TAG_TEXT_STICKY_NOTES);
    for page in pages.iter() {
        let entries: Vec<(usize, StickyNoteStyle)> = page
            .texts
            .iter()
            .take(MAX_PAGE_TEXT_ITEMS)
            .enumerate()
            .filter_map(|(idx, item)| {
                item.sticky_note
                    .as_ref()
                    .map(|style| (idx, style.sanitized()))
            })
            .collect();
        write_varint(out, entries.len() as u64);
        for (idx, style) in entries {
            write_varint(out, idx as u64);
            write_color_rgba(out, style.color);
            write_f32(out, style.min_height);
            out.push(u8::from(style.folded_corner));
        }
    }
}

fn read_text_sticky_notes_extension(
    r: &mut Reader<'_>,
    pages: &mut [NotebookPage],
) -> Result<(), FormatError> {
    for page in pages.iter_mut() {
        let count = r.read_varint_usize(page.texts.len(), "sticky note")?;
        for _ in 0..count {
            let idx =
                r.read_varint_usize(page.texts.len().saturating_sub(1), "sticky note index")?;
            let color = read_color_rgba(r)?;
            let min_height = r.read_f32()?;
            let folded_raw = r.read_u8()?;
            if folded_raw > 1 {
                return Err(FormatError::BinaryCorrupt(format!(
                    "invalid sticky note folded flag {folded_raw}"
                )));
            }
            let Some(slot) = page.texts.get_mut(idx) else {
                return Err(FormatError::BinaryCorrupt(format!(
                    "sticky note index {idx} out of bounds"
                )));
            };
            let mut item = slot.as_ref().clone();
            item.sticky_note = Some(
                StickyNoteStyle {
                    color,
                    min_height,
                    folded_corner: folded_raw != 0,
                }
                .sanitized(),
            );
            *slot = Arc::new(item.sanitized());
        }
    }
    Ok(())
}

fn write_cover_page_and_custom_cover_extension(
    out: &mut Vec<u8>,
    doc: &Document,
    pages: &ResolvedPagesRef<'_>,
) -> Result<(), FormatError> {
    let has_cover_page = pages.iter().next().is_some_and(|p| p.is_cover);
    let clean_cover = match &doc.custom_cover {
        Some(raw) => {
            if raw.png_bytes.len() > MAX_CUSTOM_COVER_IMAGE_BYTES {
                return Err(FormatError::PayloadTooLarge {
                    limit_bytes: MAX_CUSTOM_COVER_IMAGE_BYTES,
                });
            }
            raw.sanitized()
        }
        None => None,
    };
    if !has_cover_page && clean_cover.is_none() {
        return Ok(());
    }
    let flags = u8::from(has_cover_page) | (u8::from(clean_cover.is_some()) << 1);
    out.push(EXT_TAG_COVER_PAGE_AND_CUSTOM_COVER);
    out.push(flags);
    if let Some(cov) = clean_cover {
        write_str(out, &cov.id);
        write_str(out, &cov.name);
        write_varint(out, cov.png_bytes.len() as u64);
        out.extend_from_slice(&cov.png_bytes);
    }
    Ok(())
}

fn read_cover_page_and_custom_cover_extension(
    r: &mut Reader<'_>,
    pages: &mut [NotebookPage],
    ext: &mut DecodedExtensions,
) -> Result<(), FormatError> {
    let flags = r.read_u8()?;
    let has_cover_page = (flags & 0x01) != 0;
    let has_custom_cover = (flags & 0x02) != 0;
    for (idx, page) in pages.iter_mut().enumerate() {
        page.is_cover = idx == 0 && has_cover_page;
    }
    if has_custom_cover {
        let id = r.read_str()?;
        let name = r.read_str()?;
        let byte_len =
            r.read_varint_usize(MAX_CUSTOM_COVER_IMAGE_BYTES, "custom cover image bytes")?;
        let png_bytes = r.read_bytes(byte_len)?.to_vec();
        ext.custom_cover = EmbeddedCoverImage {
            id,
            name,
            png_bytes: Arc::new(png_bytes),
        }
        .sanitized();
    }
    Ok(())
}

fn write_z_order_entries<T>(out: &mut Vec<u8>, items: &[T], z_fn: impl Fn(&T) -> u64) {
    let entries: Vec<(usize, u64)> = items
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| {
            let z = z_fn(item);
            (z > 0).then_some((idx, z))
        })
        .collect();
    write_varint(out, entries.len() as u64);
    for (idx, z) in entries {
        write_varint(out, idx as u64);
        write_varint(out, z);
    }
}

fn read_z_order_entries<T: Clone>(
    r: &mut Reader<'_>,
    items: &mut [Arc<T>],
    label: &str,
    set_fn: impl Fn(&mut T, u64),
) -> Result<(), FormatError> {
    let count = r.read_varint_usize(items.len(), label)?;
    let max_idx = items.len().saturating_sub(1);
    for _ in 0..count {
        let idx = r.read_varint_usize(max_idx, label)?;
        let z = r.read_varint()?;
        if let Some(slot) = items.get_mut(idx) {
            set_fn(Arc::make_mut(slot), z);
        }
    }
    Ok(())
}

struct CappedPageSlices<'a> {
    strokes: &'a [Arc<InkStroke>],
    texts: &'a [Arc<TextItem>],
    shapes: &'a [Arc<GeometricShape>],
    images: &'a [Arc<PageImage>],
}

fn capped_page_slices(page: &NotebookPage) -> CappedPageSlices<'_> {
    CappedPageSlices {
        strokes: &page.strokes[..page.strokes.len().min(MAX_STROKES_PER_PAGE)],
        texts: &page.texts[..page.texts.len().min(MAX_PAGE_TEXT_ITEMS)],
        shapes: &page.shapes[..page.shapes.len().min(MAX_PAGE_SHAPES)],
        images: &page.images[..page.images.len().min(MAX_PAGE_IMAGES)],
    }
}

fn write_element_z_order_extension(out: &mut Vec<u8>, pages: &ResolvedPagesRef<'_>) {
    let has_z = pages.iter().any(|p| {
        let s = capped_page_slices(p);
        s.strokes.iter().any(|item| item.z_order > 0)
            || s.texts.iter().any(|item| item.z_order > 0)
            || s.shapes.iter().any(|item| item.z_order > 0)
            || s.images.iter().any(|item| item.z_order > 0)
    });
    if !has_z {
        return;
    }
    out.push(EXT_TAG_ELEMENT_Z_ORDER);
    for page in pages.iter() {
        let s = capped_page_slices(page);
        write_z_order_entries(out, s.strokes, |item| item.z_order);
        write_z_order_entries(out, s.texts, |item| item.z_order);
        write_z_order_entries(out, s.shapes, |item| item.z_order);
        write_z_order_entries(out, s.images, |item| item.z_order);
    }
}

fn read_element_z_order_extension(
    r: &mut Reader<'_>,
    pages: &mut [NotebookPage],
) -> Result<(), FormatError> {
    for page in pages {
        read_z_order_entries(r, &mut page.strokes, "stroke z_order", |s, z| {
            s.z_order = z;
        })?;
        read_z_order_entries(r, &mut page.texts, "text z_order", |t, z| {
            t.z_order = z;
        })?;
        read_z_order_entries(r, &mut page.shapes, "shape z_order", |s, z| {
            s.z_order = z;
        })?;
        read_z_order_entries(r, &mut page.images, "image z_order", |im, z| {
            im.z_order = z;
        })?;
    }
    Ok(())
}

fn write_element_groups_extension(out: &mut Vec<u8>, pages: &ResolvedPagesRef<'_>) {
    let has_groups = pages.iter().any(|p| {
        let s = capped_page_slices(p);
        s.strokes.iter().any(|item| item.group_id > 0)
            || s.texts.iter().any(|item| item.group_id > 0)
            || s.shapes.iter().any(|item| item.group_id > 0)
            || s.images.iter().any(|item| item.group_id > 0)
    });
    if !has_groups {
        return;
    }
    out.push(EXT_TAG_ELEMENT_GROUPS);
    for page in pages.iter() {
        let s = capped_page_slices(page);
        write_z_order_entries(out, s.strokes, |item| item.group_id);
        write_z_order_entries(out, s.texts, |item| item.group_id);
        write_z_order_entries(out, s.shapes, |item| item.group_id);
        write_z_order_entries(out, s.images, |item| item.group_id);
    }
}

fn read_element_groups_extension(
    r: &mut Reader<'_>,
    pages: &mut [NotebookPage],
) -> Result<(), FormatError> {
    for page in pages {
        read_z_order_entries(r, &mut page.strokes, "stroke group", |s, group_id| {
            s.group_id = group_id;
        })?;
        read_z_order_entries(r, &mut page.texts, "text group", |t, group_id| {
            t.group_id = group_id;
        })?;
        read_z_order_entries(r, &mut page.shapes, "shape group", |s, group_id| {
            s.group_id = group_id;
        })?;
        read_z_order_entries(r, &mut page.images, "image group", |im, group_id| {
            im.group_id = group_id;
        })?;
    }
    Ok(())
}

#[derive(Default)]
struct DecodedExtensions {
    id: String,
    meta_updated_at_ms: i64,
    folder_path: String,
    favorite: bool,
    tags: Vec<String>,
    created_at_ms: i64,
    updated_at_ms: i64,
    pdf_documents: Vec<EmbeddedPdf>,
    image_templates: Vec<EmbeddedImageTemplate>,
    custom_cover: Option<EmbeddedCoverImage>,
}

fn write_document_identity_extension(out: &mut Vec<u8>, doc: &Document) {
    let clean_id = sanitize_notebook_id(&doc.id);
    let meta_ts = doc.meta_updated_at_ms.max(0);
    if clean_id.is_empty() && meta_ts == 0 {
        return;
    }
    out.push(EXT_TAG_DOCUMENT_IDENTITY);
    write_str(out, &clean_id);
    write_varint(out, meta_ts as u64);
}

fn read_document_identity_extension(
    r: &mut Reader<'_>,
    ext: &mut DecodedExtensions,
) -> Result<(), FormatError> {
    ext.id = sanitize_notebook_id(&r.read_str()?);
    let meta_ts = r.read_varint()?;
    ext.meta_updated_at_ms = i64::try_from(meta_ts).unwrap_or(i64::MAX);
    Ok(())
}

fn write_library_meta_extension(out: &mut Vec<u8>, doc: &Document) {
    let folder = sanitize_folder_path(&doc.folder_path);
    let tags = sanitize_notebook_tags(&doc.tags);
    let created = doc.created_at_ms.max(0);
    let updated = doc.updated_at_ms.max(0);
    if folder.is_empty() && !doc.favorite && tags.is_empty() && created == 0 && updated == 0 {
        return;
    }
    out.push(EXT_TAG_LIBRARY_META);
    write_str(out, &folder);
    out.push(u8::from(doc.favorite));
    write_varint(out, tags.len() as u64);
    for tag in &tags {
        write_str(out, tag);
    }
    write_varint(out, created as u64);
    write_varint(out, updated as u64);
}

fn read_library_meta_extension(
    r: &mut Reader<'_>,
    meta: &mut DecodedExtensions,
) -> Result<(), FormatError> {
    meta.folder_path = sanitize_folder_path(&r.read_str()?);
    meta.favorite = r.read_u8()? != 0;
    let tag_count = r.read_varint_usize(MAX_TAGS_PER_NOTEBOOK, "notebook tag")?;
    let mut raw_tags = Vec::with_capacity(tag_count);
    for _ in 0..tag_count {
        raw_tags.push(r.read_str()?);
    }
    meta.tags = sanitize_notebook_tags(&raw_tags);
    let created = r.read_varint()?;
    let updated = r.read_varint()?;
    meta.created_at_ms = i64::try_from(created).unwrap_or(i64::MAX);
    meta.updated_at_ms = i64::try_from(updated).unwrap_or(i64::MAX);
    Ok(())
}

fn write_page_extras_extension(
    out: &mut Vec<u8>,
    image_templates: &[EmbeddedImageTemplate],
    pages: &ResolvedPagesRef<'_>,
) -> Result<(), FormatError> {
    let has_extras = !image_templates.is_empty()
        || pages.iter().any(|p| {
            p.bookmarked
                || !p.backdrop_rotation.is_multiple_of(4)
                || p.custom_image_backdrop.is_some()
                || p.custom_template_id.is_some()
        });
    if !has_extras {
        return Ok(());
    }
    let tpl_count = image_templates.len().min(MAX_DOCUMENT_IMAGE_TEMPLATES);
    let mut prepared_templates = Vec::with_capacity(tpl_count);
    let mut total_bytes = 0usize;
    for tpl in image_templates.iter().take(tpl_count) {
        if tpl.png_bytes.len() > MAX_CUSTOM_TEMPLATE_IMAGE_BYTES {
            return Err(FormatError::PayloadTooLarge {
                limit_bytes: MAX_CUSTOM_TEMPLATE_IMAGE_BYTES,
            });
        }
        let clean = tpl.sanitized();
        let len = clean.png_bytes.len().min(MAX_CUSTOM_TEMPLATE_IMAGE_BYTES);
        total_bytes = total_bytes
            .checked_add(len)
            .filter(|&tot| tot <= MAX_DOCUMENT_IMAGE_TEMPLATE_BYTES)
            .ok_or(FormatError::PayloadTooLarge {
                limit_bytes: MAX_DOCUMENT_IMAGE_TEMPLATE_BYTES,
            })?;
        prepared_templates.push((clean, len));
    }

    out.push(EXT_TAG_PAGE_EXTRAS_AND_TEMPLATES);
    write_varint(out, tpl_count as u64);
    for (clean, len) in prepared_templates {
        write_str(out, &clean.name);
        write_varint(out, len as u64);
        out.extend_from_slice(&clean.png_bytes[..len]);
    }
    for page in pages.iter() {
        let rot = page.backdrop_rotation % 4;
        let tpl_id = page
            .custom_template_id
            .as_deref()
            .map(sanitize_template_id)
            .filter(|id| !id.is_empty());
        let img_idx = page.custom_image_backdrop.filter(|&idx| idx < tpl_count);
        let flags = u8::from(page.bookmarked)
            | (rot << 1)
            | (u8::from(img_idx.is_some()) << 3)
            | (u8::from(tpl_id.is_some()) << 4);
        out.push(flags);
        if let Some(idx) = img_idx {
            write_varint(out, idx as u64);
        }
        if let Some(id) = tpl_id {
            write_str(out, &id);
        }
    }
    Ok(())
}

fn read_page_extras_extension(
    r: &mut Reader<'_>,
    image_templates: &mut Vec<EmbeddedImageTemplate>,
    pages: &mut [NotebookPage],
) -> Result<(), FormatError> {
    let tpl_count = r.read_varint_usize(MAX_DOCUMENT_IMAGE_TEMPLATES, "image template")?;
    let mut loaded = Vec::with_capacity(tpl_count.min(8));
    let mut total_bytes = 0usize;
    for _ in 0..tpl_count {
        let name = r.read_str()?;
        let byte_len =
            r.read_varint_usize(MAX_CUSTOM_TEMPLATE_IMAGE_BYTES, "image template bytes")?;
        total_bytes = total_bytes
            .checked_add(byte_len)
            .filter(|&tot| tot <= MAX_DOCUMENT_IMAGE_TEMPLATE_BYTES)
            .ok_or_else(|| {
                FormatError::BinaryCorrupt(
                    "embedded image template total size exceeds limit".to_string(),
                )
            })?;
        let raw = r.read_bytes(byte_len)?.to_vec();
        loaded.push(
            EmbeddedImageTemplate {
                name,
                png_bytes: Arc::new(raw),
            }
            .sanitized(),
        );
    }
    *image_templates = loaded;

    for page in pages.iter_mut() {
        let flags = r.read_u8()?;
        page.bookmarked = (flags & 0x01) != 0;
        page.backdrop_rotation = (flags >> 1) & 0x03;
        let has_img = (flags & (1 << 3)) != 0;
        let has_tpl_id = (flags & (1 << 4)) != 0;
        page.custom_image_backdrop = if has_img {
            let idx = r.read_varint_usize(MAX_DOCUMENT_IMAGE_TEMPLATES, "custom image index")?;
            (idx < image_templates.len()).then_some(idx)
        } else {
            None
        };
        page.custom_template_id = if has_tpl_id {
            let id = sanitize_template_id(&r.read_str()?);
            (!id.is_empty()).then_some(id)
        } else {
            None
        };
    }
    Ok(())
}

fn write_pdf_backdrops_extension(
    out: &mut Vec<u8>,
    pdfs: &[EmbeddedPdf],
    pages: &ResolvedPagesRef<'_>,
) {
    if pdfs.is_empty() && pages.iter().all(|p| p.pdf_backdrop.is_none()) {
        return;
    }
    out.push(EXT_TAG_PDF_BACKDROPS);
    write_varint(out, pdfs.len() as u64);
    for pdf in pdfs {
        let clean = pdf.sanitized();
        write_str(out, &clean.name);
        write_varint(out, clean.bytes.len() as u64);
        out.extend_from_slice(&clean.bytes);
    }
    for page in pages.iter() {
        match page.pdf_backdrop {
            Some(backdrop) => {
                out.push(1);
                write_varint(out, backdrop.pdf_index as u64);
                write_varint(out, backdrop.page_index as u64);
            }
            None => out.push(0),
        }
    }
}

fn read_pdf_backdrops_extension(
    r: &mut Reader<'_>,
    pdfs: &mut Vec<EmbeddedPdf>,
    pages: &mut [NotebookPage],
) -> Result<(), FormatError> {
    let raw_pdf_count = r.read_varint()?;
    let pdf_count = usize::try_from(raw_pdf_count)
        .map_err(|_| FormatError::BinaryCorrupt("embedded pdf count overflow".to_string()))?;
    // Each entry consumes at least 1 byte for name length and 1 byte for payload length.
    if pdf_count > r.remaining() / 2 {
        return Err(FormatError::BinaryCorrupt(format!(
            "embedded pdf count {pdf_count} exceeds stream bounds"
        )));
    }
    let mut loaded = Vec::with_capacity(pdf_count.min(8));
    for _ in 0..pdf_count {
        let name = r.read_str()?;
        let raw_byte_len = r.read_varint()?;
        let byte_len = usize::try_from(raw_byte_len)
            .map_err(|_| FormatError::BinaryCorrupt("pdf payload count overflow".to_string()))?;
        if byte_len > r.remaining() {
            return Err(FormatError::BinaryCorrupt(format!(
                "pdf payload size {byte_len} exceeds stream bounds"
            )));
        }
        let raw = r.read_bytes(byte_len)?.to_vec();
        loaded.push(
            EmbeddedPdf {
                name,
                bytes: Arc::new(raw),
            }
            .sanitized(),
        );
    }
    *pdfs = loaded;

    for page in pages.iter_mut() {
        match r.read_u8()? {
            0 => page.pdf_backdrop = None,
            1 => {
                let pdf_index = r.read_varint_usize(usize::MAX, "pdf index")?;
                let page_index = r.read_varint_usize(usize::MAX, "pdf page index")?;
                if pdfs.get(pdf_index).is_some_and(|pdf| !pdf.bytes.is_empty()) {
                    page.pdf_backdrop = Some(PdfPageBackdrop {
                        pdf_index,
                        page_index,
                    });
                } else {
                    page.pdf_backdrop = None;
                }
            }
            other => {
                return Err(FormatError::BinaryCorrupt(format!(
                    "unknown page pdf backdrop flag {other}"
                )));
            }
        }
    }
    Ok(())
}

fn write_text_links_extension(out: &mut Vec<u8>, pages: &ResolvedPagesRef<'_>) {
    let has_links = pages.iter().any(|page| {
        page.texts
            .iter()
            .take(MAX_PAGE_TEXT_ITEMS)
            .any(|item| item.sanitized().link_url.is_some())
    });
    if !has_links {
        return;
    }
    out.push(EXT_TAG_TEXT_LINKS);
    for page in pages.iter() {
        let entries: Vec<(usize, String)> = page
            .texts
            .iter()
            .take(MAX_PAGE_TEXT_ITEMS)
            .enumerate()
            .filter_map(|(idx, item)| item.sanitized().link_url.map(|url| (idx, url)))
            .collect();
        write_varint(out, entries.len() as u64);
        for (idx, url) in entries {
            write_varint(out, idx as u64);
            write_str(out, &url);
        }
    }
}

fn read_text_links_extension(
    r: &mut Reader<'_>,
    pages: &mut [NotebookPage],
) -> Result<(), FormatError> {
    for page in pages.iter_mut() {
        let count = r.read_varint_usize(page.texts.len(), "text link")?;
        for _ in 0..count {
            let idx = r.read_varint_usize(page.texts.len().saturating_sub(1), "text link index")?;
            let url = r.read_str()?;
            let Some(slot) = page.texts.get_mut(idx) else {
                return Err(FormatError::BinaryCorrupt(format!(
                    "text link index {idx} out of bounds"
                )));
            };
            let mut item = slot.as_ref().clone();
            item.link_url = papercraft_doc::sanitize_link_url(&url);
            *slot = Arc::new(item.sanitized());
        }
    }
    Ok(())
}

fn read_page_objects_extension(
    r: &mut Reader<'_>,
    pages: &mut [NotebookPage],
) -> Result<(), FormatError> {
    for page in pages.iter_mut() {
        let text_count = r.read_varint_usize(MAX_PAGE_TEXT_ITEMS, "text item")?;
        page.texts.reserve(text_count.min(256));
        for _ in 0..text_count {
            page.texts.push(Arc::new(read_text_item(r)?));
        }

        let shape_count = r.read_varint_usize(MAX_PAGE_SHAPES, "shape")?;
        page.shapes.reserve(shape_count.min(256));
        for _ in 0..shape_count {
            page.shapes.push(Arc::new(read_shape_item(r)?));
        }

        let image_count = r.read_varint_usize(MAX_PAGE_IMAGES, "image")?;
        page.images.reserve(image_count.min(64));
        for _ in 0..image_count {
            page.images.push(read_page_image(r)?);
        }
    }
    Ok(())
}

fn read_text_widths_extension(
    r: &mut Reader<'_>,
    pages: &mut [NotebookPage],
) -> Result<(), FormatError> {
    for page in pages.iter_mut() {
        let count = r.read_varint_usize(page.texts.len(), "text box width")?;
        for _ in 0..count {
            let idx =
                r.read_varint_usize(page.texts.len().saturating_sub(1), "text box width index")?;
            let width = r.read_f32()?;
            let Some(slot) = page.texts.get_mut(idx) else {
                return Err(FormatError::BinaryCorrupt(format!(
                    "text box width index {idx} out of bounds"
                )));
            };
            let mut item = slot.as_ref().clone();
            item.max_width = Some(width);
            *slot = Arc::new(item.sanitized());
        }
    }
    Ok(())
}

fn write_image_svgs_extension(out: &mut Vec<u8>, pages: &ResolvedPagesRef<'_>) {
    let has_svgs = pages.iter().any(|p| {
        p.images
            .iter()
            .take(MAX_PAGE_IMAGES)
            .any(|im| !im.svg_bytes.is_empty())
    });
    if !has_svgs {
        return;
    }
    out.push(EXT_TAG_IMAGE_SVGS);
    for page in pages.iter() {
        let entries: Vec<(usize, Arc<Vec<u8>>)> = page
            .images
            .iter()
            .take(MAX_PAGE_IMAGES)
            .enumerate()
            .filter_map(|(idx, im)| {
                let clean = im.sanitized();
                (!clean.svg_bytes.is_empty()).then_some((idx, clean.svg_bytes))
            })
            .collect();
        write_varint(out, entries.len() as u64);
        for (idx, svg) in entries {
            write_varint(out, idx as u64);
            let len = svg.len().min(MAX_IMAGE_SVG_BYTES);
            write_varint(out, len as u64);
            out.extend_from_slice(&svg[..len]);
        }
    }
}

fn read_image_svgs_extension(
    r: &mut Reader<'_>,
    pages: &mut [NotebookPage],
) -> Result<(), FormatError> {
    for page in pages.iter_mut() {
        let count = r.read_varint_usize(page.images.len(), "image svg")?;
        let max_idx = page.images.len().saturating_sub(1);
        for _ in 0..count {
            let idx = r.read_varint_usize(max_idx, "image svg index")?;
            let svg_len = r.read_varint_usize(MAX_IMAGE_SVG_BYTES, "image svg bytes")?;
            let svg_bytes = r.read_bytes(svg_len)?.to_vec();
            if let Some(slot) = page.images.get_mut(idx) {
                let mut updated = slot.as_ref().clone();
                updated.svg_bytes = Arc::new(svg_bytes);
                *slot = Arc::new(updated.sanitized());
            }
        }
    }
    Ok(())
}

fn write_image_math_extension(out: &mut Vec<u8>, pages: &ResolvedPagesRef<'_>) {
    let has_math = pages.iter().any(|p| {
        p.images
            .iter()
            .take(MAX_PAGE_IMAGES)
            .any(|im| im.sanitized().math.is_some())
    });
    if !has_math {
        return;
    }
    out.push(EXT_TAG_IMAGE_MATH);
    for page in pages.iter() {
        let entries: Vec<(usize, MathEquation)> = page
            .images
            .iter()
            .take(MAX_PAGE_IMAGES)
            .enumerate()
            .filter_map(|(idx, im)| im.sanitized().math.map(|m| (idx, m)))
            .collect();
        write_varint(out, entries.len() as u64);
        for (idx, math) in entries {
            write_varint(out, idx as u64);
            write_str(out, &math.latex);
            write_color_rgba(out, math.color);
            out.push(u8::from(math.display_mode));
        }
    }
}

fn read_image_math_extension(
    r: &mut Reader<'_>,
    pages: &mut [NotebookPage],
) -> Result<(), FormatError> {
    for page in pages.iter_mut() {
        let count = r.read_varint_usize(page.images.len(), "image math")?;
        let max_idx = page.images.len().saturating_sub(1);
        for _ in 0..count {
            let idx = r.read_varint_usize(max_idx, "image math index")?;
            let latex = r.read_str()?;
            let color = read_color_rgba(r)?;
            let flags = r.read_u8()?;
            if let Some(slot) = page.images.get_mut(idx) {
                let mut updated = slot.as_ref().clone();
                updated.math = Some(
                    MathEquation {
                        latex,
                        color,
                        display_mode: (flags & 0x01) != 0,
                    }
                    .sanitized(),
                );
                *slot = Arc::new(updated.sanitized());
            }
        }
    }
    Ok(())
}

fn read_page_extensions(
    r: &mut Reader<'_>,
    pages: &mut [NotebookPage],
) -> Result<DecodedExtensions, FormatError> {
    let mut ext = DecodedExtensions::default();
    let mut seen_objects = false;
    let mut seen_text_widths = false;
    let mut seen_text_links = false;
    let mut seen_pdf_backdrops = false;
    let mut seen_library_meta = false;
    let mut seen_page_extras = false;
    let mut seen_shapes_rich_text = false;
    let mut seen_identity = false;
    let mut seen_element_z_order = false;
    let mut seen_element_groups = false;
    let mut seen_image_svgs = false;
    let mut seen_image_math = false;
    let mut seen_cover_ext = false;
    let mut seen_text_sticky_notes = false;
    let mut seen_page_spaces = false;
    let mut seen_text_font_families = false;
    while r.has_remaining() {
        let tag = r.read_u8()?;
        match tag {
            EXT_TAG_PAGE_OBJECTS if !seen_objects => {
                seen_objects = true;
                read_page_objects_extension(r, pages)?;
            }
            EXT_TAG_TEXT_BOX_WIDTHS if seen_objects && !seen_text_widths => {
                seen_text_widths = true;
                read_text_widths_extension(r, pages)?;
            }
            EXT_TAG_TEXT_LINKS if seen_objects && !seen_text_links => {
                seen_text_links = true;
                read_text_links_extension(r, pages)?;
            }
            EXT_TAG_PDF_BACKDROPS if !seen_pdf_backdrops => {
                seen_pdf_backdrops = true;
                read_pdf_backdrops_extension(r, &mut ext.pdf_documents, pages)?;
            }
            EXT_TAG_LIBRARY_META if !seen_library_meta => {
                seen_library_meta = true;
                read_library_meta_extension(r, &mut ext)?;
            }
            EXT_TAG_PAGE_EXTRAS_AND_TEMPLATES if !seen_page_extras => {
                seen_page_extras = true;
                read_page_extras_extension(r, &mut ext.image_templates, pages)?;
            }
            EXT_TAG_SHAPES_AND_RICH_TEXT if seen_objects && !seen_shapes_rich_text => {
                seen_shapes_rich_text = true;
                read_shapes_and_rich_text_extension(r, pages)?;
            }
            EXT_TAG_DOCUMENT_IDENTITY if !seen_identity => {
                seen_identity = true;
                read_document_identity_extension(r, &mut ext)?;
            }
            EXT_TAG_ELEMENT_Z_ORDER if !seen_element_z_order => {
                seen_element_z_order = true;
                read_element_z_order_extension(r, pages)?;
            }
            EXT_TAG_ELEMENT_GROUPS if !seen_element_groups => {
                seen_element_groups = true;
                read_element_groups_extension(r, pages)?;
            }
            EXT_TAG_IMAGE_SVGS if seen_objects && !seen_image_svgs => {
                seen_image_svgs = true;
                read_image_svgs_extension(r, pages)?;
            }
            EXT_TAG_IMAGE_MATH if seen_objects && !seen_image_math => {
                seen_image_math = true;
                read_image_math_extension(r, pages)?;
            }
            EXT_TAG_COVER_PAGE_AND_CUSTOM_COVER if !seen_cover_ext => {
                seen_cover_ext = true;
                read_cover_page_and_custom_cover_extension(r, pages, &mut ext)?;
            }
            EXT_TAG_TEXT_STICKY_NOTES if seen_objects && !seen_text_sticky_notes => {
                seen_text_sticky_notes = true;
                read_text_sticky_notes_extension(r, pages)?;
            }
            EXT_TAG_PAGE_SPACES if !seen_page_spaces => {
                seen_page_spaces = true;
                read_page_spaces_extension(r, pages)?;
            }
            EXT_TAG_TEXT_FONT_FAMILIES if seen_objects && !seen_text_font_families => {
                seen_text_font_families = true;
                read_text_font_families_extension(r, pages)?;
            }
            _ => {
                return Err(FormatError::BinaryCorrupt(format!(
                    "unknown binary extension tag {tag}"
                )));
            }
        }
    }
    Ok(ext)
}

fn write_shapes_and_rich_text_extension(out: &mut Vec<u8>, pages: &ResolvedPagesRef<'_>) {
    let any_shape_extras = pages.iter().any(|p| {
        p.shapes.iter().take(MAX_PAGE_SHAPES).any(|s| {
            let s = s.sanitized();
            s.fill_color.is_some()
                || s.line_style != ShapeLineStyle::Solid
                || !s.points.is_empty()
                || s.open
                || s.is_highlighter
        })
    });
    let any_rich_text = pages.iter().any(|p| {
        p.texts.iter().take(MAX_PAGE_TEXT_ITEMS).any(|t| {
            let t = t.sanitized();
            t.alignment != TextAlignment::Left || t.spans.iter().any(TextSpan::has_legacy_style)
        })
    });
    if !any_shape_extras && !any_rich_text {
        return;
    }

    out.push(EXT_TAG_SHAPES_AND_RICH_TEXT);
    for page in pages.iter() {
        let shape_count = page.shapes.len().min(MAX_PAGE_SHAPES);
        write_varint(out, shape_count as u64);
        for shape in page.shapes.iter().take(shape_count) {
            let clean = shape.sanitized();
            let style_bits = match clean.line_style {
                ShapeLineStyle::Solid => 0_u8,
                ShapeLineStyle::Dashed => 1_u8,
                ShapeLineStyle::Dotted => 2_u8,
            };
            let has_fill = clean.fill_color.is_some();
            let has_pts = !clean.points.is_empty();
            let flags = u8::from(has_fill)
                | (style_bits << 1)
                | (u8::from(has_pts) << 3)
                | (u8::from(clean.open) << 4)
                | (u8::from(clean.is_highlighter) << 5);
            out.push(flags);
            if let Some(fill) = clean.fill_color {
                write_f32(out, fill.r);
                write_f32(out, fill.g);
                write_f32(out, fill.b);
                write_f32(out, fill.a);
            }
            if has_pts {
                let pt_count = clean.points.len().min(MAX_POLYGON_VERTICES);
                write_varint(out, pt_count as u64);
                for pt in clean.points.iter().take(pt_count) {
                    write_f64(out, pt.x);
                    write_f64(out, pt.y);
                }
            }
        }

        let text_count = page.texts.len().min(MAX_PAGE_TEXT_ITEMS);
        write_varint(out, text_count as u64);
        for item in page.texts.iter().take(text_count) {
            let clean = item.sanitized();
            let align_byte = match clean.alignment {
                TextAlignment::Left => 0_u8,
                TextAlignment::Center => 1_u8,
                TextAlignment::Right => 2_u8,
            };
            out.push(align_byte);
            let legacy_spans: Vec<&TextSpan> = clean
                .spans
                .iter()
                .filter(|span| span.has_legacy_style())
                .take(MAX_TEXT_SPANS)
                .collect();
            write_varint(out, legacy_spans.len() as u64);
            for span in legacy_spans {
                write_varint(out, span.start as u64);
                write_varint(out, span.end as u64);
                let hl_bit = u8::from(span.highlight.is_some()) << 3;
                let font_bit = u8::from(span.font.is_some()) << 4;
                let size_bit = u8::from(span.size.is_some()) << 5;
                let color_bit = u8::from(span.color.is_some()) << 6;
                let style_bits = u8::from(span.bold)
                    | (u8::from(span.italic) << 1)
                    | (u8::from(span.underline) << 2)
                    | hl_bit
                    | font_bit
                    | size_bit
                    | color_bit;
                out.push(style_bits);
                if let Some(hl) = span.highlight {
                    write_f32(out, hl.r);
                    write_f32(out, hl.g);
                    write_f32(out, hl.b);
                    write_f32(out, hl.a);
                }
                if let Some(f) = span.font {
                    out.push(match f {
                        TextFont::Sans => 0_u8,
                        TextFont::Monospace => 1_u8,
                    });
                }
                if let Some(sz) = span.size {
                    write_f32(out, sz);
                }
                if let Some(col) = span.color {
                    write_f32(out, col.r);
                    write_f32(out, col.g);
                    write_f32(out, col.b);
                    write_f32(out, col.a);
                }
            }
        }
    }
}

fn read_shapes_and_rich_text_extension(
    r: &mut Reader<'_>,
    pages: &mut [NotebookPage],
) -> Result<(), FormatError> {
    for page in pages.iter_mut() {
        let shape_count = usize::try_from(r.read_varint()?)
            .map_err(|_| FormatError::BinaryCorrupt("shape count overflow".to_string()))?;
        if shape_count > MAX_PAGE_SHAPES {
            return Err(FormatError::BinaryCorrupt(
                "shape count exceeds limit".to_string(),
            ));
        }
        for shape_idx in 0..shape_count {
            let flags = r.read_u8()?;
            let has_fill = (flags & 1) != 0;
            let line_style = match (flags >> 1) & 0b11 {
                1 => ShapeLineStyle::Dashed,
                2 => ShapeLineStyle::Dotted,
                _ => ShapeLineStyle::Solid,
            };
            let has_pts = (flags & 0b1000) != 0;
            let is_open = (flags & 0b1_0000) != 0;
            let is_highlighter = (flags & 0b10_0000) != 0;
            let fill_color = if has_fill {
                let red = r.read_f32()?;
                let green = r.read_f32()?;
                let blue = r.read_f32()?;
                let alpha = r.read_f32()?;
                Some(Color::new(red, green, blue, alpha).sanitized())
            } else {
                None
            };
            let points = if has_pts {
                let pt_count = usize::try_from(r.read_varint()?).map_err(|_| {
                    FormatError::BinaryCorrupt("polygon vertex overflow".to_string())
                })?;
                if pt_count > MAX_POLYGON_VERTICES {
                    return Err(FormatError::BinaryCorrupt(
                        "polygon vertex count exceeds limit".to_string(),
                    ));
                }
                let mut pts = Vec::with_capacity(pt_count);
                for _ in 0..pt_count {
                    pts.push(Point::new(r.read_f64()?, r.read_f64()?));
                }
                pts
            } else {
                Vec::new()
            };
            if let Some(slot) = page.shapes.get_mut(shape_idx) {
                let mut updated = slot.as_ref().clone();
                updated.fill_color = fill_color;
                updated.line_style = line_style;
                updated.open = is_open;
                updated.is_highlighter = is_highlighter;
                if has_pts {
                    updated.points = points;
                }
                *slot = Arc::new(updated.sanitized());
            }
        }

        let text_count = usize::try_from(r.read_varint()?)
            .map_err(|_| FormatError::BinaryCorrupt("rich text count overflow".to_string()))?;
        if text_count > MAX_PAGE_TEXT_ITEMS {
            return Err(FormatError::BinaryCorrupt(
                "rich text count exceeds limit".to_string(),
            ));
        }
        for text_idx in 0..text_count {
            let alignment = match r.read_u8()? {
                1 => TextAlignment::Center,
                2 => TextAlignment::Right,
                _ => TextAlignment::Left,
            };
            let span_count = usize::try_from(r.read_varint()?)
                .map_err(|_| FormatError::BinaryCorrupt("text span overflow".to_string()))?;
            if span_count > MAX_TEXT_SPANS {
                return Err(FormatError::BinaryCorrupt(
                    "text span count exceeds limit".to_string(),
                ));
            }
            let mut spans = Vec::with_capacity(span_count);
            for _ in 0..span_count {
                let start = usize::try_from(r.read_varint()?).unwrap_or(usize::MAX);
                let end = usize::try_from(r.read_varint()?).unwrap_or(usize::MAX);
                let bits = r.read_u8()?;
                let highlight = if (bits & 0b0000_1000) != 0 {
                    Some(
                        Color::new(r.read_f32()?, r.read_f32()?, r.read_f32()?, r.read_f32()?)
                            .sanitized(),
                    )
                } else {
                    None
                };
                let font = if (bits & 0b0001_0000) != 0 {
                    Some(match r.read_u8()? {
                        0 => TextFont::Sans,
                        1 => TextFont::Monospace,
                        other => {
                            return Err(FormatError::BinaryCorrupt(format!(
                                "unknown text span font tag {other}"
                            )));
                        }
                    })
                } else {
                    None
                };
                let size = if (bits & 0b0010_0000) != 0 {
                    let raw = r.read_f32()?;
                    raw.is_finite()
                        .then(|| raw.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE))
                } else {
                    None
                };
                let color = if (bits & 0b0100_0000) != 0 {
                    Some(
                        Color::new(r.read_f32()?, r.read_f32()?, r.read_f32()?, r.read_f32()?)
                            .sanitized(),
                    )
                } else {
                    None
                };
                spans.push(TextSpan {
                    start,
                    end,
                    bold: (bits & 1) != 0,
                    italic: (bits & 2) != 0,
                    underline: (bits & 4) != 0,
                    highlight,
                    font,
                    font_family: None,
                    size,
                    color,
                });
            }
            if let Some(slot) = page.texts.get_mut(text_idx) {
                let mut updated = slot.as_ref().clone();
                updated.alignment = alignment;
                updated.spans = spans;
                *slot = Arc::new(updated.sanitized());
            }
        }
    }
    Ok(())
}

fn write_text_font_families_extension(out: &mut Vec<u8>, pages: &ResolvedPagesRef<'_>) {
    let any_font_families = pages.iter().any(|page| {
        page.texts.iter().take(MAX_PAGE_TEXT_ITEMS).any(|item| {
            let clean = item.sanitized();
            clean.font_family.is_some() || clean.spans.iter().any(|s| s.font_family.is_some())
        })
    });
    if !any_font_families {
        return;
    }

    out.push(EXT_TAG_TEXT_FONT_FAMILIES);
    for page in pages.iter() {
        let entries: Vec<(usize, TextItem)> = page
            .texts
            .iter()
            .take(MAX_PAGE_TEXT_ITEMS)
            .enumerate()
            .filter_map(|(idx, item)| {
                let clean = item.sanitized();
                let has_any = clean.font_family.is_some()
                    || clean.spans.iter().any(|s| s.font_family.is_some());
                has_any.then_some((idx, clean))
            })
            .collect();
        write_varint(out, entries.len() as u64);
        for (text_idx, clean) in entries {
            write_varint(out, text_idx as u64);
            let flags = u8::from(clean.font_family.is_some());
            out.push(flags);
            if let Some(ref family) = clean.font_family {
                write_str(out, family);
            }
            let fam_spans: Vec<(&TextSpan, &str)> = clean
                .spans
                .iter()
                .filter_map(|s| s.font_family.as_deref().map(|fam| (s, fam)))
                .take(MAX_TEXT_SPANS)
                .collect();
            write_varint(out, fam_spans.len() as u64);
            for (span, fam) in fam_spans {
                write_varint(out, span.start as u64);
                write_varint(out, span.end as u64);
                write_str(out, fam);
            }
        }
    }
}

fn read_text_font_families_extension(
    r: &mut Reader<'_>,
    pages: &mut [NotebookPage],
) -> Result<(), FormatError> {
    for page in pages.iter_mut() {
        let count = r.read_varint_usize(page.texts.len(), "text font families")?;
        let max_idx = page.texts.len().saturating_sub(1);
        for _ in 0..count {
            let text_idx = r.read_varint_usize(max_idx, "text font family index")?;
            let flags = r.read_u8()?;
            let box_family = if (flags & 0x01) != 0 {
                sanitize_font_family_name(&r.read_str()?)
            } else {
                None
            };
            let span_count = r.read_varint_usize(MAX_TEXT_SPANS, "text font family spans")?;
            let mut span_families = Vec::with_capacity(span_count);
            for _ in 0..span_count {
                let start = usize::try_from(r.read_varint()?).unwrap_or(usize::MAX);
                let end = usize::try_from(r.read_varint()?).unwrap_or(usize::MAX);
                let fam = r.read_str()?;
                span_families.push((start, end, fam));
            }
            if let Some(slot) = page.texts.get_mut(text_idx) {
                let mut updated = slot.as_ref().clone();
                if box_family.is_some() {
                    updated.font_family = box_family;
                }
                for (start, end, fam) in span_families {
                    let _ = updated.set_span_font_family_only(start, end, fam);
                }
                *slot = Arc::new(updated.sanitized());
            }
        }
    }
    Ok(())
}

fn write_smoothing_config(out: &mut Vec<u8>, s: &SmoothingConfig) {
    let flags = u8::from(s.catmull_rom_subdivision)
        | (u8::from(s.adjust_for_zoom) << 1)
        | (u8::from(s.catch_up) << 2)
        | (u8::from(s.catch_up_on_end) << 3)
        | (u8::from(s.buffer_cusp_detection) << 4)
        | (u8::from(s.buffer_finalize_stroke) << 5);
    out.push(stab_mode_to_u8(s.stabilizer_mode));
    out.push(buf_avg_to_u8(s.buffer_averaging));
    out.push(buf_pre_to_u8(s.buffer_preprocessor));
    out.push(flags);
    write_f32(out, s.stabilizer_strength);
    write_f32(out, s.spline_tension);
    write_f32(out, s.streamline_amount);
    write_f32(out, s.prediction_ms);
    write_varint(out, u64::from(s.buffer_size));
    write_f32(out, s.buffer_sigma);
    write_f32(out, s.buffer_deadzone_radius);
    write_f32(out, s.buffer_drag);
    write_f32(out, s.buffer_mass);
}

fn read_smoothing_config(r: &mut Reader<'_>) -> Result<SmoothingConfig, FormatError> {
    let stabilizer_mode = u8_to_stab_mode(r.read_u8()?)?;
    let buffer_averaging = u8_to_buf_avg(r.read_u8()?)?;
    let buffer_preprocessor = u8_to_buf_pre(r.read_u8()?)?;
    let flags = r.read_u8()?;
    let stabilizer_strength = r.read_f32()?;
    let spline_tension = r.read_f32()?;
    let streamline_amount = r.read_f32()?;
    let prediction_ms = r.read_f32()?;
    let buffer_size = r.read_varint_usize(120, "buffer_size")? as u16;
    let buffer_sigma = r.read_f32()?;
    let buffer_deadzone_radius = r.read_f32()?;
    let buffer_drag = r.read_f32()?;
    let buffer_mass = r.read_f32()?;
    Ok(SmoothingConfig {
        stabilizer_mode,
        stabilizer_strength,
        catmull_rom_subdivision: (flags & (1 << 0)) != 0,
        spline_tension,
        adjust_for_zoom: (flags & (1 << 1)) != 0,
        catch_up: (flags & (1 << 2)) != 0,
        catch_up_on_end: (flags & (1 << 3)) != 0,
        streamline_amount,
        prediction_ms,
        buffer_averaging,
        buffer_preprocessor,
        buffer_size,
        buffer_sigma,
        buffer_deadzone_radius,
        buffer_cusp_detection: (flags & (1 << 4)) != 0,
        buffer_drag,
        buffer_mass,
        buffer_finalize_stroke: (flags & (1 << 5)) != 0,
    }
    .sanitized())
}

fn decode_legacy_smoothing_preset(idx: u8) -> Result<SmoothingConfig, FormatError> {
    let def = SmoothingConfig::default();
    match idx {
        0 => Ok(def),
        1 => Ok(SmoothingConfig {
            stabilizer_mode: StabilizerMode::OneEuro,
            stabilizer_strength: 0.28,
            catmull_rom_subdivision: true,
            spline_tension: 0.5,
            adjust_for_zoom: true,
            catch_up: true,
            catch_up_on_end: true,
            streamline_amount: 0.12,
            prediction_ms: 8.0,
            ..def
        }),
        2 => Ok(SmoothingConfig {
            stabilizer_mode: StabilizerMode::PulledString,
            stabilizer_strength: 0.30,
            catmull_rom_subdivision: true,
            spline_tension: 0.45,
            adjust_for_zoom: true,
            catch_up: false,
            catch_up_on_end: true,
            streamline_amount: 0.20,
            prediction_ms: 4.0,
            ..def
        }),
        3 => Ok(SmoothingConfig {
            stabilizer_mode: StabilizerMode::None,
            stabilizer_strength: 0.0,
            catmull_rom_subdivision: false,
            spline_tension: 0.0,
            adjust_for_zoom: true,
            catch_up: false,
            catch_up_on_end: false,
            streamline_amount: 0.0,
            prediction_ms: 0.0,
            ..def
        }),
        _ => Err(FormatError::BinaryCorrupt(format!(
            "unknown stabilization preset index {idx}"
        ))),
    }
}

fn write_pen_entry(out: &mut Vec<u8>, pen: &PenSettings) {
    let pen = pen.sanitized();
    let def = PenSettings::for_kind(pen.kind);
    out.push(pen_kind_to_u8(pen.kind));

    let col = pen.color.sanitized();
    let rgba8 = col.to_rgba8();
    let exact_rgba8 = Color::from_rgba8(rgba8[0], rgba8[1], rgba8[2], rgba8[3]) == col;
    if exact_rgba8 {
        out.push(0);
        out.extend_from_slice(&rgba8);
    } else {
        out.push(1);
        write_f32(out, col.r);
        write_f32(out, col.g);
        write_f32(out, col.b);
        write_f32(out, col.a);
    }

    let mut mask = 0u16;
    if pen.size != def.size {
        mask |= 1 << 0;
    }
    if pen.opacity != def.opacity {
        mask |= 1 << 1;
    }
    if pen.hardness != def.hardness {
        mask |= 1 << 2;
    }
    if pen.pressure_enabled != def.pressure_enabled
        || pen.velocity_pressure_simulation != def.velocity_pressure_simulation
        || pen.pressure_size_min != def.pressure_size_min
        || pen.pressure_opacity_min != def.pressure_opacity_min
    {
        mask |= 1 << 3;
    }
    if pen.tilt_sensitivity != def.tilt_sensitivity
        || pen.nib_flatness != def.nib_flatness
        || pen.nib_angle_deg != def.nib_angle_deg
        || pen.start_taper_px != def.start_taper_px
        || pen.end_taper_px != def.end_taper_px
    {
        mask |= 1 << 4;
    }
    if pen.smoothing != def.smoothing {
        mask |= 1 << 6;
    }
    if pen.pressure_curve != def.pressure_curve {
        mask |= 1 << 7;
    }

    out.extend_from_slice(&mask.to_le_bytes());
    if (mask & (1 << 0)) != 0 {
        write_f32(out, pen.size);
    }
    if (mask & (1 << 1)) != 0 {
        write_f32(out, pen.opacity);
    }
    if (mask & (1 << 2)) != 0 {
        write_f32(out, pen.hardness);
    }
    if (mask & (1 << 3)) != 0 {
        let pflags =
            u8::from(pen.pressure_enabled) | (u8::from(pen.velocity_pressure_simulation) << 1);
        out.push(pflags);
        write_f32(out, pen.pressure_size_min);
        write_f32(out, pen.pressure_opacity_min);
    }
    if (mask & (1 << 4)) != 0 {
        write_f32(out, pen.tilt_sensitivity);
        write_f32(out, pen.nib_flatness);
        write_f32(out, pen.nib_angle_deg);
        write_f32(out, pen.start_taper_px);
        write_f32(out, pen.end_taper_px);
    }
    if (mask & (1 << 6)) != 0 {
        write_smoothing_config(out, &pen.smoothing);
    }
    if (mask & (1 << 7)) != 0 {
        let pts = &pen.pressure_curve.points;
        let count = pts.len().min(MAX_CURVE_POINTS);
        write_varint(out, count as u64);
        for pt in pts.iter().take(count) {
            write_f32(out, pt[0]);
            write_f32(out, pt[1]);
        }
    }
}

fn read_pen_entry(r: &mut Reader<'_>) -> Result<PenSettings, FormatError> {
    let kind = u8_to_pen_kind(r.read_u8()?)?;
    let mut pen = PenSettings::for_kind(kind);

    let color_mode = r.read_u8()?;
    pen.color = match color_mode {
        0 => {
            let b = r.read_bytes(4)?;
            Color::from_rgba8(b[0], b[1], b[2], b[3])
        }
        1 => Color::new(r.read_f32()?, r.read_f32()?, r.read_f32()?, r.read_f32()?),
        other => {
            return Err(FormatError::BinaryCorrupt(format!(
                "unknown pen color encoding {other}"
            )));
        }
    };

    let mask = r.read_u16()?;
    if (mask & (1 << 0)) != 0 {
        pen.size = r.read_f32()?;
    }
    if (mask & (1 << 1)) != 0 {
        pen.opacity = r.read_f32()?;
    }
    if (mask & (1 << 2)) != 0 {
        pen.hardness = r.read_f32()?;
    }
    if (mask & (1 << 3)) != 0 {
        let pflags = r.read_u8()?;
        pen.pressure_enabled = (pflags & (1 << 0)) != 0;
        pen.velocity_pressure_simulation = (pflags & (1 << 1)) != 0;
        pen.pressure_size_min = r.read_f32()?;
        pen.pressure_opacity_min = r.read_f32()?;
    }
    if (mask & (1 << 4)) != 0 {
        pen.tilt_sensitivity = r.read_f32()?;
        pen.nib_flatness = r.read_f32()?;
        pen.nib_angle_deg = r.read_f32()?;
        pen.start_taper_px = r.read_f32()?;
        pen.end_taper_px = r.read_f32()?;
    }
    if (mask & (1 << 5)) != 0 {
        let idx = r.read_u8()?;
        pen.smoothing = decode_legacy_smoothing_preset(idx)?;
    } else if (mask & (1 << 6)) != 0 {
        pen.smoothing = read_smoothing_config(r)?;
    }
    if (mask & (1 << 7)) != 0 {
        let count = r.read_varint_usize(MAX_CURVE_POINTS, "pressure_curve")?;
        let mut pts = Vec::with_capacity(count);
        for _ in 0..count {
            pts.push([r.read_f32()?, r.read_f32()?]);
        }
        pen.pressure_curve = PressureCurve::new(pts);
    }

    Ok(pen.sanitized())
}

fn write_stroke_samples(out: &mut Vec<u8>, samples: &[StrokeSample]) {
    let n = samples.len().min(MAX_POINTS_PER_STROKE);
    write_varint(out, n as u64);
    let q_samples: Vec<QuantizedSample> = samples.iter().take(n).map(|s| s.quantize()).collect();

    let full_p = q_samples.iter().all(|q| q.pressure_q16 == 65_535);
    let const_p = !full_p
        && q_samples.first().is_some_and(|first| {
            q_samples
                .iter()
                .all(|q| q.pressure_q16 == first.pressure_q16)
        });
    let has_tilt = q_samples
        .iter()
        .any(|q| q.tilt_x_cdeg != 0 || q.tilt_y_cdeg != 0);
    let has_rot = q_samples.iter().any(|q| q.rot_cdeg != 0);
    let has_time = q_samples.iter().any(|q| q.time_ms != 0);

    let mut flags = 0u8;
    if full_p {
        flags |= SAMPLE_FLAG_FULL_PRESSURE;
    }
    if const_p {
        flags |= SAMPLE_FLAG_CONST_PRESSURE;
    }
    if has_tilt {
        flags |= SAMPLE_FLAG_HAS_TILT;
    }
    if has_rot {
        flags |= SAMPLE_FLAG_HAS_ROT;
    }
    if has_time {
        flags |= SAMPLE_FLAG_HAS_TIME;
    }
    out.push(flags);

    if const_p && let Some(first) = q_samples.first() {
        out.extend_from_slice(&first.pressure_q16.to_le_bytes());
    }

    let mut prev_x = 0i64;
    let mut prev_y = 0i64;
    let mut prev_p = 65_535i32;
    let mut prev_tx = 0i32;
    let mut prev_ty = 0i32;
    let mut prev_rot = 0i32;
    let mut prev_t = 0i64;

    for q in q_samples {
        write_zigzag(out, q.x_centipx - prev_x);
        prev_x = q.x_centipx;
        write_zigzag(out, q.y_centipx - prev_y);
        prev_y = q.y_centipx;
        if !full_p && !const_p {
            let p = i32::from(q.pressure_q16);
            write_zigzag(out, i64::from(p - prev_p));
            prev_p = p;
        }
        if has_tilt {
            let tx = i32::from(q.tilt_x_cdeg);
            let ty = i32::from(q.tilt_y_cdeg);
            write_zigzag(out, i64::from(tx - prev_tx));
            write_zigzag(out, i64::from(ty - prev_ty));
            prev_tx = tx;
            prev_ty = ty;
        }
        if has_rot {
            let rot = i32::from(q.rot_cdeg);
            write_zigzag(out, i64::from(rot - prev_rot));
            prev_rot = rot;
        }
        if has_time {
            let t = q.time_ms as i64;
            write_zigzag(out, t.saturating_sub(prev_t));
            prev_t = t;
        }
    }
}

fn read_stroke_samples(r: &mut Reader<'_>) -> Result<Vec<StrokeSample>, FormatError> {
    let n = r.read_varint_usize(MAX_POINTS_PER_STROKE, "stroke sample")?;
    let flags = r.read_u8()?;
    let full_p = (flags & SAMPLE_FLAG_FULL_PRESSURE) != 0;
    let const_p = (flags & SAMPLE_FLAG_CONST_PRESSURE) != 0;
    let has_tilt = (flags & SAMPLE_FLAG_HAS_TILT) != 0;
    let has_rot = (flags & SAMPLE_FLAG_HAS_ROT) != 0;
    let has_time = (flags & SAMPLE_FLAG_HAS_TIME) != 0;

    let const_p_val = if const_p { r.read_u16()? } else { 65_535 };

    let mut out = Vec::with_capacity(n.min(4096));
    let mut prev_x = 0i64;
    let mut prev_y = 0i64;
    let mut prev_p = 65_535i32;
    let mut prev_tx = 0i32;
    let mut prev_ty = 0i32;
    let mut prev_rot = 0i32;
    let mut prev_t = 0i64;

    for _ in 0..n {
        prev_x = prev_x
            .checked_add(r.read_zigzag()?)
            .ok_or_else(|| FormatError::BinaryCorrupt("sample x overflow".to_string()))?;
        prev_y = prev_y
            .checked_add(r.read_zigzag()?)
            .ok_or_else(|| FormatError::BinaryCorrupt("sample y overflow".to_string()))?;

        let pressure_q16 = if full_p {
            65_535
        } else if const_p {
            const_p_val
        } else {
            let dp = i32::try_from(r.read_zigzag()?)
                .map_err(|_| FormatError::BinaryCorrupt("pressure delta overflow".to_string()))?;
            prev_p = prev_p.saturating_add(dp).clamp(0, 65_535);
            prev_p as u16
        };

        let (tilt_x_cdeg, tilt_y_cdeg) = if has_tilt {
            let dtx = i32::try_from(r.read_zigzag()?)
                .map_err(|_| FormatError::BinaryCorrupt("tilt x delta overflow".to_string()))?;
            let dty = i32::try_from(r.read_zigzag()?)
                .map_err(|_| FormatError::BinaryCorrupt("tilt y delta overflow".to_string()))?;
            prev_tx = prev_tx.saturating_add(dtx).clamp(-9000, 9000);
            prev_ty = prev_ty.saturating_add(dty).clamp(-9000, 9000);
            (prev_tx as i16, prev_ty as i16)
        } else {
            (0, 0)
        };

        let rot_cdeg = if has_rot {
            let drot = i32::try_from(r.read_zigzag()?)
                .map_err(|_| FormatError::BinaryCorrupt("rotation delta overflow".to_string()))?;
            prev_rot = prev_rot.saturating_add(drot).rem_euclid(36_000);
            prev_rot as u16
        } else {
            0
        };

        let time_ms = if has_time {
            let dt = r.read_zigzag()?;
            prev_t = prev_t.saturating_add(dt).clamp(0, 1_000_000_000_000);
            prev_t as u64
        } else {
            0
        };

        out.push(StrokeSample::from_quantized(QuantizedSample {
            x_centipx: prev_x,
            y_centipx: prev_y,
            pressure_q16,
            tilt_x_cdeg,
            tilt_y_cdeg,
            rot_cdeg,
            time_ms,
        }));
    }

    Ok(out)
}

struct ResolvedPagesRef<'a> {
    pages: &'a [NotebookPage],
    active_idx: usize,
    active_snapshot: NotebookPage,
}

impl<'a> ResolvedPagesRef<'a> {
    fn new(doc: &'a Document) -> Self {
        Self {
            pages: &doc.pages,
            active_idx: doc.active_page_index(),
            active_snapshot: doc.active_page_snapshot(),
        }
    }

    fn len(&self) -> usize {
        if self.pages.is_empty() {
            1
        } else {
            self.pages.len()
        }
    }

    fn iter(&self) -> impl Iterator<Item = &NotebookPage> + '_ {
        let len = self.len();
        (0..len).map(move |idx| {
            if self.pages.is_empty() || idx == self.active_idx {
                &self.active_snapshot
            } else {
                &self.pages[idx]
            }
        })
    }
}

fn collect_pen_palette(
    pages: &ResolvedPagesRef<'_>,
) -> Result<(Vec<PenSettings>, Vec<Vec<usize>>), FormatError> {
    let mut palette: Vec<PenSettings> = Vec::new();
    let mut page_pen_indices: Vec<Vec<usize>> = Vec::with_capacity(pages.len());
    let mut last_raw: Option<(PenSettings, usize)> = None;

    for page in pages.iter() {
        let mut indices = Vec::with_capacity(page.strokes.len());
        for stroke in &page.strokes {
            let idx = if let Some((ref prev_raw, prev_idx)) = last_raw
                && *prev_raw == stroke.pen
            {
                prev_idx
            } else {
                let clean = stroke.pen.sanitized();
                let pos = if let Some(pos) = palette.iter().position(|p| *p == clean) {
                    pos
                } else {
                    if palette.len() >= MAX_PEN_PALETTE {
                        return Err(FormatError::BinaryCorrupt(
                            "document exceeded maximum pen palette entries".to_string(),
                        ));
                    }
                    let pos = palette.len();
                    palette.push(clean);
                    pos
                };
                last_raw = Some((stroke.pen.clone(), pos));
                pos
            };
            indices.push(idx);
        }
        page_pen_indices.push(indices);
    }

    Ok((palette, page_pen_indices))
}

const FAST_UNCOMPRESSED_THRESHOLD_BYTES: usize = 512 * 1024;

fn encode_binary_v2_raw(doc: &Document) -> Result<Vec<u8>, FormatError> {
    let pages = ResolvedPagesRef::new(doc);
    for page in pages.iter() {
        if page.strokes.len() > MAX_STROKES_PER_PAGE {
            return Err(FormatError::PayloadTooLarge {
                limit_bytes: MAX_STROKES_PER_PAGE,
            });
        }
    }
    let (palette, page_pen_indices) = collect_pen_palette(&pages)?;

    let mut raw = Vec::with_capacity(4096);
    write_str(&mut raw, &doc.title);
    write_cover(&mut raw, doc.cover);
    write_varint(&mut raw, doc.active_page_index() as u64);
    write_varint(&mut raw, doc.next_stroke_id);

    write_varint(&mut raw, palette.len() as u64);
    for pen in &palette {
        write_pen_entry(&mut raw, pen);
    }

    write_varint(&mut raw, pages.len() as u64);
    let mut prev_id = 0i64;
    for (page, pen_indices) in pages.iter().zip(&page_pen_indices) {
        write_varint(&mut raw, u64::from(page.width.clamp(64, 8192)));
        write_varint(&mut raw, u64::from(page.height.clamp(64, 8192)));
        raw.push(template_to_u8(page.paper_template));
        raw.push(color_to_u8(page.paper_color));

        write_varint(&mut raw, page.strokes.len() as u64);
        for (stroke, &pen_idx) in page.strokes.iter().zip(pen_indices) {
            let id_signed = stroke.id.0 as i64;
            write_zigzag(&mut raw, id_signed.wrapping_sub(prev_id));
            prev_id = id_signed;
            write_varint(&mut raw, pen_idx as u64);
            write_stroke_samples(&mut raw, &stroke.smoothed_points);
        }
    }
    write_page_extensions(&mut raw, doc, &pages)?;
    Ok(raw)
}

fn wrap_binary_v2_raw(
    raw: &[u8],
    est_cap: usize,
    compression: Compression,
) -> Result<Vec<u8>, FormatError> {
    let mut out = Vec::with_capacity(est_cap);
    out.extend_from_slice(BINARY_MAGIC);
    out.extend_from_slice(&BINARY_VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    let mut encoder = ZlibEncoder::new(out, compression);
    encoder
        .write_all(raw)
        .map_err(|e| FormatError::Compression(e.to_string()))?;
    encoder
        .finish()
        .map_err(|e| FormatError::Compression(e.to_string()))
}

/// Encodes a [`Document`] into a compact zlib-compressed `.pcraft` v2 binary byte vector.
pub fn encode_binary_v2(doc: &Document) -> Result<Vec<u8>, FormatError> {
    encode_binary_v2_with_compression(doc, None)
}

/// Encodes a [`Document`] into a latency-optimized `.pcraft` v2 binary container for local autosave.
///
/// Small detached payloads (`<= 512 KiB`) use valid zlib stored blocks (`Compression::none()`) to
/// avoid UI-thread deflate stalls, while larger payloads use `Compression::fast()`.
pub fn encode_binary_v2_fast(doc: &Document) -> Result<Vec<u8>, FormatError> {
    let raw = encode_binary_v2_raw(doc)?;
    let compression = if raw.len() <= FAST_UNCOMPRESSED_THRESHOLD_BYTES {
        Compression::none()
    } else {
        Compression::fast()
    };
    wrap_binary_v2_raw(&raw, HEADER_LEN + raw.len() + 64, compression)
}

/// Encodes a [`Document`] into a `.pcraft` v2 binary container using an explicit zlib
/// compression preset (`None` chooses automatically based on embedded assets and payload size).
pub fn encode_binary_v2_with_compression(
    doc: &Document,
    compression: Option<Compression>,
) -> Result<Vec<u8>, FormatError> {
    let raw = encode_binary_v2_raw(doc)?;
    let est_cap = if doc.pdf_documents.is_empty() {
        HEADER_LEN + raw.len() / 2
    } else {
        HEADER_LEN + raw.len()
    };

    // Embedded PDFs already hold compressed streams; fast deflate avoids multi-second CPU stalls
    // while standard stroke-only notebooks keep default compression unless overridden.
    let compression = compression.unwrap_or_else(|| {
        if !doc.pdf_documents.is_empty() || raw.len() > 2 * 1024 * 1024 {
            Compression::fast()
        } else {
            Compression::default()
        }
    });
    wrap_binary_v2_raw(&raw, est_cap, compression)
}

/// Decodes a `.pcraft` (or legacy `.ncraft`) v2 binary container into a [`Document`].
pub fn decode_binary_v2(bytes: &[u8]) -> Result<Document, FormatError> {
    if bytes.len() < HEADER_LEN
        || (&bytes[0..4] != BINARY_MAGIC && &bytes[0..4] != LEGACY_BINARY_MAGIC)
    {
        return Err(FormatError::InvalidFormat(
            "not a PCFT binary file".to_string(),
        ));
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    if version != BINARY_VERSION {
        return Err(FormatError::UnsupportedVersion(u32::from(version)));
    }
    let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
    if flags != 0 {
        return Err(FormatError::UnsupportedVersion(u32::from(version)));
    }

    // Bound decompression relative to the input stream (with a 128 MiB baseline) to block
    // zip bombs without restricting large embedded PDF notebooks.
    let max_decompressed = bytes
        .len()
        .saturating_mul(MAX_DECOMPRESSION_RATIO)
        .max(MIN_DECOMPRESSED_BYTES_CAP);
    let mut decoder =
        ZlibDecoder::new(&bytes[HEADER_LEN..]).take((max_decompressed as u64).saturating_add(1));
    let mut raw = Vec::new();
    decoder
        .read_to_end(&mut raw)
        .map_err(|e| FormatError::BinaryCorrupt(format!("zlib decompression failed: {e}")))?;
    if raw.len() > max_decompressed {
        return Err(FormatError::PayloadTooLarge {
            limit_bytes: max_decompressed,
        });
    }

    let mut r = Reader::new(&raw);
    let title = r.read_str()?;
    let cover = read_cover(&mut r)?;
    let current_page = r.read_varint_usize(usize::MAX, "current_page")?;
    let next_stroke_id = r.read_varint()?;

    let pen_count = r.read_varint_usize(MAX_PEN_PALETTE, "pen palette")?;
    let mut palette = Vec::with_capacity(pen_count.min(256));
    for _ in 0..pen_count {
        palette.push(read_pen_entry(&mut r)?);
    }

    let raw_page_count = r.read_varint()?;
    let page_count = usize::try_from(raw_page_count)
        .map_err(|_| FormatError::BinaryCorrupt("page count overflow".to_string()))?;
    // Each serialized page consumes at least 5 bytes (width, height, template, color, stroke_count).
    if page_count > r.remaining() / 5 {
        return Err(FormatError::BinaryCorrupt(format!(
            "page count {page_count} exceeds stream bounds"
        )));
    }
    if page_count == 0 {
        return Err(FormatError::BinaryCorrupt(
            "document must contain at least one page".to_string(),
        ));
    }

    let mut pages = Vec::with_capacity(page_count.min(64));
    let mut prev_id = 0i64;
    for _ in 0..page_count {
        let w = r.read_varint_usize(8192, "page width")? as u32;
        let h = r.read_varint_usize(8192, "page height")? as u32;
        let paper_template = u8_to_template(r.read_u8()?)?;
        let paper_color = u8_to_color(r.read_u8()?)?;

        let stroke_count = r.read_varint_usize(MAX_STROKES_PER_PAGE, "stroke")?;
        let mut strokes = Vec::with_capacity(stroke_count.min(1024));
        for _ in 0..stroke_count {
            let delta = r.read_zigzag()?;
            let id_signed = prev_id.wrapping_add(delta);
            prev_id = id_signed;
            let id = StrokeId(id_signed as u64);

            let pen_idx = r.read_varint_usize(pen_count.saturating_sub(1), "pen index")?;
            let pen = palette.get(pen_idx).cloned().ok_or_else(|| {
                FormatError::BinaryCorrupt(format!("pen index {pen_idx} out of bounds"))
            })?;
            let smoothed = read_stroke_samples(&mut r)?;
            strokes.push(Arc::new(InkStroke::new(id, pen, Vec::new(), smoothed)));
        }
        let mut page = NotebookPage::new(w, h, paper_template, paper_color);
        page.strokes = strokes;
        pages.push(page);
    }
    let ext = read_page_extensions(&mut r, &mut pages)?;

    let first = &pages[0];
    let mut doc = Document::new(first.width, first.height);
    doc.id = ext.id;
    doc.title = sanitize_notebook_title(&title);
    doc.cover = cover;
    doc.custom_cover = ext.custom_cover;
    doc.folder_path = ext.folder_path;
    doc.favorite = ext.favorite;
    doc.tags = ext.tags;
    doc.created_at_ms = ext.created_at_ms;
    doc.updated_at_ms = ext.updated_at_ms;
    doc.meta_updated_at_ms = ext.meta_updated_at_ms;
    doc.next_stroke_id = next_stroke_id.max(1);
    doc.pdf_documents = ext.pdf_documents;
    doc.image_templates = ext.image_templates;
    doc.pages = pages;
    doc.current_page = current_page;
    doc.load_active_from_pages();
    Ok(doc)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn write_str_snaps_truncation_to_utf8_char_boundary() {
        // 3-byte UTF-8 char '本' repeated 21_846 times = 65_538 bytes (> MAX_STRING_BYTES = 65_535).
        // Notice 65_535 IS divisible by 3! So add a 1-byte 'a' prefix so byte 65_535 falls INSIDE '本'.
        let mut long = String::from("a");
        long.push_str(&"本".repeat(21_846));
        assert!(long.len() > MAX_STRING_BYTES);
        assert!(!long.is_char_boundary(MAX_STRING_BYTES));

        let mut doc = Document::default();
        doc.pages[0].texts.push(Arc::new(TextItem {
            text: long,
            ..TextItem::default()
        }));
        doc.load_active_from_pages();

        let encoded = encode_binary_v2(&doc).unwrap();
        let decoded = decode_binary_v2(&encoded).unwrap();
        assert!(decoded.pages[0].texts[0].text.starts_with("a本"));
    }

    #[test]
    fn z_order_and_group_extensions_stay_symmetric_when_page_items_exceed_cap() {
        let mut doc = Document::default();
        for _ in 0..=MAX_PAGE_TEXT_ITEMS {
            doc.pages[0].texts.push(Arc::new(TextItem::default()));
        }
        // Item past MAX_PAGE_TEXT_ITEMS carries non-zero z_order and group_id.
        doc.pages[0].texts[MAX_PAGE_TEXT_ITEMS] = Arc::new(TextItem {
            z_order: 7,
            group_id: 9,
            ..TextItem::default()
        });
        doc.load_active_from_pages();

        let encoded = encode_binary_v2(&doc).unwrap();
        let decoded = decode_binary_v2(&encoded).unwrap();
        assert_eq!(decoded.pages[0].texts.len(), MAX_PAGE_TEXT_ITEMS);
    }

    #[test]
    fn encode_rejects_oversized_images_templates_and_strokes() {
        let mut doc_img = Document::default();
        doc_img.pages[0].images.push(Arc::new(PageImage {
            png_bytes: Arc::new(vec![0u8; MAX_IMAGE_PNG_BYTES + 1]),
            ..PageImage::default()
        }));
        doc_img.load_active_from_pages();
        assert!(matches!(
            encode_binary_v2(&doc_img),
            Err(FormatError::PayloadTooLarge {
                limit_bytes: MAX_IMAGE_PNG_BYTES
            })
        ));

        let mut doc_tpl = Document::default();
        doc_tpl.image_templates.push(EmbeddedImageTemplate {
            name: "Huge".to_string(),
            png_bytes: Arc::new(vec![1u8; MAX_CUSTOM_TEMPLATE_IMAGE_BYTES + 1]),
        });
        assert!(matches!(
            encode_binary_v2(&doc_tpl),
            Err(FormatError::PayloadTooLarge {
                limit_bytes: MAX_CUSTOM_TEMPLATE_IMAGE_BYTES
            })
        ));

        let mut doc_total_tpl = Document::default();
        for i in 0..9 {
            doc_total_tpl.image_templates.push(EmbeddedImageTemplate {
                name: format!("Tpl {i}"),
                png_bytes: Arc::new(vec![2u8; MAX_CUSTOM_TEMPLATE_IMAGE_BYTES]),
            });
        }
        assert!(matches!(
            encode_binary_v2(&doc_total_tpl),
            Err(FormatError::PayloadTooLarge {
                limit_bytes: MAX_DOCUMENT_IMAGE_TEMPLATE_BYTES
            })
        ));

        let mut doc_strokes = Document::default();
        let sample = StrokeSample::from_xy_pressure(10.0, 20.0, 0.5);
        let stroke = Arc::new(InkStroke::new(
            StrokeId(1),
            PenSettings::fountain_pen(),
            vec![sample],
            vec![sample],
        ));
        doc_strokes.pages[0].strokes = vec![stroke; MAX_STROKES_PER_PAGE + 1];
        doc_strokes.load_active_from_pages();
        assert!(matches!(
            encode_binary_v2(&doc_strokes),
            Err(FormatError::PayloadTooLarge {
                limit_bytes: MAX_STROKES_PER_PAGE
            })
        ));
    }

    #[test]
    fn decode_binary_v2_sanitizes_control_chars_and_blank_titles() {
        let doc = Document {
            title: "  \x00Hidden\x07Title\t ".to_string(),
            ..Document::default()
        };
        let encoded = encode_binary_v2(&doc).unwrap();
        let decoded = decode_binary_v2(&encoded).unwrap();
        assert_eq!(decoded.title, "HiddenTitle");
    }

    #[test]
    fn svg_images_roundtrip_v1_json_and_v2_binary_and_enforce_size_limit() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 16"><defs><linearGradient id="g"><stop offset="0%" stop-color="#f00"/></linearGradient></defs><path fill="url(#g)" d="M0 0 H32 V16 Z"/></svg>"##;
        let mut doc = Document::default();
        doc.pages[0].images.push(Arc::new(PageImage {
            x: 24.0,
            y: 36.0,
            width: 128.0,
            height: 64.0,
            svg_bytes: Arc::new(svg.to_vec()),
            ..PageImage::default()
        }));
        doc.load_active_from_pages();

        let encoded = encode_binary_v2(&doc).expect("v2 binary encodes SVG extension");
        let decoded = decode_binary_v2(&encoded).expect("v2 binary decodes SVG extension");
        assert_eq!(decoded.pages[0].images.len(), 1);
        assert_eq!(decoded.pages[0].images[0].svg_bytes.as_slice(), svg);
        assert!(decoded.pages[0].images[0].png_bytes.is_empty());

        let json_str = crate::save_document(&doc).expect("v1 JSON serializes SVG image");
        let json_decoded = crate::load_document(&json_str).expect("v1 JSON deserializes SVG image");
        assert_eq!(json_decoded.pages[0].images.len(), 1);
        assert_eq!(json_decoded.pages[0].images[0].svg_bytes.as_slice(), svg);
        assert!(json_decoded.pages[0].images[0].png_bytes.is_empty());

        let mut huge_doc = Document::default();
        huge_doc.pages[0].images.push(Arc::new(PageImage {
            x: 10.0,
            y: 10.0,
            width: 40.0,
            height: 40.0,
            svg_bytes: Arc::new(vec![b'a'; papercraft_doc::MAX_IMAGE_SVG_BYTES + 1]),
            ..PageImage::default()
        }));
        huge_doc.load_active_from_pages();
        assert!(matches!(
            encode_binary_v2(&huge_doc),
            Err(FormatError::PayloadTooLarge {
                limit_bytes: papercraft_doc::MAX_IMAGE_SVG_BYTES
            })
        ));
    }

    #[test]
    fn highlighter_shapes_roundtrip_v1_json_and_v2_binary() {
        let mut doc = Document::default();
        doc.pages[0].shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Polygon,
            x1: 40.0,
            y1: 50.0,
            x2: 200.0,
            y2: 130.0,
            curve: 6.0,
            color: papercraft_color::Color::from_rgba8(255, 232, 56, 107),
            width: 18.0,
            line_style: ShapeLineStyle::Dashed,
            points: vec![
                papercraft_doc::Point::new(40.0, 50.0),
                papercraft_doc::Point::new(140.0, 50.0),
                papercraft_doc::Point::new(200.0, 130.0),
            ],
            open: true,
            is_highlighter: true,
            z_order: 5,
            ..GeometricShape::default()
        }));
        doc.pages[0].shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: 220.0,
            y1: 60.0,
            x2: 320.0,
            y2: 140.0,
            color: papercraft_color::Color::from_rgba8(255, 232, 56, 107),
            width: 14.0,
            fill_color: Some(papercraft_color::Color::from_rgba8(255, 232, 56, 80)),
            is_highlighter: true,
            z_order: 6,
            ..GeometricShape::default()
        }));
        doc.pages[0].shapes.push(Arc::new(GeometricShape {
            kind: ShapeKind::Rectangle,
            x1: 20.0,
            y1: 20.0,
            x2: 80.0,
            y2: 60.0,
            is_highlighter: false,
            z_order: 1,
            ..GeometricShape::default()
        }));
        doc.load_active_from_pages();

        let bin = encode_binary_v2(&doc).expect("v2 binary encodes highlighter shapes");
        let bin_dec = decode_binary_v2(&bin).expect("v2 binary decodes highlighter shapes");
        let json = crate::save_document(&doc).expect("v1 JSON saves highlighter shapes");
        let json_dec = crate::load_document(&json).expect("v1 JSON loads highlighter shapes");

        for decoded in [&bin_dec, &json_dec] {
            let shapes = &decoded.pages[0].shapes;
            assert_eq!(shapes.len(), 3);
            assert!(shapes[0].is_highlighter);
            assert!(shapes[0].open);
            assert_eq!(shapes[0].points.len(), 3);
            assert!(shapes[1].is_highlighter);
            assert!(shapes[1].fill_color.is_some());
            assert!(!shapes[2].is_highlighter);
        }
    }

    #[test]
    fn math_equations_roundtrip_v1_json_and_v2_binary_without_affecting_non_math_docs() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><path d="M0 0 H40 V20 Z" fill="#1d4ed8"/></svg>"##;
        let math_color = Color::from_rgba8(29, 78, 216, 255);
        let mut doc = Document::default();
        doc.pages[0].images.push(Arc::new(PageImage {
            x: 32.0,
            y: 48.0,
            width: 140.0,
            height: 70.0,
            svg_bytes: Arc::new(svg.to_vec()),
            math: Some(MathEquation {
                latex: r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}".to_string(),
                color: math_color,
                display_mode: false,
            }),
            ..PageImage::default()
        }));
        doc.load_active_from_pages();

        let encoded = encode_binary_v2(&doc).expect("v2 binary encodes math extension");
        let decoded = decode_binary_v2(&encoded).expect("v2 binary decodes math extension");
        let json_str = crate::save_document(&doc).expect("v1 JSON serializes math");
        let json_decoded = crate::load_document(&json_str).expect("v1 JSON deserializes math");

        for round in [&decoded, &json_decoded] {
            assert_eq!(round.pages[0].images.len(), 1);
            let img = &round.pages[0].images[0];
            assert_eq!(img.svg_bytes.as_slice(), svg);
            let math = img.math_equation().expect("math equation preserved");
            assert_eq!(math.latex, r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}");
            assert_eq!(math.color.to_rgba8(), math_color.to_rgba8());
            assert!(!math.display_mode);
        }

        // Documents without math keep existing extension layout without EXT_TAG_IMAGE_MATH.
        let mut plain_doc = Document::default();
        plain_doc.pages[0].images.push(Arc::new(PageImage {
            x: 10.0,
            y: 10.0,
            width: 50.0,
            height: 50.0,
            svg_bytes: Arc::new(svg.to_vec()),
            ..PageImage::default()
        }));
        plain_doc.load_active_from_pages();
        let plain_bin = encode_binary_v2(&plain_doc).expect("plain SVG encodes");
        let plain_dec = decode_binary_v2(&plain_bin).expect("plain SVG decodes");
        assert!(plain_dec.pages[0].images[0].math.is_none());
    }

    #[test]
    fn binary_v2_and_json_roundtrip_sticky_notes_and_omit_tag_when_absent() {
        let mut doc = Document::default();
        let mint = Color::from_hex("#B7F5A6").expect("mint hex");
        let navy = Color::from_hex("#1B2845").expect("navy hex");
        doc.pages[0].texts.push(Arc::new(TextItem {
            text: String::new(),
            x: 48.0,
            y: 64.0,
            size: 18.0,
            angle_degrees: 12.0,
            color: StickyNoteStyle::ideal_ink_color(mint),
            max_width: Some(220.0),
            sticky_note: Some(StickyNoteStyle {
                color: mint,
                min_height: 220.0,
                folded_corner: true,
            }),
            ..TextItem::default()
        }));
        doc.pages[0].texts.push(Arc::new(TextItem {
            text: "Exam checklist".to_string(),
            x: 300.0,
            y: 120.0,
            size: 16.0,
            color: StickyNoteStyle::ideal_ink_color(navy),
            max_width: Some(180.0),
            sticky_note: Some(StickyNoteStyle {
                color: navy,
                min_height: 160.0,
                folded_corner: false,
            }),
            ..TextItem::default()
        }));
        doc.load_active_from_pages();

        let encoded = encode_binary_v2(&doc).expect("v2 binary encodes sticky notes");
        let decoded = decode_binary_v2(&encoded).expect("v2 binary decodes sticky notes");
        let json_str = crate::save_document(&doc).expect("v1 JSON serializes sticky notes");
        let json_decoded =
            crate::load_document(&json_str).expect("v1 JSON deserializes sticky notes");

        for round in [&decoded, &json_decoded] {
            assert_eq!(round.pages[0].texts.len(), 2);
            let blank = &round.pages[0].texts[0];
            assert!(blank.text.is_empty());
            let s0 = blank
                .sticky_note
                .as_ref()
                .expect("blank sticky note preserved");
            assert_eq!(s0.color.to_rgba8(), mint.to_rgba8());
            assert_eq!(s0.min_height, 220.0);
            assert!(s0.folded_corner);
            assert!((blank.angle_degrees - 12.0).abs() < 1e-6);

            let dark = &round.pages[0].texts[1];
            assert_eq!(dark.text, "Exam checklist");
            let s1 = dark
                .sticky_note
                .as_ref()
                .expect("dark sticky note preserved");
            assert_eq!(s1.color.to_rgba8(), navy.to_rgba8());
            assert_eq!(s1.min_height, 160.0);
            assert!(!s1.folded_corner);
        }

        // Plain text documents without sticky notes omit EXT_TAG_TEXT_STICKY_NOTES.
        let mut plain_doc = Document::default();
        plain_doc.pages[0].texts.push(Arc::new(TextItem {
            text: "Plain text only".to_string(),
            x: 20.0,
            y: 30.0,
            ..TextItem::default()
        }));
        plain_doc.load_active_from_pages();
        let plain_bin = encode_binary_v2(&plain_doc).expect("plain text encodes");
        let plain_dec = decode_binary_v2(&plain_bin).expect("plain text decodes");
        assert!(plain_dec.pages[0].texts[0].sticky_note.is_none());
    }

    #[test]
    fn binary_v2_and_json_roundtrip_page_spaces() {
        let mut doc = Document::default();
        let cream = Color::from_hex("#FDF6E7").expect("cream");
        doc.pages[0].height = 1160;
        doc.pages[0].page_spaces.push(PageSpaceBand {
            y: 320.0,
            height: 160.0,
            color: cream,
        });
        doc.load_active_from_pages();

        let encoded = encode_binary_v2(&doc).expect("v2 binary encodes page spaces");
        let decoded = decode_binary_v2(&encoded).expect("v2 binary decodes page spaces");
        let json_str = crate::save_document(&doc).expect("v1 JSON serializes page spaces");
        let json_decoded =
            crate::load_document(&json_str).expect("v1 JSON deserializes page spaces");

        for round in [&decoded, &json_decoded] {
            assert_eq!(round.pages[0].page_spaces.len(), 1);
            let band = &round.pages[0].page_spaces[0];
            assert!((band.y - 320.0).abs() < 1e-6);
            assert!((band.height - 160.0).abs() < 1e-6);
            assert_eq!(band.color.to_rgba8(), cream.to_rgba8());
        }
    }

    #[test]
    fn binary_v2_and_json_roundtrip_system_font_families_and_spans() {
        let mut doc = Document::default();
        let mut item = TextItem {
            text: "Hello Styled World End".to_string(),
            x: 40.0,
            y: 60.0,
            font: TextFont::Sans,
            font_family: Some("Georgia".to_string()),
            ..TextItem::default()
        };
        // Standalone font_family-only span.
        assert!(item.set_span_font_choice(
            6,
            12,
            Some(papercraft_doc::TextFontChoice::System(
                "Consolas".to_string()
            ))
        ));
        // Combined bold + color + font_family span.
        assert!(item.set_span_font_choice(
            13,
            18,
            Some(papercraft_doc::TextFontChoice::System("Impact".to_string()))
        ));
        assert!(item.toggle_span_style(13, 18, papercraft_doc::TextStyleAttr::Bold));
        assert!(item.set_span_color(13, 18, Some(Color::from_rgba8(220, 38, 38, 255))));
        // Built-in Monospace span override inside a system-font box.
        assert!(item.set_span_font_choice(
            19,
            22,
            Some(papercraft_doc::TextFontChoice::BuiltIn(TextFont::Monospace))
        ));
        doc.pages[0].texts.push(Arc::new(item));
        doc.load_active_from_pages();

        let encoded = encode_binary_v2(&doc).expect("v2 binary encodes system font families");
        let decoded = decode_binary_v2(&encoded).expect("v2 binary decodes system font families");
        let json_str = crate::save_document(&doc).expect("v1 JSON encodes system font families");
        let json_decoded =
            crate::load_document(&json_str).expect("v1 JSON decodes system font families");

        for round in [&decoded, &json_decoded] {
            let t = &round.pages[0].texts[0];
            assert_eq!(t.font_family.as_deref(), Some("Georgia"));
            assert_eq!(
                t.effective_font_choice_across(0, 5),
                Some(papercraft_doc::TextFontChoice::System(
                    "Georgia".to_string()
                ))
            );
            assert_eq!(
                t.effective_font_choice_across(6, 12),
                Some(papercraft_doc::TextFontChoice::System(
                    "Consolas".to_string()
                ))
            );
            assert_eq!(
                t.effective_font_choice_across(13, 18),
                Some(papercraft_doc::TextFontChoice::System("Impact".to_string()))
            );
            assert!(
                t.style_active_across(13, 18).0,
                "bold preserved on combined span"
            );
            assert_eq!(
                t.effective_color_across(13, 18),
                Some(Color::from_rgba8(220, 38, 38, 255))
            );
            assert_eq!(
                t.effective_font_choice_across(19, 22),
                Some(papercraft_doc::TextFontChoice::BuiltIn(TextFont::Monospace))
            );
        }

        // Plain built-in document omits EXT_TAG_TEXT_FONT_FAMILIES entirely.
        let mut plain_doc = Document::default();
        plain_doc.pages[0].texts.push(Arc::new(TextItem {
            text: "Plain built-in text".to_string(),
            x: 10.0,
            y: 20.0,
            font: TextFont::Sans,
            ..TextItem::default()
        }));
        plain_doc.load_active_from_pages();
        let plain_bin = encode_binary_v2(&plain_doc).expect("plain encodes");
        let plain_dec = decode_binary_v2(&plain_bin).expect("plain decodes");
        assert_eq!(plain_dec.pages[0].texts[0].font_family, None);
    }
}

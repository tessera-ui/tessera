use std::collections::HashMap;

use skrifa::{
    FontRef,
    instance::NormalizedCoord,
    raw::{TableProvider as _, types::Tag},
};

#[cfg(target_vendor = "apple")]
pub(super) use self::coretext::{AppleOutline, configure_font_context, outline_to_path};

const HVGL_PATH_TAG: Tag = Tag::new(b"TSHV");

const HVGL_TAG: [u8; 4] = *b"hvgl";
const HVPM_TAG: [u8; 4] = *b"hvpm";
const DSIG_TAG: [u8; 4] = *b"DSIG";
const TSHV_TAG: [u8; 4] = *b"TSHV";
const TTCF_TAG: [u8; 4] = *b"ttcf";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CjkRegion {
    Sc,
    Tc,
    Hk,
    Jp,
    Kr,
}

impl CjkRegion {
    fn from_locale(locale: &str) -> Self {
        let mut subtags = locale.split(['-', '_', '.', '@']).filter(|s| !s.is_empty());
        let Some(lang) = subtags.next() else {
            return Self::Sc;
        };
        if lang.eq_ignore_ascii_case("ja") {
            return Self::Jp;
        }
        if lang.eq_ignore_ascii_case("ko") {
            return Self::Kr;
        }
        if !lang.eq_ignore_ascii_case("zh") {
            return Self::Sc;
        }
        let mut is_hant = false;
        for tag in subtags {
            if tag.eq_ignore_ascii_case("hant") {
                is_hant = true;
            } else if tag.eq_ignore_ascii_case("hans") {
                return Self::Sc;
            } else if tag.eq_ignore_ascii_case("hk") || tag.eq_ignore_ascii_case("mo") {
                return Self::Hk;
            } else if tag.eq_ignore_ascii_case("tw") {
                return Self::Tc;
            } else if tag.eq_ignore_ascii_case("cn") || tag.eq_ignore_ascii_case("sg") {
                return Self::Sc;
            }
        }
        if is_hant { Self::Tc } else { Self::Sc }
    }

    const fn region_preference_order(self) -> [Self; 5] {
        match self {
            Self::Sc => [Self::Sc, Self::Tc, Self::Hk, Self::Jp, Self::Kr],
            Self::Tc => [Self::Tc, Self::Hk, Self::Sc, Self::Jp, Self::Kr],
            Self::Hk => [Self::Hk, Self::Tc, Self::Sc, Self::Jp, Self::Kr],
            Self::Jp => [Self::Jp, Self::Sc, Self::Tc, Self::Hk, Self::Kr],
            Self::Kr => [Self::Kr, Self::Sc, Self::Tc, Self::Hk, Self::Jp],
        }
    }
}

#[derive(Clone, Copy)]
struct TableRecord {
    tag: [u8; 4],
    checksum: u32,
    offset: u32,
    length: u32,
}

struct ParsedFace {
    sfnt_version: [u8; 4],
    tables: Vec<TableRecord>,
}

fn read_u16_be(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn read_u32_be(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_tag(data: &[u8], offset: usize) -> Option<[u8; 4]> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn opentype_checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    let mut chunks = data.chunks_exact(4);
    for chunk in &mut chunks {
        sum = sum.wrapping_add(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    let rem = chunks.remainder();
    if !rem.is_empty() {
        let mut last = [0u8; 4];
        last[..rem.len()].copy_from_slice(rem);
        sum = sum.wrapping_add(u32::from_be_bytes(last));
    }
    sum
}

fn collect_face_offsets(data: &[u8]) -> Option<(bool, Vec<usize>)> {
    let magic = read_tag(data, 0)?;
    if magic == TTCF_TAG {
        let num_fonts = read_u32_be(data, 8)? as usize;
        let table_end = 12usize.checked_add(num_fonts.checked_mul(4)?)?;
        if table_end > data.len() || num_fonts == 0 {
            return None;
        }
        let mut offsets = Vec::with_capacity(num_fonts);
        for i in 0..num_fonts {
            let offset = read_u32_be(data, 12 + i * 4)? as usize;
            if offset >= data.len() {
                return None;
            }
            offsets.push(offset);
        }
        Some((true, offsets))
    } else {
        if data.len() < 12 {
            return None;
        }
        Some((false, vec![0]))
    }
}

fn face_has_hvgl(data: &[u8], face_offset: usize) -> bool {
    let Some(num_tables) = read_u16_be(data, face_offset.saturating_add(4)) else {
        return false;
    };
    let records_start = face_offset.saturating_add(12);
    for i in 0..usize::from(num_tables) {
        let Some(rec_offset) = records_start.checked_add(i * 16) else {
            return false;
        };
        if read_tag(data, rec_offset) == Some(HVGL_TAG) {
            return true;
        }
    }
    false
}

fn has_hvgl_table(data: &[u8]) -> bool {
    let Some((_, offsets)) = collect_face_offsets(data) else {
        return false;
    };
    offsets
        .into_iter()
        .any(|offset| face_has_hvgl(data, offset))
}

fn write_table_directory(out: &mut [u8], dir_offset: usize, face: &ParsedFace) -> Option<()> {
    let num_tables = u16::try_from(face.tables.len()).ok()?;
    if num_tables == 0 {
        return None;
    }
    let entry_selector = num_tables.ilog2() as u16;
    let search_range = (1u16 << entry_selector).checked_mul(16)?;
    let range_shift = num_tables.checked_mul(16)?.checked_sub(search_range)?;

    out.get_mut(dir_offset..dir_offset + 4)?
        .copy_from_slice(&face.sfnt_version);
    out.get_mut(dir_offset + 4..dir_offset + 6)?
        .copy_from_slice(&num_tables.to_be_bytes());
    out.get_mut(dir_offset + 6..dir_offset + 8)?
        .copy_from_slice(&search_range.to_be_bytes());
    out.get_mut(dir_offset + 8..dir_offset + 10)?
        .copy_from_slice(&entry_selector.to_be_bytes());
    out.get_mut(dir_offset + 10..dir_offset + 12)?
        .copy_from_slice(&range_shift.to_be_bytes());

    for (i, record) in face.tables.iter().enumerate() {
        let rec_offset = dir_offset + 12 + i * 16;
        out.get_mut(rec_offset..rec_offset + 4)?
            .copy_from_slice(&record.tag);
        out.get_mut(rec_offset + 4..rec_offset + 8)?
            .copy_from_slice(&record.checksum.to_be_bytes());
        out.get_mut(rec_offset + 8..rec_offset + 12)?
            .copy_from_slice(&record.offset.to_be_bytes());
        out.get_mut(rec_offset + 12..rec_offset + 16)?
            .copy_from_slice(&record.length.to_be_bytes());
    }
    Some(())
}

/// Repacks an `sfnt` or `ttcf` containing Apple `hvgl` tables so `fontique`
/// accepts it while keeping shaping tables and face indices intact.
///
/// The original disk path is stored in `HVGL_PATH_TAG` so glyph rasterization
/// can resolve outlines through CoreText on demand.
fn repack_hvgl_font(data: &[u8], source_path: &str) -> Option<Vec<u8>> {
    if source_path.is_empty() || !has_hvgl_table(data) {
        return None;
    }
    let (is_ttc, face_offsets) = collect_face_offsets(data)?;
    let path_bytes = source_path.as_bytes();
    let path_len = u32::try_from(path_bytes.len()).ok()?;
    let path_checksum = opentype_checksum(path_bytes);

    let mut faces = Vec::with_capacity(face_offsets.len());
    for face_offset in face_offsets {
        let sfnt_version = read_tag(data, face_offset)?;
        let num_tables = usize::from(read_u16_be(data, face_offset.checked_add(4)?)?);
        let records_start = face_offset.checked_add(12)?;
        let records_end = records_start.checked_add(num_tables.checked_mul(16)?)?;
        if records_end > data.len() {
            return None;
        }
        let mut tables = Vec::with_capacity(num_tables + 1);
        for i in 0..num_tables {
            let rec_offset = records_start + i * 16;
            let tag = read_tag(data, rec_offset)?;
            if matches!(tag, HVGL_TAG | HVPM_TAG | DSIG_TAG | TSHV_TAG) {
                continue;
            }
            let checksum = read_u32_be(data, rec_offset + 4)?;
            let offset = read_u32_be(data, rec_offset + 8)?;
            let length = read_u32_be(data, rec_offset + 12)?;
            let end = (offset as usize).checked_add(length as usize)?;
            if end > data.len() {
                return None;
            }
            tables.push(TableRecord {
                tag,
                checksum,
                offset,
                length,
            });
        }
        tables.push(TableRecord {
            tag: TSHV_TAG,
            checksum: path_checksum,
            offset: 0,
            length: path_len,
        });
        // `read_fonts` binary-searches table records by 4-byte tag.
        tables.sort_by_key(|record| record.tag);
        faces.push(ParsedFace {
            sfnt_version,
            tables,
        });
    }

    let mut out = Vec::new();
    let mut dir_offsets = Vec::with_capacity(faces.len());
    if is_ttc {
        let header_size = 12usize.checked_add(faces.len().checked_mul(4)?)?;
        out.resize(header_size, 0);
        out[0..4].copy_from_slice(&TTCF_TAG);
        out[4..6].copy_from_slice(&1u16.to_be_bytes());
        out[6..8].copy_from_slice(&0u16.to_be_bytes());
        let num_fonts = u32::try_from(faces.len()).ok()?;
        out[8..12].copy_from_slice(&num_fonts.to_be_bytes());
    }

    for face in &faces {
        let dir_offset = out.len();
        let dir_size = 12usize.checked_add(face.tables.len().checked_mul(16)?)?;
        out.resize(out.len().checked_add(dir_size)?, 0);
        dir_offsets.push(dir_offset);
    }

    if is_ttc {
        for (i, &dir_offset) in dir_offsets.iter().enumerate() {
            let offset_u32 = u32::try_from(dir_offset).ok()?;
            out[12 + i * 4..16 + i * 4].copy_from_slice(&offset_u32.to_be_bytes());
        }
    }

    let path_data_offset = u32::try_from(out.len()).ok()?;
    out.extend_from_slice(path_bytes);
    let pad = (4 - (out.len() % 4)) % 4;
    out.resize(out.len() + pad, 0);

    // Deduplicate identical `(offset, length)` slices so TTC faces share large
    // tables such as `cmap`, `hmtx`, `HVAR`, `GSUB`, and `GPOS`.
    let mut copied_tables: HashMap<(u32, u32), u32> = HashMap::new();
    for face in &mut faces {
        for record in &mut face.tables {
            if record.tag == TSHV_TAG {
                record.offset = path_data_offset;
                continue;
            }
            let key = (record.offset, record.length);
            if let Some(&new_offset) = copied_tables.get(&key) {
                record.offset = new_offset;
                continue;
            }
            let new_offset = u32::try_from(out.len()).ok()?;
            let start = record.offset as usize;
            let end = start.checked_add(record.length as usize)?;
            out.extend_from_slice(data.get(start..end)?);
            let pad = (4 - (out.len() % 4)) % 4;
            out.resize(out.len() + pad, 0);
            copied_tables.insert(key, new_offset);
            record.offset = new_offset;
        }
    }

    for (face, &dir_offset) in faces.iter().zip(dir_offsets.iter()) {
        write_table_directory(&mut out, dir_offset, face)?;
    }

    Some(out)
}

fn invert_avar_coord(font: &FontRef<'_>, axis_index: usize, norm: f64) -> f64 {
    let Ok(avar) = font.avar() else {
        return norm;
    };
    let Some(Ok(segment_map)) = avar.axis_segment_maps().iter().nth(axis_index) else {
        return norm;
    };
    let maps = segment_map.axis_value_maps();
    if maps.len() < 2 {
        return norm;
    }

    let first_from = f64::from(maps[0].from_coordinate().to_f32());
    let first_to = f64::from(maps[0].to_coordinate().to_f32());
    if norm <= first_to {
        return first_from;
    }

    for pair in maps.windows(2) {
        let x0 = f64::from(pair[0].from_coordinate().to_f32());
        let y0 = f64::from(pair[0].to_coordinate().to_f32());
        let x1 = f64::from(pair[1].from_coordinate().to_f32());
        let y1 = f64::from(pair[1].to_coordinate().to_f32());
        if norm <= y1 {
            let span = y1 - y0;
            if span.abs() <= 1e-7 {
                return x0;
            }
            return x0 + ((norm - y0) / span) * (x1 - x0);
        }
    }

    f64::from(maps[maps.len() - 1].from_coordinate().to_f32())
}

fn denormalize_axis_coord(
    font: &FontRef<'_>,
    axis_index: usize,
    norm: NormalizedCoord,
) -> Option<f64> {
    let axis = font.fvar().ok()?.axes().ok()?.get(axis_index)?;
    let min = axis.min_value().to_f64();
    let default = axis.default_value().to_f64();
    let max = axis.max_value().to_f64().max(min);
    let pre_norm = invert_avar_coord(font, axis_index, f64::from(norm.to_f32())).clamp(-1.0, 1.0);
    let user_val = if pre_norm < 0.0 {
        default + pre_norm * (default - min)
    } else {
        default + pre_norm * (max - default)
    };
    Some(user_val.clamp(min, max))
}

#[cfg(target_vendor = "apple")]
mod coretext {
    use std::{
        cell::RefCell,
        collections::{HashMap, HashSet},
        ffi::c_void,
        fs::File,
        num::NonZeroUsize,
        path::{Path, PathBuf},
        ptr::{NonNull, null, null_mut},
        sync::Arc,
    };

    use fontique::{Blob, Collection, FallbackKey, FamilyId, Language, Script, ScriptExt as _};
    use lru::LruCache;
    use memmap2::Mmap;
    use objc2_core_foundation::{
        CFArray, CFDictionary, CFNumber, CFRange, CFRetained, CFString, CFType, CFURL,
        CFURLPathStyle, CGFloat, kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks,
    };
    use objc2_core_graphics::{CGPath, CGPathElement, CGPathElementType};
    use objc2_core_text::{
        CTFont, CTFontDescriptor, CTFontManagerCreateFontDescriptorsFromURL, CTFontUIFontType,
        kCTFontNameAttribute, kCTFontURLAttribute, kCTFontVariationAttribute,
    };
    use parley::{FontContext, FontData};
    use skrifa::{
        FontRef, GlyphId,
        instance::NormalizedCoord,
        raw::{FileRef, TableProvider as _, types::NameId},
    };
    use tiny_skia::{Path as SkiaPath, PathBuilder};

    use super::{
        CjkRegion, HVGL_PATH_TAG, denormalize_axis_coord, has_hvgl_table, repack_hvgl_font,
    };

    const SYSTEM_PINGFANG_PATHS: &[&str] = &[
        "/System/Library/Fonts/Core/PingFangUI.ttc",
        "/System/Library/Fonts/LanguageSupport/PingFang.ttc",
        "/System/Library/Fonts/PingFang.ttc",
    ];

    const BASE_DESCRIPTOR_CAPACITY: NonZeroUsize = match NonZeroUsize::new(32) {
        Some(value) => value,
        None => panic!("base descriptor cache capacity must be non-zero"),
    };
    const SIZED_FONT_CAPACITY: NonZeroUsize = match NonZeroUsize::new(64) {
        Some(value) => value,
        None => panic!("sized font cache capacity must be non-zero"),
    };

    pub enum AppleOutline {
        NotHvgl,
        Empty,
        Path(SkiaPath),
    }

    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    struct CtFontCacheKey {
        font_id: u64,
        font_index: u32,
        size_bits: u32,
        coords_hash: u64,
    }

    thread_local! {
        static BASE_DESCRIPTORS: RefCell<LruCache<(u64, u32), Option<CFRetained<CTFontDescriptor>>>> =
            RefCell::new(LruCache::new(BASE_DESCRIPTOR_CAPACITY));
        static SIZED_FONTS: RefCell<LruCache<CtFontCacheKey, CFRetained<CTFont>>> =
            RefCell::new(LruCache::new(SIZED_FONT_CAPACITY));
    }

    struct DiscoveredFont {
        path: Option<PathBuf>,
        post_script_name: String,
        family_name: String,
    }

    struct RegisteredNameIndex {
        ps_to_family: HashMap<String, FamilyId>,
        name_to_family: HashMap<String, FamilyId>,
    }

    impl RegisteredNameIndex {
        fn new() -> Self {
            Self {
                ps_to_family: HashMap::new(),
                name_to_family: HashMap::new(),
            }
        }

        fn record_font_names(&mut self, font: &FontRef<'_>, family_id: FamilyId) {
            let Ok(name_table) = font.name() else {
                return;
            };
            let string_data = name_table.string_data();
            for record in name_table.name_record() {
                let name_id = record.name_id();
                if !matches!(
                    name_id,
                    NameId::POSTSCRIPT_NAME | NameId::TYPOGRAPHIC_FAMILY_NAME | NameId::FAMILY_NAME
                ) {
                    continue;
                }
                let Ok(value) = record.string(string_data) else {
                    continue;
                };
                let value: String = value.chars().collect();
                if value.is_empty() {
                    continue;
                }
                if name_id == NameId::POSTSCRIPT_NAME {
                    self.ps_to_family.entry(value).or_insert(family_id);
                } else {
                    self.name_to_family.entry(value).or_insert(family_id);
                }
            }
        }

        fn resolve(
            &self,
            collection: &mut Collection,
            discovered: &DiscoveredFont,
        ) -> Option<FamilyId> {
            self.ps_to_family
                .get(&discovered.post_script_name)
                .copied()
                .or_else(|| self.name_to_family.get(&discovered.family_name).copied())
                .or_else(|| collection.family_id(&discovered.family_name))
        }

        fn resolve_candidates(
            &self,
            collection: &mut Collection,
            candidates: &[&str],
        ) -> Option<FamilyId> {
            for name in candidates {
                if let Some(&id) = self.name_to_family.get(*name) {
                    return Some(id);
                }
                if let Some(id) = collection.family_id(name) {
                    return Some(id);
                }
            }
            None
        }
    }

    fn create_base_font() -> CFRetained<CTFont> {
        // SAFETY: CoreText UI font creation with `size = 0.0` uses the system default size.
        if let Some(font) =
            unsafe { CTFont::new_ui_font_for_language(CTFontUIFontType::System, 0.0, None) }
        {
            return font;
        }
        // SAFETY: An empty dictionary with null arrays creates a default descriptor.
        unsafe {
            let attrs = CFDictionary::new(None, null_mut(), null_mut(), 0, null(), null())
                .expect("failed to create empty CFDictionary");
            let desc = CTFontDescriptor::with_attributes(&attrs);
            CTFont::with_font_descriptor(&desc, 0.0, null())
        }
    }

    fn probe_fallback(base_font: &CTFont, text: &str, locale: Option<&str>) -> DiscoveredFont {
        let text_cf = CFString::from_str(text);
        let range = CFRange {
            location: 0,
            length: text_cf.length(),
        };
        let locale_cf = locale.map(CFString::from_str);
        // SAFETY: `range` covers the entire `text_cf` UTF-16 length.
        let ct_font = unsafe {
            if let Some(locale_cf) = locale_cf.as_deref() {
                CTFont::for_string_with_language(base_font, &text_cf, range, Some(locale_cf))
            } else {
                CTFont::for_string(base_font, &text_cf, range)
            }
        };
        let post_script_name = unsafe { ct_font.post_script_name() }.to_string();
        let family_name = unsafe { ct_font.family_name() }.to_string();
        let path = font_path_for_ct_font(&ct_font);
        DiscoveredFont {
            path,
            post_script_name,
            family_name,
        }
    }

    fn font_path_for_ct_font(ct_font: &CTFont) -> Option<PathBuf> {
        let descriptor = unsafe { ct_font.font_descriptor() };
        let url_cf: CFRetained<CFType> = unsafe { descriptor.attribute(kCTFontURLAttribute)? };
        let url: CFRetained<CFURL> = url_cf.downcast::<CFURL>().ok()?;
        let path_cf = url.file_system_path(CFURLPathStyle::CFURLPOSIXPathStyle)?;
        let path = PathBuf::from(path_cf.to_string());
        path.exists().then_some(path)
    }

    fn english_or_first_name(font: &FontRef<'_>, name_id: NameId) -> Option<String> {
        let name_table = font.name().ok()?;
        let string_data = name_table.string_data();
        let mut best_rank = -1;
        let mut best_record = None;
        for (i, record) in name_table
            .name_record()
            .iter()
            .enumerate()
            .filter(|(_, rec)| rec.name_id() == name_id)
        {
            let rank = match (i, record.language_id()) {
                (_, 0x0409) => {
                    best_record = Some(record);
                    break;
                }
                (_, 0) => 2,
                (0, _) => 1,
                _ => continue,
            };
            if rank > best_rank {
                best_rank = rank;
                best_record = Some(record);
            }
        }
        let value = best_record?.string(string_data).ok()?;
        let value: String = value.chars().collect();
        (!value.is_empty()).then_some(value)
    }

    fn register_path(
        collection: &mut Collection,
        path: &Path,
        force_load_non_hvgl: bool,
        index: &mut RegisteredNameIndex,
    ) {
        let Ok(file) = File::open(path) else {
            return;
        };
        // SAFETY: System font files are treated as immutable read-only mappings.
        let Ok(mmap) = (unsafe { Mmap::map(&file) }) else {
            return;
        };
        if has_hvgl_table(&mmap) {
            let Some(path_str) = path.to_str() else {
                return;
            };
            let Some(repacked) = repack_hvgl_font(&mmap, path_str) else {
                return;
            };
            let arc = Arc::new(repacked);
            let blob_arc: Arc<Vec<u8>> = Arc::clone(&arc);
            let registered = collection.register_fonts(Blob::new(blob_arc), None);
            for (family_id, fonts) in registered {
                for font_info in fonts {
                    if let Ok(font) = FontRef::from_index(&arc, font_info.index()) {
                        index.record_font_names(&font, family_id);
                    }
                }
            }
            return;
        }
        if !force_load_non_hvgl {
            return;
        }
        collection.load_fonts_from_paths([path]);
        let Ok(file_ref) = FileRef::new(&mmap) else {
            return;
        };
        let mut record_face = |font: FontRef<'_>| {
            let family_name = english_or_first_name(&font, NameId::TYPOGRAPHIC_FAMILY_NAME)
                .or_else(|| english_or_first_name(&font, NameId::FAMILY_NAME));
            if let Some(family_name) = family_name
                && let Some(family_id) = collection.family_id(&family_name)
            {
                index.record_font_names(&font, family_id);
            }
        };
        match file_ref {
            FileRef::Font(font) => record_face(font),
            FileRef::Collection(fonts) => {
                for i in 0..fonts.len() {
                    if let Ok(font) = fonts.get(i) {
                        record_face(font);
                    }
                }
            }
        }
    }

    fn push_unique(target: &mut Vec<FamilyId>, id: FamilyId) {
        if !target.contains(&id) {
            target.push(id);
        }
    }

    fn region_candidates(region: CjkRegion) -> &'static [&'static str] {
        match region {
            CjkRegion::Sc => &[".PingFang UI SC", "PingFang SC", "Heiti SC"],
            CjkRegion::Tc => &[".PingFang UI TC", "PingFang TC", "Heiti TC"],
            CjkRegion::Hk => &[
                ".PingFang UI HK",
                "PingFang HK",
                ".PingFang UI TC",
                "PingFang TC",
            ],
            CjkRegion::Jp => &[
                ".Hiragino Kaku Gothic Interface",
                "Hiragino Sans",
                "PingFang SC",
            ],
            CjkRegion::Kr => &[
                ".Apple SD Gothic NeoI",
                "Apple SD Gothic Neo",
                "PingFang SC",
            ],
        }
    }

    fn ordered_region_families(
        primary: CjkRegion,
        region_ids: &[Option<FamilyId>; 5],
    ) -> Vec<FamilyId> {
        let mut ids = Vec::with_capacity(5);
        for region in primary.region_preference_order() {
            if let Some(id) = region_ids[region as usize] {
                push_unique(&mut ids, id);
            }
        }
        ids
    }

    pub fn configure_font_context(font_cx: &mut FontContext, locale: &str) {
        let base_font = create_base_font();
        let region_probes: [(CjkRegion, &str, &str); 5] = [
            (CjkRegion::Sc, "zh-Hans", "中"),
            (CjkRegion::Tc, "zh-Hant", "中"),
            (CjkRegion::Hk, "zh-HK", "中"),
            (CjkRegion::Jp, "ja", "漢"),
            (CjkRegion::Kr, "ko", "한"),
        ];
        let mut probed_regions = Vec::with_capacity(region_probes.len());
        for (region, lang, sample) in region_probes {
            probed_regions.push((region, probe_fallback(&base_font, sample, Some(lang))));
        }

        let explicit_scripts: [(Script, Option<&str>, &str); 5] = [
            (Script::from_bytes(*b"Hira"), Some("ja"), "あ"),
            (Script::from_bytes(*b"Kana"), Some("ja"), "ア"),
            (Script::from_bytes(*b"Hang"), Some("ko"), "한"),
            (Script::from_bytes(*b"Bopo"), Some("zh-Hant"), "ㄅ"),
            (Script::from_bytes(*b"Zyyy"), Some(locale), "，。！？"),
        ];
        let mut probed_explicit = Vec::with_capacity(explicit_scripts.len());
        for (script, lang, sample) in explicit_scripts {
            probed_explicit.push((script, probe_fallback(&base_font, sample, lang)));
        }

        let mut probed_scripts = Vec::new();
        for (script, sample) in Script::all_samples() {
            probed_scripts.push((*script, probe_fallback(&base_font, sample, None)));
        }

        let mut seen_paths = HashSet::new();
        let mut paths_to_register: Vec<(PathBuf, bool)> = Vec::new();
        let mut queue_path = |path: PathBuf, force_load_non_hvgl: bool| {
            if seen_paths.insert(path.clone()) {
                paths_to_register.push((path, force_load_non_hvgl));
            }
        };

        for (_, discovered) in &probed_regions {
            if let Some(path) = &discovered.path {
                let missing = font_cx
                    .collection
                    .family_id(&discovered.family_name)
                    .is_none();
                queue_path(path.clone(), missing);
            }
        }
        for (_, discovered) in &probed_explicit {
            if let Some(path) = &discovered.path {
                let missing = font_cx
                    .collection
                    .family_id(&discovered.family_name)
                    .is_none();
                queue_path(path.clone(), missing);
            }
        }
        for (_, discovered) in &probed_scripts {
            if let Some(path) = &discovered.path {
                let missing = font_cx
                    .collection
                    .family_id(&discovered.family_name)
                    .is_none();
                queue_path(path.clone(), missing);
            }
        }
        for raw_path in SYSTEM_PINGFANG_PATHS {
            let path = PathBuf::from(raw_path);
            if path.exists() {
                queue_path(path, false);
            }
        }

        let mut index = RegisteredNameIndex::new();
        for (path, force_load_non_hvgl) in paths_to_register {
            register_path(
                &mut font_cx.collection,
                &path,
                force_load_non_hvgl,
                &mut index,
            );
        }

        let mut region_ids = [None; 5];
        for (region, discovered) in &probed_regions {
            let id = index
                .resolve(&mut font_cx.collection, discovered)
                .or_else(|| {
                    index.resolve_candidates(&mut font_cx.collection, region_candidates(*region))
                });
            region_ids[*region as usize] = id;
        }
        for region in [
            CjkRegion::Sc,
            CjkRegion::Tc,
            CjkRegion::Hk,
            CjkRegion::Jp,
            CjkRegion::Kr,
        ] {
            if region_ids[region as usize].is_none() {
                region_ids[region as usize] =
                    index.resolve_candidates(&mut font_cx.collection, region_candidates(region));
            }
        }

        let locale_region = CjkRegion::from_locale(locale);
        let default_hani_ids = ordered_region_families(locale_region, &region_ids);
        if !default_hani_ids.is_empty() {
            let hani = Script::from_bytes(*b"Hani");
            let hans = Script::from_bytes(*b"Hans");
            let hant = Script::from_bytes(*b"Hant");
            let zyyy = Script::from_bytes(*b"Zyyy");

            font_cx.collection.set_fallbacks(
                FallbackKey::new(hani, None),
                default_hani_ids.iter().copied(),
            );
            let hans_ids = ordered_region_families(CjkRegion::Sc, &region_ids);
            if !hans_ids.is_empty() {
                font_cx
                    .collection
                    .set_fallbacks(FallbackKey::new(hans, None), hans_ids.into_iter());
            }
            let hant_ids = ordered_region_families(CjkRegion::Tc, &region_ids);
            if !hant_ids.is_empty() {
                font_cx
                    .collection
                    .set_fallbacks(FallbackKey::new(hant, None), hant_ids.into_iter());
            }

            let language_fallbacks: [(&str, CjkRegion); 11] = [
                ("zh-Hans", CjkRegion::Sc),
                ("zh-CN", CjkRegion::Sc),
                ("zh-SG", CjkRegion::Sc),
                ("zh-Hant", CjkRegion::Tc),
                ("zh-TW", CjkRegion::Tc),
                ("zh-HK", CjkRegion::Hk),
                ("zh-MO", CjkRegion::Hk),
                ("ja", CjkRegion::Jp),
                ("ja-JP", CjkRegion::Jp),
                ("ko", CjkRegion::Kr),
                ("ko-KR", CjkRegion::Kr),
            ];
            for (tag, region) in language_fallbacks {
                let ids = ordered_region_families(region, &region_ids);
                if !ids.is_empty()
                    && let Ok(lang) = Language::parse(tag)
                {
                    font_cx
                        .collection
                        .set_fallbacks(FallbackKey::new(hani, Some(&lang)), ids.into_iter());
                }
            }

            font_cx.collection.append_fallbacks(
                FallbackKey::new(zyyy, None),
                default_hani_ids.iter().copied(),
            );
        }

        for (script, discovered) in &probed_explicit {
            if let Some(id) = index
                .ps_to_family
                .get(&discovered.post_script_name)
                .copied()
                .or_else(|| index.name_to_family.get(&discovered.family_name).copied())
            {
                if *script == Script::from_bytes(*b"Zyyy") {
                    font_cx
                        .collection
                        .append_fallbacks(FallbackKey::new(*script, None), std::iter::once(id));
                } else {
                    font_cx
                        .collection
                        .set_fallbacks(FallbackKey::new(*script, None), std::iter::once(id));
                }
            }
        }

        for (script, discovered) in &probed_scripts {
            if let Some(id) = index
                .ps_to_family
                .get(&discovered.post_script_name)
                .copied()
                .or_else(|| index.name_to_family.get(&discovered.family_name).copied())
            {
                font_cx
                    .collection
                    .append_fallbacks(FallbackKey::new(*script, None), std::iter::once(id));
            }
        }
    }

    fn face_post_script_name(font: &FontRef<'_>) -> Option<String> {
        english_or_first_name(font, NameId::POSTSCRIPT_NAME)
    }

    fn descriptor_post_script_name(descriptor: &CTFontDescriptor) -> Option<String> {
        let name_cf: CFRetained<CFType> = unsafe { descriptor.attribute(kCTFontNameAttribute)? };
        let name_str: CFRetained<CFString> = name_cf.downcast::<CFString>().ok()?;
        Some(name_str.to_string())
    }

    fn load_base_descriptor(
        path_str: &str,
        font: &FontRef<'_>,
        font_index: u32,
    ) -> Option<CFRetained<CTFontDescriptor>> {
        let url = CFURL::from_file_path(path_str).or_else(|| {
            let path_cf = CFString::from_str(path_str);
            CFURL::with_file_system_path(
                None,
                Some(&path_cf),
                CFURLPathStyle::CFURLPOSIXPathStyle,
                false,
            )
        })?;
        let raw_descriptors = unsafe { CTFontManagerCreateFontDescriptorsFromURL(&url)? };
        // SAFETY: `CTFontManagerCreateFontDescriptorsFromURL` returns an array of `CTFontDescriptor`.
        let descriptors: CFRetained<CFArray<CTFontDescriptor>> =
            unsafe { CFRetained::cast_unchecked(raw_descriptors) };
        if descriptors.is_empty() {
            return None;
        }
        if let Some(target_ps) = face_post_script_name(font) {
            for i in 0..descriptors.len() {
                if let Some(descriptor) = descriptors.get(i)
                    && descriptor_post_script_name(&descriptor).as_deref()
                        == Some(target_ps.as_str())
                {
                    return Some(descriptor);
                }
            }
        }
        let idx = usize::try_from(font_index).ok()?;
        descriptors.get(idx)
    }

    fn variation_only_descriptor(
        variations: &[(u32, f64)],
    ) -> Option<CFRetained<CTFontDescriptor>> {
        if variations.is_empty() {
            return None;
        }
        let axis_keys: Vec<CFRetained<CFNumber>> = variations
            .iter()
            .map(|&(axis_tag, _)| CFNumber::new_i64(i64::from(axis_tag)))
            .collect();
        let axis_vals: Vec<CFRetained<CFNumber>> = variations
            .iter()
            .map(|&(_, value)| CFNumber::new_f64(value))
            .collect();
        let mut key_ptrs: Vec<*const c_void> = axis_keys
            .iter()
            .map(|k| CFRetained::as_ptr(k).as_ptr().cast_const().cast())
            .collect();
        let mut val_ptrs: Vec<*const c_void> = axis_vals
            .iter()
            .map(|v| CFRetained::as_ptr(v).as_ptr().cast_const().cast())
            .collect();
        // SAFETY: Key/value pointer slices stay valid for the call and are retained by CoreFoundation.
        let var_dict = unsafe {
            CFDictionary::new(
                None,
                key_ptrs.as_mut_ptr(),
                val_ptrs.as_mut_ptr(),
                variations.len() as isize,
                &kCFTypeDictionaryKeyCallBacks,
                &kCFTypeDictionaryValueCallBacks,
            )?
        };
        let mut attr_keys: [*const c_void; 1] =
            [unsafe { std::ptr::from_ref(kCTFontVariationAttribute) }.cast()];
        let mut attr_vals: [*const c_void; 1] = [CFRetained::as_ptr(&var_dict).as_ptr().cast()];
        // SAFETY: Single attribute entry uses standard CFType retain/release callbacks.
        let attrs = unsafe {
            CFDictionary::new(
                None,
                attr_keys.as_mut_ptr(),
                attr_vals.as_mut_ptr(),
                1,
                &kCFTypeDictionaryKeyCallBacks,
                &kCFTypeDictionaryValueCallBacks,
            )?
        };
        // SAFETY: `attrs` contains only `kCTFontVariationAttribute -> CFDictionary`.
        Some(unsafe { CTFontDescriptor::with_attributes(&attrs) })
    }

    fn resolve_sized_ct_font(
        font_data: &FontData,
        font: &FontRef<'_>,
        path_str: &str,
        font_size: f32,
        normalized_coords: &[NormalizedCoord],
        coords_hash: u64,
    ) -> Option<CFRetained<CTFont>> {
        let key = CtFontCacheKey {
            font_id: font_data.data.id(),
            font_index: font_data.index,
            size_bits: font_size.to_bits(),
            coords_hash,
        };
        if let Some(cached) = SIZED_FONTS.with(|cache| cache.borrow_mut().get(&key).cloned()) {
            return Some(cached);
        }

        let base_key = (font_data.data.id(), font_data.index);
        let base_desc = BASE_DESCRIPTORS.with(|cache| {
            let mut cache = cache.borrow_mut();
            if let Some(entry) = cache.get(&base_key) {
                return entry.clone();
            }
            let loaded = load_base_descriptor(path_str, font, font_data.index);
            cache.put(base_key, loaded.clone());
            loaded
        })?;

        let size = f64::from(font_size) as CGFloat;
        let mut variations = Vec::new();
        if !normalized_coords.is_empty()
            && let Ok(fvar) = font.fvar()
            && let Ok(axes) = fvar.axes()
        {
            for (axis_index, (axis, &coord)) in
                axes.iter().zip(normalized_coords.iter()).enumerate()
            {
                if let Some(user_val) = denormalize_axis_coord(font, axis_index, coord) {
                    let axis_id = u32::from_be_bytes(axis.axis_tag().to_be_bytes());
                    variations.push((axis_id, user_val));
                }
            }
        }

        let ct_font = if variations.is_empty() {
            unsafe { CTFont::with_font_descriptor(&base_desc, size, null()) }
        } else {
            let mut desc = base_desc.clone();
            for &(axis_id, user_val) in &variations {
                let axis_cf = CFNumber::new_i64(i64::from(axis_id));
                desc = unsafe { desc.copy_with_variation(&axis_cf, user_val as CGFloat) };
            }
            let candidate = unsafe { CTFont::with_font_descriptor(&desc, size, null()) };
            let expected_glyphs = font
                .maxp()
                .map(|maxp| usize::from(maxp.num_glyphs()))
                .unwrap_or(0);
            let actual_glyphs = unsafe { candidate.glyph_count() }.max(0) as usize;
            // Dot-prefixed UI fonts can fall back to the default system font when
            // matched via a mutated descriptor; apply variations on a live copy instead.
            if expected_glyphs > 0 && actual_glyphs != expected_glyphs {
                let base_ct = unsafe { CTFont::with_font_descriptor(&base_desc, size, null()) };
                if let Some(var_desc) = variation_only_descriptor(&variations) {
                    unsafe { base_ct.copy_with_attributes(size, null(), Some(&var_desc)) }
                } else {
                    base_ct
                }
            } else {
                candidate
            }
        };

        SIZED_FONTS.with(|cache| {
            cache.borrow_mut().put(key, ct_font.clone());
        });
        Some(ct_font)
    }

    unsafe extern "C-unwind" fn cg_path_applier(
        info: *mut c_void,
        element: NonNull<CGPathElement>,
    ) {
        // SAFETY: `info` points to the stack-local `PathBuilder` passed to `CGPath::apply`,
        // and `element` is provided valid for the duration of this callback by CoreGraphics.
        let builder = unsafe { &mut *info.cast::<PathBuilder>() };
        let element = unsafe { element.as_ref() };
        let points = element.points.as_ptr();
        match element.r#type {
            CGPathElementType::MoveToPoint => {
                let p0 = unsafe { *points };
                builder.move_to(p0.x as f32, p0.y as f32);
            }
            CGPathElementType::AddLineToPoint => {
                let p0 = unsafe { *points };
                builder.line_to(p0.x as f32, p0.y as f32);
            }
            CGPathElementType::AddQuadCurveToPoint => {
                let p0 = unsafe { *points };
                let p1 = unsafe { *points.add(1) };
                builder.quad_to(p0.x as f32, p0.y as f32, p1.x as f32, p1.y as f32);
            }
            CGPathElementType::AddCurveToPoint => {
                let p0 = unsafe { *points };
                let p1 = unsafe { *points.add(1) };
                let p2 = unsafe { *points.add(2) };
                builder.cubic_to(
                    p0.x as f32,
                    p0.y as f32,
                    p1.x as f32,
                    p1.y as f32,
                    p2.x as f32,
                    p2.y as f32,
                );
            }
            CGPathElementType::CloseSubpath => {
                builder.close();
            }
            _ => {}
        }
    }

    pub fn outline_to_path(
        font_data: &FontData,
        font: &FontRef<'_>,
        glyph_id: GlyphId,
        font_size: f32,
        normalized_coords: &[NormalizedCoord],
        coords_hash: u64,
    ) -> AppleOutline {
        let Some(path_data) = font.table_data(HVGL_PATH_TAG) else {
            return AppleOutline::NotHvgl;
        };
        let Ok(path_str) = std::str::from_utf8(path_data.as_bytes()) else {
            return AppleOutline::Empty;
        };
        let Ok(cg_glyph) = u16::try_from(glyph_id.to_u32()) else {
            return AppleOutline::Empty;
        };
        let Some(ct_font) = resolve_sized_ct_font(
            font_data,
            font,
            path_str,
            font_size,
            normalized_coords,
            coords_hash,
        ) else {
            return AppleOutline::Empty;
        };
        let Some(cg_path) = (unsafe { ct_font.path_for_glyph(cg_glyph, null()) }) else {
            return AppleOutline::Empty;
        };
        let mut builder = PathBuilder::new();
        // SAFETY: `builder` outlives `CGPath::apply` and is exclusively borrowed inside the callback.
        unsafe {
            CGPath::apply(
                Some(&cg_path),
                (&raw mut builder).cast(),
                Some(cg_path_applier),
            );
        }
        builder
            .finish()
            .map_or(AppleOutline::Empty, AppleOutline::Path)
    }
}

#[cfg(test)]
mod tests {
    use fontique::{Blob, Collection, CollectionOptions};
    use skrifa::{FontRef, GlyphId, MetadataProvider as _};

    use super::{
        CjkRegion, HVGL_PATH_TAG, denormalize_axis_coord, has_hvgl_table, opentype_checksum,
        repack_hvgl_font,
    };

    fn fixed_16_16(value: f64) -> [u8; 4] {
        ((value * 65536.0).round() as i32).to_be_bytes()
    }

    fn f2dot14(value: f64) -> [u8; 2] {
        ((value * 16384.0).round() as i16).to_be_bytes()
    }

    fn build_sfnt(mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
        tables.sort_by_key(|(tag, _)| *tag);
        let num_tables = tables.len() as u16;
        let entry_selector = num_tables.ilog2() as u16;
        let search_range = (1u16 << entry_selector) * 16;
        let range_shift = num_tables * 16 - search_range;

        let mut out = Vec::new();
        out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
        out.extend_from_slice(&num_tables.to_be_bytes());
        out.extend_from_slice(&search_range.to_be_bytes());
        out.extend_from_slice(&entry_selector.to_be_bytes());
        out.extend_from_slice(&range_shift.to_be_bytes());
        out.resize(12 + tables.len() * 16, 0);

        for (i, (tag, data)) in tables.iter().enumerate() {
            let offset = out.len() as u32;
            let len = data.len() as u32;
            let checksum = opentype_checksum(data);
            out.extend_from_slice(data);
            let pad = (4 - (out.len() % 4)) % 4;
            out.resize(out.len() + pad, 0);

            let rec = 12 + i * 16;
            out[rec..rec + 4].copy_from_slice(tag);
            out[rec + 4..rec + 8].copy_from_slice(&checksum.to_be_bytes());
            out[rec + 8..rec + 12].copy_from_slice(&offset.to_be_bytes());
            out[rec + 12..rec + 16].copy_from_slice(&len.to_be_bytes());
        }
        out
    }

    fn build_ttc(faces: Vec<Vec<([u8; 4], Vec<u8>)>>) -> Vec<u8> {
        let mut parsed_faces: Vec<Vec<([u8; 4], Vec<u8>)>> = faces
            .into_iter()
            .map(|mut tables| {
                tables.sort_by_key(|(tag, _)| *tag);
                tables
            })
            .collect();

        let mut out = Vec::new();
        out.extend_from_slice(b"ttcf");
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&(parsed_faces.len() as u32).to_be_bytes());
        out.resize(12 + parsed_faces.len() * 4, 0);

        let mut dir_offsets = Vec::new();
        for tables in &parsed_faces {
            let dir_offset = out.len();
            dir_offsets.push(dir_offset);
            let num_tables = tables.len() as u16;
            let entry_selector = num_tables.ilog2() as u16;
            let search_range = (1u16 << entry_selector) * 16;
            let range_shift = num_tables * 16 - search_range;
            out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
            out.extend_from_slice(&num_tables.to_be_bytes());
            out.extend_from_slice(&search_range.to_be_bytes());
            out.extend_from_slice(&entry_selector.to_be_bytes());
            out.extend_from_slice(&range_shift.to_be_bytes());
            out.resize(out.len() + tables.len() * 16, 0);
        }

        for (i, &dir_offset) in dir_offsets.iter().enumerate() {
            out[12 + i * 4..16 + i * 4].copy_from_slice(&(dir_offset as u32).to_be_bytes());
        }

        let mut shared_offsets = std::collections::HashMap::<Vec<u8>, u32>::new();
        for (face_idx, tables) in parsed_faces.iter_mut().enumerate() {
            let dir_offset = dir_offsets[face_idx];
            for (i, (tag, data)) in tables.iter().enumerate() {
                let offset = if let Some(&existing) = shared_offsets.get(data) {
                    existing
                } else {
                    let offset = out.len() as u32;
                    out.extend_from_slice(data);
                    let pad = (4 - (out.len() % 4)) % 4;
                    out.resize(out.len() + pad, 0);
                    shared_offsets.insert(data.clone(), offset);
                    offset
                };
                let checksum = opentype_checksum(data);
                let rec = dir_offset + 12 + i * 16;
                out[rec..rec + 4].copy_from_slice(tag);
                out[rec + 4..rec + 8].copy_from_slice(&checksum.to_be_bytes());
                out[rec + 8..rec + 12].copy_from_slice(&offset.to_be_bytes());
                out[rec + 12..rec + 16].copy_from_slice(&(data.len() as u32).to_be_bytes());
            }
        }
        out
    }

    fn build_head() -> Vec<u8> {
        let mut head = vec![0u8; 54];
        head[0..4].copy_from_slice(&0x00010000u32.to_be_bytes());
        head[12..16].copy_from_slice(&0x5F0F3CF5u32.to_be_bytes());
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        head[40..42].copy_from_slice(&1000i16.to_be_bytes());
        head[42..44].copy_from_slice(&860i16.to_be_bytes());
        head
    }

    fn build_hhea() -> Vec<u8> {
        let mut hhea = vec![0u8; 36];
        hhea[0..4].copy_from_slice(&0x00010000u32.to_be_bytes());
        hhea[4..6].copy_from_slice(&860i16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-140i16).to_be_bytes());
        hhea[34..36].copy_from_slice(&2u16.to_be_bytes());
        hhea
    }

    fn build_hmtx() -> Vec<u8> {
        let mut hmtx = Vec::new();
        hmtx.extend_from_slice(&1000u16.to_be_bytes());
        hmtx.extend_from_slice(&0i16.to_be_bytes());
        hmtx.extend_from_slice(&1000u16.to_be_bytes());
        hmtx.extend_from_slice(&0i16.to_be_bytes());
        hmtx
    }

    fn build_maxp() -> Vec<u8> {
        let mut maxp = vec![0u8; 6];
        maxp[0..4].copy_from_slice(&0x00005000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&2u16.to_be_bytes());
        maxp
    }

    fn build_os2() -> Vec<u8> {
        let mut os2 = vec![0u8; 96];
        os2[0..2].copy_from_slice(&4u16.to_be_bytes());
        os2[4..6].copy_from_slice(&400u16.to_be_bytes());
        os2[6..8].copy_from_slice(&5u16.to_be_bytes());
        os2[68..70].copy_from_slice(&860i16.to_be_bytes());
        os2[70..72].copy_from_slice(&(-140i16).to_be_bytes());
        os2
    }

    fn build_post() -> Vec<u8> {
        let mut post = vec![0u8; 32];
        post[0..4].copy_from_slice(&0x00030000u32.to_be_bytes());
        post
    }

    fn build_cmap_zhong() -> Vec<u8> {
        let mut sub = Vec::new();
        sub.extend_from_slice(&4u16.to_be_bytes());
        sub.extend_from_slice(&32u16.to_be_bytes());
        sub.extend_from_slice(&0u16.to_be_bytes());
        sub.extend_from_slice(&4u16.to_be_bytes());
        sub.extend_from_slice(&4u16.to_be_bytes());
        sub.extend_from_slice(&1u16.to_be_bytes());
        sub.extend_from_slice(&0u16.to_be_bytes());
        sub.extend_from_slice(&0x4E2Du16.to_be_bytes());
        sub.extend_from_slice(&0xFFFFu16.to_be_bytes());
        sub.extend_from_slice(&0u16.to_be_bytes());
        sub.extend_from_slice(&0x4E2Du16.to_be_bytes());
        sub.extend_from_slice(&0xFFFFu16.to_be_bytes());
        let id_delta = 1i16.wrapping_sub(0x4E2Du16 as i16);
        sub.extend_from_slice(&id_delta.to_be_bytes());
        sub.extend_from_slice(&1i16.to_be_bytes());
        sub.extend_from_slice(&0u16.to_be_bytes());
        sub.extend_from_slice(&0u16.to_be_bytes());

        let mut cmap = Vec::new();
        cmap.extend_from_slice(&0u16.to_be_bytes());
        cmap.extend_from_slice(&1u16.to_be_bytes());
        cmap.extend_from_slice(&3u16.to_be_bytes());
        cmap.extend_from_slice(&1u16.to_be_bytes());
        cmap.extend_from_slice(&12u32.to_be_bytes());
        cmap.extend_from_slice(&sub);
        cmap
    }

    fn build_name(family: &str, subfamily: &str, ps_name: &str) -> Vec<u8> {
        let records = [(1u16, family), (2u16, subfamily), (6u16, ps_name)];
        let mut string_data = Vec::new();
        let mut name = Vec::new();
        name.extend_from_slice(&0u16.to_be_bytes());
        name.extend_from_slice(&(records.len() as u16).to_be_bytes());
        name.extend_from_slice(&(6u16 + records.len() as u16 * 12).to_be_bytes());

        for (name_id, text) in records {
            let offset = string_data.len() as u16;
            for code_unit in text.encode_utf16() {
                string_data.extend_from_slice(&code_unit.to_be_bytes());
            }
            let length = string_data.len() as u16 - offset;
            name.extend_from_slice(&3u16.to_be_bytes());
            name.extend_from_slice(&1u16.to_be_bytes());
            name.extend_from_slice(&0x0409u16.to_be_bytes());
            name.extend_from_slice(&name_id.to_be_bytes());
            name.extend_from_slice(&length.to_be_bytes());
            name.extend_from_slice(&offset.to_be_bytes());
        }
        name.extend_from_slice(&string_data);
        name
    }

    fn build_fvar_wght(min: f64, default: f64, max: f64) -> Vec<u8> {
        let mut fvar = Vec::new();
        fvar.extend_from_slice(&1u16.to_be_bytes());
        fvar.extend_from_slice(&0u16.to_be_bytes());
        fvar.extend_from_slice(&16u16.to_be_bytes());
        fvar.extend_from_slice(&2u16.to_be_bytes());
        fvar.extend_from_slice(&1u16.to_be_bytes());
        fvar.extend_from_slice(&20u16.to_be_bytes());
        fvar.extend_from_slice(&0u16.to_be_bytes());
        fvar.extend_from_slice(&8u16.to_be_bytes());

        fvar.extend_from_slice(b"wght");
        fvar.extend_from_slice(&fixed_16_16(min));
        fvar.extend_from_slice(&fixed_16_16(default));
        fvar.extend_from_slice(&fixed_16_16(max));
        fvar.extend_from_slice(&0u16.to_be_bytes());
        fvar.extend_from_slice(&256u16.to_be_bytes());
        fvar
    }

    fn build_avar_single_axis(pairs: &[(f64, f64)]) -> Vec<u8> {
        let mut avar = Vec::new();
        avar.extend_from_slice(&1u16.to_be_bytes());
        avar.extend_from_slice(&0u16.to_be_bytes());
        avar.extend_from_slice(&0u16.to_be_bytes());
        avar.extend_from_slice(&1u16.to_be_bytes());
        avar.extend_from_slice(&(pairs.len() as u16).to_be_bytes());
        for &(from, to) in pairs {
            avar.extend_from_slice(&f2dot14(from));
            avar.extend_from_slice(&f2dot14(to));
        }
        avar
    }

    fn face_tables(family: &str, ps_name: &str, shared_payload: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
        vec![
            (*b"cmap", build_cmap_zhong()),
            (*b"head", build_head()),
            (*b"hhea", build_hhea()),
            (*b"hmtx", build_hmtx()),
            (*b"maxp", build_maxp()),
            (*b"name", build_name(family, "Regular", ps_name)),
            (*b"OS/2", build_os2()),
            (*b"post", build_post()),
            (*b"hvgl", vec![1, 2, 3, 4]),
            (*b"hvpm", vec![5, 6, 7, 8]),
            (*b"DSIG", vec![9, 10, 11, 12]),
            (*b"meta", shared_payload.to_vec()),
        ]
    }

    #[test]
    fn repack_hvgl_ttc_registers_in_fontique_and_preserves_shaping_tables() {
        let shared_payload = vec![0xAB; 2048];
        let raw_ttc = build_ttc(vec![
            face_tables(
                "Test PingFang SC",
                "TestPingFangSC-Regular",
                &shared_payload,
            ),
            face_tables(
                "Test PingFang TC",
                "TestPingFangTC-Regular",
                &shared_payload,
            ),
        ]);
        assert!(has_hvgl_table(&raw_ttc));

        let mut raw_collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        });
        assert!(
            raw_collection
                .register_fonts(Blob::new(std::sync::Arc::new(raw_ttc.clone())), None)
                .is_empty()
        );

        let source_path = "/System/Library/Fonts/Core/PingFangUI.ttc";
        let repacked = repack_hvgl_font(&raw_ttc, source_path).expect("hvgl TTC should repack");
        assert!(!has_hvgl_table(&repacked));
        assert!(
            repacked.len() < raw_ttc.len() + 256,
            "shared TTC tables must be deduplicated instead of duplicated per face"
        );

        let mut collection = Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        });
        let registered =
            collection.register_fonts(Blob::new(std::sync::Arc::new(repacked.clone())), None);
        assert_eq!(registered.len(), 2);

        let mut indices = Vec::new();
        for (_, fonts) in registered {
            for info in fonts {
                indices.push(info.index());
            }
        }
        indices.sort();
        assert_eq!(indices, vec![0, 1]);

        let mut meta_offsets = Vec::new();
        for idx in [0u32, 1u32] {
            let font = FontRef::from_index(&repacked, idx).expect("repacked face should parse");
            assert!(font.table_data(skrifa::Tag::new(b"hvgl")).is_none());
            assert!(font.table_data(skrifa::Tag::new(b"hvpm")).is_none());
            assert!(font.table_data(skrifa::Tag::new(b"DSIG")).is_none());
            let path_table = font
                .table_data(HVGL_PATH_TAG)
                .expect("TSHV path table must be present");
            assert_eq!(path_table.as_bytes(), source_path.as_bytes());
            assert_eq!(font.charmap().map('中'), Some(GlyphId::new(1)));
            meta_offsets.push(
                font.table_directory
                    .table_records()
                    .iter()
                    .find(|rec| rec.tag() == skrifa::Tag::new(b"meta"))
                    .expect("meta table record")
                    .offset(),
            );
        }
        assert_eq!(meta_offsets[0], meta_offsets[1]);
    }

    #[test]
    fn denormalize_axis_coord_inverts_avar_and_fvar_segments() {
        let sfnt = build_sfnt(vec![
            (*b"fvar", build_fvar_wght(100.0, 400.0, 900.0)),
            (
                *b"avar",
                build_avar_single_axis(&[
                    (-1.0, -1.0),
                    (-0.5, -0.3),
                    (0.0, 0.0),
                    (0.4, 0.65),
                    (1.0, 1.0),
                ]),
            ),
        ]);
        let font = FontRef::from_index(&sfnt, 0).expect("synthetic variable font should parse");
        for expected in [100.0, 250.0, 400.0, 600.0, 900.0] {
            let location = font.axes().location([("wght", expected as f32)]);
            let norm = location.coords()[0];
            let actual = denormalize_axis_coord(&font, 0, norm).expect("axis should denormalize");
            assert!(
                (actual - expected).abs() < 0.5,
                "expected {expected}, got {actual} (norm={})",
                norm.to_f32()
            );
        }
    }

    #[test]
    fn cjk_region_orders_fallbacks_by_locale() {
        assert_eq!(CjkRegion::from_locale("zh-CN"), CjkRegion::Sc);
        assert_eq!(CjkRegion::from_locale("zh-Hans-CN"), CjkRegion::Sc);
        assert_eq!(CjkRegion::from_locale("zh-TW"), CjkRegion::Tc);
        assert_eq!(CjkRegion::from_locale("zh-Hant"), CjkRegion::Tc);
        assert_eq!(CjkRegion::from_locale("zh-HK"), CjkRegion::Hk);
        assert_eq!(CjkRegion::from_locale("zh-Hant-HK"), CjkRegion::Hk);
        assert_eq!(CjkRegion::from_locale("ja-JP"), CjkRegion::Jp);
        assert_eq!(CjkRegion::from_locale("ko-KR"), CjkRegion::Kr);
        assert_eq!(
            CjkRegion::Hk.region_preference_order(),
            [
                CjkRegion::Hk,
                CjkRegion::Tc,
                CjkRegion::Sc,
                CjkRegion::Jp,
                CjkRegion::Kr
            ]
        );
        assert_eq!(
            CjkRegion::Jp.region_preference_order(),
            [
                CjkRegion::Jp,
                CjkRegion::Sc,
                CjkRegion::Tc,
                CjkRegion::Hk,
                CjkRegion::Kr
            ]
        );
    }
}

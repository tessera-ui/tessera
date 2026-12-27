#[cfg(all(test, not(target_os = "android")))]
use std::collections::HashMap;

#[cfg(any(target_os = "android", test))]
use roxmltree::Document;

#[cfg(target_os = "android")]
use parley::fontique::{self, FallbackKey, FamilyId, GenericFamily, Language, Script};
#[cfg(target_os = "android")]
use std::collections::{HashMap, HashSet};
#[cfg(target_os = "android")]
use std::path::{Path, PathBuf};

#[cfg(target_os = "android")]
const FONT_CONFIG_PATHS: &[&str] = &["/system/etc/font_fallback.xml", "/system/etc/fonts.xml"];

#[cfg(target_os = "android")]
const FONT_DIRS: &[&str] = &[
    "/system/fonts",
    "/product/fonts",
    "/system_ext/fonts",
    "/odm/fonts",
    "/vendor/fonts",
];

#[cfg(target_os = "android")]
const SANS_SERIF_CANDIDATES: &[&str] = &[
    "Roboto Flex",
    "Roboto",
    "Google Sans Flex",
    "Google Sans",
    "Noto Sans",
    "Droid Sans",
];
#[cfg(target_os = "android")]
const SERIF_CANDIDATES: &[&str] = &["Noto Serif", "Droid Serif"];
#[cfg(target_os = "android")]
const MONOSPACE_CANDIDATES: &[&str] = &["Droid Sans Mono", "Noto Sans Mono", "Cutive Mono"];
#[cfg(target_os = "android")]
const EMOJI_CANDIDATES: &[&str] = &["Noto Color Emoji", "Noto Color Emoji Flags"];

#[cfg(any(target_os = "android", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CjkRegion {
    Sc,
    Tc,
    Hk,
    Jp,
    Kr,
}

#[cfg(any(target_os = "android", test))]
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

    #[cfg(target_os = "android")]
    const fn noto_sans_families(self) -> &'static [&'static str] {
        match self {
            Self::Sc => &["Noto Sans CJK SC"],
            Self::Tc => &["Noto Sans CJK TC"],
            Self::Hk => &["Noto Sans CJK HK", "Noto Sans CJK TC"],
            Self::Jp => &["Noto Sans CJK JP"],
            Self::Kr => &["Noto Sans CJK KR"],
        }
    }

    #[cfg(target_os = "android")]
    const fn noto_serif_families(self) -> &'static [&'static str] {
        match self {
            Self::Sc => &["Noto Serif CJK SC"],
            Self::Tc => &["Noto Serif CJK TC"],
            Self::Hk => &["Noto Serif CJK HK", "Noto Serif CJK TC"],
            Self::Jp => &["Noto Serif CJK JP"],
            Self::Kr => &["Noto Serif CJK KR"],
        }
    }
}

#[cfg(any(target_os = "android", test))]
#[derive(Debug, Default)]
struct ParsedFontsXml {
    lang_families: HashMap<String, Vec<String>>,
    named_families: HashMap<String, Vec<String>>,
}

#[cfg(any(target_os = "android", test))]
fn parse_android_fonts_xml(xml: &str) -> ParsedFontsXml {
    let mut parsed = ParsedFontsXml::default();
    let Ok(doc) = Document::parse(xml) else {
        return parsed;
    };
    for node in doc.root_element().children().filter(|n| n.is_element()) {
        if node.tag_name().name() != "family" {
            continue;
        }
        if node
            .attribute("ignore")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"))
        {
            continue;
        }
        let entries: Vec<String> = node
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "font")
            .filter(|c| {
                !c.attribute("fallbackFor")
                    .is_some_and(|v| v.eq_ignore_ascii_case("serif"))
            })
            .filter_map(|c| {
                c.attribute("postScriptName")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        c.text()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                    })
            })
            .collect();
        if entries.is_empty() {
            continue;
        }
        if let Some(name) = node.attribute("name") {
            parsed
                .named_families
                .entry(name.to_ascii_lowercase())
                .or_default()
                .extend(entries);
        } else if let Some(langs) = node.attribute("lang") {
            for lang in langs.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                let target = parsed
                    .lang_families
                    .entry(lang.to_ascii_lowercase())
                    .or_default();
                for entry in &entries {
                    if !target.contains(entry) {
                        target.push(entry.clone());
                    }
                }
            }
        }
    }
    parsed
}

#[cfg(target_os = "android")]
fn present_family_ids(collection: &mut fontique::Collection, names: &[&str]) -> Vec<FamilyId> {
    let mut ids = Vec::new();
    for name in names {
        if let Some(id) = collection.family_id(name)
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    ids
}

#[cfg(target_os = "android")]
fn apply_android_font_policy(
    collection: &mut fontique::Collection,
    parsed: &ParsedFontsXml,
    locale: &str,
) {
    let sans_ids = present_family_ids(collection, SANS_SERIF_CANDIDATES);
    if !sans_ids.is_empty() {
        collection.set_generic_families(GenericFamily::SansSerif, sans_ids.iter().copied());
        collection.set_generic_families(GenericFamily::SystemUi, sans_ids.iter().copied());
    }
    let cjk_region = CjkRegion::from_locale(locale);
    let mut serif_ids = present_family_ids(collection, SERIF_CANDIDATES);
    for id in present_family_ids(collection, cjk_region.noto_serif_families()) {
        if !serif_ids.contains(&id) {
            serif_ids.push(id);
        }
    }
    if !serif_ids.is_empty() {
        collection.set_generic_families(GenericFamily::Serif, serif_ids.into_iter());
    }
    let mono_ids = present_family_ids(collection, MONOSPACE_CANDIDATES);
    if !mono_ids.is_empty() {
        collection.set_generic_families(GenericFamily::Monospace, mono_ids.into_iter());
    }
    let emoji_ids = present_family_ids(collection, EMOJI_CANDIDATES);
    if !emoji_ids.is_empty() {
        collection.set_generic_families(GenericFamily::Emoji, emoji_ids.iter().copied());
    }

    let cjk_region = CjkRegion::from_locale(locale);
    let cjk_ids = present_family_ids(collection, cjk_region.noto_sans_families());
    if !cjk_ids.is_empty() {
        let han = Script::from_bytes(*b"Hani");
        collection.set_fallbacks(FallbackKey::new(han, None), cjk_ids.iter().copied());
        let region_tag = match cjk_region {
            CjkRegion::Sc => "zh-Hans",
            CjkRegion::Tc => "zh-Hant",
            CjkRegion::Hk => "zh-HK",
            CjkRegion::Jp => "ja",
            CjkRegion::Kr => "ko",
        };
        if let Ok(lang) = Language::parse(region_tag) {
            collection.set_fallbacks(FallbackKey::new(han, Some(&lang)), cjk_ids.iter().copied());
        }
        // Keep locale-matched CJK ahead of unrelated scripts for Common punctuation.
        let mut common_ids = present_family_ids(collection, &["Noto Sans Symbols"]);
        for id in &cjk_ids {
            if !common_ids.contains(id) {
                common_ids.push(*id);
            }
        }
        for id in &emoji_ids {
            if !common_ids.contains(id) {
                common_ids.push(*id);
            }
        }
        let common = Script::from_bytes(*b"Zyyy");
        collection.append_fallbacks(FallbackKey::new(common, None), common_ids.into_iter());
    }

    let per_script_defaults: &[([u8; 4], &[&str])] = &[
        (*b"Hebr", &["Noto Sans Hebrew"]),
        (
            *b"Syrc",
            &[
                "Noto Sans Syriac Estrangela",
                "Noto Sans Syriac Eastern",
                "Noto Sans Syriac Western",
            ],
        ),
        (
            *b"Arab",
            &[
                "Noto Naskh Arabic",
                "Noto Naskh Arabic UI",
                "Noto Sans Arabic",
            ],
        ),
        (*b"Taml", &["Noto Sans Tamil", "Noto Sans Tamil UI"]),
        (*b"Tibt", &["Noto Serif Tibetan"]),
        (*b"Thai", &["Noto Sans Thai", "Noto Sans Thai UI"]),
        (
            *b"Deva",
            &["Noto Sans Devanagari", "Noto Sans Devanagari UI"],
        ),
    ];
    for &(tag, names) in per_script_defaults {
        let ids = present_family_ids(collection, names);
        if !ids.is_empty() {
            let script = Script::from_bytes(tag);
            collection.set_fallbacks(FallbackKey::new(script, None), ids.into_iter());
        }
    }

    // Ensure explicit CJK locale fallbacks always map to their regional Noto face.
    let explicit_cjk: &[(&str, &[&str])] = &[
        ("zh-Hans", CjkRegion::Sc.noto_sans_families()),
        ("zh-Hant", CjkRegion::Tc.noto_sans_families()),
        ("zh-HK", CjkRegion::Hk.noto_sans_families()),
        ("ja", CjkRegion::Jp.noto_sans_families()),
        ("ko", CjkRegion::Kr.noto_sans_families()),
    ];
    let han = Script::from_bytes(*b"Hani");
    for &(tag, names) in explicit_cjk {
        let ids = present_family_ids(collection, names);
        if !ids.is_empty()
            && let Ok(lang) = Language::parse(tag)
        {
            collection.set_fallbacks(FallbackKey::new(han, Some(&lang)), ids.into_iter());
        }
    }

    let mut seen_scripts: HashSet<[u8; 4]> = HashSet::new();
    for (lang, _) in &parsed.lang_families {
        let Some(tag) = lang.strip_prefix("und-") else {
            continue;
        };
        if tag.len() != 4 {
            continue;
        }
        let bytes = tag.as_bytes();
        let script_tag = [
            bytes[0].to_ascii_uppercase(),
            bytes[1].to_ascii_lowercase(),
            bytes[2].to_ascii_lowercase(),
            bytes[3].to_ascii_lowercase(),
        ];
        if !seen_scripts.insert(script_tag) || script_tag == *b"Zsye" || script_tag == *b"Zsym" {
            continue;
        }
        let script = Script::from_bytes(script_tag);
        if collection
            .fallback_families(FallbackKey::new(script, None))
            .next()
            .is_some()
        {
            continue;
        }
        if let Some(entries) = parsed.lang_families.get(lang) {
            let mut ids = Vec::new();
            for entry in entries {
                let stem = entry.split(['.', '-']).next().unwrap_or(entry);
                let resolved = collection.family_id(entry).or_else(|| {
                    let matched = collection
                        .family_names()
                        .find(|name| name.replace(' ', "").eq_ignore_ascii_case(stem))
                        .map(str::to_owned);
                    matched.and_then(|name| collection.family_id(&name))
                });
                if let Some(id) = resolved
                    && !ids.contains(&id)
                {
                    ids.push(id);
                }
            }
            if !ids.is_empty() {
                collection.set_fallbacks(FallbackKey::new(script, None), ids.into_iter());
            }
        }
    }
}

#[cfg(target_os = "android")]
fn collect_ndk_font_paths(seen: &mut HashSet<PathBuf>, out: &mut Vec<PathBuf>) -> bool {
    use std::ffi::{CStr, c_char, c_void};

    type ASystemFontIterator = c_void;
    type AFont = c_void;
    type FnIterOpen = unsafe extern "C" fn() -> *mut ASystemFontIterator;
    type FnIterNext = unsafe extern "C" fn(*mut ASystemFontIterator) -> *mut AFont;
    type FnIterClose = unsafe extern "C" fn(*mut ASystemFontIterator);
    type FnFontGetPath = unsafe extern "C" fn(*const AFont) -> *const c_char;
    type FnFontClose = unsafe extern "C" fn(*mut AFont);

    let before = out.len();
    // SAFETY: Resolves standard NDK system font iterator symbols (API 29+)
    // from `libandroid.so` and strictly pairs open/next/close calls.
    unsafe {
        let lib = libc::dlopen(c"libandroid.so".as_ptr(), libc::RTLD_NOW);
        if lib.is_null() {
            return false;
        }
        let open_ptr = libc::dlsym(lib, c"ASystemFontIterator_open".as_ptr());
        let next_ptr = libc::dlsym(lib, c"ASystemFontIterator_next".as_ptr());
        let iter_close_ptr = libc::dlsym(lib, c"ASystemFontIterator_close".as_ptr());
        let get_path_ptr = libc::dlsym(lib, c"AFont_getFontFilePath".as_ptr());
        let font_close_ptr = libc::dlsym(lib, c"AFont_close".as_ptr());

        if !open_ptr.is_null()
            && !next_ptr.is_null()
            && !iter_close_ptr.is_null()
            && !get_path_ptr.is_null()
            && !font_close_ptr.is_null()
        {
            let open: FnIterOpen = std::mem::transmute(open_ptr);
            let next: FnIterNext = std::mem::transmute(next_ptr);
            let iter_close: FnIterClose = std::mem::transmute(iter_close_ptr);
            let get_path: FnFontGetPath = std::mem::transmute(get_path_ptr);
            let font_close: FnFontClose = std::mem::transmute(font_close_ptr);

            let iter = open();
            if !iter.is_null() {
                loop {
                    let font = next(iter);
                    if font.is_null() {
                        break;
                    }
                    let path_ptr = get_path(font);
                    if !path_ptr.is_null() {
                        let raw = CStr::from_ptr(path_ptr).to_string_lossy();
                        if let Ok(canonical) = std::fs::canonicalize(Path::new(raw.as_ref()))
                            && seen.insert(canonical.clone())
                        {
                            out.push(canonical);
                        }
                    }
                    font_close(font);
                }
                iter_close(iter);
            }
        }
        libc::dlclose(lib);
    }
    out.len() > before
}

#[cfg(target_os = "android")]
fn extra_android_font_paths() -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut paths = Vec::new();
    if !collect_ndk_font_paths(&mut seen, &mut paths) {
        for dir in FONT_DIRS {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file()
                    && let Ok(canonical) = std::fs::canonicalize(path)
                    && seen.insert(canonical.clone())
                {
                    paths.push(canonical);
                }
            }
        }
    }
    // Always ensure flag emoji font and `/product/fonts` entries are discoverable
    // even if an OEM omits them from NDK iterator results.
    for dir in ["/product/fonts", "/system/fonts"] {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let is_extra = dir == "/product/fonts"
                || path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|name| name.contains("EmojiFlags") || name.contains("Symbols"));
            if is_extra
                && let Ok(canonical) = std::fs::canonicalize(path)
                && seen.insert(canonical.clone())
            {
                paths.push(canonical);
            }
        }
    }
    // Only pass non-`/system/fonts` paths plus flag/extra files because stock
    // fontique already indexed `/system/fonts`.
    paths.retain(|p| {
        !p.starts_with("/system/fonts/")
            || p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.contains("EmojiFlags"))
    });
    paths
}

#[cfg(target_os = "android")]
fn load_android_fonts_xml() -> ParsedFontsXml {
    for path in FONT_CONFIG_PATHS {
        if let Ok(xml) = std::fs::read_to_string(path) {
            let parsed = parse_android_fonts_xml(&xml);
            if !parsed.named_families.is_empty() || !parsed.lang_families.is_empty() {
                return parsed;
            }
        }
    }
    ParsedFontsXml::default()
}

/// Applies Android font discovery and locale-aware fallback rules to `font_cx`.
#[cfg(target_os = "android")]
pub(super) fn configure_font_context(font_cx: &mut parley::FontContext, locale: &str) {
    let extra = extra_android_font_paths();
    if !extra.is_empty() {
        font_cx.collection.load_fonts_from_paths(extra);
    }
    let parsed = load_android_fonts_xml();
    apply_android_font_policy(&mut font_cx.collection, &parsed, locale);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_region_parses_bcp47_and_posix_locales() {
        assert_eq!(CjkRegion::from_locale("zh-Hans-CN"), CjkRegion::Sc);
        assert_eq!(CjkRegion::from_locale("zh_CN.UTF-8"), CjkRegion::Sc);
        assert_eq!(CjkRegion::from_locale("zh-Hant-TW"), CjkRegion::Tc);
        assert_eq!(CjkRegion::from_locale("zh-HK"), CjkRegion::Hk);
        assert_eq!(CjkRegion::from_locale("ja-JP"), CjkRegion::Jp);
        assert_eq!(CjkRegion::from_locale("ko-KR"), CjkRegion::Kr);
        assert_eq!(CjkRegion::from_locale("en-US"), CjkRegion::Sc);
    }

    #[test]
    fn parse_fonts_xml_skips_ignored_and_serif_only_entries() {
        let xml = r#"
        <familyset version="23">
            <family name="sans-serif">
                <font weight="400">Roboto-Regular.ttf</font>
            </family>
            <family ignore="true" lang="ja">
                <font>Ignored.ttf</font>
            </family>
            <family lang="zh-Hans,zh-CN">
                <font index="2" postScriptName="NotoSansCJKsc-Regular">NotoSansCJK-Regular.ttc</font>
                <font fallbackFor="serif" index="2">NotoSerifCJK-Regular.ttc</font>
            </family>
        </familyset>
        "#;
        let parsed = parse_android_fonts_xml(xml);
        assert_eq!(
            parsed.named_families.get("sans-serif").map(Vec::as_slice),
            Some(&["Roboto-Regular.ttf".to_owned()][..])
        );
        assert!(!parsed.lang_families.contains_key("ja"));
        assert_eq!(
            parsed.lang_families.get("zh-hans").map(Vec::as_slice),
            Some(&["NotoSansCJKsc-Regular".to_owned()][..])
        );
        assert_eq!(
            parsed.lang_families.get("zh-cn").map(Vec::as_slice),
            Some(&["NotoSansCJKsc-Regular".to_owned()][..])
        );
    }
}

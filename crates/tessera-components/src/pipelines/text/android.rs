use std::collections::{HashMap, HashSet};
#[cfg(target_os = "android")]
use std::path::Path;
#[cfg(any(target_os = "android", test))]
use std::path::PathBuf;

use glyphon::{cosmic_text::Fallback, fontdb};
use unicode_script::Script;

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

const DEFAULT_SANS_SERIF_CANDIDATES: &[&str] =
    &["Roboto", "Google Sans Flex", "Google Sans", "Droid Sans"];
const DEFAULT_SERIF_CANDIDATES: &[&str] = &["Noto Serif", "Droid Serif"];
const DEFAULT_MONOSPACE_CANDIDATES: &[&str] = &["Droid Sans Mono", "Noto Sans Mono", "Cutive Mono"];
const DEFAULT_FORBIDDEN_FALLBACK: &[&str] = &["AndroidClock"];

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

    const fn noto_sans_families(self) -> &'static [&'static str] {
        match self {
            Self::Sc => &["Noto Sans CJK SC"],
            Self::Tc => &["Noto Sans CJK TC"],
            Self::Hk => &["Noto Sans CJK HK", "Noto Sans CJK TC"],
            Self::Jp => &["Noto Sans CJK JP"],
            Self::Kr => &["Noto Sans CJK KR"],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FontRefEntry {
    filename: String,
    index: u32,
}

#[derive(Debug, Default)]
struct ParsedFontsXml {
    named_families: HashMap<String, Vec<FontRefEntry>>,
    aliases: HashMap<String, String>,
    lang_families: HashMap<String, Vec<FontRefEntry>>,
}

impl ParsedFontsXml {
    fn resolve_alias(&self, name: &str) -> String {
        let mut current = name.to_ascii_lowercase();
        for _ in 0..8 {
            let Some(next) = self.aliases.get(&current) else {
                break;
            };
            current = next.to_ascii_lowercase();
        }
        current
    }

    fn named(&self, name: &str) -> Option<&[FontRefEntry]> {
        let key = self.resolve_alias(name);
        self.named_families.get(&key).map(Vec::as_slice)
    }

    fn for_lang(&self, lang: &str) -> Option<&[FontRefEntry]> {
        let key = lang.to_ascii_lowercase();
        self.lang_families.get(&key).map(Vec::as_slice)
    }
}

fn strip_xml_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        let after_start = &rest[start + 4..];
        let Some(end) = after_start.find("-->") else {
            return out;
        };
        rest = &after_start[end + 3..];
    }
    out.push_str(rest);
    out
}

fn xml_attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = attrs;
    while !rest.is_empty() {
        rest = rest.trim_start();
        let eq = rest.find('=')?;
        let key = rest[..eq].trim();
        let after_eq = rest[eq + 1..].trim_start();
        let quote = after_eq.as_bytes().first().copied()?;
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        let value_start = &after_eq[1..];
        let end = value_start.find(quote as char)?;
        let value = &value_start[..end];
        if key == name {
            return Some(value);
        }
        rest = &value_start[end + 1..];
    }
    None
}

fn parse_font_entries(family_body: &str, skip_serif_fallback: bool) -> Vec<FontRefEntry> {
    let mut entries = Vec::new();
    let mut rest = family_body;
    while let Some(start) = rest.find("<font") {
        let after_tag = &rest[start + 5..];
        if !after_tag
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/')
        {
            rest = after_tag;
            continue;
        }
        let Some(gt) = after_tag.find('>') else {
            break;
        };
        let attrs = &after_tag[..gt];
        if attrs.trim_end().ends_with('/') {
            rest = &after_tag[gt + 1..];
            continue;
        }
        let after_open = &after_tag[gt + 1..];
        let Some(close) = after_open.find("</font>") else {
            break;
        };
        let inner = &after_open[..close];
        rest = &after_open[close + 7..];

        if skip_serif_fallback
            && xml_attr(attrs, "fallbackFor")
                .is_some_and(|value| value.eq_ignore_ascii_case("serif"))
        {
            continue;
        }
        let filename = inner.split('<').next().unwrap_or("").trim();
        if filename.is_empty() {
            continue;
        }
        let index = xml_attr(attrs, "index")
            .and_then(|value| value.trim().parse::<u32>().ok())
            .unwrap_or(0);
        if !entries
            .iter()
            .any(|entry: &FontRefEntry| entry.filename == filename && entry.index == index)
        {
            entries.push(FontRefEntry {
                filename: filename.to_owned(),
                index,
            });
        }
    }
    entries
}

fn parse_android_fonts_xml(xml: &str) -> ParsedFontsXml {
    let xml = strip_xml_comments(xml);
    let mut parsed = ParsedFontsXml::default();

    let mut rest = xml.as_str();
    while let Some(start) = rest.find("<alias") {
        let after_tag = &rest[start + 6..];
        if !after_tag
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'/' || *b == b'>')
        {
            rest = after_tag;
            continue;
        }
        let Some(gt) = after_tag.find('>') else {
            break;
        };
        let attrs = after_tag[..gt].trim_end_matches('/');
        if let (Some(name), Some(to)) = (xml_attr(attrs, "name"), xml_attr(attrs, "to")) {
            parsed
                .aliases
                .entry(name.to_ascii_lowercase())
                .or_insert_with(|| to.to_owned());
        }
        rest = &after_tag[gt + 1..];
    }

    let mut rest = xml.as_str();
    while let Some(start) = rest.find("<family") {
        let after_tag = &rest[start + 7..];
        if !after_tag
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>' || *b == b'/')
        {
            rest = after_tag;
            continue;
        }
        let Some(gt) = after_tag.find('>') else {
            break;
        };
        let attrs = &after_tag[..gt];
        if attrs.trim_end().ends_with('/') {
            rest = &after_tag[gt + 1..];
            continue;
        }
        let after_open = &after_tag[gt + 1..];
        let Some(close) = after_open.find("</family>") else {
            break;
        };
        let body = &after_open[..close];
        rest = &after_open[close + 9..];

        if xml_attr(attrs, "ignore").is_some_and(|value| value.eq_ignore_ascii_case("true")) {
            continue;
        }

        if let Some(name) = xml_attr(attrs, "name") {
            let is_serif = name.eq_ignore_ascii_case("serif");
            let entries = parse_font_entries(body, !is_serif);
            if !entries.is_empty() {
                parsed
                    .named_families
                    .entry(name.to_ascii_lowercase())
                    .or_default()
                    .extend(entries);
            }
        } else if let Some(langs) = xml_attr(attrs, "lang") {
            let entries = parse_font_entries(body, true);
            if !entries.is_empty() {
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
    }

    parsed
}

fn db_has_family(db: &fontdb::Database, family: &str) -> bool {
    db.query(&fontdb::Query {
        families: &[fontdb::Family::Name(family)],
        ..Default::default()
    })
    .is_some()
}

fn resolve_family_names(db: &fontdb::Database, entries: &[FontRefEntry]) -> Vec<String> {
    let mut index_map: HashMap<(&str, u32), &str> = HashMap::new();
    for face in db.faces() {
        let Some((family, _)) = face.families.first() else {
            continue;
        };
        let filename = match &face.source {
            fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => {
                path.file_name().and_then(|s| s.to_str())
            }
            fontdb::Source::Binary(_) => None,
        };
        if let Some(filename) = filename {
            index_map
                .entry((filename, face.index))
                .or_insert(family.as_str());
        }
    }

    let mut families = Vec::new();
    for entry in entries {
        if let Some(family) = index_map.get(&(entry.filename.as_str(), entry.index))
            && !families.iter().any(|existing| existing == family)
        {
            families.push((*family).to_owned());
        }
    }
    families
}

fn first_existing_family(
    db: &fontdb::Database,
    parsed: &ParsedFontsXml,
    generic: &str,
    candidates: &[&str],
) -> Option<String> {
    if let Some(entries) = parsed.named(generic)
        && let Some(family) = resolve_family_names(db, entries).into_iter().next()
    {
        return Some(family);
    }
    candidates
        .iter()
        .find(|name| db_has_family(db, name))
        .map(|name| (*name).to_owned())
}

fn configure_generic_families(
    db: &mut fontdb::Database,
    parsed: &ParsedFontsXml,
) -> Option<String> {
    let sans_serif = first_existing_family(db, parsed, "sans-serif", DEFAULT_SANS_SERIF_CANDIDATES);
    if let Some(family) = &sans_serif {
        db.set_sans_serif_family(family.as_str());
    }
    if let Some(family) = first_existing_family(db, parsed, "serif", DEFAULT_SERIF_CANDIDATES) {
        db.set_serif_family(family);
    }
    if let Some(family) =
        first_existing_family(db, parsed, "monospace", DEFAULT_MONOSPACE_CANDIDATES)
    {
        db.set_monospace_family(family);
    }
    if let Some(family) = first_existing_family(db, parsed, "cursive", &[]) {
        db.set_cursive_family(family);
    }
    sans_serif
}

fn default_script_fallback(script: Script) -> &'static [&'static str] {
    match script {
        Script::Adlam => &["Noto Sans Adlam"],
        Script::Arabic => &[
            "Noto Naskh Arabic",
            "Noto Naskh Arabic UI",
            "Noto Sans Arabic",
        ],
        Script::Armenian => &["Noto Sans Armenian"],
        Script::Balinese => &["Noto Sans Balinese"],
        Script::Bengali => &["Noto Sans Bengali", "Noto Sans Bengali UI"],
        Script::Buhid => &["Noto Sans Buhid"],
        Script::Canadian_Aboriginal => &["Noto Sans Canadian Aboriginal"],
        Script::Chakma => &["Noto Sans Chakma"],
        Script::Cham => &["Noto Sans Cham"],
        Script::Cherokee => &["Noto Sans Cherokee"],
        Script::Deseret => &["Noto Sans Deseret"],
        Script::Devanagari => &["Noto Sans Devanagari", "Noto Sans Devanagari UI"],
        Script::Ethiopic => &["Noto Sans Ethiopic"],
        Script::Georgian => &["Noto Sans Georgian"],
        Script::Gothic => &["Noto Sans Gothic"],
        Script::Grantha => &["Noto Sans Grantha"],
        Script::Gujarati => &["Noto Sans Gujarati", "Noto Sans Gujarati UI"],
        Script::Gurmukhi => &["Noto Sans Gurmukhi", "Noto Sans Gurmukhi UI"],
        Script::Hanunoo => &["Noto Sans Hanunoo"],
        Script::Hebrew => &["Noto Sans Hebrew"],
        Script::Javanese => &["Noto Sans Javanese"],
        Script::Kannada => &["Noto Sans Kannada", "Noto Sans Kannada UI"],
        Script::Khmer => &["Noto Sans Khmer", "Noto Sans Khmer UI"],
        Script::Lao => &["Noto Sans Lao", "Noto Sans Lao UI"],
        Script::Malayalam => &["Noto Sans Malayalam", "Noto Sans Malayalam UI"],
        Script::Mongolian => &["Noto Sans Mongolian"],
        Script::Myanmar => &["Noto Sans Myanmar", "Noto Sans Myanmar UI"],
        Script::Oriya => &["Noto Sans Oriya", "Noto Sans Oriya UI"],
        Script::Runic => &["Noto Sans Runic"],
        Script::Sinhala => &["Noto Sans Sinhala", "Noto Sans Sinhala UI"],
        Script::Syriac => &[
            "Noto Sans Syriac Estrangela",
            "Noto Sans Syriac Eastern",
            "Noto Sans Syriac Western",
        ],
        Script::Tagalog => &["Noto Sans Tagalog"],
        Script::Tagbanwa => &["Noto Sans Tagbanwa"],
        Script::Tai_Le => &["Noto Sans Tai Le"],
        Script::Tai_Tham => &["Noto Sans Tai Tham"],
        Script::Tai_Viet => &["Noto Sans Tai Viet"],
        Script::Tamil => &["Noto Sans Tamil", "Noto Sans Tamil UI"],
        Script::Telugu => &["Noto Sans Telugu", "Noto Sans Telugu UI"],
        Script::Thaana => &["Noto Sans Thaana"],
        Script::Thai => &["Noto Sans Thai", "Noto Sans Thai UI"],
        Script::Tibetan => &["Noto Serif Tibetan"],
        Script::Tifinagh => &["Noto Sans Tifinagh"],
        Script::Vai => &["Noto Sans Vai"],
        Script::Yi => &["Noto Sans Yi"],
        _ => &[],
    }
}

fn leak_str(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn leak_slice(items: Vec<&'static str>) -> &'static [&'static str] {
    Box::leak(items.into_boxed_slice())
}

fn push_unique(list: &mut Vec<&'static str>, candidate: &'static str) {
    if !list.contains(&candidate) {
        list.push(candidate);
    }
}

fn merge_families(
    db: &fontdb::Database,
    primary: Option<&[FontRefEntry]>,
    defaults: &[&'static str],
    intern: &mut impl FnMut(String) -> &'static str,
) -> &'static [&'static str] {
    let mut merged = Vec::new();
    if let Some(entries) = primary {
        for family in resolve_family_names(db, entries) {
            let family = intern(family);
            push_unique(&mut merged, family);
        }
    }
    for &family in defaults {
        if db_has_family(db, family) {
            push_unique(&mut merged, family);
        }
    }
    leak_slice(merged)
}

#[derive(Debug)]
struct AndroidFallbackConfig {
    common: &'static [&'static str],
    cjk_sc: &'static [&'static str],
    cjk_tc: &'static [&'static str],
    cjk_hk: &'static [&'static str],
    cjk_jp: &'static [&'static str],
    cjk_kr: &'static [&'static str],
    scripts: HashMap<[u8; 4], &'static [&'static str]>,
}

impl AndroidFallbackConfig {
    fn from_db_and_xml(
        db: &fontdb::Database,
        parsed: &ParsedFontsXml,
        sans_serif: Option<&str>,
        locale: &str,
    ) -> Self {
        let mut interned: HashSet<&'static str> = HashSet::new();
        let mut intern = |s: String| -> &'static str {
            if let Some(&existing) = interned.get(s.as_str()) {
                return existing;
            }
            let leaked = leak_str(s);
            interned.insert(leaked);
            leaked
        };

        let cjk_sc = merge_families(
            db,
            parsed.for_lang("zh-Hans"),
            CjkRegion::Sc.noto_sans_families(),
            &mut intern,
        );
        let cjk_tc = merge_families(
            db,
            parsed.for_lang("zh-Hant"),
            CjkRegion::Tc.noto_sans_families(),
            &mut intern,
        );
        // Android fonts.xml rarely defines a dedicated zh-HK entry, so keep
        // Noto Sans CJK HK ahead of zh-Hant/TC entries when present.
        let mut hk_list = Vec::new();
        for &family in CjkRegion::Hk.noto_sans_families() {
            if db_has_family(db, family) {
                push_unique(&mut hk_list, family);
            }
        }
        if let Some(entries) = parsed
            .for_lang("zh-HK")
            .or_else(|| parsed.for_lang("zh-Hant"))
        {
            for family in resolve_family_names(db, entries) {
                let family = intern(family);
                push_unique(&mut hk_list, family);
            }
        }
        let cjk_hk = leak_slice(hk_list);
        let cjk_jp = merge_families(
            db,
            parsed.for_lang("ja"),
            CjkRegion::Jp.noto_sans_families(),
            &mut intern,
        );
        let cjk_kr = merge_families(
            db,
            parsed.for_lang("ko"),
            CjkRegion::Kr.noto_sans_families(),
            &mut intern,
        );

        let mut scripts: HashMap<[u8; 4], &'static [&'static str]> = HashMap::new();
        for (lang, entries) in &parsed.lang_families {
            let Some(tag) = lang.strip_prefix("und-") else {
                continue;
            };
            if tag.len() != 4 {
                continue;
            }
            let mut key = [0u8; 4];
            for (dst, src) in key.iter_mut().zip(tag.as_bytes()) {
                *dst = src.to_ascii_lowercase();
            }
            if key == *b"zsye" || key == *b"zsym" {
                continue;
            }
            let resolved = resolve_family_names(db, entries);
            if !resolved.is_empty() {
                let mut list = Vec::new();
                for family in resolved {
                    let family = intern(family);
                    push_unique(&mut list, family);
                }
                scripts.insert(key, leak_slice(list));
            }
        }

        // Preserve Android's Estrangela preference for Syriac before Eastern/Western.
        if db_has_family(db, "Noto Sans Syriac Estrangela") {
            let mut syriac = Vec::new();
            for &family in default_script_fallback(Script::Syriac) {
                if db_has_family(db, family) {
                    push_unique(&mut syriac, family);
                }
            }
            scripts.insert(*b"syrc", leak_slice(syriac));
        }

        let mut common = Vec::new();
        if let Some(sans) = sans_serif {
            push_unique(&mut common, intern(sans.to_owned()));
        }
        for &family in ["Roboto", "Noto Sans", "Noto Sans Symbols"].iter() {
            if db_has_family(db, family) {
                push_unique(&mut common, family);
            }
        }
        let region_cjk = match CjkRegion::from_locale(locale) {
            CjkRegion::Sc => cjk_sc,
            CjkRegion::Tc => cjk_tc,
            CjkRegion::Hk => cjk_hk,
            CjkRegion::Jp => cjk_jp,
            CjkRegion::Kr => cjk_kr,
        };
        for &family in region_cjk {
            push_unique(&mut common, family);
        }
        if db_has_family(db, "Noto Color Emoji") {
            push_unique(&mut common, "Noto Color Emoji");
        }

        Self {
            common: leak_slice(common),
            cjk_sc,
            cjk_tc,
            cjk_hk,
            cjk_jp,
            cjk_kr,
            scripts,
        }
    }

    fn han_families(&self, locale: &str) -> &'static [&'static str] {
        match CjkRegion::from_locale(locale) {
            CjkRegion::Sc => self.cjk_sc,
            CjkRegion::Tc => self.cjk_tc,
            CjkRegion::Hk => self.cjk_hk,
            CjkRegion::Jp => self.cjk_jp,
            CjkRegion::Kr => self.cjk_kr,
        }
    }

    fn script_families(&self, script: Script, locale: &str) -> &'static [&'static str] {
        match script {
            Script::Han | Script::Bopomofo => self.han_families(locale),
            Script::Hiragana | Script::Katakana => self.cjk_jp,
            Script::Hangul => self.cjk_kr,
            _ => {
                let mut key = [0u8; 4];
                let short = script.short_name().as_bytes();
                if short.len() == 4 {
                    for (dst, src) in key.iter_mut().zip(short) {
                        *dst = src.to_ascii_lowercase();
                    }
                    if let Some(&families) = self.scripts.get(&key) {
                        return families;
                    }
                }
                default_script_fallback(script)
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct AndroidFallback(&'static AndroidFallbackConfig);

impl Fallback for AndroidFallback {
    fn common_fallback(&self) -> &[&'static str] {
        self.0.common
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        DEFAULT_FORBIDDEN_FALLBACK
    }

    fn script_fallback(&self, script: Script, locale: &str) -> &[&'static str] {
        self.0.script_families(script, locale)
    }
}

#[cfg(target_os = "android")]
fn load_font_file_dedup(db: &mut fontdb::Database, path: &Path, seen: &mut HashSet<PathBuf>) {
    let Ok(canonical) = std::fs::canonicalize(path) else {
        return;
    };
    if !seen.insert(canonical.clone()) {
        return;
    }
    let ext_ok = canonical
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("ttf")
                || ext.eq_ignore_ascii_case("ttc")
                || ext.eq_ignore_ascii_case("otf")
                || ext.eq_ignore_ascii_case("otc")
        });
    if ext_ok && let Err(err) = db.load_font_file(&canonical) {
        tracing::warn!(
            "Failed to load Android font '{}': {err}",
            canonical.display()
        );
    }
}

#[cfg(target_os = "android")]
fn load_via_ndk_iterator(db: &mut fontdb::Database, seen: &mut HashSet<PathBuf>) -> bool {
    use std::ffi::{CStr, c_char, c_void};

    type ASystemFontIterator = c_void;
    type AFont = c_void;
    type FnIterOpen = unsafe extern "C" fn() -> *mut ASystemFontIterator;
    type FnIterNext = unsafe extern "C" fn(*mut ASystemFontIterator) -> *mut AFont;
    type FnIterClose = unsafe extern "C" fn(*mut ASystemFontIterator);
    type FnFontGetPath = unsafe extern "C" fn(*const AFont) -> *const c_char;
    type FnFontClose = unsafe extern "C" fn(*mut AFont);

    let initial_len = db.len();
    // SAFETY: We resolve standard NDK font iterator symbols from `libandroid.so`
    // (API 29+) and strictly pair open/next/close calls on non-null handles.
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
                        let path = CStr::from_ptr(path_ptr).to_string_lossy();
                        load_font_file_dedup(db, Path::new(path.as_ref()), seen);
                    }
                    font_close(font);
                }
                iter_close(iter);
            }
        }
        libc::dlclose(lib);
    }
    db.len() > initial_len
}

#[cfg(target_os = "android")]
fn load_android_fonts(db: &mut fontdb::Database) {
    let mut seen = HashSet::new();
    if load_via_ndk_iterator(db, &mut seen) {
        return;
    }
    for dir in FONT_DIRS {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                load_font_file_dedup(db, &path, &mut seen);
            }
        }
    }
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

#[cfg(target_os = "android")]
pub(super) fn system_fonts() -> glyphon::FontSystem {
    use std::sync::OnceLock;

    static FALLBACK_CONFIG: OnceLock<AndroidFallbackConfig> = OnceLock::new();

    let (locale, mut db) = glyphon::FontSystem::new().into_locale_and_db();
    load_android_fonts(&mut db);
    let parsed = load_android_fonts_xml();
    let sans_serif = configure_generic_families(&mut db, &parsed);
    let fallback = FALLBACK_CONFIG.get_or_init(|| {
        AndroidFallbackConfig::from_db_and_xml(&db, &parsed, sans_serif.as_deref(), &locale)
    });
    // Build FontSystem after populating db so monospace_font_ids includes Android fonts.
    glyphon::FontSystem::new_with_locale_and_db_and_fallback(locale, db, AndroidFallback(fallback))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_synthetic_face(db: &mut fontdb::Database, family: &str, filename: &str, index: u32) {
        let info = fontdb::FaceInfo {
            id: fontdb::ID::dummy(),
            source: fontdb::Source::File(PathBuf::from(format!("/system/fonts/{filename}"))),
            index,
            families: vec![(family.to_owned(), fontdb::Language::English_UnitedStates)],
            post_script_name: family.replace(' ', "-"),
            style: fontdb::Style::Normal,
            weight: fontdb::Weight::NORMAL,
            stretch: fontdb::Stretch::Normal,
            monospaced: filename.contains("Mono"),
        };
        db.push_face_info(info);
    }

    #[test]
    fn cjk_region_parses_bcp47_and_posix_locales() {
        assert_eq!(CjkRegion::from_locale("zh-Hans-CN"), CjkRegion::Sc);
        assert_eq!(CjkRegion::from_locale("zh-CN"), CjkRegion::Sc);
        assert_eq!(CjkRegion::from_locale("zh-SG"), CjkRegion::Sc);
        assert_eq!(CjkRegion::from_locale("zh_CN.UTF-8"), CjkRegion::Sc);
        assert_eq!(CjkRegion::from_locale("zh-Hant"), CjkRegion::Tc);
        assert_eq!(CjkRegion::from_locale("zh-Hant-TW"), CjkRegion::Tc);
        assert_eq!(CjkRegion::from_locale("zh-TW"), CjkRegion::Tc);
        assert_eq!(CjkRegion::from_locale("zh-HK"), CjkRegion::Hk);
        assert_eq!(CjkRegion::from_locale("zh-MO"), CjkRegion::Hk);
        assert_eq!(CjkRegion::from_locale("zh-Hant-HK"), CjkRegion::Hk);
        assert_eq!(CjkRegion::from_locale("ja-JP"), CjkRegion::Jp);
        assert_eq!(CjkRegion::from_locale("ja_JP.UTF-8"), CjkRegion::Jp);
        assert_eq!(CjkRegion::from_locale("ko-KR"), CjkRegion::Kr);
        assert_eq!(CjkRegion::from_locale("en-US"), CjkRegion::Sc);
        assert_eq!(CjkRegion::from_locale("ZH_HANT_MO"), CjkRegion::Hk);
    }

    #[test]
    fn parse_fonts_xml_resolves_named_aliases_langs_and_filters() {
        let xml = r#"
        <?xml version="1.0" encoding="utf-8"?>
        <!-- <family name="fake"><font>Ignored.ttf</font></family> -->
        <familyset version="23">
            <family name="sans-serif">
                <font weight="400" style="normal">Roboto-Regular.ttf
                    <axis tag="wght" stylevalue="400" />
                </font>
            </family>
            <alias name="arial" to="sans-serif" />
            <family name="serif">
                <font weight="400" style="normal">NotoSerif-Regular.ttf</font>
            </family>
            <family name="monospace">
                <font weight="400" style="normal">DroidSansMono.ttf</font>
            </family>
            <family lang="zh-Hans">
                <font weight="400" style="normal" index="2">NotoSansCJK-Regular.ttc
                    <axis tag="wght" stylevalue="400"/>
                </font>
                <font weight="400" style="normal" index="2" fallbackFor="serif">NotoSerifCJK-Regular.ttc</font>
            </family>
            <family lang="zh-Hant,zh-Bopo">
                <font weight="400" style="normal" index="3">NotoSansCJK-Regular.ttc</font>
            </family>
            <family lang="ja">
                <font weight="400" style="normal" index="0">NotoSansCJK-Regular.ttc</font>
            </family>
            <family lang="ko">
                <font weight="400" style="normal" index="1">NotoSansCJK-Regular.ttc</font>
            </family>
            <family lang="und-Zsye" ignore="true">
                <font weight="400" style="normal">NotoColorEmojiLegacy.ttf</font>
            </family>
            <family lang="und-Arab">
                <font weight="400" style="normal">NotoNaskhArabic-Regular.ttf</font>
            </family>
            <family lang="und-Taml">
                <font weight="400" style="normal">NotoSansTamil-VF.ttf</font>
            </family>
        </familyset>
        "#;
        let parsed = parse_android_fonts_xml(xml);
        assert_eq!(
            parsed.named("sans-serif").unwrap()[0].filename,
            "Roboto-Regular.ttf"
        );
        assert_eq!(
            parsed.named("arial").unwrap()[0].filename,
            "Roboto-Regular.ttf"
        );
        assert_eq!(
            parsed.named("serif").unwrap()[0].filename,
            "NotoSerif-Regular.ttf"
        );
        assert_eq!(
            parsed.named("monospace").unwrap()[0].filename,
            "DroidSansMono.ttf"
        );
        let zh_hans = parsed.for_lang("zh-Hans").unwrap();
        assert_eq!(zh_hans.len(), 1);
        assert_eq!(zh_hans[0].filename, "NotoSansCJK-Regular.ttc");
        assert_eq!(zh_hans[0].index, 2);
        assert_eq!(parsed.for_lang("zh-Hant").unwrap()[0].index, 3);
        assert_eq!(parsed.for_lang("zh-Bopo").unwrap()[0].index, 3);
        assert_eq!(parsed.for_lang("ja").unwrap()[0].index, 0);
        assert_eq!(parsed.for_lang("ko").unwrap()[0].index, 1);
        assert!(parsed.for_lang("und-Zsye").is_none());
        assert_eq!(
            parsed.for_lang("und-Arab").unwrap()[0].filename,
            "NotoNaskhArabic-Regular.ttf"
        );
    }

    #[test]
    fn fallback_config_prefers_locale_cjk_symbols_before_emoji_and_generic_families() {
        let mut db = fontdb::Database::new();
        push_synthetic_face(&mut db, "Roboto", "Roboto-Regular.ttf", 0);
        push_synthetic_face(&mut db, "Noto Serif", "NotoSerif-Regular.ttf", 0);
        push_synthetic_face(&mut db, "Droid Sans Mono", "DroidSansMono.ttf", 0);
        push_synthetic_face(
            &mut db,
            "Noto Sans Symbols",
            "NotoSansSymbols-Regular-Subsetted.ttf",
            0,
        );
        push_synthetic_face(&mut db, "Noto Sans CJK JP", "NotoSansCJK-Regular.ttc", 0);
        push_synthetic_face(&mut db, "Noto Sans CJK KR", "NotoSansCJK-Regular.ttc", 1);
        push_synthetic_face(&mut db, "Noto Sans CJK SC", "NotoSansCJK-Regular.ttc", 2);
        push_synthetic_face(&mut db, "Noto Sans CJK TC", "NotoSansCJK-Regular.ttc", 3);
        push_synthetic_face(&mut db, "Noto Sans CJK HK", "NotoSansCJK-Regular.ttc", 4);
        push_synthetic_face(&mut db, "Noto Color Emoji", "NotoColorEmoji.ttf", 0);
        push_synthetic_face(
            &mut db,
            "Noto Naskh Arabic",
            "NotoNaskhArabic-Regular.ttf",
            0,
        );
        push_synthetic_face(&mut db, "Noto Sans Tamil", "NotoSansTamil-VF.ttf", 0);
        push_synthetic_face(
            &mut db,
            "Noto Sans Syriac Estrangela",
            "NotoSansSyriacEstrangela-Regular.ttf",
            0,
        );
        push_synthetic_face(
            &mut db,
            "Noto Sans Syriac Eastern",
            "NotoSansSyriacEastern-Regular.ttf",
            0,
        );

        let xml = r#"
        <familyset>
            <family name="sans-serif"><font>Roboto-Regular.ttf</font></family>
            <family name="serif"><font>NotoSerif-Regular.ttf</font></family>
            <family name="monospace"><font>DroidSansMono.ttf</font></family>
            <family lang="zh-Hans"><font index="2">NotoSansCJK-Regular.ttc</font></family>
            <family lang="zh-Hant"><font index="3">NotoSansCJK-Regular.ttc</font></family>
            <family lang="ja"><font index="0">NotoSansCJK-Regular.ttc</font></family>
            <family lang="ko"><font index="1">NotoSansCJK-Regular.ttc</font></family>
            <family lang="und-Arab"><font>NotoNaskhArabic-Regular.ttf</font></family>
            <family lang="und-Taml"><font>NotoSansTamil-VF.ttf</font></family>
        </familyset>
        "#;
        let parsed = parse_android_fonts_xml(xml);
        let sans = configure_generic_families(&mut db, &parsed);
        assert_eq!(sans.as_deref(), Some("Roboto"));
        assert_eq!(db.family_name(&fontdb::Family::SansSerif), "Roboto");
        assert_eq!(db.family_name(&fontdb::Family::Serif), "Noto Serif");
        assert_eq!(
            db.family_name(&fontdb::Family::Monospace),
            "Droid Sans Mono"
        );

        let config =
            AndroidFallbackConfig::from_db_and_xml(&db, &parsed, sans.as_deref(), "zh-Hans-CN");
        assert_eq!(
            config.script_families(Script::Han, "zh-Hans-CN"),
            &["Noto Sans CJK SC"]
        );
        assert_eq!(
            config.script_families(Script::Han, "zh-Hant-TW"),
            &["Noto Sans CJK TC"]
        );
        assert_eq!(
            config.script_families(Script::Han, "zh-HK")[0],
            "Noto Sans CJK HK"
        );
        assert_eq!(
            config.script_families(Script::Hiragana, "zh-Hans-CN"),
            &["Noto Sans CJK JP"]
        );
        assert_eq!(
            config.script_families(Script::Katakana, "zh-Hans-CN"),
            &["Noto Sans CJK JP"]
        );
        assert_eq!(
            config.script_families(Script::Hangul, "zh-Hans-CN"),
            &["Noto Sans CJK KR"]
        );
        assert_eq!(
            config.script_families(Script::Arabic, "zh-Hans-CN"),
            &["Noto Naskh Arabic"]
        );
        assert_eq!(
            config.script_families(Script::Tamil, "zh-Hans-CN"),
            &["Noto Sans Tamil"]
        );
        assert_eq!(
            config.script_families(Script::Syriac, "zh-Hans-CN")[0],
            "Noto Sans Syriac Estrangela"
        );
        assert_eq!(
            config.common,
            &[
                "Roboto",
                "Noto Sans Symbols",
                "Noto Sans CJK SC",
                "Noto Color Emoji",
            ]
        );
        let fallback = AndroidFallback(Box::leak(Box::new(config)));
        assert!(fallback.forbidden_fallback().contains(&"AndroidClock"));
    }
}

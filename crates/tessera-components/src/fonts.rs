//! Fonts loaded on demand when text uses their family or Unicode ranges.
//!
//! Text uses system fonts unless an application registers [`Fonts`], a
//! [`FontStylesheet`], or runtime font data via [`register_font_bytes`]. Web
//! builds bundle a startup font and load additional fonts from a CDN.

#[cfg(target_family = "wasm")]
mod web;

use std::{borrow::Cow, cell::RefCell, io, rc::Rc, sync::Arc};

use rustc_hash::FxHashMap;
use skrifa::FontRef;
use tessera_ui::{
    Asset, Dispatcher, EntryRegistry, LoadState, ModelStore, Resource, State, TesseraPackage,
    asset::Bytes, on,
};

pub use tessera_ui::FontAsset as Font;

use crate::pipelines::text::pipeline::{
    is_family_installed, register_font_source, uncovered_chars,
};

#[cfg(target_family = "wasm")]
use web::fetch;

/// An entry package supplying fonts on demand.
pub struct Fonts(
    /// Font sources available to this application.
    pub &'static [Font],
);

/// An entry package supplying the fonts declared by a CSS stylesheet's
/// `@font-face` rules, such as a web font CDN. Each rule's file is fetched when
/// text uses a character in its `unicode-range`.
///
/// Remote fonts are available on the web. Other platforms report the
/// stylesheet as unavailable; package fonts with [`Fonts`] instead.
pub struct FontStylesheet(
    /// Stylesheet URL.
    pub &'static str,
);

impl TesseraPackage for Fonts {
    fn register(self, _: &mut EntryRegistry) {
        let update = {
            let registry = registry();
            let mut registry = registry.borrow_mut();
            let mut added = false;
            for font in self.0 {
                let font = FontSource::from(*font);
                if !registry
                    .sources
                    .iter()
                    .any(|source| source.origin == font.origin)
                {
                    registry.sources.push(font);
                    added = true;
                }
            }
            if added {
                registry.revision += 1;
                Some((registry.dynamic_revision, registry.revision))
            } else {
                None
            }
        };
        if let Some((dynamic_revision, revision)) = update {
            dynamic_revision.set(revision);
        }
    }
}

impl TesseraPackage for FontStylesheet {
    fn register(self, _: &mut EntryRegistry) {
        let update = {
            let registry = registry();
            let mut registry = registry.borrow_mut();
            if !registry.stylesheets.iter().any(|sheet| sheet.url == self.0) {
                registry.stylesheets.push(Stylesheet::new(self.0));
                registry.revision += 1;
                Some((registry.dynamic_revision, registry.revision))
            } else {
                None
            }
        };
        if let Some((dynamic_revision, revision)) = update {
            dynamic_revision.set(revision);
        }
    }
}

struct Stylesheet {
    url: &'static str,
    faces: Option<Resource<Arc<[FontFace]>>>,
}

impl Stylesheet {
    fn new(url: &'static str) -> Self {
        Self { url, faces: None }
    }
}

#[derive(Clone)]
struct FontFace {
    family: String,
    src: String,
    ranges: Vec<(u32, u32)>,
}

#[derive(Clone, PartialEq)]
enum FontOrigin {
    Asset(Asset),
    Url(Arc<str>),
}

impl FontOrigin {
    fn load(&self) -> Resource<Arc<Vec<u8>>> {
        match self {
            Self::Asset(asset) => Resource::load(*asset, parse_font),
            Self::Url(url) => {
                let url = Arc::clone(url);
                Resource::spawn_local(async move {
                    let bytes = fetch(&url).await?;
                    on(Dispatcher::Default, async move { parse_font(bytes) }).await
                })
            }
        }
    }
}

#[derive(Clone)]
struct FontSource {
    origin: FontOrigin,
    family: Cow<'static, str>,
    fallback: Cow<'static, [(u32, u32)]>,
    coverage: Cow<'static, [(u32, u32)]>,
}

impl From<Font> for FontSource {
    fn from(font: Font) -> Self {
        Self {
            origin: FontOrigin::Asset(font.asset),
            family: font.family.into(),
            fallback: font.fallback.into(),
            coverage: font.coverage.into(),
        }
    }
}

struct FontRequest {
    font: FontSource,
    faces: Resource<Arc<Vec<u8>>>,
    /// Revision that installed the font; zero when it failed to load.
    installed: Option<u64>,
}

struct FontRegistry {
    _store: ModelStore,
    dynamic_revision: State<u64>,
    sources: Vec<FontSource>,
    stylesheets: Vec<Stylesheet>,
    requests: Vec<FontRequest>,
    revision: u64,
    prepare_cache: FxHashMap<Option<&'static str>, FxHashMap<Box<str>, u64>>,
    prepare_cache_len: usize,
    prepare_cache_version: (u64, usize, usize),
}

impl Default for FontRegistry {
    fn default() -> Self {
        let store = ModelStore::new();
        let dynamic_revision = store.model(|| State::new(0_u64)).with(|state| *state);
        #[cfg(target_family = "wasm")]
        let stylesheets = [
            "https://cdn.jsdelivr.net/npm/@fontsource-variable/roboto/index.css",
            "https://cdn.jsdelivr.net/npm/@fontsource-variable/noto-sans-sc/index.css",
        ]
        .map(Stylesheet::new)
        .into();
        #[cfg(not(target_family = "wasm"))]
        let stylesheets = Vec::new();
        Self {
            _store: store,
            dynamic_revision,
            sources: Vec::new(),
            stylesheets,
            requests: Vec::new(),
            revision: 0,
            prepare_cache: FxHashMap::default(),
            prepare_cache_len: 0,
            prepare_cache_version: (0, 0, 0),
        }
    }
}

fn registry() -> Rc<RefCell<FontRegistry>> {
    tessera_ui::runtime_resource::<RefCell<FontRegistry>>()
}

/// Registers font bytes into the current UI session.
///
/// Accepts TrueType, OpenType, font collection, or WOFF2 data. Pass
/// `Some(family)` to expose the faces under an explicit family name, or `None`
/// to keep the family names declared by the font tables.
///
/// Returns `true` when at least one supported face was registered. Mounted
/// text remeasures on the next frame.
///
/// # Examples
///
/// ```
/// use tessera_components::fonts::register_font_bytes;
/// use tessera_ui::RuntimeSession;
///
/// RuntimeSession::new().run(|| {
///     assert!(!register_font_bytes(Some("Custom Sans"), b"not a font"));
/// });
/// ```
pub fn register_font_bytes(family: Option<&str>, bytes: impl AsRef<[u8]>) -> bool {
    let Ok(decoded) = decode_font_bytes(bytes.as_ref()) else {
        return false;
    };
    if !register_font_source(family.unwrap_or(""), decoded, &[], &[]) {
        return false;
    }
    let (dynamic_revision, next_revision) = {
        let registry = registry();
        let mut registry = registry.borrow_mut();
        registry.revision += 1;
        (registry.dynamic_revision, registry.revision)
    };
    dynamic_revision.set(next_revision);
    true
}

pub(crate) fn prepare(text: &str, family: Option<&'static str>) -> Option<u64> {
    let dynamic_revision = registry().borrow().dynamic_revision;
    let dynamic_key = dynamic_revision.get();
    let registry = registry();
    let mut registry = registry.borrow_mut();
    let FontRegistry {
        sources,
        stylesheets,
        requests,
        revision,
        prepare_cache,
        prepare_cache_len,
        prepare_cache_version,
        ..
    } = &mut *registry;
    if sources.is_empty() && stylesheets.is_empty() {
        return Some(dynamic_key);
    }

    let version = (*revision, sources.len(), stylesheets.len());
    if *prepare_cache_version != version {
        prepare_cache.clear();
        *prepare_cache_len = 0;
        *prepare_cache_version = version;
    } else if let Some(&cached_key) = prepare_cache
        .get(&family)
        .and_then(|entries| entries.get(text))
    {
        return Some(dynamic_key.max(cached_key));
    }

    let initial_sources_len = sources.len();
    let mut pending = false;
    let mut named_loading = false;
    let mut key = dynamic_key;
    if let Some(family_name) = family {
        for font in &sources[..initial_sources_len] {
            if font.family != family_name || !named_needed(font, text) {
                continue;
            }
            match poll_request(font, requests, revision) {
                Some(installed) => key = key.max(installed),
                None => {
                    pending = true;
                    if font.coverage.is_empty() {
                        named_loading = true;
                    }
                }
            }
        }
    }

    if !named_loading {
        let uncovered = uncovered_chars(family, text);
        let needs_stylesheets = !stylesheets.is_empty()
            && (family.is_some_and(|name| !is_family_installed(name)) || !uncovered.is_empty());
        if needs_stylesheets {
            stylesheets.retain_mut(|sheet| {
                match sheet
                    .faces
                    .get_or_insert_with(|| {
                        let url = sheet.url;
                        Resource::spawn_local(async move { parse_stylesheet(fetch(url).await?) })
                    })
                    .get()
                {
                    LoadState::Loading => {
                        pending = true;
                        return true;
                    }
                    LoadState::Ready(faces) => {
                        sources.extend(faces.iter().map(|face| face.font(sheet.url)));
                    }
                    LoadState::Failed(_) => {}
                }
                false
            });
        }

        for (source_index, font) in sources.iter().enumerate() {
            let is_named = family == Some(&*font.family);
            if is_named && source_index < initial_sources_len {
                continue;
            }
            let is_needed = if is_named {
                named_needed(font, text)
            } else {
                fallback_needed(font, &uncovered)
            };
            if !is_needed {
                continue;
            }
            match poll_request(font, requests, revision) {
                Some(installed) => key = key.max(installed),
                None => pending = true,
            }
        }
    }

    if pending {
        return None;
    }

    let next_version = (*revision, sources.len(), stylesheets.len());
    if *prepare_cache_version != next_version {
        prepare_cache.clear();
        *prepare_cache_len = 0;
        *prepare_cache_version = next_version;
    }
    const MAX_PREPARE_CACHE_ENTRIES: usize = 1024;
    if *prepare_cache_len >= MAX_PREPARE_CACHE_ENTRIES {
        prepare_cache.clear();
        *prepare_cache_len = 0;
    }
    let entries = prepare_cache.entry(family).or_default();
    if entries.insert(Box::from(text), key).is_none() {
        *prepare_cache_len += 1;
    }
    Some(key)
}

fn poll_request(
    font: &FontSource,
    requests: &mut Vec<FontRequest>,
    revision: &mut u64,
) -> Option<u64> {
    let index = match requests
        .iter()
        .position(|request| request.font.origin == font.origin)
    {
        Some(index) => index,
        None => {
            requests.push(FontRequest {
                font: font.clone(),
                faces: font.origin.load(),
                installed: None,
            });
            requests.len() - 1
        }
    };
    let installed = match requests[index].installed {
        Some(installed) => installed,
        None => match requests[index].faces.get() {
            LoadState::Loading => return None,
            LoadState::Ready(bytes) => {
                if register_font_source(
                    &font.family,
                    Arc::clone(&bytes),
                    &font.fallback,
                    &font.coverage,
                ) {
                    *revision += 1;
                    *revision
                } else {
                    0
                }
            }
            LoadState::Failed(_) => 0,
        },
    };
    requests[index].installed = Some(installed);
    Some(installed)
}

fn contains(ranges: &[(u32, u32)], c: char) -> bool {
    ranges
        .iter()
        .any(|&(start, end)| (start..=end).contains(&(c as u32)))
}

fn named_needed(font: &FontSource, text: &str) -> bool {
    font.coverage.is_empty() || text.chars().any(|c| contains(&font.coverage, c))
}

fn fallback_needed(font: &FontSource, uncovered: &[char]) -> bool {
    !font.fallback.is_empty()
        && uncovered.iter().copied().any(|c| {
            (font.coverage.is_empty() || contains(&font.coverage, c)) && contains(&font.fallback, c)
        })
}

fn decode_font_bytes(raw: &[u8]) -> io::Result<Arc<Vec<u8>>> {
    let bytes = if raw.starts_with(b"wOF2") {
        wuff::decompress_woff2(raw).map_err(|error| io::Error::other(format!("{error:?}")))?
    } else {
        raw.to_vec()
    };
    if FontRef::from_index(&bytes, 0).is_err() {
        return Err(io::Error::other("font contains no supported faces"));
    }
    Ok(Arc::new(bytes))
}

fn parse_font(bytes: Bytes) -> io::Result<Arc<Vec<u8>>> {
    decode_font_bytes(&bytes)
}

#[cfg(not(target_family = "wasm"))]
async fn fetch(url: &str) -> io::Result<Bytes> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!("remote font {url} requires the web platform"),
    ))
}

fn parse_stylesheet(bytes: Bytes) -> io::Result<Arc<[FontFace]>> {
    let css = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
    Ok(css
        .split("@font-face")
        .skip(1)
        .filter_map(|rule| {
            let rule = &rule[rule.find('{')? + 1..rule.find('}')?];
            let property = |name: &str| {
                rule.split(';').find_map(|declaration| {
                    let (key, value) = declaration.split_once(':')?;
                    (key.trim() == name).then(|| value.trim())
                })
            };
            let src = property("src")?;
            let src = &src[src.find("url(")? + 4..];
            let src = src[..src.find(')')?].trim_matches(['"', '\'']);
            let ranges = property("unicode-range").map_or_else(
                || vec![(0, 0x10ffff)],
                |ranges| {
                    ranges
                        .split(',')
                        .filter_map(|range| {
                            let range = range.trim().strip_prefix("U+")?;
                            let (start, end) = range.split_once('-').unwrap_or((range, range));
                            let parse = |value: &str, fill| {
                                u32::from_str_radix(&value.replace('?', fill), 16).ok()
                            };
                            Some((parse(start, "0")?, parse(end, "F")?))
                        })
                        .collect()
                },
            );
            Some(FontFace {
                family: property("font-family")?
                    .trim_matches(['"', '\''])
                    .to_owned(),
                src: src.to_owned(),
                ranges,
            })
        })
        .collect())
}

impl FontFace {
    fn font(&self, stylesheet: &str) -> FontSource {
        let url = if self.src.contains("://") {
            self.src.clone()
        } else {
            let base = &stylesheet[..stylesheet.rfind('/').map_or(0, |end| end + 1)];
            format!("{base}{}", self.src.trim_start_matches("./"))
        };
        FontSource {
            origin: FontOrigin::Url(url.into()),
            family: self.family.clone().into(),
            fallback: self.ranges.clone().into(),
            coverage: self.ranges.clone().into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        future::poll_fn,
        task::{Poll, Waker},
    };

    use tessera_foundation::modifier::ModifierExt as _;
    use tessera_ui::{
        Dp, Modifier,
        testing::{UiTest, WorkPhase},
    };

    use super::*;

    #[test]
    fn stylesheet_rules_resolve_files_and_unicode_ranges() {
        let css = br#"
            /* latin */
            @font-face {
              font-family: 'Example Sans';
              src: url(./files/latin.woff2) format('woff2');
              unicode-range: U+0000-00FF, U+4??, U+2014;
            }
            @font-face { font-family: "Other"; src: url("https://cdn.test/other.ttf"); }
        "#;
        let fonts = parse_stylesheet(Bytes::from(&css[..]))
            .unwrap()
            .iter()
            .map(|face| face.font("https://cdn.test/sans/index.css"))
            .collect::<Vec<_>>();
        assert!(
            fonts[0].origin == FontOrigin::Url("https://cdn.test/sans/files/latin.woff2".into())
        );
        assert_eq!(fonts[0].family, "Example Sans");
        assert_eq!(
            *fonts[0].coverage,
            [(0, 0xff), (0x400, 0x4ff), (0x2014, 0x2014)]
        );
        assert!(fonts[1].origin == FontOrigin::Url("https://cdn.test/other.ttf".into()));
        assert_eq!(*fonts[1].coverage, [(0, 0x10ffff)]);
    }

    #[test]
    fn register_font_bytes_accepts_named_default_and_rejects_invalid_bytes() {
        let roboto = include_bytes!("../assets/Roboto-Regular.ttf");
        tessera_ui::RuntimeSession::new().run(|| {
            assert!(!register_font_bytes(None, b"invalid"));
            assert!(!register_font_bytes(Some("Invalid Font"), b"invalid"));
            assert!(register_font_bytes(Some("Runtime Custom"), roboto));
            assert!(register_font_bytes(None, roboto));
            let mut engine = crate::pipelines::text::pipeline::shaping_engine();
            assert!(
                engine
                    .font_cx
                    .collection
                    .family_id("Runtime Custom")
                    .is_some()
            );
            assert!(engine.font_cx.collection.family_id("Roboto").is_some());
        });
    }

    #[tessera_ui::tessera]
    fn late_font_fixture() {
        crate::md3::text::text("Hello")
            .modifier(Modifier::new().size(Dp(120.0), Dp(32.0)))
            .style(crate::md3::theme::TextStyle {
                font_family: Some("Runtime Late Font"),
                ..Default::default()
            });
    }

    #[test]
    fn register_font_bytes_remeasures_and_repaints_fixed_size_mounted_text() {
        let mut ui = UiTest::new()
            .with_render_graph()
            .content(late_font_fixture)
            .viewport(240, 80);
        ui.frame();
        assert_eq!(
            ui.run(|| prepare("Hello", Some("Runtime Late Font"))),
            Some(0)
        );
        let registered = ui.run(|| {
            register_font_bytes(
                Some("Runtime Late Font"),
                include_bytes!("../assets/Roboto-Regular.ttf"),
            )
        });
        assert!(registered);
        ui.frames(1);
        assert!(
            ui.work().phase(WorkPhase::Measure).count() > 0,
            "mounted text must remeasure after runtime font registration"
        );
        assert!(
            ui.work().phase(WorkPhase::Paint).count() > 0,
            "mounted fixed-size text must repaint after runtime font registration"
        );
        assert!(matches!(
            ui.run(|| prepare("Hello", Some("Runtime Late Font"))),
            Some(revision) if revision > 0
        ));
    }

    #[tessera_ui::tessera]
    fn async_font_fixture() {
        crate::md3::text::text("Hello")
            .modifier(Modifier::new().size(Dp(120.0), Dp(32.0)))
            .style(crate::md3::theme::TextStyle {
                font_family: Some("Async Slice Font"),
                ..Default::default()
            });
    }

    #[test]
    fn async_font_completion_repaints_fixed_size_text_without_bounds_change() {
        type Gate = Rc<RefCell<(Option<io::Result<Arc<Vec<u8>>>>, Option<Waker>)>>;

        let mut ui = UiTest::new()
            .with_render_graph()
            .content(async_font_fixture)
            .viewport(240, 80);
        let gate: Gate = ui.run(|| {
            let gate: Gate = Rc::new(RefCell::new((None, None)));
            let observed = Rc::clone(&gate);
            let faces = Resource::spawn_local(poll_fn(move |cx| {
                let mut state = observed.borrow_mut();
                if let Some(result) = state.0.take() {
                    Poll::Ready(result)
                } else {
                    state.1 = Some(cx.waker().clone());
                    Poll::Pending
                }
            }));
            let font = FontSource {
                origin: FontOrigin::Url("https://cdn.test/async-slice.woff2".into()),
                family: "Async Slice Font".into(),
                fallback: (&[][..]).into(),
                coverage: (&[][..]).into(),
            };
            let registry = registry();
            let mut registry = registry.borrow_mut();
            registry.sources.push(font.clone());
            registry.requests.push(FontRequest {
                font,
                faces,
                installed: None,
            });
            gate
        });

        ui.frame();
        assert_eq!(ui.run(|| prepare("Hello", Some("Async Slice Font"))), None);

        ui.run(|| {
            let decoded =
                decode_font_bytes(include_bytes!("../assets/Roboto-Regular.ttf")).unwrap();
            let waker = {
                let mut state = gate.borrow_mut();
                state.0 = Some(Ok(decoded));
                state.1.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        });

        // First frame polls the woken local future and enqueues session delivery;
        // the next frame flushes delivery and must remeasure and repaint in place.
        ui.frames(1);
        ui.frames(1);
        assert!(
            matches!(
                ui.run(|| prepare("Hello", Some("Async Slice Font"))),
                Some(revision) if revision > 0
            ),
            "async font source must install when its resource resolves"
        );
        assert!(
            ui.work().phase(WorkPhase::Measure).count() > 0,
            "fixed-size text must remeasure once pending async fonts finish loading"
        );
        assert!(
            ui.work().phase(WorkPhase::Paint).count() > 0,
            "fixed-size text must record draw commands once pending async fonts finish loading"
        );
    }

    #[test]
    fn installed_named_family_skips_pending_fallbacks_for_covered_glyphs() {
        let roboto = include_bytes!("../assets/Roboto-Regular.ttf");
        tessera_ui::RuntimeSession::new().run(|| {
            assert!(register_font_bytes(Some("Bundled Primary"), roboto));
            {
                let pending_sheet = Resource::spawn_local(std::future::pending());
                let pending_fallback = Resource::spawn_local(std::future::pending());
                let pending_emoji = Resource::spawn_local(std::future::pending());
                let fallback_source = FontSource {
                    origin: FontOrigin::Url("https://cdn.test/latin-fallback.woff2".into()),
                    family: "Remote Fallback".into(),
                    fallback: (&[(0x0000, 0x00ff)][..]).into(),
                    coverage: (&[(0x0000, 0x00ff)][..]).into(),
                };
                let emoji_source = FontSource {
                    origin: FontOrigin::Url("https://cdn.test/emoji-fallback.woff2".into()),
                    family: "Remote Emoji".into(),
                    fallback: (&[(0x1f600, 0x1f64f)][..]).into(),
                    coverage: (&[(0x1f600, 0x1f64f)][..]).into(),
                };
                let registry = registry();
                let mut registry = registry.borrow_mut();
                registry.stylesheets.push(Stylesheet {
                    url: "https://cdn.test/unused.css",
                    faces: Some(pending_sheet),
                });
                registry.sources.push(fallback_source.clone());
                registry.sources.push(emoji_source.clone());
                registry.requests.push(FontRequest {
                    font: fallback_source,
                    faces: pending_fallback,
                    installed: None,
                });
                registry.requests.push(FontRequest {
                    font: emoji_source,
                    faces: pending_emoji,
                    installed: None,
                });
            }

            assert!(
                prepare("Hello\nWorld", Some("Bundled Primary")).is_some(),
                "characters covered by the installed named family must not block on fallback fonts or stylesheets"
            );
            assert_eq!(
                prepare("Hello \u{1f600}", Some("Bundled Primary")),
                None,
                "characters missing from the installed named family must still request fallback fonts"
            );
        });
    }
}

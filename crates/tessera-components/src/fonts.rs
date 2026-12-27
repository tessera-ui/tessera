//! Fonts loaded on demand when text uses their family or Unicode ranges.
//!
//! Text uses system fonts unless an application registers [`Fonts`], a
//! [`FontStylesheet`], or runtime font data via [`register_font_bytes`]. Web
//! builds bundle a startup font and load additional fonts from a CDN.

#[cfg(target_family = "wasm")]
mod web;

use std::{borrow::Cow, cell::RefCell, io, rc::Rc, sync::Arc};

use skrifa::FontRef;
use tessera_ui::{
    Asset, Dispatcher, EntryRegistry, LoadState, ModelStore, Resource, State, TesseraPackage,
    asset::Bytes, on,
};

pub use tessera_ui::FontAsset as Font;

use crate::pipelines::text::pipeline::register_font_source;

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
        ..
    } = &mut *registry;
    let mut pending = false;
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
    let mut key = dynamic_key;
    for font in sources.iter().filter(|font| needed(font, family, text)) {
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
                LoadState::Loading => {
                    pending = true;
                    continue;
                }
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
        key = key.max(installed);
    }
    (!pending).then_some(key)
}

fn needed(font: &FontSource, family: Option<&str>, text: &str) -> bool {
    let contains = |ranges: &[(u32, u32)], c: char| {
        ranges
            .iter()
            .any(|&(start, end)| (start..=end).contains(&(c as u32)))
    };
    let named = family == Some(&*font.family);
    (named && font.coverage.is_empty())
        || text.chars().any(|c| {
            (font.coverage.is_empty() || contains(&font.coverage, c))
                && (named || contains(&font.fallback, c))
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
        crate::md3::text::text("Hello").style(crate::md3::theme::TextStyle {
            font_family: Some("Runtime Late Font"),
            ..Default::default()
        });
    }

    #[test]
    fn register_font_bytes_invalidates_mounted_text_on_next_frame() {
        let mut ui = tessera_ui::testing::UiTest::new()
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
            ui.work()
                .phase(tessera_ui::testing::WorkPhase::Measure)
                .count()
                > 0,
            "mounted text must remeasure after runtime font registration"
        );
        assert!(matches!(
            ui.run(|| prepare("Hello", Some("Runtime Late Font"))),
            Some(revision) if revision > 0
        ));
    }
}

//! Text processing: normalization, transliteration, homoglyphs.

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;
use unicode_normalization::UnicodeNormalization;

use crate::error::Error;

/// Cyrillic-to-latin and latin-to-cyrillic maps, built from one table.
type TransliterationMaps = (HashMap<char, String>, HashMap<String, char>);

#[derive(Debug, Clone)]
pub struct TextProcessor {
    pub normalize_text: bool,
    pub aggressive_normalize: bool,
    pub transliterate: bool,
    pub replace_homoglyphs: bool,
    unicode_mappings: HashMap<char, Option<char>>,
    homoglyph_map: HashMap<char, char>,
    cyrillic_to_latin: HashMap<char, String>,
    latin_to_cyrillic: HashMap<String, char>,
}

#[derive(Debug, Deserialize)]
struct UnicodeMappingsFile {
    #[serde(flatten)]
    categories: HashMap<String, HashMap<String, String>>,
}

#[derive(Debug, Deserialize)]
struct HomoglyphsFile(HashMap<String, Vec<String>>);

#[derive(Debug, Deserialize)]
struct TransliterationFile {
    cyrillic_to_latin: HashMap<String, String>,
}

impl TextProcessor {
    pub fn new(
        normalize_text: bool,
        aggressive_normalize: bool,
        transliterate: bool,
        replace_homoglyphs: bool,
    ) -> Self {
        Self {
            normalize_text,
            aggressive_normalize,
            transliterate,
            replace_homoglyphs,
            unicode_mappings: HashMap::new(),
            homoglyph_map: HashMap::new(),
            cyrillic_to_latin: HashMap::new(),
            latin_to_cyrillic: HashMap::new(),
        }
    }

    /// Load the normalization tables from a `data/` directory.
    ///
    /// # Errors
    /// [`Error::Io`] or [`Error::Json`].
    pub fn load_from_dir(&mut self, data_dir: &Path) -> Result<(), Error> {
        let unicode_content = read(data_dir, "unicode_mappings.json")?;
        let homoglyph_content = read(data_dir, "homoglyphs.json")?;
        let translit_content = read(data_dir, "transliteration.json")?;
        self.load_from_str(&unicode_content, &homoglyph_content, &translit_content)
    }

    /// Load the normalization tables from string contents.
    ///
    /// # Errors
    /// [`Error::Json`] if a table is malformed.
    pub fn load_from_str(
        &mut self,
        unicode_mappings_json: &str,
        homoglyphs_json: &str,
        transliteration_json: &str,
    ) -> Result<(), Error> {
        self.unicode_mappings = Self::parse_unicode_mappings(unicode_mappings_json)?;
        self.homoglyph_map = Self::parse_homoglyph_map(homoglyphs_json)?;

        if self.transliterate {
            let (cyrillic_to_latin, latin_to_cyrillic) =
                Self::parse_transliteration(transliteration_json)?;
            self.cyrillic_to_latin = cyrillic_to_latin;
            self.latin_to_cyrillic = latin_to_cyrillic;
        }

        Ok(())
    }

    /// Each character's replacement; an empty one drops the character.
    fn parse_unicode_mappings(content: &str) -> Result<HashMap<char, Option<char>>, Error> {
        let data: UnicodeMappingsFile = parse(content, "unicode_mappings.json")?;

        let mut mappings = HashMap::new();
        for category in data.categories.values() {
            for (k, v) in category {
                if let Some(from) = k.chars().next() {
                    mappings.insert(from, v.chars().next());
                }
            }
        }
        Ok(mappings)
    }

    fn parse_homoglyph_map(content: &str) -> Result<HashMap<char, char>, Error> {
        let data: HomoglyphsFile = parse(content, "homoglyphs.json")?;

        let mut map = HashMap::new();
        for (standard, variants) in data.0 {
            let standard_char = standard.chars().next();
            if let Some(std_c) = standard_char {
                for variant in variants {
                    if let Some(var_c) = variant.chars().next() {
                        map.insert(var_c, std_c);
                    }
                }
            }
        }
        Ok(map)
    }

    fn parse_transliteration(content: &str) -> Result<TransliterationMaps, Error> {
        let data: TransliterationFile = parse(content, "transliteration.json")?;

        let mut cyrillic_to_latin = HashMap::new();
        let mut latin_to_cyrillic = HashMap::new();

        for (k, v) in data.cyrillic_to_latin {
            if let Some(cyr) = k.chars().next() {
                cyrillic_to_latin.insert(cyr, v.clone());
                latin_to_cyrillic.insert(v, cyr);
            }
        }
        Ok((cyrillic_to_latin, latin_to_cyrillic))
    }

    /// Single-pass normalization: unicode mappings + filter + collapse whitespace.
    /// Merges normalize_text and aggressive_normalize to avoid duplicate passes.
    fn normalize_unicode_and_filter(&self, text: &str, allow_underscore: bool) -> String {
        let text = text.nfkc().collect::<String>();
        let filtered: String = text
            .to_lowercase()
            .chars()
            .filter_map(|c| self.unicode_mappings.get(&c).copied().unwrap_or(Some(c)))
            .filter(|c| c.is_alphanumeric() || c.is_whitespace() || (allow_underscore && *c == '_'))
            .collect();
        filtered.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn transliterate_char(&self, c: char, to_latin: bool) -> String {
        if to_latin {
            self.cyrillic_to_latin
                .get(&c)
                .cloned()
                .unwrap_or_else(|| c.to_string())
        } else {
            let mut s = String::new();
            s.push(c);
            self.latin_to_cyrillic
                .get(&s)
                .map(|&cyr| cyr.to_string())
                .unwrap_or_else(|| c.to_string())
        }
    }

    fn transliterate(&self, text: &str, to_latin: bool) -> String {
        if to_latin {
            text.chars()
                .map(|c| self.transliterate_char(c, true))
                .collect::<Vec<_>>()
                .join("")
        } else {
            let mut result = String::new();
            let mut i = 0;
            let chars: Vec<char> = text.chars().collect();
            while i < chars.len() {
                let mut matched = false;
                for len in (1..=4).rev() {
                    if i + len <= chars.len() {
                        let chunk: String = chars[i..i + len].iter().collect();
                        if let Some(&cyr) = self.latin_to_cyrillic.get(&chunk) {
                            result.push(cyr);
                            i += len;
                            matched = true;
                            break;
                        }
                    }
                }
                if !matched {
                    result.push(chars[i]);
                    i += 1;
                }
            }
            result
        }
    }

    fn replace_homoglyphs(&self, text: &str) -> String {
        text.chars()
            .map(|c| *self.homoglyph_map.get(&c).unwrap_or(&c))
            .collect()
    }

    #[inline]
    fn contains_cyrillic(text: &str) -> bool {
        text.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
    }

    pub fn process_text(&self, text: &str) -> String {
        let mut txt = if self.normalize_text || self.aggressive_normalize {
            let allow_underscore = self.normalize_text && !self.aggressive_normalize;
            self.normalize_unicode_and_filter(text, allow_underscore)
        } else {
            text.to_string()
        };

        // Homoglyphs must be folded BEFORE transliteration. The other way round,
        // transliteration maps latin `s` to cyrillic `с`, which the homoglyph pass
        // then folds back to latin `c` - making `s` and `c` (and `h` and `x`)
        // indistinguishable, so `sock` matched `cock` and `disk` matched `dick`.
        if self.replace_homoglyphs {
            txt = self.replace_homoglyphs(&txt);
        }
        if self.transliterate {
            if Self::contains_cyrillic(&txt) {
                txt = self.transliterate(&txt, true);
            }
            txt = self.transliterate(&txt, false);
        }
        txt
    }
}

fn read(dir: &Path, name: &str) -> Result<String, Error> {
    let path = dir.join(name);
    std::fs::read_to_string(&path).map_err(|source| Error::Io { path, source })
}

fn parse<T: serde::de::DeserializeOwned>(content: &str, resource: &str) -> Result<T, Error> {
    serde_json::from_str(content).map_err(|source| Error::Json {
        resource: resource.to_string(),
        source,
    })
}

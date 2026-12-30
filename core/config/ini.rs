//! Minimal INI reader/writer for desktop configuration.
//!
//! The format is intentionally small: sections, `key=value` pairs, `#`/`;`
//! comments, and backslash escapes for control characters.

use std::{collections::HashMap, fmt::Write};

#[derive(Default)]
pub struct Ini {
    sections: HashMap<String, HashMap<String, String>>,
}

impl Ini {
    pub fn parse(text: &str) -> Self {
        let mut ini = Self::default();
        let mut values = ini.sections.entry(String::new()).or_default();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                values = ini.sections.entry(name.trim().to_owned()).or_default();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            if key.is_empty() {
                continue;
            }
            values.insert(key.to_owned(), unescape(value.trim()));
        }
        ini
    }

    pub fn value(&self, section: &str, key: &str) -> Option<&str> {
        self.sections
            .get(section)
            .and_then(|values| values.get(key))
            .map(String::as_str)
    }

    pub fn has_section(&self, section: &str) -> bool {
        self.sections.contains_key(section)
    }

    pub fn section_entries(&self, section: &str) -> impl Iterator<Item = (&str, &str)> {
        self.sections
            .get(section)
            .into_iter()
            .flat_map(|values| values.iter())
            .map(|(key, value)| (key.as_str(), value.as_str()))
    }

    pub fn sections_starting_with<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a str> {
        self.sections
            .keys()
            .map(String::as_str)
            .filter(move |name| name.starts_with(prefix))
    }
}

#[derive(Default)]
pub struct IniWriter(String);

impl IniWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn section(&mut self, name: &str) {
        if !self.0.is_empty() {
            self.0.push('\n');
        }
        writeln!(self.0, "[{name}]").unwrap();
    }

    pub fn set(&mut self, key: &str, value: impl ToString) {
        self.0.push_str(key);
        self.0.push('=');
        for character in value.to_string().chars() {
            match character {
                '\\' => self.0.push_str("\\\\"),
                '\n' => self.0.push_str("\\n"),
                '\r' => self.0.push_str("\\r"),
                '\t' => self.0.push_str("\\t"),
                other => self.0.push(other),
            }
        }
        self.0.push('\n');
    }

    pub fn set_optional(&mut self, key: &str, value: Option<&str>) {
        self.set(key, value.unwrap_or("-"));
    }

    pub fn finish(mut self) -> String {
        self.0.push('\n');
        self.0
    }
}

fn unescape(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            result.push(character);
            continue;
        }
        match characters.next() {
            Some('n') => result.push('\n'),
            Some('r') => result.push('\r'),
            Some('t') => result.push('\t'),
            Some('\\') => result.push('\\'),
            Some(other) => {
                result.push('\\');
                result.push(other);
            }
            None => result.push('\\'),
        }
    }
    result
}

pub fn parse_bool(value: &str) -> Option<bool> {
    match value {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_sections_and_escapes() {
        let mut writer = IniWriter::new();
        writer.section("meta");
        writer.set("version", 2);
        writer.section("file.0");
        writer.set("path", "/tmp/a=b;c\\d\nline");
        writer.set("items", "0:1,2:3");
        let text = writer.finish();
        let ini = Ini::parse(&text);
        assert_eq!(ini.value("meta", "version"), Some("2"));
        assert_eq!(ini.value("file.0", "path"), Some("/tmp/a=b;c\\d\nline"));
        assert_eq!(ini.value("file.0", "items"), Some("0:1,2:3"));
    }

    #[test]
    fn reopening_a_section_does_not_leak_values_to_the_previous_one() {
        let mut writer = IniWriter::new();
        writer.section("a");
        writer.set("one", 1);
        writer.section("b");
        writer.set("two", 2);
        writer.section("a");
        writer.set("two", 3);
        let ini = Ini::parse(&writer.finish());
        assert_eq!(ini.value("a", "one"), Some("1"));
        assert_eq!(ini.value("a", "two"), Some("3"));
        assert_eq!(ini.value("b", "two"), Some("2"));
    }

    #[test]
    fn ignores_comments_and_blank_lines() {
        let ini = Ini::parse("# c\n\n[s]\n; c\nk=v\n");
        assert_eq!(ini.value("s", "k"), Some("v"));
    }
}

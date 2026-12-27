//! These embedded dictionaries are deliberately restricted to flat JSON strings.
use std::{collections::BTreeMap, sync::OnceLock};
const EN: &str = include_str!("../../../locales/en.json");
type Dictionary = BTreeMap<&'static str, &'static str>;
fn parse(data: &'static str) -> Dictionary {
    let inner = data
        .trim()
        .strip_prefix('{')
        .unwrap()
        .strip_suffix('}')
        .unwrap();
    let mut table = BTreeMap::new();
    for line in inner.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (k, v) = line.trim_end_matches(',').split_once(':').unwrap();
        fn string(s: &str) -> &str {
            let s = s
                .trim()
                .strip_prefix('"')
                .unwrap()
                .strip_suffix('"')
                .unwrap();
            assert!(!s.is_empty() && !s.contains(['"', '\\']));
            s
        }
        assert!(table.insert(string(k), string(v)).is_none());
    }
    table
}
pub fn tr(key: &str) -> &'static str {
    static STRINGS: OnceLock<Dictionary> = OnceLock::new();
    STRINGS.get_or_init(|| parse(EN))[key]
}
#[test]
fn language_samples_match() {
    let en = parse(EN);
    let zh = parse(include_str!("../../../locales/zh-CN.example.json"));
    assert!(en.keys().eq(zh.keys()));
    let slots = |text: &str| {
        let mut names: Vec<_> = text
            .split('{')
            .skip(1)
            .map(|s| s.split_once('}').unwrap().0.to_owned())
            .collect();
        names.sort();
        names
    };
    for (key, val) in en {
        assert_eq!(slots(val), slots(zh[key]), "{key}")
    }
}

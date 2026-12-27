//! Input methods and keyboard layouts. Pure data and helpers with no Windows dependency.

/// How Windows identifies and activates an input method profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Profile {
    /// Classic keyboard layout (8-hex KLID and loaded HKL).
    Layout { klid: u32, hkl: isize },
    /// TSF Text Input Processor (e.g. Microsoft Japanese IME, Vietnamese Telex, VNI).
    Tip { clsid: u128, profile: u128, hkl: isize },
}

impl Profile {
    pub fn hkl(&self) -> isize {
        match *self {
            Profile::Layout { hkl, .. } | Profile::Tip { hkl, .. } => hkl,
        }
    }
}

/// An input method currently enabled for the user session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputMethod {
    /// Canonical `InstallLayoutOrTip` string:
    /// - Layout: `"0409:00000409"`
    /// - TIP:    `"0411:{03B5835F-F03C-411B-9CE2-AA23E1171E36}{A76C93D9-5523-4E90-AAFA-4DB112F9AC76}"`
    pub id: String,
    pub langid: u16,
    /// Three-letter uppercase badge shown on the bar, e.g. `"ENG"`, `"VIE"`, `"JPN"`.
    pub code: String,
    /// Localized language name, e.g. `"English (United States)"`.
    pub language: String,
    /// Layout or IME display name, e.g. `"US"`, `"Vietnamese Telex"`, `"Microsoft IME"`.
    pub layout: String,
    pub profile: Profile,
    pub active: bool,
}

/// An input method installed in Windows that can be added to the user's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvailableInput {
    pub id: String,
    pub langid: u16,
    pub code: String,
    pub language: String,
    pub layout: String,
    pub is_tip: bool,
}

/// Packs a Windows GUID's fields into a `u128` preserving exact field order for formatting.
pub fn pack_guid(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> u128 {
    let mut b = [0u8; 16];
    b[0..4].copy_from_slice(&data1.to_be_bytes());
    b[4..6].copy_from_slice(&data2.to_be_bytes());
    b[6..8].copy_from_slice(&data3.to_be_bytes());
    b[8..16].copy_from_slice(&data4);
    u128::from_be_bytes(b)
}

/// Unpacks a `u128` produced by [`pack_guid`] back into `(data1, data2, data3, data4)`.
pub fn unpack_guid(v: u128) -> (u32, u16, u16, [u8; 8]) {
    let b = v.to_be_bytes();
    let d1 = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let d2 = u16::from_be_bytes([b[4], b[5]]);
    let d3 = u16::from_be_bytes([b[6], b[7]]);
    let d4 = [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]];
    (d1, d2, d3, d4)
}

/// Formats a packed GUID in uppercase braced registry / `InstallLayoutOrTip` form.
pub fn format_guid(v: u128) -> String {
    let (d1, d2, d3, d4) = unpack_guid(v);
    format!("{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}", d1, d2, d3, d4[0], d4[1], d4[2], d4[3], d4[4], d4[5], d4[6], d4[7])
}

/// Canonical `InstallLayoutOrTip` id for a classic keyboard layout.
pub fn format_layout_id(langid: u16, klid: u32) -> String {
    format!("{langid:04X}:{klid:08X}")
}

/// Canonical `InstallLayoutOrTip` id for a TSF Text Input Processor profile.
pub fn format_tip_id(langid: u16, clsid: u128, profile: u128) -> String {
    format!("{langid:04X}:{}{}", format_guid(clsid), format_guid(profile))
}

/// Short uppercase badge for the bar (`ENG`, `VIE`, `JPN`).
///
/// Uses `iso3` (`LOCALE_SISO639LANGNAME2`, e.g. `"eng"`, `"vie"`, `"jpn"`) when present,
/// falling back to the leading ASCII letters of `locale_tag` or `"KEY"`.
pub fn badge_code(iso3: &str, locale_tag: &str) -> String {
    let clean = |s: &str| -> String { s.chars().filter(|c| c.is_ascii_alphabetic()).take(3).collect::<String>().to_ascii_uppercase() };
    let primary = clean(iso3);
    if !primary.is_empty() {
        return primary;
    }
    let fallback = clean(locale_tag.split('-').next().unwrap_or(locale_tag));
    if !fallback.is_empty() {
        fallback
    } else {
        "KEY".into()
    }
}

/// The currently active input method, falling back to the first enabled item.
pub fn active(list: &[InputMethod]) -> Option<&InputMethod> {
    list.iter().find(|m| m.active).or_else(|| list.first())
}

/// The id of the input method `delta` positions from the active one (wrapping around),
/// if cycling is possible.
pub fn step_id(list: &[InputMethod], delta: isize) -> Option<&str> {
    if list.len() < 2 {
        return None;
    }
    let cur = list.iter().position(|m| m.active).unwrap_or(0);
    let idx = (cur as isize + delta).rem_euclid(list.len() as isize) as usize;
    Some(&list[idx].id)
}

/// The id of the input method after the active one (wrapping around), if cycling is possible.
pub fn next_id(list: &[InputMethod]) -> Option<&str> {
    step_id(list, 1)
}

/// The last remaining input method must never be removed.
pub fn can_remove(list: &[InputMethod]) -> bool {
    list.len() > 1
}

/// Filters installed input methods to those not yet enabled and matching every search term.
pub fn filter_available<'a>(all: &'a [AvailableInput], enabled: &[InputMethod], query: &str) -> Vec<&'a AvailableInput> {
    let terms: Vec<String> = query.split_whitespace().map(|t| t.to_lowercase()).collect();
    all.iter()
        .filter(|a| !enabled.iter().any(|e| e.id.eq_ignore_ascii_case(&a.id)))
        .filter(|a| {
            if terms.is_empty() {
                return true;
            }
            let code = a.code.to_lowercase();
            let lang = a.language.to_lowercase();
            let layout = a.layout.to_lowercase();
            let id = a.id.to_lowercase();
            terms.iter().all(|t| code.contains(t) || lang.contains(t) || layout.contains(t) || id.contains(t))
        })
        .collect()
}

/// Tooltip / accessible summary combining language and layout name without duplication.
pub fn display_label(language: &str, layout: &str) -> String {
    if layout.is_empty() || layout.eq_ignore_ascii_case(language) {
        language.to_string()
    } else if language.is_empty() {
        layout.to_string()
    } else {
        format!("{language} – {layout}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, code: &str, active: bool) -> InputMethod {
        InputMethod { id: id.into(), langid: 0x0409, code: code.into(), language: code.into(), layout: "US".into(), profile: Profile::Layout { klid: 0x0409, hkl: 0x04090409 }, active }
    }

    #[test]
    fn badge_codes_use_iso3_and_fallback() {
        assert_eq!(badge_code("eng", "en-US"), "ENG");
        assert_eq!(badge_code("vie", "vi-VN"), "VIE");
        assert_eq!(badge_code("jpn", "ja-JP"), "JPN");
        assert_eq!(badge_code("", "fr-FR"), "FR");
        assert_eq!(badge_code("  ", "de-DE"), "DE");
        assert_eq!(badge_code("", ""), "KEY");
    }

    #[test]
    fn guid_pack_unpack_and_ids_match_windows_format() {
        let clsid = pack_guid(0x03B5835F, 0xF03C, 0x411B, [0x9C, 0xE2, 0xAA, 0x23, 0xE1, 0x17, 0x1E, 0x36]);
        let profile = pack_guid(0xA76C93D9, 0x5523, 0x4E90, [0xAA, 0xFA, 0x4D, 0xB1, 0x12, 0xF9, 0xAC, 0x76]);
        assert_eq!(unpack_guid(clsid), (0x03B5835F, 0xF03C, 0x411B, [0x9C, 0xE2, 0xAA, 0x23, 0xE1, 0x17, 0x1E, 0x36]));
        assert_eq!(format_layout_id(0x0409, 0x00000409), "0409:00000409");
        assert_eq!(format_tip_id(0x0411, clsid, profile), "0411:{03B5835F-F03C-411B-9CE2-AA23E1171E36}{A76C93D9-5523-4E90-AAFA-4DB112F9AC76}");
    }

    #[test]
    fn active_next_and_remove_guard() {
        assert!(active(&[]).is_none());
        assert_eq!(next_id(&[]), None);
        assert!(!can_remove(&[]));

        let one = vec![sample("0409:00000409", "ENG", true)];
        assert_eq!(active(&one).unwrap().code, "ENG");
        assert_eq!(next_id(&one), None);
        assert_eq!(step_id(&one, -1), None);
        assert!(!can_remove(&one));

        let three = vec![sample("0409:00000409", "ENG", false), sample("042A:0000042A", "VIE", true), sample("0411:TIP", "JPN", false)];
        assert!(can_remove(&three));
        assert_eq!(active(&three).unwrap().code, "VIE");
        assert_eq!(next_id(&three), Some("0411:TIP"));
        assert_eq!(step_id(&three, -1), Some("0409:00000409"));

        let wrap = vec![sample("0409:00000409", "ENG", false), sample("042A:0000042A", "VIE", false), sample("0411:TIP", "JPN", true)];
        assert_eq!(next_id(&wrap), Some("0409:00000409"));

        let wrap_back = vec![sample("0409:00000409", "ENG", true), sample("042A:0000042A", "VIE", false), sample("0411:TIP", "JPN", false)];
        assert_eq!(step_id(&wrap_back, -1), Some("0411:TIP"));
    }

    #[test]
    fn filter_excludes_enabled_and_matches_all_terms() {
        let enabled = vec![sample("0409:00000409", "ENG", true)];
        let all = vec![
            AvailableInput { id: "0409:00000409".into(), langid: 0x0409, code: "ENG".into(), language: "English (United States)".into(), layout: "US".into(), is_tip: false },
            AvailableInput { id: "042A:{C2CB2CF0}{5FB02EC5}".into(), langid: 0x042A, code: "VIE".into(), language: "Vietnamese (Vietnam)".into(), layout: "Vietnamese Telex".into(), is_tip: true },
            AvailableInput {
                id: "042A:{C2CB2CF0}{591AE943}".into(),
                langid: 0x042A,
                code: "VIE".into(),
                language: "Vietnamese (Vietnam)".into(),
                layout: "Vietnamese Number Key-Based".into(),
                is_tip: true,
            },
            AvailableInput { id: "0411:{03B5835F}{A76C93D9}".into(), langid: 0x0411, code: "JPN".into(), language: "Japanese (Japan)".into(), layout: "Microsoft IME".into(), is_tip: true },
        ];

        assert_eq!(filter_available(&all, &enabled, "").len(), 3);
        let telex = filter_available(&all, &enabled, "vie telex");
        assert_eq!(telex.len(), 1);
        assert_eq!(telex[0].layout, "Vietnamese Telex");
        assert_eq!(filter_available(&all, &enabled, "jpn").len(), 1);
        assert!(filter_available(&all, &enabled, "korean").is_empty());
        assert!(filter_available(&all, &enabled, "0409:00000409").is_empty());
    }
}

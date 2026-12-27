//! Input methods and keyboard layouts via Windows TSF (`ITfInputProcessorProfileMgr`)
//! and classic Win32 `HKL` / `input.dll` APIs.
use crate::util::{hwnd, reg_keys, reg_text, text};
use smooth_core::ime::{badge_code, format_guid, format_layout_id, format_tip_id, pack_guid, unpack_guid, AvailableInput, InputMethod, Profile};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use windows::core::{w, Interface, BOOL, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SISO639LANGNAME2, LOCALE_SLOCALIZEDDISPLAYNAME, LOCALE_SNATIVELANGNAME};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, LoadKeyboardLayoutW, UnloadKeyboardLayout, HKL, KLF_SUBSTITUTE_OK};
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, ITfInputProcessorProfileMgr, ITfInputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, TF_INPUTPROCESSORPROFILE, TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE,
    TF_IPPMF_FORSESSION, TF_IPP_FLAG_ENABLED, TF_IPP_FLAG_SUBSTITUTEDBYINPUTPROCESSOR, TF_PROFILETYPE_INPUTPROCESSOR, TF_PROFILETYPE_KEYBOARDLAYOUT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetGUIThreadInfo, GetShellWindow, GetWindowThreadProcessId, PostMessageW, GUITHREADINFO, WM_INPUTLANGCHANGEREQUEST};

const ILOT_UNINSTALL: u32 = 1;
const LAYOUTS_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";
const TIP_KEY: &str = r"SOFTWARE\Microsoft\CTF\TIP";

type InstallLayoutOrTipFn = unsafe extern "system" fn(PCWSTR, u32) -> BOOL;

fn ensure_com() {
    // TSF works in both STA and MTA; ignore RPC_E_CHANGED_MODE if the caller already chose a model.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

fn guid_to_u128(g: &GUID) -> u128 {
    pack_guid(g.data1, g.data2, g.data3, g.data4)
}

fn u128_to_guid(v: u128) -> GUID {
    let (data1, data2, data3, data4) = unpack_guid(v);
    GUID { data1, data2, data3, data4 }
}

fn loaded_hkls() -> Vec<HKL> {
    let mut all = [HKL::default(); 64];
    let n = unsafe { GetKeyboardLayoutList(Some(&mut all)) };
    all.iter().take(n.max(0) as usize).copied().collect()
}

fn active_hkl(target: isize) -> HKL {
    unsafe {
        let w = if target != 0 { hwnd(target) } else { GetForegroundWindow() };
        let tid = if !w.is_invalid() { GetWindowThreadProcessId(w, None) } else { 0 };
        GetKeyboardLayout(tid)
    }
}

fn locale_info(langid: u16) -> (String, String) {
    let mut tag_buf = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(langid as u32, Some(&mut tag_buf), 0) };
    let tag = if n > 0 { text(&tag_buf) } else { format!("{langid:04x}") };
    let tag_h = HSTRING::from(&tag);

    let info = |lc_type: u32| -> String {
        let mut buf = [0u16; 160];
        let len = unsafe { GetLocaleInfoEx(&tag_h, lc_type, Some(&mut buf)) };
        if len > 0 {
            text(&buf)
        } else {
            String::new()
        }
    };

    let iso3 = info(LOCALE_SISO639LANGNAME2);
    let mut display = info(LOCALE_SLOCALIZEDDISPLAYNAME);
    if display.is_empty() {
        display = info(LOCALE_SNATIVELANGNAME);
    }
    if display.is_empty() {
        display = tag.clone();
    }
    (badge_code(&iso3, &tag), display)
}

/// Maps Windows `Layout Id` (e.g. `0x0002`) to its full 8-hex KLID (e.g. `0x00010409`).
fn layout_id_map() -> &'static HashMap<u16, u32> {
    static MAP: OnceLock<HashMap<u16, u32>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut map = HashMap::new();
        for key in reg_keys(HKEY_LOCAL_MACHINE, LAYOUTS_KEY) {
            let Ok(klid) = u32::from_str_radix(&key, 16) else { continue };
            let path = format!(r"{LAYOUTS_KEY}\{key}");
            if let Some(lid_str) = reg_text(HKEY_LOCAL_MACHINE, &path, "Layout Id") {
                if let Ok(lid) = u16::from_str_radix(lid_str.trim(), 16) {
                    map.insert(lid, klid);
                }
            }
        }
        map
    })
}

fn klid_from_hkl(hkl: HKL) -> u32 {
    let raw = hkl.0 as usize;
    let low = raw as u16;
    let high = (raw >> 16) as u16;
    if (high & 0xF000) == 0xF000 {
        let lid = high & 0x0FFF;
        layout_id_map().get(&lid).copied().unwrap_or(low as u32)
    } else if high != 0 {
        high as u32
    } else {
        low as u32
    }
}

fn indirect_string(src: &str) -> String {
    let mut out = [0u16; 256];
    let hr = unsafe { SHLoadIndirectString(&HSTRING::from(src), &mut out, None) };
    if hr.is_ok() {
        let s = text(&out);
        if !s.trim().is_empty() {
            return s.trim().to_string();
        }
    }
    String::new()
}

fn layout_name(klid: u32) -> String {
    let path = format!(r"{LAYOUTS_KEY}\{klid:08x}");
    if let Some(disp) = reg_text(HKEY_LOCAL_MACHINE, &path, "Layout Display Name") {
        let s = indirect_string(&disp);
        if !s.is_empty() {
            return s;
        }
    }
    reg_text(HKEY_LOCAL_MACHINE, &path, "Layout Text").unwrap_or_default()
}

fn tip_name(profiles: Option<&ITfInputProcessorProfiles>, clsid: &GUID, langid: u16, profile: &GUID) -> String {
    if let Some(p) = profiles {
        if let Ok(bstr) = unsafe { p.GetLanguageProfileDescription(clsid, langid, profile) } {
            let s = bstr.to_string();
            if !s.trim().is_empty() {
                return s.trim().to_string();
            }
        }
    }
    let clsid_s = format_guid(guid_to_u128(clsid));
    let prof_s = format_guid(guid_to_u128(profile));
    let path = format!(r"{TIP_KEY}\{clsid_s}\LanguageProfile\0x{langid:08x}\{prof_s}");
    if let Some(disp) = reg_text(HKEY_LOCAL_MACHINE, &path, "Display Description") {
        let s = indirect_string(&disp);
        if !s.is_empty() {
            return s;
        }
    }
    reg_text(HKEY_LOCAL_MACHINE, &path, "Description").unwrap_or_default()
}

fn tsf_mgr() -> Option<(ITfInputProcessorProfileMgr, ITfInputProcessorProfiles)> {
    ensure_com();
    unsafe {
        let mgr: ITfInputProcessorProfileMgr = CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER).ok()?;
        let profiles: ITfInputProcessorProfiles = mgr.cast().ok()?;
        Some((mgr, profiles))
    }
}

fn enum_tsf_profiles(mgr: &ITfInputProcessorProfileMgr) -> Vec<TF_INPUTPROCESSORPROFILE> {
    let mut out = Vec::new();
    let Ok(enumerator) = (unsafe { mgr.EnumProfiles(0) }) else {
        return out;
    };
    let mut buf = [TF_INPUTPROCESSORPROFILE::default(); 1];
    let mut fetched = 0u32;
    while unsafe { enumerator.Next(&mut buf, &mut fetched) }.is_ok() && fetched == 1 {
        out.push(buf[0]);
    }
    out
}

fn match_hkl(hkls: &[HKL], langid: u16, preferred: HKL) -> isize {
    if !preferred.is_invalid() && preferred.0 as usize != 0 {
        return preferred.0 as isize;
    }
    hkls.iter().find(|h| h.0 as usize as u16 == langid).map_or(0, |h| h.0 as isize)
}

/// All input methods currently enabled in the user's Windows session, with the active one flagged.
pub fn enabled(target_hwnd: isize) -> Vec<InputMethod> {
    let hkls = loaded_hkls();
    let fg_hkl = active_hkl(target_hwnd);
    let mut items: Vec<InputMethod> = Vec::new();
    let mut active_tip: Option<(u16, u128, u128)> = None;
    let mut tip_langs: HashSet<u16> = HashSet::new();
    let mut seen_ids: HashSet<String> = HashSet::new();

    if let Some((mgr, profiles)) = tsf_mgr() {
        let mut act = TF_INPUTPROCESSORPROFILE::default();
        if unsafe { mgr.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut act) }.is_ok() && act.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR && act.langid != 0 {
            active_tip = Some((act.langid, guid_to_u128(&act.clsid), guid_to_u128(&act.guidProfile)));
        }
        let all = enum_tsf_profiles(&mgr);
        for p in &all {
            if p.langid == 0 || (p.dwFlags & TF_IPP_FLAG_ENABLED) == 0 {
                continue;
            }
            if p.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR && p.catid == GUID_TFCAT_TIP_KEYBOARD {
                tip_langs.insert(p.langid);
            }
        }
        for p in &all {
            if p.langid == 0 || (p.dwFlags & TF_IPP_FLAG_ENABLED) == 0 {
                continue;
            }
            if p.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR && p.catid == GUID_TFCAT_TIP_KEYBOARD {
                let clsid = guid_to_u128(&p.clsid);
                let profile = guid_to_u128(&p.guidProfile);
                let id = format_tip_id(p.langid, clsid, profile);
                if !seen_ids.insert(id.to_ascii_lowercase()) {
                    continue;
                }
                let (code, language) = locale_info(p.langid);
                let layout = tip_name(Some(&profiles), &p.clsid, p.langid, &p.guidProfile);
                let hkl = match_hkl(&hkls, p.langid, p.hklSubstitute);
                items.push(InputMethod { id, langid: p.langid, code, language, layout, profile: Profile::Tip { clsid, profile, hkl }, active: false });
            } else if p.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT {
                if (p.dwFlags & TF_IPP_FLAG_SUBSTITUTEDBYINPUTPROCESSOR) != 0 || tip_langs.contains(&p.langid) {
                    continue;
                }
                let hkl = if !p.hkl.is_invalid() && p.hkl.0 as usize != 0 { p.hkl } else { HKL(match_hkl(&hkls, p.langid, HKL::default()) as _) };
                if hkl.0 as usize == 0 {
                    continue;
                }
                let klid = klid_from_hkl(hkl);
                let id = format_layout_id(p.langid, klid);
                if !seen_ids.insert(id.to_ascii_lowercase()) {
                    continue;
                }
                let (code, language) = locale_info(p.langid);
                let layout = layout_name(klid);
                items.push(InputMethod { id, langid: p.langid, code, language, layout, profile: Profile::Layout { klid, hkl: hkl.0 as isize }, active: false });
            }
        }
    }

    // Fallback: include any loaded HKL whose language is not already represented.
    for hkl in &hkls {
        let langid = hkl.0 as usize as u16;
        if langid == 0 || items.iter().any(|m| m.langid == langid) {
            continue;
        }
        let klid = klid_from_hkl(*hkl);
        let id = format_layout_id(langid, klid);
        if !seen_ids.insert(id.to_ascii_lowercase()) {
            continue;
        }
        let (code, language) = locale_info(langid);
        let layout = layout_name(klid);
        items.push(InputMethod { id, langid, code, language, layout, profile: Profile::Layout { klid, hkl: hkl.0 as isize }, active: false });
    }

    // Determine the active entry: prefer the TSF active TIP when reported, otherwise match foreground HKL.
    let mut marked = false;
    if let Some((langid, clsid, profile)) = active_tip {
        if let Some(m) = items.iter_mut().find(|m| matches!(m.profile, Profile::Tip { clsid: c, profile: p, .. } if m.langid == langid && c == clsid && p == profile)) {
            m.active = true;
            marked = true;
        }
    }
    if !marked {
        let fg_val = fg_hkl.0 as isize;
        let fg_lang = fg_hkl.0 as usize as u16;
        if let Some(m) = items.iter_mut().find(|m| m.profile.hkl() == fg_val && fg_val != 0) {
            m.active = true;
            marked = true;
        } else if let Some(m) = items.iter_mut().find(|m| m.langid == fg_lang && fg_lang != 0) {
            m.active = true;
            marked = true;
        }
    }
    if !marked {
        if let Some(first) = items.first_mut() {
            first.active = true;
        }
    }

    items
}

/// All keyboard layouts and TSF keyboard TIPs installed on this Windows machine.
pub fn available() -> Vec<AvailableInput> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if let Some((mgr, profiles)) = tsf_mgr() {
        for p in enum_tsf_profiles(&mgr) {
            if p.langid == 0 || p.dwProfileType != TF_PROFILETYPE_INPUTPROCESSOR || p.catid != GUID_TFCAT_TIP_KEYBOARD {
                continue;
            }
            let clsid = guid_to_u128(&p.clsid);
            let profile = guid_to_u128(&p.guidProfile);
            let id = format_tip_id(p.langid, clsid, profile);
            if !seen.insert(id.to_ascii_lowercase()) {
                continue;
            }
            let (code, language) = locale_info(p.langid);
            let layout = tip_name(Some(&profiles), &p.clsid, p.langid, &p.guidProfile);
            out.push(AvailableInput { id, langid: p.langid, code, language, layout, is_tip: true });
        }
    }

    for key in reg_keys(HKEY_LOCAL_MACHINE, LAYOUTS_KEY) {
        let Ok(klid) = u32::from_str_radix(&key, 16) else { continue };
        let langid = (klid & 0xFFFF) as u16;
        if langid == 0 {
            continue;
        }
        let id = format_layout_id(langid, klid);
        if !seen.insert(id.to_ascii_lowercase()) {
            continue;
        }
        let (code, language) = locale_info(langid);
        let layout = layout_name(klid);
        if layout.is_empty() {
            continue;
        }
        out.push(AvailableInput { id, langid, code, language, layout, is_tip: false });
    }

    out.sort_by(|a, b| a.language.to_lowercase().cmp(&b.language.to_lowercase()).then_with(|| a.layout.to_lowercase().cmp(&b.layout.to_lowercase())));
    out
}

/// Switches the active input method for the session and notifies the target window.
/// Always uses `PostMessageW` (never `SendMessageW`) so a hung window cannot block the shell.
pub fn activate(method: &InputMethod, target_hwnd: isize) -> bool {
    let mut ok = false;
    if let Some((mgr, _)) = tsf_mgr() {
        let flags = TF_IPPMF_FORSESSION | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE;
        let hr = match method.profile {
            Profile::Tip { clsid, profile, .. } => unsafe { mgr.ActivateProfile(TF_PROFILETYPE_INPUTPROCESSOR, method.langid, &u128_to_guid(clsid), &u128_to_guid(profile), HKL::default(), flags) },
            Profile::Layout { hkl, .. } => unsafe { mgr.ActivateProfile(TF_PROFILETYPE_KEYBOARDLAYOUT, method.langid, &GUID::zeroed(), &GUID::zeroed(), HKL(hkl as _), flags) },
        };
        ok |= hr.is_ok();
    }

    let hkl = method.profile.hkl();
    if hkl != 0 {
        unsafe {
            let mut target = if target_hwnd != 0 { hwnd(target_hwnd) } else { GetForegroundWindow() };
            if target.is_invalid() {
                target = GetShellWindow();
            }
            if !target.is_invalid() {
                let tid = GetWindowThreadProcessId(target, None);
                let mut gui = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
                let focus = if tid != 0 && GetGUIThreadInfo(tid, &mut gui).is_ok() && !gui.hwndFocus.is_invalid() { gui.hwndFocus } else { target };
                ok |= PostMessageW(Some(focus), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(hkl)).is_ok();
            }
        }
    }
    ok
}

fn call_install_layout_or_tip(id: &str, flags: u32) -> bool {
    unsafe {
        let Ok(module) = LoadLibraryExW(w!("input.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else {
            return false;
        };
        let Some(proc) = GetProcAddress(module, windows::core::s!("InstallLayoutOrTip")) else {
            return false;
        };
        let func: InstallLayoutOrTipFn = std::mem::transmute(proc);
        let wide = HSTRING::from(id);
        func(PCWSTR(wide.as_ptr()), flags).as_bool()
    }
}

/// Enables/adds an input method or keyboard layout by its canonical `InstallLayoutOrTip` id.
pub fn add(id: &str) -> bool {
    let ok = call_install_layout_or_tip(id, 0);
    if !id.contains('{') {
        if let Some((_, klid)) = id.split_once(':') {
            unsafe {
                let _ = LoadKeyboardLayoutW(&HSTRING::from(klid), KLF_SUBSTITUTE_OK);
            }
        }
    }
    ok
}

/// Disables/removes an input method or keyboard layout from the user's session and profile.
pub fn remove(method: &InputMethod, fallback: Option<&InputMethod>) -> bool {
    if method.active {
        if let Some(fb) = fallback {
            activate(fb, 0);
        }
    }
    let mut ok = call_install_layout_or_tip(&method.id, ILOT_UNINSTALL);
    match method.profile {
        Profile::Layout { hkl, .. } if hkl != 0 => unsafe {
            ok |= UnloadKeyboardLayout(HKL(hkl as _)).is_ok();
        },
        Profile::Tip { clsid, profile, .. } => {
            if let Some((_, profiles)) = tsf_mgr() {
                let hr = unsafe { profiles.EnableLanguageProfile(&u128_to_guid(clsid), method.langid, &u128_to_guid(profile), false) };
                ok |= hr.is_ok();
            }
        }
        _ => {}
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_guid_round_trips_exactly() {
        let orig = GUID::from_u128(0x03b5835f_f03c_411b_9ce2_aa23e1171e36);
        let packed = guid_to_u128(&orig);
        assert_eq!(u128_to_guid(packed), orig);
        assert_eq!(format_guid(packed), "{03B5835F-F03C-411B-9CE2-AA23E1171E36}");
    }
}

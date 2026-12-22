//! The languages the user picked in the operating system.

/// Language tags in order of preference (empty when unknown).
pub fn system_languages() -> &'static [String] {
    static L: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    L.get_or_init(read)
}

/// `en`, `en-US`, `zh-Hans-CN`: letters and digits in non-empty parts.
fn is_tag(t: &str) -> bool {
    t.len() <= 35 && t.starts_with(|c: char| c.is_ascii_alphabetic()) && t.split('-').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// `Accept-Language` for a list of language tags.
pub fn accept_language_for<S: AsRef<str>>(languages: &[S]) -> Option<String> {
    let tags: Vec<&str> = languages.iter().map(AsRef::as_ref).filter(|t| is_tag(t)).collect();
    let base = |t: &str| t.split('-').next().unwrap_or_default().to_string();
    let mut out: Vec<String> = Vec::new();
    for (i, t) in tags.iter().enumerate() {
        // A plain language goes after its run of regional forms.
        let last = tags.get(i + 1).is_none_or(|x| !base(x).eq_ignore_ascii_case(&base(t)));
        for tag in [Some(t.to_string()), last.then(|| base(t))].into_iter().flatten() {
            if !out.iter().any(|x| x.eq_ignore_ascii_case(&tag)) {
                out.push(tag);
            }
        }
    }
    let parts: Vec<String> = out.iter().take(9).enumerate().map(|(i, t)| if i == 0 { t.to_string() } else { format!("{t};q=0.{}", 10 - i) }).collect();
    (!parts.is_empty()).then(|| parts.join(","))
}

/// The default `Accept-Language` header.
pub fn default_accept_language() -> String {
    accept_language_for(system_languages()).unwrap_or_else(|| "es-ES,es;q=0.9,en;q=0.8".into())
}

/// The language to translate pages into: the first one the user added
/// besides English, which most pages are in already.
pub fn translation_language() -> Option<String> {
    let l = system_languages();
    l.iter().find(|t| !t.split('-').next().unwrap_or_default().eq_ignore_ascii_case("en")).or(l.first()).map(|t| {
        let base = t.split('-').next().unwrap_or(t);
        // Google Translate names only these with their region.
        if matches!(base, "zh" | "pt") { t.clone() } else { base.to_string() }
    })
}

#[cfg(not(windows))]
fn read() -> Vec<String> {
    Vec::new()
}

/// Settings > Time & language > Preferred languages.
#[cfg(windows)]
fn read() -> Vec<String> {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(key: isize, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut u8, len: *mut u32) -> i32;
    }
    const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const RRF_RT_REG_MULTI_SZ: u32 = 0x20;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (sub, value) = (wide("Control Panel\\International\\User Profile"), wide("Languages"));
    let mut buf = [0u16; 512];
    let mut len = std::mem::size_of_val(&buf) as u32;
    // SAFETY: both names end in zero and `len` is the size of `buf` in bytes.
    let rc = unsafe { RegGetValueW(HKEY_CURRENT_USER, sub.as_ptr(), value.as_ptr(), RRF_RT_REG_MULTI_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len) };
    if rc != 0 {
        return Vec::new();
    }
    let text = String::from_utf16_lossy(&buf[..(len as usize / 2).min(buf.len())]);
    text.split('\0').filter(|t| is_tag(t)).map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_lists_regions_before_their_language() {
        let h = |l: &[&str]| accept_language_for(l);
        assert_eq!(h(&["en-US", "ru"]).unwrap(), "en-US,en;q=0.9,ru;q=0.8");
        assert_eq!(h(&["en-US", "en-GB", "de-DE"]).unwrap(), "en-US,en-GB;q=0.9,en;q=0.8,de-DE;q=0.7,de;q=0.6");
        assert_eq!(h(&["ru"]).unwrap(), "ru");
        assert_eq!(h(&["en-US", "ru", "en-GB"]).unwrap(), "en-US,en;q=0.9,ru;q=0.8,en-GB;q=0.7");
        assert_eq!(h(&["-US", "", "en--US", "ru\r\nX: 1", "fr;q=0.5"]), None);
        assert_eq!(h(&["en-US", "EN-us", "EN"]).unwrap(), "en-US,EN;q=0.9");
        assert_eq!(h(&[]), None);
    }
}

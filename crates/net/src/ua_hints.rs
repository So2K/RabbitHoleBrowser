//! One source of truth for the Chromium-compatible identity: the Chrome
//! major we present as, the GREASE brand list (Chromium's
//! `user_agent_utils.cc`) and the User-Agent Client Hints values. Used by the
//! `Sec-CH-UA*` request headers and by `navigator.userAgentData`.

/// Chrome major version we present as.
pub const CHROME_MAJOR: u32 = 159;
/// The full Chromium version behind [`CHROME_MAJOR`] (what `fullVersionList`
/// reports; the User-Agent string itself carries the reduced `N.0.0.0`).
pub const CHROME_FULL_VERSION: &str = "159.0.8154.110";
/// Our own product brand, listed next to `Chromium` as Edge or Opera do.
pub const PRODUCT_BRAND: &str = "RabbitHole";

const GREASY_CHARS: [&str; 11] = [" ", "(", ":", "-", ".", "/", ")", ";", "=", "?", "_"];
const GREASED_VERSIONS: [&str; 3] = ["8", "99", "24"];
const ORDERS: [[usize; 3]; 6] = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];

/// The greased brand name and (major) version for `seed`.
pub fn grease_brand(seed: u32) -> (String, &'static str) {
    let s = seed as usize;
    (format!("Not{}A{}Brand", GREASY_CHARS[s % 11], GREASY_CHARS[(s + 1) % 11]), GREASED_VERSIONS[s % 3])
}

/// Brand list in Chromium's order for `major`, with `product` next to
/// `Chromium`. `full` selects the full-version form (`fullVersionList`).
pub fn brand_list(major: u32, product: &str, full: bool) -> Vec<(String, String)> {
    let (grease, grease_version) = grease_brand(major);
    let (v, gv) = if full {
        (if major == CHROME_MAJOR { CHROME_FULL_VERSION.to_string() } else { format!("{major}.0.0.0") }, format!("{grease_version}.0.0.0"))
    } else {
        (major.to_string(), grease_version.to_string())
    };
    let mut list: [Option<(String, String)>; 3] = [None, None, None];
    let order = ORDERS[major as usize % 6];
    list[order[0]] = Some((grease, gv));
    list[order[1]] = Some(("Chromium".to_string(), v.clone()));
    list[order[2]] = Some((product.to_string(), v));
    list.into_iter().flatten().collect()
}

/// `Sec-CH-UA` header value: `"Brand";v="N", ...`.
pub fn sec_ch_ua(major: u32, product: &str) -> String {
    brand_list(major, product, false).iter().map(|(b, v)| format!("\"{b}\";v=\"{v}\"")).collect::<Vec<_>>().join(", ")
}

/// `Sec-CH-UA` for the identity we present.
pub fn default_sec_ch_ua() -> String {
    sec_ch_ua(CHROME_MAJOR, PRODUCT_BRAND)
}

/// The UA's `Chrome/N.0.0.0` token.
pub fn chrome_token() -> String {
    format!("Chrome/{CHROME_MAJOR}.0.0.0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grease_matches_chromium() {
        assert_eq!(sec_ch_ua(131, "Google Chrome"), "\"Google Chrome\";v=\"131\", \"Chromium\";v=\"131\", \"Not_A Brand\";v=\"24\"");
        assert_eq!(sec_ch_ua(142, "RabbitHole"), "\"Chromium\";v=\"142\", \"RabbitHole\";v=\"142\", \"Not_A Brand\";v=\"99\"");
        // Observed in the Sec-CH-UA header and navigator.userAgentData of Chrome 159.0.8154.110 on macOS.
        assert_eq!(sec_ch_ua(159, "Google Chrome"), "\"Google Chrome\";v=\"159\", \"Not/A)Brand\";v=\"8\", \"Chromium\";v=\"159\"");
        assert_eq!(sec_ch_ua(159, "RabbitHole"), "\"RabbitHole\";v=\"159\", \"Not/A)Brand\";v=\"8\", \"Chromium\";v=\"159\"");
    }

    #[test]
    fn full_list_uses_full_version() {
        let l = brand_list(CHROME_MAJOR, "RabbitHole", true);
        assert!(l.iter().any(|(b, v)| b == "Chromium" && v == CHROME_FULL_VERSION));
        assert!(l.iter().any(|(b, v)| b.starts_with("Not") && v.ends_with(".0.0.0")));
    }
}

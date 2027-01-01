//! **A Wi-Fi network's profile**, as Windows takes one: the text `WlanSetProfile` is given for a network that
//! was never joined before. Pure.

/// How the network is kept, as Windows reports it (`DOT11_AUTH_ALGORITHM`, `DOT11_CIPHER_ALGORITHM`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Security {
    pub auth: i32,
    pub cipher: i32,
}

fn escaped(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            '\'' => "&apos;".into(),
            c => c.to_string(),
        })
        .collect()
}

/// The profile of `ssid` with `key` (empty: an open network).
pub fn profile(ssid: &str, key: &str, s: Security) -> String {
    let auth = match s.auth {
        4 => "WPAPSK",
        9 => "WPA3SAE",
        _ => "WPA2PSK",
    };
    let kind = if key.chars().count() == 64 && key.chars().all(|c| c.is_ascii_hexdigit()) { "networkKey" } else { "passPhrase" };
    let security = if key.is_empty() {
        "<authEncryption><authentication>open</authentication><encryption>none</encryption><useOneX>false</useOneX></authEncryption>".to_string()
    } else {
        format!(
            "<authEncryption><authentication>{auth}</authentication><encryption>{}</encryption><useOneX>false</useOneX></authEncryption>\
             <sharedKey><keyType>{kind}</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",
            if s.cipher == 2 { "TKIP" } else { "AES" },
            escaped(key)
        )
    };
    let name = escaped(ssid);
    format!(
        "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{name}</name>\
         <SSIDConfig><SSID><name>{name}</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>auto</connectionMode>\
         <MSM><security>{security}</security></MSM></WLANProfile>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_names_its_network_and_its_key_escaped() {
        let p = profile("Tom & <Co>", "p\"ss'word", Security { auth: 7, cipher: 4 });
        assert!(p.contains("<name>Tom &amp; &lt;Co&gt;</name>") && p.contains("<keyMaterial>p&quot;ss&apos;word</keyMaterial>"), "{p}");
        assert!(p.contains("WPA2PSK") && p.contains("AES") && p.contains("passPhrase"));
    }

    #[test]
    fn the_key_and_the_security_are_the_networks_own() {
        assert!(profile("n", &"a1".repeat(32), Security { auth: 9, cipher: 4 }).contains("networkKey"));
        assert!(profile("n", "12345678", Security { auth: 9, cipher: 4 }).contains("WPA3SAE"));
        let open = profile("n", "", Security { auth: 1, cipher: 0 });
        assert!(open.contains(">open<") && !open.contains("sharedKey"));
    }
}

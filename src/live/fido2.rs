//! Security keys that are plugged in. The one query is the plain `fido2-token -L`: with any
//! further switch the tool asks for the PIN, so sites, credentials and fingerprints are never
//! looked up.
use super::{query, Rows};

pub(super) fn devices() -> Rows {
    parse(&query("fido2-token", &[], &["-L"]))
}

/// `PATH: vendor=0x1234, product=0x5678 (MAKER PRODUCT)`. A path can hold colons and spaces.
fn parse(text: &str) -> Rows {
    text.lines()
        .filter_map(|line| {
            let (path, rest) = line.split_once(": vendor=")?;
            let label = rest.split_once('(').and_then(|(_, s)| s.strip_suffix(')')).unwrap_or_default().trim();
            let label = if label.is_empty() { "security key" } else { label };
            (!path.is_empty() && !path.starts_with('-') && !path.chars().any(char::is_control)).then(|| (path.to_string(), label.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn devices_have_their_whole_path_and_a_name() {
        let rows = super::parse(concat!(
            "ioreg://4242: vendor=0x1111, product=0x2222 (Example Corp Key (USB))\n",
            "/dev/my key: vendor=0x1111, product=0x2222 ( )\n",
            "-x: vendor=0x1, product=0x2 (Trap)\nfido2-token: some error\n"
        ));
        assert_eq!(rows, [
            ("ioreg://4242".to_string(), "Example Corp Key (USB)".to_string()),
            ("/dev/my key".to_string(), "security key".to_string()),
        ]);
    }
}

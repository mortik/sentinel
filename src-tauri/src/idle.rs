//! How long since the last keyboard or mouse input, to tell whether you are at
//! the computer. It keeps counting while the screen is locked.

/// Seconds since the last input, where the platform can tell.
pub async fn seconds() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        let out = tokio::process::Command::new("ioreg")
            .args(["-c", "IOHIDSystem", "-d", "4"])
            .output()
            .await
            .ok()?;
        parse_ioreg(&String::from_utf8_lossy(&out.stdout))
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// `"HIDIdleTime" = 651449916` is in nanoseconds.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_ioreg(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.contains("\"HIDIdleTime\""))?;
    let nanos: u64 = line.rsplit('=').next()?.trim().parse().ok()?;
    Some(nanos / 1_000_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_idle_time_from_ioreg() {
        let text = "    | |   \"HIDIdleTime\" = 312000000000\n    | |   \"Other\" = 1";
        assert_eq!(parse_ioreg(text), Some(312));
        assert_eq!(parse_ioreg("nothing here"), None);
    }
}

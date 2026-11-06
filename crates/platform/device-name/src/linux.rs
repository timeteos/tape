pub(super) fn read() -> Option<String> {
    // systemd stores PrettyHostname here. Read it each time, without spawning
    // hostnamectl or depending on a live D-Bus service (also works offline).
    std::fs::read_to_string("/etc/machine-info")
        .ok()
        .and_then(|info| pretty_name(&info))
        .or_else(hostname)
}

fn pretty_name(info: &str) -> Option<String> {
    let value = info
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix("PRETTY_HOSTNAME="))?;
    let words = shlex::split(value)?;
    if words.len() != 1 {
        return None;
    }
    crate::nonempty(words.into_iter().next()?)
}

fn hostname() -> Option<String> {
    let mut buffer = [0u8; 256];
    // Linux hostnames are at most 64 bytes. Leave ample room for the NUL.
    if unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) } != 0 {
        return None;
    }
    let end = buffer.iter().position(|byte| *byte == 0)?;
    String::from_utf8(buffer[..end].to_vec())
        .ok()
        .and_then(crate::nonempty)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_quoted_pretty_name() {
        assert_eq!(
            super::pretty_name("# comment\nPRETTY_HOSTNAME=\"Portable de Zoé\"\n"),
            Some("Portable de Zoé".into())
        );
        assert_eq!(super::pretty_name("PRETTY_HOSTNAME=''"), None);
        assert_eq!(super::pretty_name("PRETTY_HOSTNAME=\"broken"), None);
    }
}

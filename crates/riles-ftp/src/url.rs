//! `ftp://`, `ftps://` and `ftpes://` addresses.

use std::fmt;

use crate::{Credentials, Error, Result};

/// How the connection is protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// `ftp://`: nothing is encrypted.
    Plain,
    /// `ftps://`: TLS from the first byte.
    Implicit,
    /// `ftpes://`, and `ftps://` on port 21: TLS started with `AUTH TLS`.
    Explicit,
}

/// An address without its login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FtpUrl {
    pub security: Security,
    /// Without the brackets of an IPv6 address.
    pub host: String,
    pub port: u16,
    /// Normalized absolute path, "/" for the root. Taken literally, not percent-decoded.
    pub path: String,
}

/// Whether the text is an FTP address.
pub fn is_ftp_path(path: &str) -> bool {
    split_scheme(path).is_some()
}

fn split_scheme(path: &str) -> Option<(&'static str, &str)> {
    ["ftp://", "ftps://", "ftpes://"]
        .into_iter()
        .find_map(|scheme| {
            let head = path.get(..scheme.len())?;
            head.eq_ignore_ascii_case(scheme)
                .then(|| (scheme, &path[scheme.len()..]))
        })
}

/// Normalizes a remote path: `/` separated, absolute, without `.`, `..` or control bytes that
/// would end a command line.
pub(crate) fn normalize(path: &str) -> Result<String> {
    let invalid = || Error::InvalidPath(path.to_owned());
    if path.contains(['\r', '\n', '\0']) {
        return Err(invalid());
    }
    let mut normalized = String::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return Err(invalid()),
            _ => {
                normalized.push('/');
                normalized.push_str(part);
            }
        }
    }
    if normalized.is_empty() {
        normalized.push('/');
    }
    Ok(normalized)
}

fn percent_decode(text: &str) -> Result<String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = (bytes[index] == b'%')
            .then(|| text.get(index + 1..index + 3))
            .flatten()
            .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escaped {
            Some(byte) => {
                decoded.push(byte);
                index += 3;
            }
            None => {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8(decoded).map_err(|_| Error::InvalidAddress("the login is not UTF-8"))
}

impl FtpUrl {
    /// Parses an address. A login written into it is returned separately and is not part of
    /// the result, so the result is safe to show and to store.
    pub fn parse(address: &str) -> Result<(Self, Option<Credentials>)> {
        let (scheme, rest) =
            split_scheme(address).ok_or(Error::InvalidAddress("not an FTP address"))?;
        let end = rest.find(['/', '\\']).unwrap_or(rest.len());
        let (authority, path) = rest.split_at(end);
        // The last '@': passwords are often typed with an unescaped one.
        let (login, server) = match authority.rsplit_once('@') {
            Some((login, server)) => (Some(login), server),
            None => (None, authority),
        };
        let credentials = match login {
            Some(login) => {
                let (user, password) = login.split_once(':').unwrap_or((login, ""));
                let (user, password) = (percent_decode(user)?, percent_decode(password)?);
                (!user.is_empty()).then(|| Credentials::new(user, password))
            }
            None => None,
        };

        let bad_port = Error::InvalidAddress("the port is not valid");
        let (host, port) = if let Some(rest) = server.strip_prefix('[') {
            let (host, after) = rest
                .split_once(']')
                .ok_or(Error::InvalidAddress("the host is not valid"))?;
            match after.strip_prefix(':') {
                Some(port) => (host, Some(port)),
                None if after.is_empty() => (host, None),
                None => return Err(bad_port),
            }
        } else {
            match server.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (server, None),
            }
        };
        if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(Error::InvalidAddress("the host is not valid"));
        }
        let port = match port {
            Some(port) => Some(
                port.parse::<u16>()
                    .ok()
                    .filter(|&p| p != 0)
                    .ok_or(bad_port)?,
            ),
            None => None,
        };
        let (security, port) = match scheme {
            "ftp://" => (Security::Plain, port.unwrap_or(21)),
            "ftpes://" => (Security::Explicit, port.unwrap_or(21)),
            _ if port == Some(21) => (Security::Explicit, 21),
            _ => (Security::Implicit, port.unwrap_or(990)),
        };
        let url = Self {
            security,
            host: host.to_owned(),
            port,
            path: normalize(path)?,
        };
        Ok((url, credentials))
    }
}

impl fmt::Display for FtpUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (scheme, default) = match self.security {
            Security::Plain => ("ftp", 21),
            Security::Implicit => ("ftps", 990),
            Security::Explicit => ("ftpes", 21),
        };
        write!(f, "{scheme}://")?;
        if self.host.contains(':') {
            write!(f, "[{}]", self.host)?;
        } else {
            f.write_str(&self.host)?;
        }
        if self.port != default {
            write!(f, ":{}", self.port)?;
        }
        f.write_str(&self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> (FtpUrl, Option<Credentials>) {
        FtpUrl::parse(text).unwrap()
    }

    #[test]
    fn schemes_ports_and_paths() {
        let (url, login) = parse("FTP://example.test");
        assert_eq!((url.port, url.path.as_str()), (21, "/"));
        assert!(login.is_none());
        assert_eq!(parse("ftps://h").0.port, 990);
        assert_eq!(parse("ftps://h:21").0.security, Security::Explicit);
        assert_eq!(parse("ftpes://h").0.security, Security::Explicit);
        let (url, _) = parse("ftp://[::1]:2121\\a//b/./c%20#d/");
        assert_eq!(url.host, "::1");
        assert_eq!(url.path, "/a/b/c%20#d");
        assert_eq!(url.to_string(), "ftp://[::1]:2121/a/b/c%20#d");
    }

    #[test]
    fn the_login_is_split_off_and_never_shown() {
        let (url, login) = parse("ftp://me%40x:p@ss%3Aword@h/dir");
        let login = login.unwrap();
        assert_eq!((login.user(), login.password()), ("me@x", "p@ss:word"));
        assert_eq!(url.to_string(), "ftp://h/dir");
        assert!(!format!("{url:?} {login:?}").contains("p@ss"));
    }

    #[test]
    fn bad_addresses_are_rejected_without_echoing_them() {
        for address in [
            "http://h",
            "ftp://",
            "ftp://h:0",
            "ftp://h:99999",
            "ftp://h/a/../b",
            "ftp://h/a\r\nDELE x",
            "ftp://u:secret@:21",
        ] {
            let error = FtpUrl::parse(address).unwrap_err();
            assert!(!error.to_string().contains("secret"), "{address}");
        }
    }
}

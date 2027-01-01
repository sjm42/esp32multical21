//! What the URL of an MQTT broker tells.

/// The schemes of ESP-IDF's MQTT client, and whether they use TLS.
const SCHEMES: [(&str, bool); 4] = [("mqtt", false), ("mqtts", true), ("ws", false), ("wss", true)];

/// Whether the connection uses TLS, or `None` if the URL is not one of a broker.
pub fn tls(url: &str) -> Option<bool> {
    let (scheme, _) = url.split_once("://")?;
    let known = SCHEMES.iter().find(|(name, _)| name.eq_ignore_ascii_case(scheme))?;
    (!host(url).is_empty()).then_some(known.1)
}

/// The host name or address, in lower case.
pub fn host(url: &str) -> String {
    let server = &url[server_range(url)];
    let server = server.rsplit_once('@').map_or(server, |(_, server)| server);
    let host = match server.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => server,
    };
    host.trim().to_ascii_lowercase()
}

/// Cuts the username and password out of a URL like `mqtt://user:password@broker.example`.
pub fn take_login(url: &mut String) -> Option<(String, String)> {
    let range = server_range(url);
    let at = url[range.clone()].rfind('@')?;
    let login: String = url.drain(range.start..=range.start + at).collect();
    let login = login.strip_suffix('@')?;
    let (username, password) = login.split_once(':').unwrap_or((login, ""));
    Some((percent_decoded(username), percent_decoded(password)))
}

/// The part between the scheme and the path.
fn server_range(url: &str) -> std::ops::Range<usize> {
    let start = url.find("://").map_or(0, |scheme| scheme + 3);
    let len = url[start..].find(['/', '?', '#']).unwrap_or(url.len() - start);
    start..start + len
}

/// Leaves the text as it is if it is not valid percent-encoding.
fn percent_decoded(text: &str) -> String {
    let mut parts = text.split('%');
    let mut bytes = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let byte = part
            .get(..2)
            .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        let Some(byte) = byte else {
            return text.to_owned();
        };
        bytes.push(byte);
        bytes.extend_from_slice(&part.as_bytes()[2..]);
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_tls_by_the_scheme() {
        assert_eq!(tls("mqtt://10.0.0.1:1883"), Some(false));
        assert_eq!(tls("mqtts://broker.example"), Some(true));
        assert_eq!(tls("WSS://broker.example/mqtt"), Some(true));
        for url in [
            "",
            "broker.example:1883",
            "http://broker.example",
            "mqtt://",
            "mqtts://:8883",
        ] {
            assert_eq!(tls(url), None, "{url}");
        }
    }

    #[test]
    fn finds_the_host() {
        for url in [
            "mqtt://Broker.example",
            "mqtts://broker.example:8883",
            "mqtt://user:p@ss@broker.example:1883/",
            "wss://broker.example/mqtt?a=b@c",
        ] {
            assert_eq!(host(url), "broker.example", "{url}");
        }
        assert_ne!(host("mqtt://broker.example"), host("mqtt://broker.example.org"));
    }

    #[test]
    fn takes_the_login_out() {
        for (url, rest, username, password) in [
            ("mqtt://me:secret@broker:1883/", "mqtt://broker:1883/", "me", "secret"),
            ("mqtts://me@broker", "mqtts://broker", "me", ""),
            ("mqtt://a%40b:p%3Aq%c3%a4:r@broker", "mqtt://broker", "a@b", "p:qä:r"),
            ("mqtt://me:100%@broker", "mqtt://broker", "me", "100%"),
            ("mqtt://me:%ä@broker", "mqtt://broker", "me", "%ä"),
        ] {
            let mut left = url.to_owned();
            assert_eq!(
                take_login(&mut left),
                Some((username.to_owned(), password.to_owned())),
                "{url}"
            );
            assert_eq!(left, rest);
        }
    }

    #[test]
    fn leaves_a_url_without_login_alone() {
        for url in ["", "mqtt://broker:1883", "wss://broker/mqtt?a=b@c", "broker"] {
            let mut left = url.to_owned();
            assert_eq!(take_login(&mut left), None, "{url}");
            assert_eq!(left, url);
        }
    }
}

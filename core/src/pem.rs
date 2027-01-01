/// Whether the text looks like one or more certificates in PEM format.
pub fn is_certificate(pem: &str, max_len: usize) -> bool {
    pem.len() <= max_len
        && pem.starts_with("-----BEGIN CERTIFICATE-----")
        && pem.ends_with("-----END CERTIFICATE-----")
        && !pem.contains('\0')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_certificates() {
        let pem = "-----BEGIN CERTIFICATE-----\nAB\n-----END CERTIFICATE-----";
        assert!(is_certificate(pem, pem.len()));
        assert!(!is_certificate(pem, pem.len() - 1));
        assert!(!is_certificate(&pem.replace("AB", "A\0B"), 100));
        assert!(!is_certificate(&pem.replace("CERTIFICATE", "PRIVATE KEY"), 100));
        assert!(!is_certificate("", 100));
    }
}

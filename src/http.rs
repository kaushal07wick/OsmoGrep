//! Share reqwest with MCP while retaining the bundled roots used for CLI requests.
use rustls::{ClientConfig, RootCertStore};

fn tls() -> ClientConfig {
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut config = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols.push(b"http/1.1".to_vec());
    config
}

pub(crate) fn blocking() -> reqwest::blocking::ClientBuilder {
    reqwest::blocking::Client::builder().tls_backend_preconfigured(tls())
}

pub(crate) fn asynchronous() -> reqwest::ClientBuilder {
    reqwest::Client::builder().tls_backend_preconfigured(tls())
}

#[cfg(test)]
mod tests {
    #[test]
    fn both_http_clients_accept_the_configured_tls_backend() {
        super::blocking().build().unwrap();
        super::asynchronous().build().unwrap();
    }
}

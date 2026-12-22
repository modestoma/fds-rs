//! The TLS configuration, observed from outside: what a client offers in its
//! ClientHello, and that it neither needs nor touches the process-wide rustls
//! provider. No certificate is verified here.
//!
//! The process default is global, so the case that installs one runs in a
//! child process.
use fds::Client;
use rustls::crypto::{ring, CryptoProvider};
use rustls::{server::Acceptor, CipherSuite};
use std::net::TcpListener;

/// What the server saw in the ClientHello of one request.
#[derive(Debug)]
struct Hello {
    server_name: Option<String>,
    alpn: Vec<String>,
    cipher_suites: Vec<CipherSuite>,
}

fn client(endpoint: String) -> Client {
    Client::builder()
        .endpoint(endpoint)
        .credentials("AKID", "sk")
        .build()
        .unwrap()
}

/// Read the ClientHello of one request, then close the connection.
async fn hello() -> Hello {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = client(format!(
        "https://localhost:{}",
        listener.local_addr().unwrap().port()
    ));
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut acceptor = Acceptor::default();
        loop {
            acceptor.read_tls(&mut socket).unwrap();
            if let Some(accepted) = acceptor.accept().map_err(|(error, _)| error).unwrap() {
                let hello = accepted.client_hello();
                return Hello {
                    server_name: hello.server_name().map(str::to_owned),
                    alpn: hello
                        .alpn()
                        .into_iter()
                        .flatten()
                        .map(|name| String::from_utf8(name.to_vec()).unwrap())
                        .collect(),
                    cipher_suites: hello.cipher_suites().to_vec(),
                };
            }
        }
    });
    client.head_object("b", "o").send().await.unwrap_err();
    server.join().unwrap()
}

#[tokio::test]
async fn client_needs_no_process_provider_and_installs_none() {
    assert!(CryptoProvider::get_default().is_none());
    let hello = hello().await;
    assert!(CryptoProvider::get_default().is_none());

    assert_eq!(hello.server_name.as_deref(), Some("localhost"));
    assert_eq!(hello.alpn, ["http/1.1"]);
    // Both TLS 1.3 and TLS 1.2 are offered.
    for suite in [
        CipherSuite::TLS13_AES_128_GCM_SHA256,
        CipherSuite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
    ] {
        assert!(hello.cipher_suites.contains(&suite), "{hello:?}");
    }
}

#[tokio::test]
async fn client_uses_the_provider_the_process_installed() {
    const CHILD_ENV: &str = "FDS_INSTALLED_PROVIDER_TEST_CHILD";
    if std::env::var_os(CHILD_ENV).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "client_uses_the_provider_the_process_installed",
                "--nocapture",
            ])
            .env(CHILD_ENV, "1")
            .output()
            .expect("start isolated provider test");
        assert!(
            output.status.success(),
            "isolated provider test failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        return;
    }
    let only = ring::cipher_suite::TLS13_CHACHA20_POLY1305_SHA256;
    #[expect(deprecated, reason = "the provider the SDK itself falls back to")]
    let provider = ring::default_provider();
    CryptoProvider {
        cipher_suites: vec![only],
        ..provider
    }
    .install_default()
    .unwrap();
    assert_eq!(hello().await.cipher_suites, [only.suite()]);
}

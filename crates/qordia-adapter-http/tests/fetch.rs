//! `HttpFetch` against a real HTTP server on loopback, with canned answers per path.
#![cfg(test)]

use std::time::Duration;

use qordia_adapter_http::{HttpFetch, Network};
use qordia_manifest::NetworkRefusal;
use qordia_runtime::{Fetch, FetchError};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

const MAX: usize = 64;

fn answer(path: &str) -> Option<String> {
    let redirect =
        |to: &str| format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n");
    let ok = |body: &str| {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    Some(match path {
        "/ok" => ok("hello"),
        "/missing" => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_owned(),
        "/declared-big" => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", MAX + 1),
        "/streamed-big" => format!(
            "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{}",
            "x".repeat(MAX + 1)
        ),
        "/hop" => redirect("/ok"),
        "/away" => redirect("http://example.com/"),
        "/loop" => redirect("/loop"),
        "/hops/0" => ok("arrived"),
        hops if hops.starts_with("/hops/") => {
            let n: u8 = hops.trim_start_matches("/hops/").parse().unwrap();
            redirect(&format!("/hops/{}", n - 1))
        }
        _ => return None, // `/slow`: never answer
    })
}

/// Serves `answer` on a random loopback port and returns the base URL.
async fn server() -> Url {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut head = vec![0; 4096];
                let read = socket.read(&mut head).await.unwrap();
                let request = String::from_utf8_lossy(&head[..read]).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                match answer(&path) {
                    Some(response) => socket.write_all(response.as_bytes()).await.unwrap(),
                    None => tokio::time::sleep(Duration::from_secs(30)).await,
                }
            });
        }
    });
    Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap()
}

async fn fetch(path: &str) -> Result<qordia_runtime::Fetched, FetchError> {
    let base = server().await;
    let fetcher =
        HttpFetch::new(&Network::new(&[], &[]).unwrap(), Duration::from_millis(500)).unwrap();
    fetcher.fetch(&base.join(path).unwrap(), MAX).await
}

#[tokio::test]
async fn a_body_and_its_final_url_come_back() {
    let fetched = fetch("hop").await.unwrap();
    assert_eq!(fetched.body, b"hello");
    assert_eq!(fetched.url.path(), "/ok");
}

#[tokio::test]
async fn error_statuses_and_oversized_bodies_fail() {
    assert_eq!(fetch("missing").await, Err(FetchError::Status(404)));
    assert_eq!(fetch("declared-big").await, Err(FetchError::TooLarge(MAX)));
    assert_eq!(fetch("streamed-big").await, Err(FetchError::TooLarge(MAX)));
}

#[tokio::test]
async fn redirects_are_bounded_and_checked() {
    let away = fetch("away").await.unwrap_err();
    let refusal = NetworkRefusal {
        url: "http://example.com/".to_owned(),
    };
    assert_eq!(away, FetchError::NotAllowed(refusal));
    assert_eq!(fetch("hops/5").await.unwrap().body, b"arrived");
    let six = fetch("hops/6").await.unwrap_err();
    assert!(
        matches!(&six, FetchError::Redirect(m) if m.contains("more than 5 redirects")),
        "{six}"
    );
    let looping = fetch("loop").await.unwrap_err();
    assert!(
        matches!(&looping, FetchError::Redirect(m) if m.contains("more than 5 redirects")),
        "{looping}"
    );
}

#[tokio::test]
async fn a_silent_server_times_out() {
    assert_eq!(
        fetch("slow").await,
        Err(FetchError::Timeout(Duration::from_millis(500)))
    );
}

#[tokio::test]
async fn plain_http_to_a_remote_host_is_never_sent() {
    let fetcher = HttpFetch::new(&Network::new(&[], &[]).unwrap(), Duration::from_secs(1)).unwrap();
    let url = Url::parse("http://example.com/qordia.json").unwrap();
    let error = fetcher.fetch(&url, MAX).await.unwrap_err();
    assert_eq!(
        error,
        FetchError::NotAllowed(NetworkRefusal {
            url: "http://example.com/qordia.json".to_owned()
        })
    );
    assert_eq!(
        error.to_string(),
        "`http://example.com/qordia.json` is not https or http on localhost"
    );
}

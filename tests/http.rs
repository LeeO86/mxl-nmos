//! The node's own listener: broken requests, clients that go away, and the end.

mod common;

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use mxl_nmos::{Node, NodeImplementation, ResourceType, Role, Settings};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use uuid::Uuid;

type Serving = tokio::task::JoinHandle<std::io::Result<()>>;

async fn serve(implementation: NodeImplementation) -> (Node, SocketAddr, Serving) {
    serve_with(settings(), implementation).await
}

async fn serve_with(
    settings: Settings,
    implementation: NodeImplementation,
) -> (Node, SocketAddr, Serving) {
    let node = Node::new(settings, implementation.domains(domains)).unwrap();
    build(&node);
    let server = node.bind(([127, 0, 0, 1], 0).into()).await.unwrap();
    let addr = server.local_addr().unwrap();
    (node, addr, tokio::spawn(server.run()))
}

fn patch_request(node: &Node, flow: Uuid) -> String {
    let id = node.resource_id(ResourceType::Receiver, "audio-in");
    let body = json!({
        "master_enable": true,
        "activation": {"mode": "activate_immediate"},
        "transport_params": [{"mxl_domain_id": DOMAIN.to_string(), "mxl_flow_id": flow.to_string()}]
    })
    .to_string();
    format!(
        "PATCH /x-nmos/connection/v1.2/single/receivers/{id}/staged HTTP/1.1\r\nHost: x\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

/// Send `raw` and return what comes back within 300 ms.
async fn send(addr: SocketAddr, raw: &[u8]) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let _ = stream.write_all(raw).await;
    let mut buffer = vec![0; 4096];
    match tokio::time::timeout(Duration::from_millis(300), stream.read(&mut buffer)).await {
        Ok(Ok(n)) => String::from_utf8_lossy(&buffer[..n]).into(),
        _ => String::new(),
    }
}

#[tokio::test]
async fn broken_requests_do_not_end_the_server() {
    let (node, addr, serving) =
        serve(NodeImplementation::new(|_| Box::pin(async { Ok(()) }))).await;
    let staged = format!(
        "/x-nmos/connection/v1.2/single/receivers/{}/staged",
        node.resource_id(ResourceType::Receiver, "audio-in")
    );
    let mut requests: Vec<Vec<u8>> = vec![
        b"\r\n\r\n".to_vec(),
        b"GET /\r\n\r\n".to_vec(),
        (0..=255).collect(),
        format!(
            "GET /x-nmos HTTP/1.1\r\nHost: x\r\nX: {}\r\n\r\n",
            "a".repeat(70_000)
        )
        .into(),
        format!(
            "PATCH {staged} HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nabc\r\n"
        )
        .into(),
    ];
    for length in [
        "abc",
        "",
        "-1",
        "99999999999999999999999",
        "18446744073709551615",
    ] {
        requests.push(
            format!("PATCH {staged} HTTP/1.1\r\nHost: x\r\nContent-Length: {length}\r\n\r\n{{}}")
                .into(),
        );
    }
    for id in [
        "%zz",
        "%00",
        "-1",
        "abc",
        "..%2f..",
        "99999999999999999999999",
    ] {
        requests.push(
            format!("GET /x-nmos/connection/v1.2/single/senders/{id}/active HTTP/1.1\r\nHost: x\r\n\r\n")
                .into(),
        );
    }
    for body in ["{", "[]", "null", "1", "\"x\"", &"{\"a\":".repeat(3000)] {
        for (method, path) in [
            ("PATCH", staged.as_str()),
            ("POST", "/x-nmos/connection/v1.2/bulk/receivers"),
        ] {
            requests.push(
                format!(
                    "{method} {path} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .into(),
            );
        }
    }
    for raw in requests {
        send(addr, &raw).await;
        let answer = send(addr, b"GET /x-nmos HTTP/1.1\r\nHost: x\r\n\r\n").await;
        assert!(
            answer.starts_with("HTTP/1.1 200"),
            "after {:?}",
            String::from_utf8_lossy(&raw[..raw.len().min(80)])
        );
    }
    assert!(!serving.is_finished());
}

#[tokio::test]
async fn an_activation_goes_on_when_the_client_goes_away() {
    let applied = Arc::new(AtomicBool::new(false));
    let seen = applied.clone();
    // The application switches at once and then waits for a confirmation.
    let (node, addr, _serving) = serve(NodeImplementation::new(move |_| {
        let applied = applied.clone();
        Box::pin(async move {
            applied.store(true, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(300)).await;
            Ok(())
        })
    }))
    .await;
    let flow = Uuid::new_v4();
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(patch_request(&node, flow).as_bytes())
        .await
        .unwrap();
    wait_for("the callback", 2, || seen.load(Ordering::SeqCst)).await;
    drop(stream);
    wait_for("/active shows what the application did", 2, || {
        node.active(Role::Receiver, "audio-in").unwrap().mxl_flow_id == Some(flow)
    })
    .await;
}

#[tokio::test]
async fn a_panic_in_the_callback_answers_500() {
    let (node, addr, _serving) = serve(NodeImplementation::new(|_| {
        Box::pin(async { panic!("bug in the application") })
    }))
    .await;
    let answer = send(addr, patch_request(&node, Uuid::new_v4()).as_bytes()).await;
    assert!(answer.starts_with("HTTP/1.1 500"), "{answer}");
    let active = node.active(Role::Receiver, "audio-in").unwrap();
    assert_eq!(active.mxl_flow_id, None);
}

#[tokio::test]
async fn an_unfinished_request_does_not_hold_up_the_shutdown() {
    let (node, addr, serving) =
        serve(NodeImplementation::new(|_| Box::pin(async { Ok(()) }))).await;
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /x-nmos HTTP/1.1\r\nHo")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    node.shutdown(Duration::from_secs(1)).await;
    tokio::time::timeout(Duration::from_secs(3), serving)
        .await
        .expect("the server ended")
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn a_running_activation_finishes_during_the_shutdown() {
    let (started, finished) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let (seen, done) = (started.clone(), finished.clone());
    let mut settings = settings();
    settings.activation_timeout = Duration::from_secs(2);
    let (node, addr, serving) = serve_with(
        settings,
        NodeImplementation::new(move |_| {
            let (started, finished) = (started.clone(), finished.clone());
            Box::pin(async move {
                started.store(true, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(1600)).await;
                finished.store(true, Ordering::SeqCst);
                Ok(())
            })
        }),
    )
    .await;
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(patch_request(&node, Uuid::new_v4()).as_bytes())
        .await
        .unwrap();
    wait_for("the callback", 2, || seen.load(Ordering::SeqCst)).await;
    node.shutdown(Duration::from_secs(1)).await;
    serving.await.unwrap().unwrap();
    assert!(done.load(Ordering::SeqCst));
}

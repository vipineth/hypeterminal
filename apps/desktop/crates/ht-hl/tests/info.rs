use ht_hl::info::{InfoClient, InfoError, InfoRequest};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

struct Received {
    request_line: String,
    content_type: Option<String>,
    body: Value,
}

/// Answers exactly one HTTP request with `status` and `body`, and reports what it received.
async fn respond_once(status: u16, body: String) -> (String, oneshot::Receiver<Received>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = oneshot::channel();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let (head_end, content_length) = loop {
            let n = socket.read(&mut chunk).await.unwrap();
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                let length = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .map(|v| v.trim().parse::<usize>().unwrap())
                    .unwrap_or(0);
                break (pos + 4, length);
            }
        };
        while buf.len() < head_end + content_length {
            let n = socket.read(&mut chunk).await.unwrap();
            buf.extend_from_slice(&chunk[..n]);
        }
        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
        let mut lines = head.lines();
        let request_line = lines.next().unwrap().to_string();
        let content_type = lines.find_map(|l| {
            l.to_lowercase()
                .strip_prefix("content-type:")
                .map(|v| v.trim().to_string())
        });
        let request_body =
            serde_json::from_slice(&buf[head_end..head_end + content_length]).unwrap();
        let reply = format!(
            "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(reply.as_bytes()).await.unwrap();
        tx.send(Received {
            request_line,
            content_type,
            body: request_body,
        })
        .ok();
    });
    (base_url, rx)
}

fn mainnet_fixture() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../terminal/fixtures/hl-mainnet-meta.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[tokio::test]
async fn posts_the_request_body_to_info_and_decodes_the_response() {
    let spot_meta = mainnet_fixture()["spotMeta"].clone();
    let (base_url, received) = respond_once(200, spot_meta.to_string()).await;

    let decoded: Value = InfoClient::with_base_url(&base_url)
        .request(&InfoRequest::SpotMeta)
        .await
        .unwrap();

    assert_eq!(decoded, spot_meta);
    let received = received.await.unwrap();
    assert_eq!(received.request_line, "POST /info HTTP/1.1");
    assert_eq!(received.content_type.as_deref(), Some("application/json"));
    assert_eq!(received.body, json!({ "type": "spotMeta" }));
}

#[test]
fn request_bodies_match_the_api_type_strings() {
    let cases = [
        (InfoRequest::Meta { dex: None }, json!({ "type": "meta" })),
        (
            InfoRequest::Meta {
                dex: Some("xyz".into()),
            },
            json!({ "type": "meta", "dex": "xyz" }),
        ),
        (
            InfoRequest::MetaAndAssetCtxs { dex: None },
            json!({ "type": "metaAndAssetCtxs" }),
        ),
        (InfoRequest::SpotMeta, json!({ "type": "spotMeta" })),
        (
            InfoRequest::SpotMetaAndAssetCtxs,
            json!({ "type": "spotMetaAndAssetCtxs" }),
        ),
        (InfoRequest::PerpDexs, json!({ "type": "perpDexs" })),
        (InfoRequest::AllPerpMetas, json!({ "type": "allPerpMetas" })),
        (InfoRequest::OutcomeMeta, json!({ "type": "outcomeMeta" })),
    ];
    for (request, expected) in cases {
        assert_eq!(serde_json::to_value(&request).unwrap(), expected);
    }
}

#[tokio::test]
async fn non_success_status_is_a_status_error() {
    let (base_url, _received) = respond_once(422, "\"bad request\"".into()).await;
    let result = InfoClient::with_base_url(&base_url)
        .request::<Value>(&InfoRequest::PerpDexs)
        .await;
    match result {
        Err(InfoError::Status { status, body }) => {
            assert_eq!(status, 422);
            assert_eq!(body, "\"bad request\"");
        }
        other => panic!("expected a status error, got {other:?}"),
    }
}

#[tokio::test]
async fn a_body_of_the_wrong_shape_is_a_decode_error() {
    let (base_url, _received) = respond_once(200, "{\"universe\":[]}".into()).await;
    let result = InfoClient::with_base_url(&base_url)
        .request::<Vec<Value>>(&InfoRequest::PerpDexs)
        .await;
    assert!(
        matches!(result, Err(InfoError::Decode(_))),
        "got {result:?}"
    );
}

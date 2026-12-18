use super::*;
use std::time::Duration;
use tokio::time::timeout;

#[tokio::test]
async fn refuses_unbound_services_and_invalid_frames() {
    for frame in [
        *b"OTHER-MUX",
        [1, 0, 0, 0, 1, 0, 0, 0, 0],
        [2, 0, 0, 0, 1, 0, 0, 0, 0],
        [0, 0, 0, 0, 0, 0, 0, 128, 1],
        [1, 0, 0, 0, 0, 0, 0, 0, 0],
    ] {
        let (mut guest, pipe) = tokio::io::duplex(128);
        let (reader, writer) = tokio::io::split(pipe);
        let mut browser = Services::default().connect(reader, writer);
        if frame != *b"OTHER-MUX" {
            guest.write_all(b"HUTR-MUX1").await.unwrap();
        }
        guest.write_all(&frame).await.unwrap();
        let size = timeout(Duration::from_secs(2), browser.read(&mut [0]))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(size, 0);
    }
}

#[tokio::test]
async fn fragmented_control_frames_remain_ordered() {
    let (mut guest, pipe) = tokio::io::duplex(7);
    let (reader, writer) = tokio::io::split(pipe);
    let mut browser = Services::default().connect(reader, writer);
    timeout(Duration::from_secs(2), async {
        guest.write_all(b"HUTR-MUX1").await.unwrap();
        for data in [b"one", b"two"] {
            guest.write_all(&[0, 0, 0, 0, 0, 0, 0, 0, 3]).await.unwrap();
            guest.write_all(data).await.unwrap();
        }
        let mut bytes = [0; 6];
        browser.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"onetwo");
        browser.write_all(b"ok").await.unwrap();
        let mut response = [0; 11];
        guest.read_exact(&mut response).await.unwrap();
        assert_eq!(&response, b"\0\0\0\0\0\0\0\0\x02ok");
    })
    .await
    .unwrap();
}

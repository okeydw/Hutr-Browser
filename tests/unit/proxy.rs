use super::*;

async fn head(socket: &mut TcpStream) -> Result<String> {
    let mut buffer = Vec::new();
    while !buffer.ends_with(b"\r\n\r\n") {
        ensure!(buffer.len() < 8192, "Invalid response");
        buffer.push(socket.read_u8().await?);
    }
    Ok(String::from_utf8(buffer)?)
}

async fn mock_proxy(marker: u8) -> Result<(Route, JoinHandle<()>)> {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    let address = listener.local_addr()?;
    let (proxy, password) = Proxy::parse(&format!("http://{address}"), None)?;
    let handle = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let request = head(&mut socket).await.unwrap();
        assert!(request.starts_with("CONNECT origin.example:443 HTTP/1.1"));
        socket.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await.unwrap();
        socket.write_u8(marker).await.unwrap();
        let _ = socket.read_u8().await;
    });
    Ok((Route { id: Uuid::new_v4(), proxy, password }, handle))
}

async fn connect(gateway: &Gateway) -> Result<(TcpStream, String)> {
    let mut socket = TcpStream::connect(gateway.address()).await?;
    socket.write_all(b"CONNECT origin.example:443 HTTP/1.1\r\nHost: origin.example:443\r\n\r\n").await?;
    let response = head(&mut socket).await?;
    Ok((socket, response))
}

#[tokio::test]
async fn failover_closes_old_tunnels_and_waits_without_an_upstream() -> Result<()> {
    timeout(Duration::from_secs(5), async {
        let (first, first_task) = mock_proxy(1).await?;
        let (second, second_task) = mock_proxy(2).await?;
        let gateway = Gateway::listen(Some(first)).await?;
        let (mut original, response) = connect(&gateway).await?;
        assert!(response.starts_with("HTTP/1.1 200"));
        assert_eq!(original.read_u8().await?, 1);
        gateway.switch(Some(second));
        assert!(original.read_u8().await.is_err());
        let (mut replacement, response) = connect(&gateway).await?;
        assert!(response.starts_with("HTTP/1.1 200"));
        assert_eq!(replacement.read_u8().await?, 2);
        gateway.switch(None);
        assert!(replacement.read_u8().await.is_err());
        let (_, response) = connect(&gateway).await?;
        assert!(response.starts_with("HTTP/1.1 503"));
        first_task.await?;
        second_task.await?;
        Ok::<_, anyhow::Error>(())
    }).await??;
    Ok(())
}

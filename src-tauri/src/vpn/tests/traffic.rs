use super::super::{config, import, write_config, Mode, VpnSettings};
use serde_json::{json, Value};
use std::net::TcpListener;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};

// The only route installed on the disposable Windows runner is this test address.
// No service listens there. The VLESS test server alone can return the local response.
const DESTINATION: &str = "198.51.100.42";
const CLIENT_ID: &str = "604bc840-5701-4c54-9273-11907fde01a7";

async fn wait_for_tunnel_adapter(client: &mut Child) {
    tokio::time::timeout(Duration::from_secs(25), async {
        loop {
            if let Some(status) = client.try_wait().unwrap() {
                panic!("client exited before the TUN adapter appeared: {status}");
            }
            let ready = Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!(
                        "if (Get-NetAdapter -Name '{}' -ErrorAction SilentlyContinue) {{ exit 0 }} else {{ exit 1 }}",
                        config::TUN_NAME
                    ),
                ])
                .status()
                .await
                .map(|status| status.success())
                .unwrap_or(false);
            if ready {
                // Routes are installed just after the adapter alias becomes visible.
                tokio::time::sleep(Duration::from_millis(500)).await;
                return;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("TUN adapter {} did not appear", config::TUN_NAME));
}

async fn start_core(
    directory: &Path,
    name: &str,
    binary: &Path,
    flag: &str,
    config: &Value,
    port: u16,
) -> Child {
    let path = directory.join(format!("{name}.json"));
    write_config(&path, config).unwrap();
    let mut child = Command::new(binary)
        .args(["run", flag])
        .arg(path)
        .current_dir(directory)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                panic!("{name} exited during startup: {status}");
            }
            if tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .is_ok()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{name} did not open its listener"));
    child
}

#[tokio::test]
async fn transfers_data_through_packaged_engines_and_windows_tunnel() {
    let Some(sing) = std::env::var_os("EASYZAPRET_TEST_SINGBOX") else {
        return;
    };
    let xray = std::env::var_os("EASYZAPRET_TEST_XRAY").unwrap();
    let test_tun = cfg!(windows) && std::env::var_os("EASYZAPRET_TEST_WINDOWS_TUN").is_some();
    let directory =
        std::env::temp_dir().join(format!("easyzapret-traffic-{}", rand::random::<u64>()));
    std::fs::create_dir(&directory).unwrap();
    let web = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let origin = web.local_addr().unwrap();
    let token = format!("easyzapret-{}", rand::random::<u64>());
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{token}",
        token.len()
    );
    let requests = if test_tun { 2 } else { 1 };
    let responder = tokio::spawn(async move {
        for _ in 0..requests {
            let (mut socket, _) = web.accept().await.unwrap();
            let mut header = [0; 512];
            assert!(socket.read(&mut header).await.unwrap() > 0);
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
        }
    });

    let remote = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let remote_port = remote.local_addr().unwrap().port();
    let local_port = loop {
        let first = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = first.local_addr().unwrap().port();
        if port <= 65533 && TcpListener::bind(("127.0.0.1", port + 1)).is_ok() {
            break port;
        }
    };
    let settings = VpnSettings {
        local_port,
        mode: if test_tun { Mode::All } else { Mode::Proxy },
        bypass_lan: false,
        ..Default::default()
    };
    let url = format!("vless://{CLIENT_ID}@127.0.0.1:{remote_port}?security=none&type=tcp#Local");
    let profile = import::parse(&url).unwrap().remove(0);
    let server = json!({
        "inbounds": [{"listen":"127.0.0.1","port":remote_port,"protocol":"vless",
            "settings":{"clients":[{"id":CLIENT_ID}],"decryption":"none"}}],
        "outbounds": [{"protocol":"freedom","settings":{"redirect":origin.to_string()}}]
    });
    drop(remote);
    let mut peer = start_core(
        &directory,
        "peer",
        Path::new(&xray),
        "-config",
        &server,
        remote_port,
    )
    .await;
    let mut bridge = start_core(
        &directory,
        "bridge",
        Path::new(&xray),
        "-config",
        &config::xray_config(&settings, &profile),
        local_port + 1,
    )
    .await;
    let mut tunnel = config::build(&settings, &profile).unwrap();
    if test_tun {
        tunnel["inbounds"][1]["route_address"] = json!([format!("{DESTINATION}/32")]);
    }
    let mut client = start_core(
        &directory,
        "client",
        Path::new(&sing),
        "-c",
        &tunnel,
        local_port,
    )
    .await;
    if test_tun {
        wait_for_tunnel_adapter(&mut client).await;
    }

    for direct_socket in [false, true].into_iter().take(requests) {
        let path = if direct_socket { "tun" } else { "proxy" };
        let mut http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(10));
        if !direct_socket {
            http =
                http.proxy(reqwest::Proxy::all(format!("http://127.0.0.1:{local_port}")).unwrap());
        }
        let body = http
            .build()
            .unwrap()
            .get(format!("http://{DESTINATION}/probe"))
            .send()
            .await
            .unwrap_or_else(|error| panic!("{path} probe failed: {error}"))
            .error_for_status()
            .unwrap_or_else(|error| panic!("{path} probe status failed: {error}"))
            .text()
            .await
            .unwrap_or_else(|error| panic!("{path} probe body failed: {error}"));
        assert_eq!(body, token, "{path} probe returned unexpected body");
    }
    responder.await.unwrap();
    client.kill().await.unwrap();
    bridge.kill().await.unwrap();
    peer.kill().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

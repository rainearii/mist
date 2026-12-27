//! Shows and removes certificates that the player trusts. The client keeps
//! the list, and only its own question can add to it.
use super::*;
use std::net::Ipv6Addr;

fn server(host: &str, port: u16) -> Result<String> {
    if port == 0
        || host.is_empty()
        || host.starts_with('-')
        || host.contains(|c: char| c.is_whitespace() || c.is_control())
    {
        return Err("Enter a server address and port first.".into());
    }
    let host = host.to_ascii_lowercase();
    Ok(if host.parse::<Ipv6Addr>().is_ok() {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    })
}

/// Finds the fingerprint in the client's list of `ADDRESS FINGERPRINT` lines.
fn find(list: &str, address: &str) -> Option<String> {
    list.lines()
        .filter_map(|line| line.split_once(' '))
        .find(|(known, _)| *known == address)
        .map(|(_, fingerprint)| fingerprint.to_owned())
}

async fn client(args: Vec<String>) -> Result<String> {
    tauri::async_runtime::spawn_blocking(move || packages::output(args))
        .await
        .map_err(|e| e.to_string())?
        .map(|text| String::from_utf8_lossy(&text).into_owned())
}

/// The fingerprint of the certificate trusted for this server, if there is one.
#[tauri::command]
pub(super) async fn trusted_certificate(host: String, port: u16) -> Result<Option<String>> {
    let address = server(&host, port)?;
    let list = client(vec!["--trusted-certificates".into()]).await?;
    Ok(find(&list, &address))
}

/// Stops trusting the certificate of this server.
#[tauri::command]
pub(super) async fn forget_certificate(host: String, port: u16) -> Result<()> {
    server(&host, port)?;
    client(vec!["--forget-certificate".into(), host, port.to_string()])
        .await
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_the_exact_server() {
        let list = "game.example:443 AA:BB\n[::1]:443 CC:DD\n";
        let found = |host, port| find(list, &server(host, port).unwrap());
        assert_eq!(found("Game.Example", 443).as_deref(), Some("AA:BB"));
        assert_eq!(found("::1", 443).as_deref(), Some("CC:DD"));
        assert_eq!(found("game.example", 44), None);
        assert_eq!(found("ame.example", 443), None);
        for host in ["", "--web", "a b"] {
            assert!(server(host, 443).is_err());
        }
    }
}
